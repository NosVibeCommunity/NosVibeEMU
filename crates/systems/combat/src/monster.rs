//! A monster's attack (`docs/spec/combat/hits.md` §4): `MonsterAttacks` answered through the same pipeline, a skill
//! cast like a player's (`ct`, its cast time, then its targets by its kinds), and the monsters' MP regeneration.

use crate::Reads;
use crate::cast::{self, NO_DAMAGE, Shown, Spot, TENTH_MS};
use crate::hit::{self, Weapon};
use crate::procs;
use content::{SkillAffects, SkillDef, SkillHit, SkillTarget};
use effects::StateFlag;
use game_api::{Audience, Ctx, Entity, EntityKinds, Event, MonsterCast, MonsterKey};
use ids::SkillVnum;
use packets::combat::CastStart;
use rules::combat::Landing;
use rules::position::octile_distance;

/// The hit animation of a monster's basic attack.
///
/// Source: reference server, a monster's basic skill (`HitAnimation = 11`).
pub const BASIC_ANIMATION: i32 = 11;

/// The `ai.behaviour` bit of a monster that regenerates its MP.
///
/// Source: reference server, monster behaviour flags (`RegeneratesMp = 1024`).
pub const REGENERATES_MP: i64 = 1024;

/// How often a monster that regenerates its MP gets some back, in milliseconds.
///
/// Source: reference server, a monster's mana regeneration (every 3 s).
pub const MP_REGEN_MS: u64 = 3_000;

/// The percent of its maximum MP a monster gets back each time (rounded down).
///
/// Source: reference server, a monster's mana regeneration (1 % of its maximum, truncated).
pub const MP_REGEN_PERCENT: u64 = 1;

/// The most players a monster's area skill reaches.
const MAX_TARGETS: usize = cast::MAX_TARGETS;

/// On `MonsterAttacks`: the monster attacks its target with the skill its AI chose, or with its basic attack when the
/// skill is cooling down, costs more MP than it has, or is not in the version (`docs/spec/monsters/ai.md` question
/// 4, settled). A skill used costs its MP and starts the monster's skill cooldown, and is cast like a player's
/// ([`begin`]). The target must be a living player or companion on the monster's instance, not an invisible game
/// master's; the AI checked the reach. A monster casting a skill does not attack meanwhile.
///
/// Source: reference server, monster fight (a drawn skill that cannot be used now is replaced by the basic attack in
/// the same think; the basic attack: number 0, hit animation 11, the monster's attack effect, its attack kind and
/// element); the skills' shared cooldown is ours (`hits.md` question 3).
pub fn attacks(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::MonsterAttacks { monster, target, skill } = *event else {
        return;
    };
    let (Entity::Player(_) | Entity::Mate(_)) = target else {
        return;
    };
    let Some(m) = ctx.monster(monster).copied() else {
        return;
    };
    if m.hp == 0 || m.cast.is_some() {
        return;
    }
    if !seen(ctx, monster, target) {
        return;
    }
    match choose(ctx, monster, skill) {
        (Weapon::Skill(skill) | Weapon::Ranked(skill, _), _) => begin(ctx, monster, skill, target),
        (weapon @ Weapon::Basic, shown) => {
            if in_basic_reach(ctx, monster, target) {
                cast::deliver(ctx, Entity::Monster(monster), target, weapon, shown, Spot::Main);
            }
        }
    }
}

/// Whether `target` stands within the monster's basic attack range (`attack.range`, the reference distance): the
/// AI checked the reach of the skill it chose, which may be longer than the basic attack that replaces it.
///
/// Source: reference server, monster fight (an unusable skill is replaced by the basic attack before the range
/// check; out of range the monster approaches).
fn in_basic_reach(ctx: &Ctx<'_>, monster: MonsterKey, target: Entity) -> bool {
    let range = ctx
        .monster(monster)
        .and_then(|m| ctx.view::<Reads>().monster(m.vnum))
        .map_or(0, |def| u32::from(def.attack.range));
    let world = ctx.world();
    match (
        hit::cell_of(world, Entity::Monster(monster)),
        hit::cell_of(world, target),
    ) {
        (Some(from), Some(to)) => octile_distance(from, to) <= range,
        _ => false,
    }
}

/// Whether `target` is a player or a companion the monster may hit: living, on its instance, not an invisible game
/// master (nor the companion of one).
fn seen(ctx: &Ctx<'_>, monster: MonsterKey, target: Entity) -> bool {
    match target {
        Entity::Player(player) => ctx
            .player(player)
            .is_some_and(|p| !p.fight.is_dead() && !p.flags.invisible && p.instance() == Some(monster.instance())),
        Entity::Mate(mate) => {
            mate.instance() == monster.instance()
                && ctx.world().mate_record(mate).is_some_and(|(m, record)| {
                    record.is_alive() && ctx.player(m.owner()).is_some_and(|p| !p.flags.invisible)
                })
        }
        _ => false,
    }
}

/// The weapon of the attack and what `su` shows of it: the skill when it can be used now (paid, its cooldown
/// started), else the basic attack.
fn choose(ctx: &mut Ctx<'_>, monster: MonsterKey, skill: Option<SkillVnum>) -> (Weapon, Shown) {
    let now = ctx.now();
    let view = ctx.view::<Reads>();
    let Some(m) = ctx.monster(monster).copied() else {
        return basic(ctx, monster);
    };
    let usable = skill
        .and_then(|skill| view.skill(skill).map(|def| (skill, def)))
        .filter(|(_, def)| m.skills_ready <= now && m.mp >= u32::from(def.mp_cost));
    let Some((skill, def)) = usable else {
        return basic(ctx, monster);
    };
    let (mp, cast_time, cooldown) = (u32::from(def.mp_cost), def.cast_time, def.cooldown);
    if let Some(m) = ctx.monster_mut(monster) {
        m.mp -= mp;
        // Source: reference server, the monster's last skill (its cooldown runs from the cast's end).
        let ends = now.plus_millis(u64::from(cast_time) * TENTH_MS);
        m.skills_ready = ends.plus_millis(u64::from(cooldown) * TENTH_MS);
    }
    (Weapon::Skill(skill), shown(def))
}

/// What `su` shows of a monster's skill.
fn shown(def: &SkillDef) -> Shown {
    Shown {
        skill: i32::from(def.id.get()),
        cooldown: def.cooldown,
        animation: def.hit_animation,
        effect: def.hit_effect,
        dash: None,
    }
}

/// The basic attack: number 0, animation 11, the monster's `attack_effect`.
fn basic(ctx: &Ctx<'_>, monster: MonsterKey) -> (Weapon, Shown) {
    let effect = ctx
        .monster(monster)
        .and_then(|m| ctx.view::<Reads>().monster(m.vnum))
        .map_or(0, |def| i32::try_from(cast::ai_row(def, "attack_effect")).unwrap_or(0));
    (
        Weapon::Basic,
        Shown {
            skill: 0,
            cooldown: 0,
            animation: BASIC_ANIMATION,
            effect,
            dash: None,
        },
    )
}

/// Whether a monster's skill is aimed at the monster itself: one aimed at its user, or one that buffs allies (a
/// monster's only ally is itself yet).
///
/// Source: reference server, monster fight (a skill aimed at itself targets the monster) and the skill's execution (a
/// buff for allies aimed at "self or target" turns to the caster when its target is an enemy).
fn on_self(def: &SkillDef) -> bool {
    def.target == SkillTarget::User || def.affects == SkillAffects::BuffForAllies
}

/// A skill paid for: `ct` to the instance (aimed at its target, or at itself), then it lands now, or when its cast
/// time is over (on the combat system's tick: [`land`]); meanwhile the monster stands and does not attack.
///
/// Source: reference server, monster fight (the cast packet, the cast's end `cast_time × 100` ms on, the next think
/// after it) and the skill's execution.
fn begin(ctx: &mut Ctx<'_>, monster: MonsterKey, skill: SkillVnum, target: Entity) {
    let now = ctx.now();
    let Some(def) = ctx.view::<Reads>().skill(skill) else {
        return;
    };
    let on_self = on_self(def);
    let aimed = if on_self { Entity::Monster(monster) } else { target };
    let me = crate::entity_ref(ctx.world(), Entity::Monster(monster));
    if let (Some(me), Some(whom)) = (me, crate::entity_ref(ctx.world(), aimed)) {
        let ct = CastStart::new(me, whom, skill.get(), def.cast_animation, def.cast_effect);
        ctx.broadcast(Audience::Instance(monster.instance()), &ct);
    }
    if def.cast_time == 0 {
        land(ctx, monster, MonsterCast::new(skill, on_self, now));
        return;
    }
    let ends = now.plus_millis(u64::from(def.cast_time) * TENTH_MS);
    if let Some(m) = ctx.monster_mut(monster) {
        m.cast = Some(MonsterCast::new(skill, on_self, ends));
        m.next_think = m.next_think.max(ends);
    }
}

/// A monster's skill lands, by the kind it affects: its damage on its target or on the players around it or around
/// the monster (as a player's skill, [`crate::cast::land`]); a debuff's effects on them instead of damage (`su`
/// without damage); a buff's on the monster itself. A monster that died, or that a state now keeps from attacking,
/// casts nothing; a target gone or dead is skipped. Its per-cast effects on itself run once.
///
/// Source: reference server, the skill's execution (damage, debuff for enemies, buff for allies; the targets of its
/// hit kind; `su` without damage for a debuff's main target (`-1`) and the others around (`5`), and on itself for a
/// buff).
pub fn land(ctx: &mut Ctx<'_>, monster: MonsterKey, cast: MonsterCast) {
    let Some(def) = ctx.view::<Reads>().skill(cast.skill) else {
        return;
    };
    let Some(m) = ctx.monster(monster).copied() else {
        return;
    };
    let held = ctx
        .effects(Entity::Monster(monster))
        .is_some_and(|effects| effects.states().contains(StateFlag::CannotAttack));
    if m.hp == 0 || held {
        return;
    }
    let me = Entity::Monster(monster);
    let target = m.ai.target().filter(|&target| seen(ctx, monster, target));
    let aimed = if cast.on_self { Some(me) } else { target };
    let Some(aimed) = aimed else {
        return;
    };
    let shown = shown(def);
    let weapon = Weapon::Skill(cast.skill);
    let mut hits = 0;
    // An area around the monster shows on it first (`su` on itself, no damage, mode -2), as a player's does
    // (`cast.rs`).
    let around_me = def.target == SkillTarget::User && def.hit == SkillHit::EnemiesInArea;
    match def.affects {
        SkillAffects::Enemies => {
            if around_me {
                cast::show(ctx, me, me, shown, cast::NO_DAMAGE_FAIL);
            }
            let first = (!cast.on_self).then_some(aimed);
            let go_on = match (def.hit, first) {
                (SkillHit::TargetOnly | SkillHit::SpecialArea, Some(first)) => {
                    match cast::deliver(ctx, me, first, weapon, shown, Spot::Main) {
                        Some(landing) => {
                            hits += 1;
                            def.hit == SkillHit::SpecialArea && landing != Landing::Miss
                        }
                        None => false,
                    }
                }
                // Aimed at a player: the area is around it and takes it in, the player hit first as a single target,
                // as a player's area skill does (`cast.rs`).
                (SkillHit::EnemiesInArea, Some(first)) => {
                    if cast::deliver(ctx, me, first, weapon, shown, Spot::Main).is_some() {
                        hits += 1;
                    }
                    true
                }
                (SkillHit::EnemiesInArea | SkillHit::SpecialArea, None) => true,
                _ => false,
            };
            if go_on && def.area > 0 {
                for player in players_around(ctx, monster, aimed, def.area, first)
                    .into_iter()
                    .flatten()
                {
                    if cast::deliver(ctx, me, player, weapon, shown, Spot::Around).is_some() {
                        hits += 1;
                    }
                }
            }
        }
        SkillAffects::DebuffForEnemies => {
            let first = (!cast.on_self).then_some(aimed);
            // On itself: `su` of the monster on itself first (no damage, mode -2), as a player's debuff (`cast.rs`).
            if first.is_none() {
                cast::show(ctx, me, me, shown, cast::NO_DAMAGE_FAIL);
                hits += 1;
            }
            if let Some(first) = first {
                cast::show(ctx, me, first, shown, NO_DAMAGE);
                procs::on_target(ctx, me, def, first, None);
                hits += 1;
            }
            if def.hit == SkillHit::EnemiesInArea && def.area > 0 {
                for player in players_around(ctx, monster, aimed, def.area, first)
                    .into_iter()
                    .flatten()
                {
                    cast::show(ctx, me, player, shown, AREA_HIT);
                    procs::on_target(ctx, me, def, player, None);
                    hits += 1;
                }
            }
        }
        SkillAffects::BuffForAllies | SkillAffects::None => {}
    }
    if hits == 0 && cast.on_self && !(around_me && def.affects == SkillAffects::Enemies) {
        cast::show(ctx, me, me, shown, NO_DAMAGE);
    }
    procs::on_cast(ctx, me, def, def.affects == SkillAffects::BuffForAllies, None);
}

/// The `su` hit mode of an entity reached in an area without damage.
///
/// Source: reference server, `su` hit modes (`5`, attacked in an area).
pub(crate) const AREA_HIT: i8 = 5;

/// The living, visible players and companions within `area` cells of `centre`'s cell on the monster's instance, but
/// `except`, [`MAX_TARGETS`] at most, in the spatial index's order.
fn players_around(
    ctx: &Ctx<'_>,
    monster: MonsterKey,
    centre: Entity,
    area: u16,
    except: Option<Entity>,
) -> [Option<Entity>; MAX_TARGETS] {
    let mut found = [None::<Entity>; MAX_TARGETS];
    let Some(at) = hit::cell_of(ctx.world(), centre) else {
        return found;
    };
    let mut count = 0;
    let kinds = EntityKinds::PLAYERS.with(EntityKinds::MATES);
    ctx.for_each_within(monster.instance(), at, area, kinds, |entity, cell| {
        if Some(entity) != except
            && octile_distance(at, cell) <= u32::from(area)
            && let Some(slot) = found.get_mut(count)
        {
            *slot = Some(entity);
            count += 1;
        }
    });
    for slot in &mut found {
        if slot.is_some_and(|entity| !seen(ctx, monster, entity)) {
            *slot = None;
        }
    }
    found
}

/// A monster's MP regeneration due: a monster whose kind regenerates MP (`ai.behaviour` bit 1024) and that is below
/// its maximum gets 1 % of it back; the next one is due 3 s later either way.
///
/// Source: reference server, a monster's mana regeneration (behaviour "regenerates MP"; 1 % of its maximum,
/// truncated, every 3 s while below it).
pub fn regenerate_mp(ctx: &mut Ctx<'_>, monster: MonsterKey) {
    let now = ctx.now();
    let Some(vnum) = ctx.monster(monster).map(|m| m.vnum) else {
        return;
    };
    let regenerates = ctx
        .view::<Reads>()
        .monster(vnum)
        .is_some_and(|def| cast::ai_row(def, "behaviour") & REGENERATES_MP != 0);
    let mp_max = ctx.monster_sheet::<Reads>(vnum).map_or(0, |sheet| sheet.max_mp);
    let Some(m) = ctx.monster_mut(monster) else {
        return;
    };
    if regenerates && m.hp > 0 && m.mp < mp_max {
        let back = u64::from(mp_max) * MP_REGEN_PERCENT / 100;
        m.mp = u32::try_from(u64::from(m.mp) + back).unwrap_or(mp_max).min(mp_max);
    }
    m.set_mp_regen_at(now.plus_millis(MP_REGEN_MS));
}
