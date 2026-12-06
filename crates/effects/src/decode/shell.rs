//! Shell lines: a shell option and its value into an effect.
//!
//! Source: the reference server's shell option list and its use of each option (the owner's catalogue §5: shells
//! are not BCards); the owner's decisions of 2026-12-04 place the S-% and the race shells on the base attack,
//! before defence (`dmg.base.s_pct`). Every other placement is assumed until the damage lab or the game says.

use crate::action::{Action as A, Bar, Basis, Party as P, Pool, ShellDebuff as Sd, SpecialId as Sp, TriggerEvent as E};
use crate::bucket::Bucket as B;
use crate::condition::Condition as C;
use crate::model::{Evidence, Op, Origin, Verification};
use crate::options::ShellOption;
use crate::stat_id::StatId as S;

use super::line::{LineRule, LineValue as V};
use super::row::Meaning;
use super::{DecodeError, Decoded};

const fn rule(meaning: Meaning, value: V, condition: C, trigger: Option<E>, status: Verification) -> LineRule {
    LineRule {
        meaning,
        value,
        condition,
        trigger,
        status,
    }
}
const fn stat(stat: S) -> LineRule {
    rule(
        Meaning::Stat(stat, Op::Add),
        V::Amount,
        C::None,
        None,
        Verification::Assumed,
    )
}
const fn less(stat: S) -> LineRule {
    rule(
        Meaning::Stat(stat, Op::Add),
        V::Less,
        C::None,
        None,
        Verification::Assumed,
    )
}
const fn pvp(stat: S) -> LineRule {
    rule(
        Meaning::Stat(stat, Op::Add),
        V::Amount,
        C::Pvp,
        None,
        Verification::Assumed,
    )
}
const fn dmg(bucket: B, value: V, condition: C) -> LineRule {
    rule(
        Meaning::Damage(bucket, Op::Add),
        value,
        condition,
        None,
        Verification::Assumed,
    )
}
/// The owner's decision: S-% and race shells on the base attack, before defence.
const fn s_pct(condition: C) -> LineRule {
    rule(
        Meaning::Damage(B::BaseSPct, Op::Add),
        V::Amount,
        condition,
        None,
        Verification::Verified(Evidence::Owner),
    )
}
/// The rule, verified by the community damage calculator's answers (`evidence/combat/`, phase 5 D94).
const fn calc(rule: LineRule) -> LineRule {
    LineRule {
        status: Verification::Verified(Evidence::Calculator),
        ..rule
    }
}
const fn on(event: E, action: A, value: V, condition: C) -> LineRule {
    rule(
        Meaning::Proc(action),
        value,
        condition,
        Some(event),
        Verification::Assumed,
    )
}

/// The rule of a shell option.
#[must_use]
pub const fn rule_of(option: ShellOption) -> LineRule {
    use ShellOption as O;
    match option {
        O::EnhancedDamage => stat(S::AttackFlatWeapon),
        O::DamagePct => calc(s_pct(C::None)),
        O::MinorBleeding => on(E::Attack, A::ShellDebuff(Sd::MinorBleeding), V::Chance(0), C::None),
        O::Bleeding => on(E::Attack, A::ShellDebuff(Sd::Bleeding), V::Chance(0), C::None),
        O::HeavyBleeding => on(E::Attack, A::ShellDebuff(Sd::HeavyBleeding), V::Chance(0), C::None),
        O::Blackout => on(E::Attack, A::ShellDebuff(Sd::Blackout), V::Chance(0), C::None),
        O::Freeze => on(E::Attack, A::ShellDebuff(Sd::Freeze), V::Chance(0), C::None),
        O::DeadlyBlackout => on(E::Attack, A::ShellDebuff(Sd::DeadlyBlackout), V::Chance(0), C::None),
        O::VsPlant => s_pct(C::TargetPlant),
        O::VsAnimal => calc(s_pct(C::TargetAnimal)),
        O::VsEnemy => s_pct(C::TargetEnemy),
        O::VsUndead => s_pct(C::TargetUndead),
        O::VsSmallMonster => s_pct(C::TargetSmallMonster),
        O::VsBigMonster => s_pct(C::TargetBigMonster),
        O::CritChance => stat(S::CritChance),
        O::CritDamage => dmg(B::PhysicalCritDamage, V::Amount, C::None),
        O::AntiMagicDisorder => stat(S::ConcentrationFlat),
        O::FireEnergy => calc(stat(S::ElementEnergyFire)),
        O::WaterEnergy => stat(S::ElementEnergyWater),
        O::LightEnergy => stat(S::ElementEnergyLight),
        O::ShadowEnergy => stat(S::ElementEnergyShadow),
        O::ElementEnergy => stat(S::ElementEnergyAll),
        O::ReducedMpCost => less(S::MpCostPct),
        O::HpOnKill => on(
            E::Kill,
            A::Restore(Pool::Hp, Basis::Flat, P::Holder),
            V::Amount,
            C::None,
        ),
        O::MpOnKill => on(
            E::Kill,
            A::Restore(Pool::Mp, Basis::Flat, P::Holder),
            V::Amount,
            C::None,
        ),
        O::SpAttack => stat(S::SpPointsAttack),
        O::SpDefence => stat(S::SpPointsDefence),
        O::SpElement => stat(S::SpPointsElement),
        O::SpHpMp => stat(S::SpPointsHpMp),
        O::SpAll => stat(S::SpPointsAll),
        O::GainGold => stat(S::GainGold),
        O::GainXp => stat(S::GainXp),
        O::GainJobXp => stat(S::GainJobXp),
        O::PvpDamagePct => dmg(B::TotalPvpAttack, V::Amount, C::Pvp),
        O::PvpDefenceIgnore => dmg(B::DefenceIgnore, V::Amount, C::Pvp),
        O::PvpPierceFire => pvp(S::ResistancePierceFire),
        O::PvpPierceWater => pvp(S::ResistancePierceWater),
        O::PvpPierceLight => pvp(S::ResistancePierceLight),
        O::PvpPierceShadow => pvp(S::ResistancePierceShadow),
        O::PvpPierceAll => pvp(S::ResistancePierceAll),
        O::PvpNeverMiss => pvp(S::HitGuaranteedChance),
        O::PvpDamageAt15 => on(E::Attack, A::ModifyHit(B::TotalPvpAttack), V::Chance(15), C::Pvp),
        O::PvpDrainMp => on(
            E::Attack,
            A::Restore(Pool::Mp, Basis::PctMax, P::Opponent),
            V::Less,
            C::Pvp,
        ),
        O::PiercePctFire => stat(S::ResistancePierceFire),
        O::PiercePctWater => stat(S::ResistancePierceWater),
        O::PiercePctLight => stat(S::ResistancePierceLight),
        O::PiercePctShadow => stat(S::ResistancePierceShadow),
        O::SpOnKill => on(E::Kill, A::Resource(Bar::SpPoints), V::Amount, C::None),
        O::Precision => stat(S::HitFlatAll),
        O::Focus => stat(S::ConcentrationFlat),
        O::MeleeDefence => stat(S::DefenceFlatMelee),
        O::RangedDefence => stat(S::DefenceFlatRanged),
        O::MagicDefence => stat(S::DefenceFlatMagic),
        O::DefencePct => dmg(B::DefenceShellPct, V::Amount, C::None),
        O::ResistMinorBleeding => stat(S::ShellResistMinorBleeding),
        O::ResistBleeding => stat(S::ShellResistBleeding),
        O::ResistAllBleeding => stat(S::ShellResistAllBleeding),
        O::ResistStun => stat(S::ShellResistStun),
        O::ResistAllStun => stat(S::ShellResistAllStun),
        O::ResistParalysis => stat(S::ShellResistParalysis),
        O::ResistFreeze => stat(S::ShellResistFreeze),
        O::ResistBlind => stat(S::ShellResistBlind),
        O::ResistSlow => stat(S::ShellResistSlow),
        O::ResistArmourBreak => stat(S::ShellResistArmourBreak),
        O::ResistShock => stat(S::ShellResistShock),
        O::ResistPoisonParalysis => stat(S::ShellResistPoisonParalysis),
        O::ResistAll => stat(S::ShellResistAll),
        O::HpRecoveryRest => stat(S::HpRegenRest),
        O::HpRecovery => stat(S::HpRegenFlat),
        O::MpRecoveryRest => stat(S::MpRegenRest),
        O::MpRecovery => stat(S::MpRegenFlat),
        O::HpRecoveryDefending => stat(S::HpRegenDefending),
        O::ReducedCritReceived => less(S::CritReceivedChance),
        O::FireResistance => stat(S::ResistanceFire),
        O::WaterResistance => stat(S::ResistanceWater),
        O::LightResistance => stat(S::ResistanceLight),
        O::ShadowResistance => stat(S::ResistanceShadow),
        O::AllResistance => stat(S::ResistanceAll),
        O::ReducedDignityLoss => less(S::LossDignityOnDeath),
        O::ReducedProductionCost => less(S::MinilandProductionCostPct),
        O::ProductionChance => stat(S::MinilandProductionChancePct),
        O::RecoveryItems => stat(S::RecoveryItemPct),
        O::PvpDefencePct => dmg(B::TotalPvpTaken, V::Less, C::Pvp),
        O::PvpDodgeMelee => stat(S::DodgePvpMelee),
        O::PvpDodgeRanged => stat(S::DodgePvpRanged),
        // Client texts 2910 and 2911 say "in PvP"; the reference server's dodge check adds both to the PvP dodge
        // chance only (magic attacks for 86, every attack for 87), beside the melee and ranged options above.
        O::IgnoreMagicDamage => stat(S::DodgePvpMagic),
        O::DodgeAll => pvp(S::DodgeGuaranteedChance),
        O::PvpProtectMp => rule(
            Meaning::Special(Sp::ProtectMp),
            V::Amount,
            C::Pvp,
            None,
            Verification::Assumed,
        ),
        O::PvpImmuneFire => on(E::Defend, A::ModifyHit(B::ElementTakenFire), V::Chance(-100), C::Pvp),
        O::PvpImmuneWater => on(E::Defend, A::ModifyHit(B::ElementTakenWater), V::Chance(-100), C::Pvp),
        O::PvpImmuneLight => on(E::Defend, A::ModifyHit(B::ElementTakenLight), V::Chance(-100), C::Pvp),
        O::PvpImmuneShadow => on(E::Defend, A::ModifyHit(B::ElementTakenShadow), V::Chance(-100), C::Pvp),
        O::AbsorbA | O::AbsorbB | O::AbsorbC => dmg(B::TotalReceived, V::Less, C::None),
        O::Evasion => stat(S::DodgeFlatAll),
    }
}

/// Decodes a shell line: passive while the item is worn, or a proc on the hit its rule names.
#[must_use]
pub fn decode(option: ShellOption, value: i32) -> Decoded {
    Decoded::one(rule_of(option).effect(value, Origin::Shell { option, value }))
}

/// Decodes a shell line by the option's game code.
///
/// # Errors
///
/// [`DecodeError::UnknownShellOption`] for a code the game does not have.
pub fn decode_code(code: u8, value: i32) -> Result<Decoded, DecodeError> {
    ShellOption::from_code(code)
        .map(|option| decode(option, value))
        .ok_or(DecodeError::UnknownShellOption(code))
}
