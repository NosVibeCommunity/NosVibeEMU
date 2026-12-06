//! A companion in combat (task 6.6, D120; `docs/spec/companions/combat.md`): its attack landed through the one hit
//! path ([`attacks`], `Event::MateAttacks`), its gauges after a change of HP ([`send_gauges`]), its death ([`died`]).
//!
//! The orders are checked where the client sends them (the companions system: `suctl`, `u_pet`, `u_ps`, D116);
//! combat lands what was ordered: the pipeline, `su` to the instance, the damage path, the skill's per-cast effects.
//! A companion's HP and MP are its record's (on its owner); its maxima its sheet's.

use crate::cast::{self, Shown};
use crate::hit::{Ranked, Weapon};
use crate::{Reads, entity_ref, procs};
use content::{SkillAffects, SkillDef, SkillHit, SkillTarget};
use effects::{Activation, EffectKind, TriggerEvent};
use game_api::{Audience, CompanionRef, Ctx, Entity, Event, MateKey, Player, PlayerKey};
use packets::combat::Died;
use packets::companions::{MateGauges, PstBuff, PstBuffs};
use packets::monsters::NpcTag;
use rules::procs::order;
use rules::stats::MonsterSheet;

/// The hit animation of a companion's basic attack.
///
/// Source: reference server, a mate's basic skill (`HitAnimation = 11`).
pub const BASIC_ANIMATION: i32 = 11;

/// The longest cooldown a companion's basic attack shows and waits, in tenths of a second.
///
/// Source: reference server, the `suctl` handler (a basic attack's cooldown above 10 tenths is cut to 10).
pub const BASIC_COOLDOWN_CAP: u16 = 10;

/// A companion's owner and record.
#[must_use]
pub fn owner_of(ctx: &Ctx<'_>, mate: MateKey) -> Option<(PlayerKey, CompanionRef)> {
    ctx.mate(mate).map(|m| (m.owner(), m.companion()))
}

/// A companion's HP and MP maxima, from its sheet; `None` for one gone or without a sheet.
#[must_use]
pub fn maxima(ctx: &Ctx<'_>, mate: MateKey) -> Option<(u32, u32)> {
    let vitals = ctx.world().mate_sheet(mate)?.vitals();
    Some((
        u32::try_from(vitals.hp_max).unwrap_or(0),
        u32::try_from(vitals.mp_max).unwrap_or(0),
    ))
}

/// The most running buffs a companion's `pst` lists (the first, in the order they landed).
const PST_BUFFS: usize = 32;

/// `pst 2` of a companion to its owner: its HP and MP after a hit, a heal or its death, and its running buffs.
///
/// Source: reference server, the mate's life packet after every change of its HP or MP (`pst`: its buffs, each its
/// card and caster level).
pub fn send_gauges(ctx: &mut Ctx<'_>, mate: MateKey) {
    let Some((owner, _)) = owner_of(ctx, mate) else {
        return;
    };
    let (hp_max, mp_max) = maxima(ctx, mate).unwrap_or((0, 0));
    ctx.send_with(owner, |world, out| {
        let Some((m, record)) = world.mate_record(mate) else {
            return;
        };
        let mut buffs = [PstBuff { card: 0, level: 0 }; PST_BUFFS];
        let mut count = 0;
        let running = world
            .effects(Entity::Mate(mate))
            .map_or(&[][..], game_api::Effects::buffs);
        for (slot, buff) in buffs.iter_mut().zip(running) {
            *slot = PstBuff {
                card: buff.card.get(),
                level: buff.level,
            };
            count += 1;
        }
        out.packet(&MateGauges {
            kind: NpcTag,
            id: m.client_id().get(),
            mate_kind: record.at().kind.code(),
            hp_percent: MonsterSheet::percent(record.hp, hp_max),
            mp_percent: MonsterSheet::percent(record.mp, mp_max),
            hp: record.hp,
            mp: record.mp,
            unknown_7: 0,
            unknown_8: 0,
            unknown_9: 0,
            buffs: PstBuffs(buffs.get(..count).unwrap_or_default()),
        });
    });
}

/// What `su` shows of a companion's attack: its basic attack (number 0, animation 11, its monster's attack effect or
/// the one the order names, its monster's cooldown at most 1 s), or its skill. `None` for a skill the version lacks.
///
/// Source: reference server, a mate's basic skill (number 0, animation 11, its monster's `AttackEffect`, its basic
/// cooldown) and the `suctl` handler (the cooldown cut to 10 tenths; a transformed partner's basic attack effect
/// from its card's morph, which the order carries).
#[must_use]
pub fn shown(ctx: &Ctx<'_>, mate: MateKey, skill: Option<ids::SkillVnum>, effect: Option<i32>) -> Option<Shown> {
    let view = ctx.view::<Reads>();
    if let Some(skill) = skill {
        let def = view.skill(skill)?;
        return Some(Shown {
            skill: i32::from(skill.get()),
            cooldown: def.cooldown,
            animation: def.hit_animation,
            effect: def.hit_effect,
            dash: None,
        });
    }
    let (_, record) = ctx.world().mate_record(mate)?;
    let def = view.monster(record.vnum)?;
    let effect = effect.unwrap_or_else(|| i32::try_from(cast::ai_row(def, "attack_effect")).unwrap_or(0));
    Some(Shown {
        skill: 0,
        cooldown: basic_cooldown(def),
        animation: BASIC_ANIMATION,
        effect,
        dash: None,
    })
}

/// A companion's basic attack cooldown in tenths: its monster's, at most [`BASIC_COOLDOWN_CAP`].
#[must_use]
pub fn basic_cooldown(def: &content::MonsterDef) -> u16 {
    def.attack.cooldown.min(BASIC_COOLDOWN_CAP)
}

/// On [`Event::MateAttacks`]: the companion's attack or skill lands, by what the skill affects (D120), as a monster's
/// skill does ([`crate::monster::land`]):
///
/// - **enemies** (and a basic attack): the hit through the pipeline on its target (`su` to the instance, the damage
///   path: a kill credited to its owner, `hit::take_hp`), then for an area skill the enemies around the target; a
///   skill aimed at the companion itself hits the enemies around it, else shows on it without damage;
/// - **a debuff**: no damage: `su` without damage on its target (`-1`) and the enemies of its area (`5`), its
///   per-target effects on each (`procs::on_target`);
/// - **a buff for allies**: on the ally it was aimed at (its owner or a mate of its owner), `su` without damage and its
///   per-target effects there; aimed at itself, on itself.
///
/// Then its per-cast effects on itself. A partner card skill's amounts are scaled by its rank and its ranked buffs land
/// at its rank (D123). A dash's `su` names the cell it landed on. Nothing for a dead or gone companion, or a target
/// that is not what the skill affects (a living monster of its instance; an ally; itself): checked again, the order
/// was checked when the client sent it. Its last attack's time is kept (regeneration waits after it).
///
/// Source: reference server, the mate's skill execution (`BattleExecuteSkillEvent` on its target, its area by the
/// skill's hit kind, damage, debuff for enemies or buff for allies by what it affects, the skill's BCards; a partner
/// skill's BCards by its rank).
pub fn attacks(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::MateAttacks {
        mate,
        target,
        skill,
        rank,
        scale,
        effect,
        dash,
    } = *event
    else {
        return;
    };
    if !ctx
        .world()
        .mate_record(mate)
        .is_some_and(|(_, record)| record.is_alive())
    {
        return;
    }
    let me = Entity::Mate(mate);
    let def = skill.and_then(|skill| ctx.view::<Reads>().skill(skill));
    if skill.is_some() && def.is_none() {
        return;
    }
    let affects = def.map_or(SkillAffects::Enemies, |def| def.affects);
    let on_self = target == me;
    let fits = on_self
        || match affects {
            SkillAffects::BuffForAllies => ally(ctx, mate, target),
            SkillAffects::Enemies | SkillAffects::DebuffForEnemies => {
                matches!(target, Entity::Monster(monster) if monster.instance() == mate.instance())
                    && cast::enemy(ctx, target)
            }
            SkillAffects::None => false,
        };
    if !fits {
        return;
    }
    let Some(mut shown) = shown(ctx, mate, skill, effect) else {
        return;
    };
    shown.dash = dash;
    let now = ctx.now();
    if let Some(m) = ctx.mate_mut(mate) {
        m.fight.attacked_at = Some(now);
    }
    let ranked = (rank > 0).then_some(Ranked { rank, scale });
    let weapon = match (skill, ranked) {
        (None, _) => Weapon::Basic,
        (Some(skill), Some(ranked)) => Weapon::Ranked(skill, ranked),
        (Some(skill), None) => Weapon::Skill(skill),
    };
    let Some(def) = def else {
        if !on_self {
            cast::deliver(ctx, me, target, weapon, shown, cast::Spot::Main);
        }
        return;
    };
    let ally = match affects {
        SkillAffects::Enemies => {
            // An area around the companion shows on it first (`su` on itself, no damage, mode -2), as a player's
            // does (`cast.rs`).
            let around_me = on_self && def.target == SkillTarget::User && def.hit == SkillHit::EnemiesInArea;
            if around_me {
                cast::show(ctx, me, me, shown, cast::NO_DAMAGE_FAIL);
            }
            let landing = if on_self {
                None
            } else {
                cast::deliver(ctx, me, target, weapon, shown, cast::Spot::Main)
            };
            let around = matches!(def.hit, SkillHit::EnemiesInArea)
                || (def.hit == SkillHit::SpecialArea
                    && (on_self || landing.is_some_and(|l| l != rules::combat::Landing::Miss)));
            let mut hits = usize::from(landing.is_some());
            if around && def.area > 0 {
                hits += area(ctx, mate, def, weapon, target, shown);
            }
            if on_self && hits == 0 && !around_me {
                cast::show(ctx, me, me, shown, cast::NO_DAMAGE);
            }
            on_self
        }
        SkillAffects::DebuffForEnemies => {
            // Aimed at an enemy: `su` on it without damage; on itself: `su` of the companion on itself first (no
            // damage, mode -2), as a player's debuff (`cast.rs`).
            if on_self {
                cast::show(ctx, me, me, shown, cast::NO_DAMAGE_FAIL);
            } else {
                cast::show(ctx, me, target, shown, cast::NO_DAMAGE);
                procs::on_target(ctx, me, def, target, ranked);
            }
            if def.hit == SkillHit::EnemiesInArea && def.area > 0 {
                debuff_area(ctx, mate, def, target, shown, ranked);
            }
            false
        }
        SkillAffects::BuffForAllies => {
            cast::show(ctx, me, target, shown, cast::NO_DAMAGE);
            if !on_self {
                procs::on_target(ctx, me, def, target, ranked);
            }
            on_self
        }
        SkillAffects::None => {
            cast::show(ctx, me, me, shown, cast::NO_DAMAGE);
            on_self
        }
    };
    procs::on_cast(ctx, me, def, ally, ranked);
}

/// Whether `target` is an ally of `mate` a skill that buffs allies may land on: its owner, or a mate of its owner, on
/// its instance and alive (no groups yet: plan, Phase 8).
///
/// Source: reference server, `u_ps` (a skill that buffs allies goes to a friendly player, pet or partner).
#[must_use]
pub fn ally(ctx: &Ctx<'_>, mate: MateKey, target: Entity) -> bool {
    let Some(owner) = ctx.mate(mate).map(game_api::Mate::owner) else {
        return false;
    };
    match target {
        Entity::Player(player) => {
            player == owner
                && ctx
                    .player(player)
                    .is_some_and(|p| !p.fight.is_dead() && p.instance() == Some(mate.instance()))
        }
        Entity::Mate(other) => {
            other.instance() == mate.instance()
                && ctx
                    .world()
                    .mate_record(other)
                    .is_some_and(|(m, record)| m.owner() == owner && record.is_alive())
        }
        Entity::Monster(_) | Entity::Npc(_) | Entity::Ground(_) => false,
    }
}

/// The enemies of a companion's debuff area around its target (or itself), but the target: `su` without damage
/// (`5`) and the debuff's per-target effects on each; how many it reached.
fn debuff_area(
    ctx: &mut Ctx<'_>,
    mate: MateKey,
    def: &SkillDef,
    target: Entity,
    shown: Shown,
    ranked: Option<Ranked>,
) -> usize {
    let Some(centre) = crate::hit::cell_of(ctx.world(), target) else {
        return 0;
    };
    let me = Entity::Mate(mate);
    let except = (target != me).then_some(target);
    let mut hits = 0;
    for other in cast::enemies_around(ctx, mate.instance(), centre, def.area, except)
        .into_iter()
        .flatten()
    {
        if cast::enemy(ctx, other) {
            cast::show(ctx, me, other, shown, crate::monster::AREA_HIT);
            procs::on_target(ctx, me, def, other, ranked);
            hits += 1;
        }
    }
    hits
}

/// The enemies within a companion's area skill around its target (or itself), but the target; how many it hit.
fn area(ctx: &mut Ctx<'_>, mate: MateKey, def: &SkillDef, weapon: Weapon, target: Entity, shown: Shown) -> usize {
    let Some(centre) = crate::hit::cell_of(ctx.world(), target) else {
        return 0;
    };
    let mut hits = 0;
    for other in cast::enemies_around(ctx, mate.instance(), centre, def.area, Some(target))
        .into_iter()
        .flatten()
    {
        if cast::enemy(ctx, other)
            && cast::deliver(ctx, Entity::Mate(mate), other, weapon, shown, cast::Spot::Around).is_some()
        {
            hits += 1;
        }
    }
    hits
}

/// A companion's death: `die` to its instance, its owner's `MateDeath` effects (and `AllMatesDown`'s when no team
/// member of its owner lives any more), then `Died` (the companions system decides its fate: a saver or the
/// kennel). It stays on the map, dead, until then (the client draws it fallen).
///
/// Source: reference server, a mate's death (the death packet to the map, the mate death BCard event on its owner,
/// the mate death event: the revival or the Miniland) and the decode table (`mate_death`, `all_mates_down`).
pub fn died(ctx: &mut Ctx<'_>, key: MateKey, killer: Option<Entity>) {
    let Some(me) = entity_ref(ctx.world(), Entity::Mate(key)) else {
        return;
    };
    let killer_ref = killer.and_then(|k| entity_ref(ctx.world(), k)).unwrap_or(me);
    ctx.broadcast(
        Audience::Instance(key.instance()),
        &Died {
            entity: me,
            killer: killer_ref,
        },
    );
    if let Some((owner, _)) = owner_of(ctx, key) {
        fire(ctx, owner, TriggerEvent::MateDeath);
        let anyone = ctx
            .player(owner)
            .and_then(Player::companions)
            .is_some_and(|c| c.team_members().any(game_api::Companion::is_alive));
        if !anyone {
            fire(ctx, owner, TriggerEvent::AllMatesDown);
        }
    }
    ctx.emit(Event::Died {
        entity: Entity::Mate(key),
        killer,
        first_damager: None,
    });
}

/// Fires `player`'s effects that act on `event` (its sheet's procs of that trigger): each rolls its chance (the
/// shard's generator) and its orders run as for a hit's procs, the player their holder.
///
/// Source: reference server, the BCard events on the owner (a proc's chance, then its card).
pub fn fire(ctx: &mut Ctx<'_>, player: PlayerKey, event: TriggerEvent) {
    let Some(count) = ctx.player(player).map(|p| p.stats.sheet.procs().len()) else {
        return;
    };
    for index in 0..count {
        let Some(entry) = ctx
            .player(player)
            .and_then(|p| p.stats.sheet.procs().get(index).copied())
        else {
            return;
        };
        if entry.effect.when != Activation::Trigger(event) {
            continue;
        }
        let EffectKind::Proc { action, .. } = entry.effect.what else {
            continue;
        };
        if entry.chance < 100 && i64::try_from(ctx.rng().below(100)).unwrap_or(i64::MAX) >= i64::from(entry.chance) {
            continue;
        }
        for one in order(action, &entry.effect, entry.amount).into_iter().flatten() {
            procs::carry_order(ctx, Entity::Player(player), None, one);
        }
    }
}
