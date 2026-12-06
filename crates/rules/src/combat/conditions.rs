//! Whether an effect's [`Condition`] holds for a hit, from its holder's side (`damage.md` §3).
//!
//! The holder is the attacker or the target; "the target" of a condition is the other side of the hit, "the attack"
//! is this hit. Conditions the hit cannot see (areas, hidden states, a kill by a companion) do not hold: their effects stay out of the
//! hit, and the trace shows nothing for them (`damage.md` §3, open questions). A transformed player's bar (D115) is
//! seen: `by.rage` holds and scales by it; the other bars' conditions wait for their cards' own code. An effect for
//! the holder's companions (`mates`) holds on a companion's side (D120).

use content::{AttackKind, Element};
use effects::{Arg, Condition, Effect};

use super::context::{Fighter, FighterKind, HitContext, Race};
use super::outcome::Side;

/// The race codes (race, sub-race) of the reference server's monster races: low-level 0 and high-level 1 (plant 0,
/// animal 1, monster 2), furry 2 (kovolt 0, bushtail 1, catsy 2), people 3, angel 4 (angel 0, demon 1), undead 5
/// (low-level 0, high-level 1, vampire 2), spirit 6 (low-level spirit 0, high-level 1, low-level ghost 2, high-level
/// ghost 3), other 7, fixed 8.
mod races {
    pub const LOW_LEVEL: u8 = 0;
    pub const HIGH_LEVEL: u8 = 1;
    pub const FURRY: u8 = 2;
    pub const ANGEL: u8 = 4;
    pub const UNDEAD: u8 = 5;
    pub const SPIRIT: u8 = 6;
    pub const PLANT: u8 = 0;
    pub const ANIMAL: u8 = 1;
    pub const MONSTER: u8 = 2;
}

/// Whether a monster of `race` is small: what the reference server gives the shell "damage to small monsters" (the
/// low-level plants, animals and monsters, low-level undead, spirits and ghosts).
#[must_use]
pub const fn is_small(race: Race) -> bool {
    matches!(
        (race.race, race.sub),
        (races::LOW_LEVEL, _) | (races::UNDEAD, 0) | (races::SPIRIT, 0 | 2)
    )
}

/// The other side's race (none for a player).
fn race_of(fighter: &Fighter<'_>) -> Option<Race> {
    fighter.race
}

/// Whether `race` is the plant, animal or monster sub-race of a low- or high-level monster.
const fn levelled(race: Race, sub: u8) -> bool {
    matches!(race.race, races::LOW_LEVEL | races::HIGH_LEVEL) && race.sub == sub
}

/// The first number of an effect's args that a threshold condition reads (a threshold, a level, a parameter).
fn number(effect: &Effect, level: u16) -> Option<i32> {
    effect.args.both().into_iter().find_map(|arg| match arg {
        Arg::Threshold(value) | Arg::Level(value) | Arg::Param(value) => Some(value.resolve(level)),
        _ => None,
    })
}

/// The race code an effect names.
fn race_code(effect: &Effect) -> Option<u16> {
    effect.args.both().into_iter().find_map(|arg| match arg {
        Arg::Race(code) => Some(code),
        _ => None,
    })
}

/// Whether `effect`'s condition holds for a hit, held by `side`. A condition that scales the value (per buff, per
/// debuff) holds; [`scale`] gives its multiplier.
#[must_use]
pub fn holds(effect: &Effect, side: Side, ctx: &HitContext<'_>) -> bool {
    let (holder, other) = match side {
        Side::Target => (&ctx.target, &ctx.attacker),
        Side::Attacker | Side::Skill => (&ctx.attacker, &ctx.target),
    };
    let level = u16::from(holder.level);
    let kind = ctx.skill.kind;
    let other_race = race_of(other);
    let race_is = |test: fn(Race) -> bool| other_race.is_some_and(test);
    use Condition as C;
    match effect.condition {
        C::None => true,
        C::AttackMelee => kind == AttackKind::Melee,
        C::AttackRanged => kind == AttackKind::Ranged,
        C::AttackMagic => kind == AttackKind::Magic,
        C::AttackFire => ctx.skill.element == Element::Fire,
        C::AttackWater => ctx.skill.element == Element::Water,
        C::AttackLight => ctx.skill.element == Element::Light,
        C::AttackShadow => ctx.skill.element == Element::Shadow,
        C::AttackMagicOrRangedSkill => !ctx.skill.basic && kind != AttackKind::Melee,
        C::AttackBasic => ctx.skill.basic,
        C::AttackCombo => ctx.skill.combo,
        C::WeaponMain => !ctx.skill.secondary,
        C::WeaponSecondary => ctx.skill.secondary,
        C::Pve => other.kind == FighterKind::Monster || holder.kind == FighterKind::Monster,
        C::Pvp => other.kind == FighterKind::Player && holder.kind == FighterKind::Player,
        C::TargetRace => match (race_code(effect), other_race) {
            (Some(code), Some(race)) => code == race.code(),
            _ => false,
        },
        C::TargetPlant => race_is(|race| levelled(race, races::PLANT)),
        C::TargetAnimal => race_is(|race| levelled(race, races::ANIMAL)),
        C::TargetEnemy => race_is(|race| levelled(race, races::MONSTER)),
        C::TargetUndead => race_is(|race| race.race == races::UNDEAD),
        C::TargetSmallMonster => race_is(is_small),
        C::TargetBigMonster => other.kind == FighterKind::Monster && other.boss,
        C::TargetLowLevelPlant => race_is(|race| race.race == races::LOW_LEVEL && race.sub == races::PLANT),
        C::TargetLowLevelAnimal => race_is(|race| race.race == races::LOW_LEVEL && race.sub == races::ANIMAL),
        C::TargetLowLevelMonster => race_is(|race| race.race == races::LOW_LEVEL && race.sub == races::MONSTER),
        C::TargetLowLevelSpirit => race_is(|race| race.race == races::SPIRIT && race.sub == 0),
        C::TargetLowLevelUndead => race_is(|race| race.race == races::UNDEAD && race.sub == 0),
        C::TargetKovolt => race_is(|race| race.race == races::FURRY && race.sub == 0),
        C::TargetCatsy => race_is(|race| race.race == races::FURRY && race.sub == 2),
        C::TargetAngel => race_is(|race| race.race == races::ANGEL && race.sub == 0),
        C::TargetDemon => race_is(|race| race.race == races::ANGEL && race.sub == 1),
        C::TargetLevelAtLeastOwn => other.level >= holder.level,
        C::TargetLevelAbove => number(effect, level).is_some_and(|least| i32::from(other.level) > least),
        C::TargetLevelBelow => number(effect, level).is_some_and(|most| i32::from(other.level) < most),
        C::TargetHpBelow => number(effect, level).is_some_and(|pct| other.hp_pct() < pct),
        C::HolderHpBelow => number(effect, level).is_some_and(|pct| holder.hp_pct() < pct),
        C::AttackerUpgradeBelow => match side {
            // The attacker's weapon upgrade below the number: a defence of the target.
            Side::Target => number(effect, level).is_some_and(|most| i32::from(ctx.attacker.attack.upgrade) < most),
            Side::Attacker | Side::Skill => false,
        },
        C::HolderMonster => holder.kind == FighterKind::Monster,
        C::HolderPlayer => holder.kind == FighterKind::Player,
        // An effect "for the holder's companions" counts on a companion's own side (D120): the effect reached the
        // companion's sheet. Source: BCard 104.4 (damage dealt by the NosMates).
        C::Mates => holder.kind == FighterKind::Mate,
        C::Skill => match (effect.args.skill(), ctx.skill.skill) {
            (Some(named), Some(used)) => named == used,
            _ => false,
        },
        C::PerDebuffOnHolder | C::PerBuffOnHolder | C::PerDebuffOnTarget | C::PerBuffOnTarget => true,
        // D115: the holder's bar, a transformed player's. Source: reference server, "attack increased by the rage bar"
        // (60.41: the bar's points × the value, as flat attack before defence).
        C::ByRage => holder.bar.is_some(),
        // What the hit cannot see yet: areas, hidden states, factions, a kill by a companion, card and skill groups; the heat, fuel,
        // token and gravitation bars (each card's own rule: `docs/spec/specialists/skills.md` question 3).
        _ => false,
    }
}

/// The multiplier of a value whose condition scales it: the count of buffs or debuffs it names; 1 for every other
/// condition.
#[must_use]
pub fn scale(effect: &Effect, side: Side, ctx: &HitContext<'_>) -> i32 {
    let (holder, other) = match side {
        Side::Target => (&ctx.target, &ctx.attacker),
        Side::Attacker | Side::Skill => (&ctx.attacker, &ctx.target),
    };
    match effect.condition {
        Condition::PerDebuffOnHolder => i32::from(holder.debuffs),
        Condition::PerBuffOnHolder => i32::from(holder.buffs),
        Condition::PerDebuffOnTarget => i32::from(other.debuffs),
        Condition::PerBuffOnTarget => i32::from(other.buffs),
        Condition::ByRage => holder.bar.unwrap_or(0),
        _ => 1,
    }
}
