//! Decode rows of types 11–20: one row per server id (`x1` then `x2` for each sub-type, in table order).
//!
//! Source: the owner's BCard catalogue (§1 meanings, §2 stats and stacking, §3 buckets, §4 context), the client's
//! value formats and the reference server's audit for the verification marks (`docs/spec/combat/effects.md`).

use super::prelude::*;

pub(super) static ROWS: [Row; 100] = [
    r(
        11,
        1,
        X1,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalSoftDefenceAll)),
        F::Chance,
        F::Amount,
    )
    .on(E::Defend)
    .ok(),
    r(
        11,
        1,
        X2,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalSoftDefenceAll)),
        F::Chance,
        F::Less,
    )
    .on(E::Defend)
    .ok(),
    r(
        11,
        2,
        X1,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalSoftDefenceMelee)),
        F::Chance,
        F::Amount,
    )
    .on(E::Defend)
    .ok(),
    r(
        11,
        2,
        X2,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalSoftDefenceMelee)),
        F::Chance,
        F::Less,
    )
    .on(E::Defend)
    .ok(),
    r(
        11,
        3,
        X1,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalSoftDefenceRanged)),
        F::Chance,
        F::Amount,
    )
    .on(E::Defend)
    .ok(),
    r(
        11,
        3,
        X2,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalSoftDefenceRanged)),
        F::Chance,
        F::Less,
    )
    .on(E::Defend)
    .ok(),
    r(
        11,
        4,
        X1,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalSoftDefenceMagic)),
        F::Chance,
        F::Amount,
    )
    .on(E::Defend)
    .ok(),
    r(
        11,
        4,
        X2,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalSoftDefenceMagic)),
        F::Chance,
        F::Less,
    )
    .on(E::Defend)
    .ok(),
    r(
        11,
        5,
        X1,
        2,
        Meaning::Damage(B::TotalFinalCritReceived, Op::Add),
        F::Less,
        F::Stacks,
    )
    .cond(C::PerCrit)
    .stack(St::UniquePerSource)
    .ok(),
    r(
        11,
        5,
        X2,
        2,
        Meaning::Damage(B::TotalFinalCritReceived, Op::Add),
        F::Less,
        F::Stacks,
    )
    .cond(C::PerCrit)
    .stack(St::UniquePerSource),
    r(
        12,
        1,
        X1,
        2,
        Meaning::Damage(B::TotalReceivedBelowUpgradeAll, Op::Add),
        F::Threshold,
        F::Amount,
    )
    .cond(C::AttackerUpgradeBelow)
    .stack(St::UniquePerSource),
    r(
        12,
        1,
        X2,
        2,
        Meaning::Damage(B::TotalReceivedBelowUpgradeAll, Op::Add),
        F::Threshold,
        F::Less,
    )
    .cond(C::AttackerUpgradeBelow)
    .stack(St::UniquePerSource),
    r(
        12,
        2,
        X1,
        2,
        Meaning::Damage(B::TotalReceivedBelowUpgradeMelee, Op::Add),
        F::Threshold,
        F::Amount,
    )
    .cond(C::AttackerUpgradeBelow)
    .stack(St::UniquePerSource),
    r(
        12,
        2,
        X2,
        2,
        Meaning::Damage(B::TotalReceivedBelowUpgradeMelee, Op::Add),
        F::Threshold,
        F::Less,
    )
    .cond(C::AttackerUpgradeBelow)
    .stack(St::UniquePerSource),
    r(
        12,
        3,
        X1,
        2,
        Meaning::Damage(B::TotalReceivedBelowUpgradeRanged, Op::Add),
        F::Threshold,
        F::Amount,
    )
    .cond(C::AttackerUpgradeBelow)
    .stack(St::UniquePerSource),
    r(
        12,
        3,
        X2,
        2,
        Meaning::Damage(B::TotalReceivedBelowUpgradeRanged, Op::Add),
        F::Threshold,
        F::Less,
    )
    .cond(C::AttackerUpgradeBelow)
    .stack(St::UniquePerSource),
    r(
        12,
        4,
        X1,
        2,
        Meaning::Damage(B::TotalReceivedBelowUpgradeMagic, Op::Add),
        F::Threshold,
        F::Amount,
    )
    .cond(C::AttackerUpgradeBelow)
    .stack(St::UniquePerSource),
    r(
        12,
        4,
        X2,
        2,
        Meaning::Damage(B::TotalReceivedBelowUpgradeMagic, Op::Add),
        F::Threshold,
        F::Less,
    )
    .cond(C::AttackerUpgradeBelow)
    .stack(St::UniquePerSource),
    r(12, 5, X1, 1, Meaning::Special(Sp::AbsorbPool), F::Limit, F::Card).ok(),
    r(12, 5, X2, 1, Meaning::Special(Sp::AbsorbPool), F::Limit, F::Card),
    r(
        13,
        1,
        X1,
        1,
        Meaning::Stat(S::ResistanceAll, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(13, 1, X2, 1, Meaning::Stat(S::ResistanceAll, Op::Add), F::Less, F::None).ok(),
    r(
        13,
        2,
        X1,
        1,
        Meaning::Stat(S::ResistanceFire, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        13,
        2,
        X2,
        1,
        Meaning::Stat(S::ResistanceFire, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        13,
        3,
        X1,
        1,
        Meaning::Stat(S::ResistanceWater, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        13,
        3,
        X2,
        1,
        Meaning::Stat(S::ResistanceWater, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        13,
        4,
        X1,
        1,
        Meaning::Stat(S::ResistanceLight, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        13,
        4,
        X2,
        1,
        Meaning::Stat(S::ResistanceLight, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        13,
        5,
        X1,
        1,
        Meaning::Stat(S::ResistanceShadow, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        13,
        5,
        X2,
        1,
        Meaning::Stat(S::ResistanceShadow, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        14,
        1,
        X1,
        1,
        Meaning::Stat(S::ResistancePierceAll, Op::Add),
        F::Less,
        F::None,
    ),
    r(
        14,
        1,
        X2,
        1,
        Meaning::Stat(S::ResistancePierceAll, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        14,
        2,
        X1,
        1,
        Meaning::Stat(S::ResistancePierceFire, Op::Add),
        F::Less,
        F::None,
    ),
    r(
        14,
        2,
        X2,
        1,
        Meaning::Stat(S::ResistancePierceFire, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        14,
        3,
        X1,
        1,
        Meaning::Stat(S::ResistancePierceWater, Op::Add),
        F::Less,
        F::None,
    ),
    r(
        14,
        3,
        X2,
        1,
        Meaning::Stat(S::ResistancePierceWater, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        14,
        4,
        X1,
        1,
        Meaning::Stat(S::ResistancePierceLight, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        14,
        4,
        X2,
        1,
        Meaning::Stat(S::ResistancePierceLight, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        14,
        5,
        X1,
        1,
        Meaning::Stat(S::ResistancePierceShadow, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        14,
        5,
        X2,
        1,
        Meaning::Stat(S::ResistancePierceShadow, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        15,
        1,
        X1,
        1,
        Meaning::Damage(B::PhysicalTakenAll, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        15,
        1,
        X2,
        1,
        Meaning::Damage(B::PhysicalTakenAll, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        15,
        2,
        X1,
        1,
        Meaning::Damage(B::PhysicalTakenMelee, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        15,
        2,
        X2,
        1,
        Meaning::Damage(B::PhysicalTakenMelee, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        15,
        3,
        X1,
        1,
        Meaning::Damage(B::PhysicalTakenRanged, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        15,
        3,
        X2,
        1,
        Meaning::Damage(B::PhysicalTakenRanged, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        15,
        4,
        X1,
        1,
        Meaning::Damage(B::PhysicalTakenMagic, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        15,
        4,
        X2,
        1,
        Meaning::Damage(B::PhysicalTakenMagic, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        15,
        5,
        X1,
        2,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctMax, P::Holder)),
        F::Amount,
        F::Stacks,
    )
    .on(E::Defend)
    .ok(),
    r(
        15,
        5,
        X2,
        2,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctMax, P::Holder)),
        F::Amount,
        F::Stacks,
    )
    .on(E::Defend)
    .ok(),
    r(
        16,
        1,
        X1,
        1,
        Meaning::Stat(S::HitGuaranteedChance, Op::Add),
        F::Amount,
        F::None,
    )
    .stack(St::UniquePerSource),
    r(
        16,
        1,
        X2,
        1,
        Meaning::Stat(S::HitGuaranteedChance, Op::Add),
        F::Amount,
        F::None,
    )
    .stack(St::UniquePerSource),
    r(
        16,
        2,
        X1,
        1,
        Meaning::Stat(S::DodgeGuaranteedChance, Op::Add),
        F::Amount,
        F::None,
    )
    .stack(St::UniquePerSource),
    r(
        16,
        2,
        X2,
        1,
        Meaning::Stat(S::DodgeGuaranteedChance, Op::Add),
        F::Amount,
        F::None,
    )
    .stack(St::UniquePerSource),
    r(16, 3, X1, 0, Meaning::State(F2::RangePenaltyOff), F::None, F::None).ok(),
    r(16, 3, X2, 0, Meaning::State(F2::RangePenaltyOn), F::None, F::None),
    r(
        16,
        4,
        X1,
        0,
        Meaning::Damage(B::PhysicalRange, Op::Add),
        F::None,
        F::None,
    )
    .cond(C::ByDistance),
    r(
        16,
        4,
        X2,
        0,
        Meaning::Damage(B::PhysicalRange, Op::Add),
        F::None,
        F::None,
    )
    .cond(C::ByDistance),
    r(
        16,
        5,
        X1,
        1,
        Meaning::Damage(B::ElementFairy, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::PerDebuffOnTarget)
    .ok(),
    r(
        16,
        5,
        X2,
        1,
        Meaning::Damage(B::ElementFairy, Op::Add),
        F::Less,
        F::None,
    )
    .cond(C::PerDebuffOnTarget),
    r(17, 1, X1, 1, Meaning::Stat(S::Morale, Op::Add), F::Amount, F::None).ok(),
    r(17, 1, X2, 1, Meaning::Stat(S::Morale, Op::Add), F::Less, F::None).ok(),
    r(
        17,
        2,
        X1,
        0,
        Meaning::Stat(S::MoraleFactor, Op::Multiply),
        F::Param,
        F::None,
    ),
    r(
        17,
        2,
        X2,
        0,
        Meaning::Stat(S::MoraleFactor, Op::Multiply),
        F::Param,
        F::None,
    ),
    r(17, 3, X1, 0, Meaning::State(F2::MoraleNoEffect), F::None, F::None),
    r(17, 3, X2, 0, Meaning::State(F2::MoraleNoEffect), F::None, F::None),
    r(17, 4, X1, 1, Meaning::Stat(S::CooldownPct, Op::Add), F::Amount, F::None).ok(),
    r(17, 4, X2, 1, Meaning::Stat(S::CooldownPct, Op::Add), F::Less, F::None),
    r(17, 5, X1, 0, Meaning::State(F2::MoraleIgnoreTarget), F::None, F::None),
    r(17, 5, X2, 0, Meaning::State(F2::MoraleIgnoreTarget), F::None, F::None),
    r(
        18,
        1,
        X1,
        1,
        Meaning::Stat(S::EffectDurationPct, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        18,
        1,
        X2,
        1,
        Meaning::Stat(S::EffectDurationPct, Op::Add),
        F::Less,
        F::None,
    ),
    r(18, 2, X1, 1, Meaning::Stat(S::MpCostPct, Op::Add), F::Amount, F::None).ok(),
    r(18, 2, X2, 1, Meaning::Stat(S::MpCostPct, Op::Add), F::Less, F::None).ok(),
    r(
        18,
        3,
        X1,
        1,
        Meaning::Stat(S::AttackSpeedPct, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        18,
        3,
        X2,
        1,
        Meaning::Stat(S::AttackSpeedPct, Op::Add),
        F::Less,
        F::None,
    ),
    r(18, 4, X1, 0, Meaning::State(F2::CastFails), F::None, F::None),
    r(18, 4, X2, 0, Meaning::State(F2::CastFails), F::None, F::None),
    r(18, 5, X1, 0, Meaning::Special(Sp::InterruptCast), F::None, F::None)
        .by_container()
        .ok(),
    r(18, 5, X2, 0, Meaning::Special(Sp::InterruptCast), F::None, F::None).by_container(),
    r(19, 1, X1, 0, Meaning::State(F2::CannotMove), F::None, F::None).ok(),
    r(19, 1, X2, 0, Meaning::State(F2::CannotMove), F::None, F::None),
    r(
        19,
        2,
        X1,
        1,
        Meaning::Stat(S::MoveSpeedPct, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(19, 2, X2, 1, Meaning::Stat(S::MoveSpeedPct, Op::Add), F::Less, F::None).ok(),
    r(
        19,
        3,
        X1,
        1,
        Meaning::Stat(S::MoveSpeedHidden, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::HolderHidden)
    .ok(),
    r(
        19,
        3,
        X2,
        1,
        Meaning::Stat(S::MoveSpeedHidden, Op::Add),
        F::Less,
        F::None,
    )
    .cond(C::HolderHidden),
    r(
        19,
        4,
        X1,
        1,
        Meaning::Stat(S::MoveSpeedFlat, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(19, 4, X2, 1, Meaning::Stat(S::MoveSpeedFlat, Op::Add), F::Less, F::None).ok(),
    r(19, 5, X1, 0, Meaning::State(F2::MoveSpeedMax), F::None, F::None),
    r(19, 5, X2, 0, Meaning::State(F2::MoveSpeedMax), F::None, F::None),
    r(
        20,
        1,
        X1,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Holder)),
        F::Amount,
        F::None,
    )
    .on(E::Attack)
    .ok(),
    r(
        20,
        1,
        X2,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Holder)),
        F::Less,
        F::None,
    )
    .on(E::Attack)
    .ok(),
    r(
        20,
        2,
        X1,
        1,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctOfDamage, P::Holder)),
        F::Amount,
        F::None,
    )
    .on(E::Attack)
    .ok(),
    r(
        20,
        2,
        X2,
        1,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctOfDamage, P::Holder)),
        F::Less,
        F::None,
    )
    .on(E::Attack),
    r(
        20,
        3,
        X1,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Opponent)),
        F::Amount,
        F::None,
    )
    .on(E::Defend)
    .ok(),
    r(
        20,
        3,
        X2,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Opponent)),
        F::Less,
        F::None,
    )
    .on(E::Defend),
    r(
        20,
        4,
        X1,
        1,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctOfDamage, P::Opponent)),
        F::Amount,
        F::None,
    )
    .on(E::Defend)
    .ok(),
    r(
        20,
        4,
        X2,
        1,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctOfDamage, P::Opponent)),
        F::Less,
        F::None,
    )
    .on(E::Defend)
    .ok(),
    r(20, 5, X1, 2, Meaning::Inert(Inert::Marker), F::None, F::None),
    r(
        20,
        5,
        X2,
        2,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctCurrent, P::Holder)),
        F::Chance,
        F::Less,
    )
    .by_container()
    .ok(),
];
