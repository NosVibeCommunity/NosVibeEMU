//! Decode rows of types 31–40: one row per server id (`x1` then `x2` for each sub-type, in table order).
//!
//! Source: the owner's BCard catalogue (§1 meanings, §2 stats and stacking, §3 buckets, §4 context), the client's
//! value formats and the reference server's audit for the verification marks (`docs/spec/combat/effects.md`).

use super::prelude::*;

pub(super) static ROWS: [Row; 100] = [
    r(31, 1, X1, 1, Meaning::State(F2::AttackLevelZero), F::Param, F::None).ok(),
    r(31, 1, X2, 1, Meaning::State(F2::AttackLevelZero), F::Param, F::None),
    r(31, 2, X1, 1, Meaning::State(F2::DefenceLevelZero), F::Param, F::None).ok(),
    r(31, 2, X2, 1, Meaning::State(F2::DefenceLevelZero), F::Param, F::None),
    r(
        31,
        3,
        X1,
        1,
        Meaning::Damage(B::DefencePctMelee, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        31,
        3,
        X2,
        1,
        Meaning::Damage(B::DefencePctMelee, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        31,
        4,
        X1,
        1,
        Meaning::Damage(B::DefencePctRanged, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        31,
        4,
        X2,
        1,
        Meaning::Damage(B::DefencePctRanged, Op::Add),
        F::Less,
        F::None,
    ),
    r(
        31,
        5,
        X1,
        1,
        Meaning::Damage(B::DefencePctMagic, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        31,
        5,
        X2,
        1,
        Meaning::Damage(B::DefencePctMagic, Op::Add),
        F::Less,
        F::None,
    ),
    r(32, 1, X1, 1, Meaning::Stat(S::HpRegenFlat, Op::Add), F::Amount, F::None).ok(),
    r(32, 1, X2, 1, Meaning::Stat(S::HpRegenFlat, Op::Add), F::Less, F::None),
    r(32, 2, X1, 1, Meaning::Stat(S::MpRegenFlat, Op::Add), F::Amount, F::None).ok(),
    r(32, 2, X2, 1, Meaning::Stat(S::MpRegenFlat, Op::Add), F::Less, F::None),
    r(32, 3, X1, 1, Meaning::Stat(S::MpRegenPct, Op::Add), F::Amount, F::None),
    r(32, 3, X2, 1, Meaning::Stat(S::MpRegenPct, Op::Add), F::Less, F::None),
    r(32, 4, X1, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Amount, F::None).ok(),
    r(32, 4, X2, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Less, F::None),
    r(32, 5, X1, 1, Meaning::Stat(S::MpMaxPct, Op::Add), F::Amount, F::None).ok(),
    r(32, 5, X2, 1, Meaning::Stat(S::MpMaxPct, Op::Add), F::Less, F::None),
    r(33, 1, X1, 1, Meaning::Stat(S::HpMaxFlat, Op::Add), F::Amount, F::None).ok(),
    r(33, 1, X2, 1, Meaning::Stat(S::HpMaxFlat, Op::Add), F::Less, F::None).ok(),
    r(33, 2, X1, 1, Meaning::Stat(S::MpMaxFlat, Op::Add), F::Amount, F::None).ok(),
    r(33, 2, X2, 1, Meaning::Stat(S::MpMaxFlat, Op::Add), F::Less, F::None),
    r(33, 3, X1, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Amount, F::None).ok(),
    r(33, 3, X2, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Less, F::None),
    r(33, 4, X1, 1, Meaning::Stat(S::MpMaxPct, Op::Add), F::Amount, F::None).ok(),
    r(33, 4, X2, 1, Meaning::Stat(S::MpMaxPct, Op::Add), F::Less, F::None),
    r(33, 5, X1, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Amount, F::None)
        .also(Meaning::Stat(S::MpMaxPct, Op::Add), F::Amount, F::None, C::None)
        .ok(),
    r(33, 5, X2, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Less, F::None)
        .also(Meaning::Stat(S::MpMaxPct, Op::Add), F::Less, F::None, C::None)
        .ok(),
    r(
        34,
        1,
        X1,
        1,
        Meaning::Damage(B::BaseFactorAll, Op::Multiply),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        34,
        1,
        X2,
        1,
        Meaning::Damage(B::BaseFactorAll, Op::Multiply),
        F::Less,
        F::None,
    ),
    r(
        34,
        2,
        X1,
        1,
        Meaning::Damage(B::BaseFactorMelee, Op::Multiply),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        34,
        2,
        X2,
        1,
        Meaning::Damage(B::BaseFactorMelee, Op::Multiply),
        F::Less,
        F::None,
    ),
    r(
        34,
        3,
        X1,
        1,
        Meaning::Damage(B::BaseFactorRanged, Op::Multiply),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        34,
        3,
        X2,
        1,
        Meaning::Damage(B::BaseFactorRanged, Op::Multiply),
        F::Less,
        F::None,
    ),
    r(
        34,
        4,
        X1,
        1,
        Meaning::Damage(B::BaseFactorMagic, Op::Multiply),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        34,
        4,
        X2,
        1,
        Meaning::Damage(B::BaseFactorMagic, Op::Multiply),
        F::Less,
        F::None,
    ),
    r(
        34,
        5,
        X1,
        1,
        Meaning::Damage(B::TotalReceived, Op::Add),
        F::Param,
        F::None,
    )
    .cond(C::ByMissingHp),
    r(
        34,
        5,
        X2,
        1,
        Meaning::Damage(B::TotalCommon, Op::Add),
        F::Param,
        F::None,
    )
    .cond(C::ByMissingHp),
    r(
        35,
        1,
        X1,
        1,
        Meaning::Damage(B::DefenceFactorAll, Op::Multiply),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        35,
        1,
        X2,
        1,
        Meaning::Damage(B::DefenceFactorAll, Op::Multiply),
        F::Less,
        F::None,
    ),
    r(
        35,
        2,
        X1,
        1,
        Meaning::Damage(B::DefenceFactorMelee, Op::Multiply),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        35,
        2,
        X2,
        1,
        Meaning::Damage(B::DefenceFactorMelee, Op::Multiply),
        F::Less,
        F::None,
    ),
    r(
        35,
        3,
        X1,
        1,
        Meaning::Damage(B::DefenceFactorRanged, Op::Multiply),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        35,
        3,
        X2,
        1,
        Meaning::Damage(B::DefenceFactorRanged, Op::Multiply),
        F::Less,
        F::None,
    ),
    r(
        35,
        4,
        X1,
        1,
        Meaning::Damage(B::DefenceFactorMagic, Op::Multiply),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        35,
        4,
        X2,
        1,
        Meaning::Damage(B::DefenceFactorMagic, Op::Multiply),
        F::Less,
        F::None,
    ),
    r(
        35,
        5,
        X1,
        2,
        Meaning::Damage(B::TotalReceived, Op::Add),
        F::Less,
        F::Limit,
    )
    .cond(C::PerDebuffOnHolder)
    .stack(St::UniquePerSource),
    r(
        35,
        5,
        X2,
        2,
        Meaning::Damage(B::TotalReceived, Op::Add),
        F::Amount,
        F::Limit,
    )
    .cond(C::PerDebuffOnHolder)
    .stack(St::UniquePerSource),
    r(36, 1, X1, 1, Meaning::Special(Sp::Charge), F::Amount, F::None).ok(),
    r(36, 1, X2, 1, Meaning::Special(Sp::Charge), F::Amount, F::None),
    r(36, 2, X1, 0, Meaning::State(F2::HpNoLoss), F::None, F::None),
    r(36, 2, X2, 0, Meaning::State(F2::HpNoRecovery), F::None, F::None),
    r(36, 3, X1, 0, Meaning::State(F2::MpNoCost), F::None, F::None).ok(),
    r(36, 3, X2, 0, Meaning::State(F2::MpNoRecovery), F::None, F::None),
    r(
        36,
        4,
        X1,
        0,
        Meaning::Proc(A::Cleanse(Cl::AllGood, P::Opponent)),
        F::None,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        36,
        4,
        X2,
        0,
        Meaning::Proc(A::Cleanse(Cl::AllGood, P::Opponent)),
        F::None,
        F::None,
    )
    .by_container(),
    r(36, 5, X1, 0, Meaning::State(F2::CannotUseItems), F::None, F::None).ok(),
    r(36, 5, X2, 0, Meaning::State(F2::CannotUseItems), F::None, F::None),
    r(
        37,
        1,
        X1,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctMax, P::Holder)),
        F::Amount,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        37,
        1,
        X2,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctMax, P::Holder)),
        F::Less,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        37,
        2,
        X1,
        1,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctMax, P::Holder)),
        F::Amount,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        37,
        2,
        X2,
        1,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctMax, P::Holder)),
        F::Less,
        F::None,
    )
    .by_container(),
    r(
        37,
        3,
        X1,
        1,
        Meaning::Damage(B::SetterPctMaxHp, Op::Set),
        F::Amount,
        F::None,
    )
    .stack(St::UniquePerSource)
    .ok(),
    r(
        37,
        3,
        X2,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctMax, P::Holder)),
        F::Less,
        F::None,
    )
    .on(E::Defend)
    .ok(),
    r(
        37,
        4,
        X1,
        2,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PerDebuff, P::Holder)),
        F::Amount,
        F::Limit,
    )
    .by_container(),
    r(
        37,
        4,
        X2,
        2,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PerDebuff, P::Holder)),
        F::Less,
        F::Limit,
    )
    .by_container(),
    r(
        37,
        5,
        X1,
        2,
        Meaning::Proc(A::Drain(Pool::Hp, Basis::Flat)),
        F::Amount,
        F::Param,
    )
    .by_container(),
    r(
        37,
        5,
        X2,
        2,
        Meaning::Proc(A::Drain(Pool::Mp, Basis::Flat)),
        F::Amount,
        F::Param,
    )
    .by_container(),
    r(
        38,
        1,
        X1,
        3,
        Meaning::Proc(A::Summon(Summon::Monster)),
        F::Count,
        F::Monster,
    )
    .on(E::MpZero)
    .ok(),
    r(
        38,
        1,
        X2,
        3,
        Meaning::Proc(A::Summon(Summon::Monster)),
        F::Chance,
        F::Monster,
    )
    .on(E::MpZero),
    r(
        38,
        2,
        X1,
        0,
        Meaning::Proc(A::BossScript(BossScript::BelialReflect)),
        F::None,
        F::None,
    )
    .by_container(),
    r(
        38,
        2,
        X2,
        0,
        Meaning::Proc(A::BossScript(BossScript::BelialReflect)),
        F::None,
        F::None,
    )
    .by_container(),
    r(
        38,
        3,
        X1,
        1,
        Meaning::Damage(B::TotalFinalCrit, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        38,
        3,
        X2,
        1,
        Meaning::Damage(B::TotalFinalCrit, Op::Add),
        F::Less,
        F::None,
    ),
    r(
        38,
        4,
        X1,
        1,
        Meaning::Damage(B::TotalFinalCritReceived, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        38,
        4,
        X2,
        1,
        Meaning::Damage(B::TotalFinalCritReceived, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        38,
        5,
        X1,
        3,
        Meaning::Proc(A::Summon(Summon::Npc)),
        F::Count,
        F::Monster,
    )
    .on(E::Death)
    .ok(),
    r(
        38,
        5,
        X2,
        3,
        Meaning::Proc(A::Summon(Summon::Npc)),
        F::Count,
        F::Monster,
    )
    .on(E::Death),
    r(39, 1, X1, 0, Meaning::State(F2::CannotDie), F::None, F::None).ok(),
    r(39, 1, X2, 0, Meaning::State(F2::CannotKill), F::None, F::None),
    r(39, 2, X1, 0, Meaning::State(F2::Invulnerable), F::None, F::None),
    r(39, 2, X2, 0, Meaning::State(F2::Harmless), F::None, F::None).ok(),
    r(39, 3, X1, 0, Meaning::Special(Sp::AbsorbAsCharge), F::None, F::None),
    r(39, 3, X2, 0, Meaning::Special(Sp::AbsorbAsCharge), F::None, F::None),
    r(39, 4, X1, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Amount, F::None).ok(),
    r(39, 4, X2, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Less, F::None),
    r(39, 5, X1, 1, Meaning::Stat(S::MpMaxPct, Op::Add), F::Amount, F::None),
    r(39, 5, X2, 1, Meaning::Stat(S::MpMaxPct, Op::Add), F::Less, F::None),
    r(
        40,
        1,
        X1,
        1,
        Meaning::Proc(A::Move(Movement::PushBack)),
        F::Cells,
        F::Param,
    )
    .by_container()
    .ok(),
    r(
        40,
        1,
        X2,
        1,
        Meaning::Proc(A::Move(Movement::PushBack)),
        F::Cells,
        F::Param,
    )
    .by_container(),
    r(40, 2, X1, 1, Meaning::Proc(A::Move(Movement::Pull)), F::Cells, F::Param)
        .by_container()
        .ok(),
    r(40, 2, X2, 1, Meaning::Proc(A::Move(Movement::Pull)), F::Cells, F::Param).by_container(),
    r(40, 3, X1, 1, Meaning::Proc(A::Move(Movement::Rush)), F::Cells, F::None).by_container(),
    r(40, 3, X2, 1, Meaning::Proc(A::Move(Movement::Rush)), F::Cells, F::None).by_container(),
    r(40, 4, X1, 0, Meaning::Proc(A::Move(Movement::Flee)), F::None, F::None).by_container(),
    r(40, 4, X2, 0, Meaning::Proc(A::Move(Movement::Flee)), F::None, F::None).by_container(),
    r(40, 5, X1, 0, Meaning::State(F2::Hidden), F::None, F::None).ok(),
    r(40, 5, X2, 0, Meaning::State(F2::SeesHidden), F::None, F::Level).ok(),
];
