//! A skill used (`docs/spec/combat/skills.md` §3–§5): `u_s` and `u_as`, their checks in the reference server's order,
//! the MP paid, `ct`, a cast time, then the landing: the targets, one hit each (`su`), the cooldown.

use crate::hit::{self, Draw, Weapon};
use crate::skills::Upgrades;
use crate::{Reads, entity_ref, procs, regen, trace};
use content::{CellPos, MonsterDef, SkillAffects, SkillAttack, SkillDef, SkillHit, SkillTarget};
use effects::{StatId, StateFlag};
use game_api::{
    Aim, Audience, Cast, Cooldown, Ctx, Entity, EntityKind, EntityKinds, Event, MapInstanceId, PacketError, PlayerKey,
};
use ids::SkillVnum;
use packets::combat::{Cancel, CastOnCell, CastStart, SkillHit as Hit, SkillOnCell, UseAreaSkill, UseSkill};
use packets::entity::{EntityKind as RefKind, EntityRef};
use rules::position::octile_distance;
use rules::stats::{FIXED_RACE, StatSheet, StateSet};

/// The most entities an area skill hits.
///
/// Source: reference server, the area skill's target list (taken 50 at most).
pub const MAX_TARGETS: usize = 50;

/// Cells a skill reaches past its range when aimed at a player (a check for lag, not a longer reach).
///
/// Source: reference server, the skill handler's range check (`range + 7` for a player target).
pub const PLAYER_SLACK: u32 = 7;

/// Cells a skill reaches past its range when aimed at a monster, before the monster's own cell size.
///
/// Source: reference server, the skill handler's range check (`range + 3 + cell size` for a monster target).
pub const MONSTER_SLACK: u32 = 3;

/// The `su` hit mode of a success without damage: a skill on its caster.
///
/// Source: reference server, `su` hit modes (`-1`, sent for a skill on its caster).
pub const NO_DAMAGE: i8 = -1;

/// The `su` hit mode of a skill that found no target: a dash that landed its caster but hit no one.
///
/// Source: reference server, `su` hit modes (`-2`, sent on the caster for a hit without targets).
pub const NO_DAMAGE_FAIL: i8 = -2;

/// Milliseconds in a tenth of a second (cast times and cooldowns are stored in tenths).
pub const TENTH_MS: u64 = 100;

/// Why a skill use was refused (answered with `cancel 0 0 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The player stands on no map.
    NoMap,
    /// It is dead.
    Dead,
    /// It is an invisible game master.
    Invisible,
    /// It is casting a skill already.
    Casting,
    /// It knows no usable skill of that cast ID (or the content lacks it).
    Unknown,
    /// Not enough MP.
    NoMana,
    /// The skill is cooling down.
    Cooling,
    /// The target is not there, or is dead.
    NoTarget,
    /// The target is out of reach.
    OutOfReach,
    /// The target is a monster of the fixed race (a totem, a stone, a collectable).
    Fixed,
    /// The target is not an enemy (another player: no map allows fighting players; an NPC).
    NotEnemy,
    /// A state of its buffs keeps it from attacking (`docs/spec/combat/buffs.md` §3).
    Held,
    /// A dash's cell is refused: the skill is not a dash, the cell is not walkable or out of its reach.
    Dash,
    /// The caster transformed or turned back while casting, or a reload took the skill out of its card's set: the cast
    /// belonged to the other skill set.
    SpecialistChange,
}

impl Refusal {
    /// Its name, for traces and tests.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NoMap => "no_map",
            Self::Dead => "dead",
            Self::Invisible => "invisible",
            Self::Casting => "casting",
            Self::Unknown => "unknown_skill",
            Self::NoMana => "no_mana",
            Self::Cooling => "cooling",
            Self::NoTarget => "no_target",
            Self::OutOfReach => "out_of_reach",
            Self::Fixed => "fixed_race",
            Self::NotEnemy => "not_enemy",
            Self::Held => "held",
            Self::Dash => "dash_cell",
            Self::SpecialistChange => "specialist_change",
        }
    }
}

/// What a use asks for: an entity (`u_s`, with a dash's cell) or a cell (`u_as`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wanted {
    Entity(EntityRef, Option<CellPos>),
    Cell(CellPos),
}

/// A use that passed its checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ready {
    skill: SkillVnum,
    aim: Aim,
    mp: u32,
}

/// `u_s <cast id> <type> <id> [<x> <y>]`: uses the learned skill of that cast ID on an entity. A refusal is answered
/// with `cancel 0 0 1`.
///
/// Source: reference server, the skill handler (its checks in order: alive and able to fight, not an invisible game
/// master, not casting; the skill learned; the MP, the cooldown; the target there and alive, in reach, not of the fixed
/// race, an enemy; then the MP paid and the skill cast).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `u_s`.
pub fn use_skill(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: UseSkill = game_api::decode(line)?;
    let dash = packet.x.zip(packet.y).map(|(x, y)| CellPos::new(x, y));
    answer(ctx, player, packet.cast_id, Wanted::Entity(packet.target, dash));
    Ok(())
}

/// `u_as <cast id> <x> <y>`: uses the learned skill of that cast ID aimed at no one (its kind "non target") on a cell
/// in its range. A refusal is answered with `cancel 0 0 1`.
///
/// Source: reference server, the area skill handler (the same checks, the cell instead of a target).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `u_as`.
pub fn use_area_skill(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: UseAreaSkill = game_api::decode(line)?;
    answer(
        ctx,
        player,
        packet.cast_id,
        Wanted::Cell(CellPos::new(packet.x, packet.y)),
    );
    Ok(())
}

fn answer(ctx: &mut Ctx<'_>, player: PlayerKey, cast_id: u16, wanted: Wanted) {
    match check(ctx, player, cast_id, wanted) {
        Ok(ready) => begin(ctx, player, ready),
        Err(refusal) => {
            ctx.send(player, &Cancel::SKILL);
            trace::refused(ctx, player, cast_id, refusal);
        }
    }
}

/// The checks of a use, in the reference server's order.
fn check(ctx: &Ctx<'_>, player: PlayerKey, cast_id: u16, wanted: Wanted) -> Result<Ready, Refusal> {
    let now = ctx.now();
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(Refusal::NoMap)?;
    let at = p.location().ok_or(Refusal::NoMap)?;
    if p.fight.is_dead() {
        return Err(Refusal::Dead);
    }
    // Source: reference server, the skill handler's first check (a character that cannot attack does not use a
    // skill); the state is a running buff's (`buffs.md` §3).
    let states = p.stats.sheet.states();
    if states.contains(StateFlag::CannotAttack) {
        return Err(Refusal::Held);
    }
    if p.flags.invisible {
        return Err(Refusal::Invisible);
    }
    if p.fight.cast.is_some() {
        return Err(Refusal::Casting);
    }
    let on_cell = matches!(wanted, Wanted::Cell(_));
    let (skill, def) = crate::skills::usable(view, p, cast_id, on_cell).ok_or(Refusal::Unknown)?;
    if held(states, def) {
        return Err(Refusal::Held);
    }
    let upgrades = Upgrades::of(view, p, skill);
    let range = u32::from(upgrades.range(def));
    let mp = mp_cost(upgrades.mp_cost(def), &p.stats.sheet);
    if p.mp < mp {
        return Err(Refusal::NoMana);
    }
    if p.fight.cooling(skill, now).is_some() {
        return Err(Refusal::Cooling);
    }
    let aim = match wanted {
        Wanted::Cell(cell) => {
            if octile_distance(at.cell, cell) > range {
                return Err(Refusal::OutOfReach);
            }
            Aim::Cell(cell)
        }
        // A dash's cell is checked first, whatever the skill aims at: a self-aimed dash lands there too, and a cell
        // on a skill that is not a dash is refused.
        //
        // Source: reference server, the skill handler (the cell checked after the target is set to the caster for a
        // skill on itself; cancelled for a cell on a skill other than a dash).
        Wanted::Entity(_, Some(cell)) if def.target == SkillTarget::User => {
            dash_cell(ctx, at, def, range, cell)?;
            Aim::Entity {
                target: Entity::Player(player),
                dash: Some(cell),
            }
        }
        Wanted::Entity(_, None) if def.target == SkillTarget::User => Aim::Entity {
            target: Entity::Player(player),
            dash: None,
        },
        Wanted::Entity(target, dash) => {
            if let Some(cell) = dash {
                dash_cell(ctx, at, def, range, cell)?;
            }
            let entity = resolve(ctx, at.instance, target).ok_or(Refusal::NoTarget)?;
            match entity {
                Entity::Player(key) if key == player && def.target == SkillTarget::SelfOrTarget => {}
                // A mate is never a player's enemy (no PvP: `docs/spec/companions/combat.md`).
                Entity::Player(_) | Entity::Npc(_) | Entity::Ground(_) | Entity::Mate(_) => {
                    return Err(Refusal::NotEnemy);
                }
                Entity::Monster(key) => {
                    let monster = ctx.monster(key).filter(|m| m.hp > 0).ok_or(Refusal::NoTarget)?;
                    let kind = view.monster(monster.vnum).ok_or(Refusal::NoTarget)?;
                    let reach = range + MONSTER_SLACK + cell_size(kind);
                    // A dash with its cell is not checked for reach: the caster lands on that cell (checked above).
                    // One sent without a cell does not move the caster, so it gets the normal check (ours: the
                    // reference server skips it for every dash, which lets a dash hit from afar without moving).
                    //
                    // Source: reference server, the skill handler (a dash's target is not checked for reach).
                    let lands = def.attack == SkillAttack::Dash && dash.is_some();
                    if !lands && octile_distance(at.cell, monster.cell()) > reach {
                        return Err(Refusal::OutOfReach);
                    }
                    if kind.race.race == FIXED_RACE {
                        return Err(Refusal::Fixed);
                    }
                }
            }
            Aim::Entity { target: entity, dash }
        }
    };
    Ok(Ready { skill, aim, mp })
}

/// Cells a dash may land past its skill's range.
///
/// Source: reference server, the skill handler (`range + 2` for the dash's cell).
pub const DASH_SLACK: u32 = 2;

/// The cell a dash (`u_s` with `x y`) lands on: refused for a skill that is not a dash, a cell that is not walkable
/// or one farther than the skill's range + [`DASH_SLACK`] (`skills.md` question 2, settled).
///
/// Source: reference server, the skill handler (cancelled for a cell on a skill other than a dash, a blocked cell, one
/// out of `range + 2`).
fn dash_cell(ctx: &Ctx<'_>, at: game_api::Location, def: &SkillDef, range: u32, cell: CellPos) -> Result<(), Refusal> {
    if def.attack != SkillAttack::Dash {
        return Err(Refusal::Dash);
    }
    let walkable = ctx
        .view::<Reads>()
        .grid(at.map)
        .is_some_and(|grid| grid.is_walkable(cell));
    if !walkable || octile_distance(at.cell, cell) > range + DASH_SLACK {
        return Err(Refusal::Dash);
    }
    Ok(())
}

/// Whether a state of the caster's buffs keeps it from using `def`: `cannot_attack`, or (ours, `buffs.md` question 5)
/// the state that forbids the skill's kind of attack.
///
/// Source: reference server, the skill handler's first check (a character that cannot attack does not use a skill).
#[must_use]
pub fn held(states: StateSet, def: &SkillDef) -> bool {
    let forbidden = match def.attack {
        SkillAttack::Melee => Some(StateFlag::CannotAttackMelee),
        SkillAttack::Ranged => Some(StateFlag::CannotAttackRanged),
        SkillAttack::Magic => Some(StateFlag::CannotAttackMagic),
        SkillAttack::Other | SkillAttack::Charge | SkillAttack::Dash => None,
    };
    states.contains(StateFlag::CannotAttack) || forbidden.is_some_and(|flag| states.contains(flag))
}

/// A cast in progress stopped by a state of the caster's buffs ([`held`]) before it landed: dropped, no cooldown,
/// `cancel` to the caster.
///
/// Source: reference server, a cast cancelled (`cancel 0 0 1`; the hit and its cooldown never come); plan ("a cast in
/// progress is cancelled by a state that stops casting").
pub fn interrupt(ctx: &mut Ctx<'_>, player: PlayerKey) {
    cancel(ctx, player, Refusal::Held);
}

/// A cast in progress dropped before it landed, for `why`: no hit, no cooldown, `cancel 0 0 1` to the caster. Nothing
/// without a cast.
///
/// Source: reference server, a cast cancelled (`cancel 0 0 1`; the hit and its cooldown never come).
pub fn cancel(ctx: &mut Ctx<'_>, player: PlayerKey, why: Refusal) {
    let Some(cast) = ctx.player_mut(player).and_then(|p| p.fight.cast.take()) else {
        return;
    };
    ctx.send(player, &Cancel::SKILL);
    let cast_id = ctx.view::<Reads>().skill(cast.skill).map_or(0, |def| def.cast_id);
    trace::refused(ctx, player, cast_id, why);
}

/// The entity a client names on the player's instance: a player by its character, a monster or NPC by its client ID.
#[must_use]
pub fn resolve(ctx: &Ctx<'_>, instance: MapInstanceId, target: EntityRef) -> Option<Entity> {
    let world = ctx.world();
    match target.kind() {
        RefKind::Player => {
            let key = world.player_by_character(target.as_player()?)?;
            (world.player(key)?.instance() == Some(instance)).then_some(Entity::Player(key))
        }
        RefKind::Monster => world.entity_by_client_id(instance, EntityKind::Monster, client_id(target)?),
        RefKind::Npc => world.entity_by_client_id(instance, EntityKind::Npc, client_id(target)?),
        RefKind::Object => None,
    }
}

fn client_id(target: EntityRef) -> Option<game_api::ClientId> {
    target.client_id().map(game_api::ClientId::new)
}

/// A monster's cell size (`ai` row `cell_size`, 0 when absent).
#[must_use]
pub fn cell_size(def: &MonsterDef) -> u32 {
    u32::try_from(ai_row(def, "cell_size")).unwrap_or(0)
}

/// A named `ai` row of a monster's definition, 0 when absent.
#[must_use]
pub fn ai_row(def: &MonsterDef, name: &str) -> i64 {
    def.ai
        .iter()
        .find(|(row, _)| &**row == name)
        .map_or(0, |&(_, value)| value)
}

/// A skill's MP cost for the player: its own with its upgrades' (`Upgrades::mp_cost`), changed by the sheet's
/// `mp_cost.pct`.
///
/// Source: reference server, the mana check (the skill's cost with the cost reduction applied); the upgraded skill
/// (its upgrades' costs added).
#[must_use]
pub fn mp_cost(cost: u16, sheet: &StatSheet) -> u32 {
    scaled(u64::from(cost), sheet.total(StatId::MpCostPct))
}

/// A skill's cooldown for the player, in tenths: its own with its upgrades' (`Upgrades::cooldown`), changed by the
/// sheet's `cooldown.pct`.
///
/// Source: reference server, the cooldown set when a skill lands (`cooldown × 100` ms, the reduction applied); the
/// upgraded skill (its upgrades' cooldowns added).
#[must_use]
pub fn cooldown_tenths(cooldown: u16, sheet: &StatSheet) -> u32 {
    scaled(u64::from(cooldown), sheet.total(StatId::CooldownPct))
}

/// `value × (100 + pct) / 100`, at least 0.
fn scaled(value: u64, pct: i32) -> u32 {
    let factor = u64::try_from(100 + i64::from(pct)).unwrap_or(0);
    u32::try_from(value * factor / 100).unwrap_or(u32::MAX)
}

/// A use that passed: the MP paid, `ct` to the instance, then the skill lands now or when its cast time is over.
///
/// Source: reference server, the skill's execution (the cast packet, then the hit after the cast time).
fn begin(ctx: &mut Ctx<'_>, player: PlayerKey, ready: Ready) {
    let now = ctx.now();
    let view = ctx.view::<Reads>();
    let Some(def) = view.skill(ready.skill) else {
        return;
    };
    let cast_time = ctx
        .player(player)
        .map_or(def.cast_time, |p| Upgrades::of(view, p, ready.skill).cast_time(def));
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let Some(instance) = p.instance() else {
        return;
    };
    p.mp -= ready.mp;
    p.fight.last_skill = Some(now);
    let caster = EntityRef::player(p.character());
    match ready.aim {
        Aim::Entity { target, .. } => {
            let target = entity_ref(ctx.world(), target).unwrap_or(caster);
            let cast = CastStart::new(caster, target, ready.skill.get(), def.cast_animation, def.cast_effect);
            ctx.broadcast(Audience::Instance(instance), &cast);
        }
        // Source: reference server, a skill used on a position (`ct_n`, then the hit after the cast time).
        Aim::Cell(_) => {
            let cast = CastOnCell::new(caster, ready.skill.get(), def.cast_animation, def.cast_effect);
            ctx.broadcast(Audience::Instance(instance), &cast);
        }
    }
    if ready.mp > 0 {
        hit::send_vitals(ctx, player);
        // Below its MP maximum now: it regenerates (after the wait that follows a skill).
        regen::arm(ctx, player);
    }
    if cast_time == 0 {
        land(ctx, player, ready.skill, ready.aim);
    } else if let Some(p) = ctx.player_mut(player) {
        p.fight.cast = Some(Cast {
            skill: ready.skill,
            aim: ready.aim,
            ends: now.plus_millis(u64::from(cast_time) * TENTH_MS),
        });
    }
}

/// A skill lands: its cooldown starts, and each of its targets takes a hit (`su` each). A target that died or left
/// meanwhile is skipped. A skill aimed at its caster (or at "self or target" and cast on itself) that hits no one
/// shows on the caster (`su` without damage, mode -1).
///
/// Source: reference server, the skill's hit processing (the cooldown set, the targets of its hit kind: the target
/// alone, the enemies within its area around the target or the caster, or for a special area the target first and
/// the enemies around it, 50 at most).
pub fn land(ctx: &mut Ctx<'_>, player: PlayerKey, skill: SkillVnum, aim: Aim) {
    let now = ctx.now();
    let view = ctx.view::<Reads>();
    let Some(def) = view.skill(skill) else {
        return;
    };
    let Some(upgrades) = ctx.player(player).map(|p| Upgrades::of(view, p, skill)) else {
        return;
    };
    let area = upgrades.area(def);
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let Some(at) = p.location() else {
        return;
    };
    if p.fight.is_dead() {
        return;
    }
    let tenths = cooldown_tenths(upgrades.cooldown(def), &p.stats.sheet);
    p.fight.cooldowns.retain(|cooldown| cooldown.skill != skill);
    if tenths > 0 {
        p.fight.cooldowns.push(Cooldown {
            skill,
            cast_id: def.cast_id,
            ready: now.plus_millis(u64::from(tenths) * TENTH_MS),
        });
    }
    // A dash lands its caster on the cell it asked for (checked at use), before the hit.
    //
    // Source: reference server, the hit processing (the caster moved to the dash's position on the first hit; its
    // `su` names the cell).
    let dash = match aim {
        Aim::Entity { dash: Some(cell), .. } if def.attack == SkillAttack::Dash => {
            ctx.move_player(player, cell).ok().map(|()| cell)
        }
        _ => None,
    };
    let shown = Shown {
        skill: i32::from(skill.get()),
        cooldown: u16::try_from(tenths).unwrap_or(u16::MAX),
        animation: def.hit_animation,
        effect: def.hit_effect,
        dash,
    };
    let attacker = Entity::Player(player);
    let weapon = Weapon::Skill(skill);
    // A skill aimed at "self or target" cast on its caster works as one aimed at its user.
    let on_self = match def.target {
        SkillTarget::User => true,
        SkillTarget::SelfOrTarget => matches!(aim, Aim::Entity { target, .. } if target == attacker),
        _ => false,
    };
    // A debuff deals no damage: its effects land on its targets.
    if def.affects == SkillAffects::DebuffForEnemies {
        debuff(ctx, player, def, aim, shown, at.instance);
        procs::on_cast(ctx, attacker, def, false, None);
        return;
    }
    let mut hits = 0;
    // A skill on a cell lands there first (`bs`, also when the area holds no one); an area around its caster shows
    // on the caster first (`su` on itself, no damage, mode -2).
    //
    // Source: reference server, the hit's processing (`bs` on the first target, or alone without targets; for a skill
    // aimed at its user that hits the enemies around, `su` of the caster on itself before the first target, or alone
    // without targets).
    let around_me = def.target == SkillTarget::User && def.hit == SkillHit::EnemiesInArea;
    if let Aim::Cell(cell) = aim {
        show_on_cell(ctx, player, cell, shown);
    } else if around_me {
        let me = Entity::Player(player);
        show(ctx, me, me, shown, NO_DAMAGE_FAIL);
    }
    // The first entity hit stands apart (but in an area around the caster), the others are hit in the area.
    let mut spot = match aim {
        Aim::Cell(_) => Spot::FirstOnCell,
        Aim::Entity { .. } if around_me => Spot::Around,
        Aim::Entity { .. } => Spot::Main,
    };
    match def.hit {
        SkillHit::TargetOnly => {
            if let Aim::Entity {
                target: target @ Entity::Monster(_),
                ..
            } = aim
                && on_instance(ctx, target, at.instance)
                && deliver(ctx, attacker, target, weapon, shown, Spot::Main).is_some()
            {
                hits += 1;
            }
        }
        SkillHit::EnemiesInArea => {
            // Aimed at a monster: it is hit first, as a single target, then the enemies around it.
            //
            // Source: reference server, the hit's processing (the main target put first among the enemies in range;
            // the first target's hit modes).
            let (main, centre) = match aim {
                Aim::Entity { target, .. } => {
                    let main = (matches!(target, Entity::Monster(_))
                        && on_instance(ctx, target, at.instance)
                        && enemy(ctx, target))
                    .then_some(target);
                    (main, hit::cell_of(ctx.world(), target))
                }
                Aim::Cell(cell) => (None, Some(cell)),
            };
            let Some(centre) = centre else {
                return;
            };
            if let Some(main) = main
                && deliver(ctx, attacker, main, weapon, shown, spot).is_some()
            {
                hits += 1;
                spot = Spot::Around;
            }
            // 50 targets at most, the main one among them.
            for target in enemies_around(ctx, at.instance, centre, area, main)
                .into_iter()
                .take(MAX_TARGETS - usize::from(main.is_some()))
                .flatten()
            {
                if enemy(ctx, target) && deliver(ctx, attacker, target, weapon, shown, spot).is_some() {
                    hits += 1;
                    spot = Spot::Around;
                }
            }
        }
        SkillHit::SpecialArea => {
            // The monster aimed at first (`u_s`), then the enemies within the skill's area around it, or around the
            // cell (`u_as`). A miss on the first target stops the others.
            let (first, centre) = match aim {
                Aim::Entity {
                    target: target @ Entity::Monster(_),
                    ..
                } if on_instance(ctx, target, at.instance) => (Some(target), hit::cell_of(ctx.world(), target)),
                Aim::Entity { .. } => (None, None),
                Aim::Cell(cell) => (None, Some(cell)),
            };
            let go_on = match first {
                Some(target) => match deliver(ctx, attacker, target, weapon, shown, spot) {
                    Some(landing) => {
                        hits += 1;
                        spot = Spot::Around;
                        landing != rules::combat::Landing::Miss
                    }
                    None => false,
                },
                None => true,
            };
            if go_on
                && area > 0
                && let Some(centre) = centre
            {
                for target in enemies_around(ctx, at.instance, centre, area, first)
                    .into_iter()
                    .flatten()
                {
                    if enemy(ctx, target) && deliver(ctx, attacker, target, weapon, shown, spot).is_some() {
                        hits += 1;
                        spot = Spot::Around;
                    }
                }
            }
        }
        SkillHit::AlliesInArea | SkillHit::PlayerAndMates | SkillHit::SpecialZone => {}
    }
    // An area around the caster showed on it already.
    if hits == 0 && !around_me {
        if dash.is_some() {
            // The caster moved but hit no one (its target died or left during the cast, or no enemy stood around
            // the cell): the instance still sees where it landed.
            //
            // Source: reference server, a hit without targets (`su` of the caster on itself, no damage, mode -2,
            // the dash's cell).
            let me = Entity::Player(player);
            show(ctx, me, me, shown, NO_DAMAGE_FAIL);
        } else if on_self {
            show_on_self(ctx, player, shown);
        }
    }
    let ally = on_self || matches!(def.hit, SkillHit::AlliesInArea | SkillHit::PlayerAndMates);
    procs::on_cast(ctx, attacker, def, ally, None);
}

/// A player's debuff for enemies lands: no damage roll, `su` without damage on each target and its effects aimed at
/// the targets on each (`procs::on_target`). Aimed at a monster: that monster (mode -1) then, for an area, the enemies
/// around it (mode 5); an area around the caster or a cell: `su` of the caster on itself (mode -2), then each enemy
/// within the area (mode 5).
///
/// Source: reference server, the debuff path of a skill (no damage; `su` of the caster on its target, the caster
/// itself for a skill aimed at its user or a position, "no damage, fail"; then each target of the area, 5 but the
/// main target's -1; the BCards "after attack, all targets" on each); its double `su` to a main target is one here,
/// as a monster's debuff sends it (`hits.md` question 6); owner's play test 6 (2026-12-06: Provoke dealt damage and
/// drew no one).
fn debuff(ctx: &mut Ctx<'_>, player: PlayerKey, def: &SkillDef, aim: Aim, shown: Shown, instance: MapInstanceId) {
    let me = Entity::Player(player);
    let (main, centre) = match aim {
        Aim::Entity { target, .. } if target == me => (None, hit::cell_of(ctx.world(), me)),
        Aim::Entity { target, .. } => {
            let main =
                (matches!(target, Entity::Monster(_)) && on_instance(ctx, target, instance) && enemy(ctx, target))
                    .then_some(target);
            (main, hit::cell_of(ctx.world(), target))
        }
        Aim::Cell(cell) => (None, Some(cell)),
    };
    match main {
        Some(main) => {
            show(ctx, me, main, shown, NO_DAMAGE);
            procs::on_target(ctx, me, def, main, None);
        }
        None => show(ctx, me, me, shown, NO_DAMAGE_FAIL),
    }
    let (true, Some(centre)) = (def.hit == SkillHit::EnemiesInArea, centre) else {
        return;
    };
    let area = Upgrades::of_caster(ctx, me, def.id).area(def);
    for target in enemies_around(ctx, instance, centre, area, main)
        .into_iter()
        .take(MAX_TARGETS - usize::from(main.is_some()))
        .flatten()
    {
        if enemy(ctx, target) {
            show(ctx, me, target, shown, crate::monster::AREA_HIT);
            procs::on_target(ctx, me, def, target, None);
        }
    }
}

/// What `su` shows of the skill: its number, cooldown, hit animation and effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The skill (`0`: a monster's basic attack).
    pub skill: i32,
    /// Its cooldown in tenths.
    pub cooldown: u16,
    /// The hit animation.
    pub animation: i32,
    /// The hit effect.
    pub effect: i32,
    /// The cell a dash landed the caster on (the `su`'s two numbers after the effect; `0 0` otherwise).
    pub dash: Option<CellPos>,
}

/// Where a hit stands among its skill's targets: it picks the `su` hit mode.
///
/// Source: reference server, the hit modes of `su` (the first target of a skill aimed at an entity: 0 a hit, 1 a
/// miss, 3 a crit; the others, and every target of an area around its caster: 5, 4, 6; the first target of a skill
/// on a cell: 5 a hit, 1 a miss, 3 a crit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// The entity the skill was aimed at (or a basic attack's target).
    Main,
    /// Another entity in the area, or any in an area around the caster.
    Around,
    /// The first entity hit by a skill used on a cell.
    FirstOnCell,
}

impl Spot {
    /// The `su` hit mode of `outcome` here.
    #[must_use]
    pub const fn mode(self, outcome: &rules::combat::HitOutcome) -> i8 {
        match (self, outcome.landing) {
            (Self::Main, _) => outcome.hit_mode(false),
            (Self::Around, _) => outcome.hit_mode(true),
            (Self::FirstOnCell, rules::combat::Landing::Normal) => 5,
            (Self::FirstOnCell, rules::combat::Landing::Miss) => 1,
            (Self::FirstOnCell, rules::combat::Landing::Crit) => 3,
        }
    }
}

/// Whether `target` stands on `instance`.
fn on_instance(ctx: &Ctx<'_>, target: Entity, instance: MapInstanceId) -> bool {
    match target {
        Entity::Monster(key) => key.instance() == instance && ctx.monster(key).is_some(),
        Entity::Player(key) => ctx.player(key).and_then(game_api::Player::instance) == Some(instance),
        Entity::Mate(key) => key.instance() == instance && ctx.mate(key).is_some(),
        Entity::Npc(_) | Entity::Ground(_) => false,
    }
}

/// Whether a monster found in an area is one a player's skill hits: alive, not of the fixed race.
pub(crate) fn enemy(ctx: &Ctx<'_>, target: Entity) -> bool {
    let Entity::Monster(key) = target else {
        return false;
    };
    ctx.monster(key).filter(|m| m.hp > 0).is_some_and(|m| {
        ctx.view::<Reads>()
            .monster(m.vnum)
            .is_some_and(|def| def.race.race != FIXED_RACE)
    })
}

/// The monsters within `area` cells (octile distance) of `centre` on `instance`, but `except`, [`MAX_TARGETS`] at
/// most, in the spatial index's order.
pub(crate) fn enemies_around(
    ctx: &Ctx<'_>,
    instance: MapInstanceId,
    centre: CellPos,
    area: u16,
    except: Option<Entity>,
) -> [Option<Entity>; MAX_TARGETS] {
    let mut found = [None::<Entity>; MAX_TARGETS];
    let mut count = 0;
    ctx.for_each_within(instance, centre, area, EntityKinds::MONSTERS, |entity, cell| {
        if Some(entity) != except
            && octile_distance(centre, cell) <= u32::from(area)
            && let Some(slot) = found.get_mut(count)
        {
            *slot = Some(entity);
            count += 1;
        }
    });
    found
}

/// Whether `target` is a player in a game master's god mode (`player.godmode`, D175).
fn god_mode(ctx: &Ctx<'_>, target: Entity) -> bool {
    matches!(target, Entity::Player(key) if ctx.world().gm_overrides().god_mode(key))
}

/// One hit of `attacker` on `target`: the pipeline, the damage path's first half, `su` to the instance, the trace,
/// then the damage path's second half (a death after the `su`). How it landed; `None` when it did not run (a side
/// was gone or dead).
///
/// Source: reference server, a hit's processing (damage, the `su` with the target's HP after it, then a death).
pub fn deliver(
    ctx: &mut Ctx<'_>,
    attacker: Entity,
    target: Entity,
    weapon: Weapon,
    shown: Shown,
    spot: Spot,
) -> Option<rules::combat::Landing> {
    if !alive(ctx, target) {
        return None;
    }
    let traced = trace::is_traced(ctx, attacker) || trace::is_traced(ctx, target);
    let struck = hit::strike(ctx, attacker, target, weapon, Draw::Shard, traced)?;
    let outcome = struck.outcome;
    let amount = u32::try_from(outcome.hp_loss.max(0)).unwrap_or(0);
    let taken = if outcome.landing == rules::combat::Landing::Miss {
        current(ctx, target)
    } else {
        hit::take_hp(ctx, target, Some(attacker), amount)
    };
    let taken = taken?;
    let (Some(caster), Some(whom)) = (entity_ref(ctx.world(), attacker), entity_ref(ctx.world(), target)) else {
        return None;
    };
    let su = Hit {
        caster,
        target: whom,
        skill: shown.skill,
        cooldown: shown.cooldown,
        animation: shown.animation,
        effect: shown.effect,
        unknown_8: shown.dash.map_or(0, |cell| i32::from(cell.x)),
        unknown_9: shown.dash.map_or(0, |cell| i32::from(cell.y)),
        alive: !taken.killed,
        hp_percent: taken.percent(),
        // A player in god mode takes nothing: the hit is shown with no damage (D175).
        damage: if god_mode(ctx, target) {
            0
        } else {
            u32::try_from(outcome.damage.max(0)).unwrap_or(0)
        },
        mode: spot.mode(&outcome),
        reflection: false,
        hp: Some(taken.hp),
        hp_max: Some(taken.hp_max),
    };
    if let Some(instance) = instance_of(ctx, target) {
        ctx.broadcast(Audience::Instance(instance), &su);
    }
    let skill = match weapon {
        Weapon::Skill(skill) | Weapon::Ranked(skill, _) => Some(skill),
        Weapon::Basic => None,
    };
    if let Some(log) = struck.trace {
        trace::record(ctx, attacker, target, skill, &outcome, &log);
    }
    if taken.lost > 0 || taken.killed {
        hit::after_damage(ctx, target, Some(attacker), taken);
    }
    procs::after_hit(ctx, attacker, target, &outcome, skill, weapon.ranked());
    Some(outcome.landing)
}

/// A miss: the target's HP as it is.
fn current(ctx: &mut Ctx<'_>, target: Entity) -> Option<hit::Taken> {
    let (hp, hp_max) = match target {
        Entity::Player(key) => (ctx.player(key)?.hp, hit::maxima_of_player(ctx, key).0),
        Entity::Monster(key) => (ctx.monster(key)?.hp, hit::maxima_of_monster(ctx, key)?.0),
        Entity::Mate(key) => (ctx.world().mate_record(key)?.1.hp, crate::mate::maxima(ctx, key)?.0),
        Entity::Npc(_) | Entity::Ground(_) => return None,
    };
    Some(hit::Taken {
        lost: 0,
        hp,
        hp_max,
        killed: false,
    })
}

/// Whether an entity lives (a player not dead and on a map, a monster with HP).
pub(crate) fn alive(ctx: &Ctx<'_>, entity: Entity) -> bool {
    match entity {
        Entity::Player(key) => ctx
            .player(key)
            .is_some_and(|p| !p.fight.is_dead() && p.location().is_some()),
        Entity::Monster(key) => ctx.monster(key).is_some_and(|m| m.hp > 0),
        Entity::Mate(key) => ctx
            .world()
            .mate_record(key)
            .is_some_and(|(_, record)| record.is_alive()),
        Entity::Npc(_) | Entity::Ground(_) => false,
    }
}

/// The instance an entity stands on.
fn instance_of(ctx: &Ctx<'_>, entity: Entity) -> Option<MapInstanceId> {
    match entity {
        Entity::Player(key) => ctx.player(key)?.instance(),
        Entity::Monster(key) => Some(key.instance()),
        Entity::Npc(key) => Some(key.instance()),
        Entity::Ground(key) => Some(key.instance()),
        Entity::Mate(key) => Some(key.instance()),
    }
}

/// `su` of a skill on its own caster, without damage (mode -1): what a skill aimed at its caster that hit no one
/// shows.
fn show_on_self(ctx: &mut Ctx<'_>, player: PlayerKey, shown: Shown) {
    let me = Entity::Player(player);
    show(ctx, me, me, shown, NO_DAMAGE);
}

/// `bs` of a player's skill on a cell, to the player's instance: the client draws its hit there.
fn show_on_cell(ctx: &mut Ctx<'_>, player: PlayerKey, cell: CellPos, shown: Shown) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let Some(instance) = p.instance() else {
        return;
    };
    let bs = SkillOnCell {
        caster: EntityRef::player(p.character()),
        x: cell.x,
        y: cell.y,
        skill: shown.skill,
        cooldown: shown.cooldown,
        animation: shown.animation,
        effect: shown.effect,
        unknown_8: 0,
        unknown_9: 0,
        unknown_10: 1,
    };
    ctx.broadcast(Audience::Instance(instance), &bs);
}

/// `su` of `caster`'s skill on `target` without damage, in `mode`, to the target's instance: a buff, a debuff, a
/// skill on its caster.
///
/// Source: reference server, the buff and debuff paths' `su` (no damage; mode -1 on the caster or the main target, 5
/// on the others of an area).
pub fn show(ctx: &mut Ctx<'_>, caster: Entity, target: Entity, shown: Shown, mode: i8) {
    let (hp, hp_max) = match target {
        Entity::Player(key) => {
            let Some(hp) = ctx.player(key).map(|p| p.hp) else {
                return;
            };
            (hp, hit::maxima_of_player(ctx, key).0)
        }
        Entity::Monster(key) => {
            let Some(hp) = ctx.monster(key).map(|m| m.hp) else {
                return;
            };
            let Some((hp_max, _)) = hit::maxima_of_monster(ctx, key) else {
                return;
            };
            (hp, hp_max)
        }
        Entity::Mate(key) => {
            let Some(hp) = ctx.world().mate_record(key).map(|(_, record)| record.hp) else {
                return;
            };
            let Some((hp_max, _)) = crate::mate::maxima(ctx, key) else {
                return;
            };
            (hp, hp_max)
        }
        Entity::Npc(_) | Entity::Ground(_) => return,
    };
    let (Some(from), Some(whom), Some(instance)) = (
        entity_ref(ctx.world(), caster),
        entity_ref(ctx.world(), target),
        instance_of(ctx, target),
    ) else {
        return;
    };
    let su = Hit {
        caster: from,
        target: whom,
        skill: shown.skill,
        cooldown: shown.cooldown,
        animation: shown.animation,
        effect: shown.effect,
        unknown_8: shown.dash.map_or(0, |cell| i32::from(cell.x)),
        unknown_9: shown.dash.map_or(0, |cell| i32::from(cell.y)),
        alive: hp > 0,
        hp_percent: rules::stats::MonsterSheet::percent(hp, hp_max),
        damage: 0,
        mode,
        reflection: false,
        hp: Some(hp),
        hp_max: Some(hp_max),
    };
    ctx.broadcast(Audience::Instance(instance), &su);
}

/// On `LeftMap`: a skill being cast is dropped (its target is out of reach now).
pub fn on_left_map(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::LeftMap { player, .. } = *event
        && let Some(p) = ctx.player_mut(player)
    {
        p.fight.cast = None;
    }
}
