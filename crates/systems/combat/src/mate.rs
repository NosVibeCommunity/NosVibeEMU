//! A companion in combat (task 6.6, D120; `docs/spec/companions/combat.md`): its attack landed through the one hit
//! path ([`attacks`], `Event::MateAttacks`), its gauges after a change of HP ([`send_gauges`]), its death ([`died`]).
//!
//! The orders are checked where the client sends them (the companions system: `suctl`, `u_pet`, `u_ps`, D116);
//! combat lands what was ordered: the pipeline, `su` to the instance, the damage path, the skill's per-cast effects.
//! A companion's HP and MP are its record's (on its owner); its maxima its sheet's.

use crate::cast::{self, Shown};
use crate::hit::Weapon;
use crate::{Reads, entity_ref, procs};
use content::{SkillDef, SkillHit};
use effects::{Activation, EffectKind, TriggerEvent};
use game_api::{Audience, CompanionRef, Ctx, Entity, Event, MateKey, Player, PlayerKey};
use packets::combat::Died;
use packets::companions::{MateGauges, PstBuffs};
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

/// `pst 2` of a companion to its owner: its HP and MP after a hit, a heal or its death.
///
/// Source: reference server, the mate's life packet after every change of its HP or MP (`pst`).
pub fn send_gauges(ctx: &mut Ctx<'_>, mate: MateKey) {
    let Some((owner, _)) = owner_of(ctx, mate) else {
        return;
    };
    let (hp_max, mp_max) = maxima(ctx, mate).unwrap_or((0, 0));
    let Some((id, kind, hp, mp)) = ctx
        .world()
        .mate_record(mate)
        .map(|(m, record)| (m.client_id().get(), record.at().kind.code(), record.hp, record.mp))
    else {
        return;
    };
    ctx.send(
        owner,
        &MateGauges {
            kind: NpcTag,
            id,
            mate_kind: kind,
            hp_percent: MonsterSheet::percent(hp, hp_max),
            mp_percent: MonsterSheet::percent(mp, mp_max),
            hp,
            mp,
            unknown_7: 0,
            unknown_8: 0,
            unknown_9: 0,
            buffs: PstBuffs(&[]),
        },
    );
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

/// On [`Event::MateAttacks`]: the companion's attack lands on its target, through the pipeline as every caster's
/// (D120): `su` to the instance, the damage path (a kill credited to its owner: `hit::take_hp`), then for a skill
/// the enemies within its area around the target (an area skill) and its per-cast effects; a partner card skill's
/// amounts scaled by its rank (D123). A skill aimed at the companion itself (its user, or a dash that moved it) hits
/// the enemies of its area around it, else shows on it without damage, and its per-cast effects count it as an ally.
/// Nothing for a dead or gone companion, or a target that is neither a living monster of its instance nor itself
/// (checked again: the order was checked when the client sent it). Its last attack's time is kept (regeneration waits
/// after it).
///
/// Source: reference server, the mate's skill execution (`BattleExecuteSkillEvent` on its target, its area by the
/// skill's hit kind, the skill's BCards on cast).
pub fn attacks(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::MateAttacks {
        mate,
        target,
        skill,
        rank,
        scale,
        effect,
        ..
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
    let on_self = target == me;
    if !on_self {
        let Entity::Monster(monster) = target else {
            return;
        };
        if monster.instance() != mate.instance() || !cast::enemy(ctx, target) {
            return;
        }
    }
    let Some(shown) = shown(ctx, mate, skill, effect) else {
        return;
    };
    let now = ctx.now();
    if let Some(m) = ctx.mate_mut(mate) {
        m.fight.attacked_at = Some(now);
    }
    let weapon = match skill {
        None => Weapon::Basic,
        Some(skill) if rank > 0 => Weapon::Ranked(skill, scale),
        Some(skill) => Weapon::Skill(skill),
    };
    let landing = if on_self {
        None
    } else {
        cast::deliver(ctx, me, target, weapon, shown, false)
    };
    let Some(def) = skill.and_then(|skill| ctx.view::<Reads>().skill(skill)) else {
        return;
    };
    let around = matches!(def.hit, SkillHit::EnemiesInArea)
        || (def.hit == SkillHit::SpecialArea
            && (on_self || landing.is_some_and(|l| l != rules::combat::Landing::Miss)));
    let mut hits = usize::from(landing.is_some());
    if around && def.area > 0 {
        hits += area(ctx, mate, def, weapon, target, shown);
    }
    if on_self && hits == 0 {
        cast::show(ctx, me, me, shown, cast::NO_DAMAGE);
    }
    procs::on_cast(ctx, me, def, on_self);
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
        if cast::enemy(ctx, other) && cast::deliver(ctx, Entity::Mate(mate), other, weapon, shown, true).is_some() {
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
