//! Decode rows of types 41–50: one row per server id (`x1` then `x2` for each sub-type, in table order).
//!
//! Source: the owner's BCard catalogue (§1 meanings, §2 stats and stacking, §3 buckets, §4 context), the client's
//! value formats and the reference server's audit for the verification marks (`docs/spec/combat/effects.md`).

use super::prelude::*;

pub(super) static ROWS: [Row; 100] = [
    r(
        41,
        1,
        X1,
        1,
        Meaning::Proc(A::MonsterHook(MonsterHook::RangeChange)),
        F::Cells,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        41,
        1,
        X2,
        1,
        Meaning::Proc(A::MonsterHook(MonsterHook::RangeChange)),
        F::Cells,
        F::None,
    )
    .by_container(),
    r(41, 2, X1, 0, Meaning::State(F2::MonsterNoDamage), F::None, F::None),
    r(41, 2, X2, 0, Meaning::State(F2::MonsterDirectDamage), F::None, F::None),
    r(
        41,
        3,
        X1,
        1,
        Meaning::Stat(S::BasicAttackCooldown, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        41,
        3,
        X2,
        1,
        Meaning::Stat(S::BasicAttackCooldown, Op::Add),
        F::Less,
        F::None,
    )
    .ok(),
    r(
        41,
        4,
        X1,
        1,
        Meaning::Proc(A::MonsterHook(MonsterHook::ModeChange)),
        F::Chance,
        F::None,
    )
    .by_container(),
    r(
        41,
        4,
        X2,
        1,
        Meaning::Proc(A::MonsterHook(MonsterHook::ModeChange)),
        F::Chance,
        F::None,
    )
    .by_container(),
    r(
        41,
        5,
        X1,
        3,
        Meaning::Proc(A::Summon(Summon::Jump)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(
        41,
        5,
        X2,
        3,
        Meaning::Proc(A::Summon(Summon::Jump)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(42, 1, X1, 0, Meaning::State(F2::ElementNullifyAll), F::None, F::None),
    r(42, 1, X2, 0, Meaning::State(F2::ResistanceNullifyAll), F::None, F::None),
    r(42, 2, X1, 0, Meaning::State(F2::ElementNullifyFire), F::None, F::None),
    r(
        42,
        2,
        X2,
        0,
        Meaning::State(F2::ResistanceNullifyFire),
        F::None,
        F::None,
    ),
    r(42, 3, X1, 0, Meaning::State(F2::ElementNullifyWater), F::None, F::None),
    r(
        42,
        3,
        X2,
        0,
        Meaning::State(F2::ResistanceNullifyWater),
        F::None,
        F::None,
    ),
    r(42, 4, X1, 0, Meaning::State(F2::ElementNullifyLight), F::None, F::None),
    r(
        42,
        4,
        X2,
        0,
        Meaning::State(F2::ResistanceNullifyLight),
        F::None,
        F::None,
    ),
    r(42, 5, X1, 0, Meaning::State(F2::ElementNullifyShadow), F::None, F::None),
    r(
        42,
        5,
        X2,
        0,
        Meaning::State(F2::ResistanceNullifyShadow),
        F::None,
        F::None,
    ),
    r(43, 1, X1, 1, Meaning::Special(Sp::ManaShield), F::Amount, F::None).ok(),
    r(43, 1, X2, 1, Meaning::Special(Sp::ManaShield), F::Amount, F::None),
    r(
        43,
        2,
        X1,
        1,
        Meaning::Proc(A::Cleanse(Cl::Bad, P::Holder)),
        F::Level,
        F::None,
    )
    .by_container(),
    r(
        43,
        2,
        X2,
        1,
        Meaning::Proc(A::Cleanse(Cl::Good, P::Holder)),
        F::Level,
        F::None,
    )
    .by_container(),
    r(
        43,
        3,
        X1,
        0,
        Meaning::Proc(A::Damage(Basis::Flat, P::Opponent)),
        F::None,
        F::None,
    )
    .by_container()
    .cond(C::TargetUndead),
    r(
        43,
        3,
        X2,
        0,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::Flat, P::Opponent)),
        F::None,
        F::None,
    )
    .by_container()
    .cond(C::TargetUndead),
    r(
        43,
        4,
        X1,
        1,
        Meaning::Damage(B::BaseFlatAmbush, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::FromHiding)
    .ok(),
    r(
        43,
        4,
        X2,
        1,
        Meaning::Damage(B::BaseFlatVsHidden, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::TargetHidden),
    r(
        43,
        5,
        X1,
        1,
        Meaning::Damage(B::BaseFlatAmbush, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::FromHiding),
    r(
        43,
        5,
        X2,
        1,
        Meaning::Damage(B::BaseFlatVsHidden, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::TargetHidden),
    r(44, 1, X1, 1, Meaning::Stat(S::GainXp, Op::Add), F::Amount, F::None).ok(),
    r(44, 1, X2, 1, Meaning::Stat(S::GainXp, Op::Add), F::Amount, F::None),
    r(
        44,
        2,
        X1,
        1,
        Meaning::Damage(B::TotalCommon, Op::Add),
        F::Amount,
        F::None,
    )
    .calc(),
    r(
        44,
        2,
        X2,
        1,
        Meaning::Damage(B::DefencePct, Op::Add),
        F::Amount,
        F::None,
    )
    .ok(),
    r(
        44,
        3,
        X1,
        1,
        Meaning::Proc(A::MonsterHook(MonsterHook::DropOnHit)),
        F::Count,
        F::None,
    )
    .on(E::Defend)
    .ok(),
    r(
        44,
        3,
        X2,
        1,
        Meaning::Proc(A::MonsterHook(MonsterHook::DropOnHit)),
        F::Count,
        F::None,
    )
    .on(E::Defend),
    r(44, 4, X1, 0, Meaning::Inert(Inert::Marker), F::None, F::None),
    r(44, 4, X2, 0, Meaning::Inert(Inert::Marker), F::None, F::None),
    r(44, 5, X1, 1, Meaning::Stat(S::GainGold, Op::Add), F::Amount, F::None).ok(),
    r(44, 5, X2, 1, Meaning::Stat(S::GainGold, Op::Add), F::Amount, F::None),
    r(
        45,
        1,
        X1,
        2,
        Meaning::Stat(S::DebuffResistAll, Op::Add),
        F::Level,
        F::Less,
    )
    .stack(St::UniquePerSource),
    r(
        45,
        1,
        X2,
        2,
        Meaning::Stat(S::DebuffResistAll, Op::Add),
        F::Level,
        F::Amount,
    )
    .stack(St::UniquePerSource)
    .ok(),
    r(
        45,
        2,
        X1,
        2,
        Meaning::Stat(S::DebuffResistGeneral, Op::Add),
        F::Level,
        F::Less,
    )
    .stack(St::UniquePerSource),
    r(
        45,
        2,
        X2,
        2,
        Meaning::Stat(S::DebuffResistGeneral, Op::Add),
        F::Level,
        F::Amount,
    )
    .stack(St::UniquePerSource)
    .ok(),
    r(
        45,
        3,
        X1,
        2,
        Meaning::Stat(S::DebuffResistMagic, Op::Add),
        F::Level,
        F::Less,
    )
    .stack(St::UniquePerSource),
    r(
        45,
        3,
        X2,
        2,
        Meaning::Stat(S::DebuffResistMagic, Op::Add),
        F::Level,
        F::Amount,
    )
    .stack(St::UniquePerSource),
    r(
        45,
        4,
        X1,
        2,
        Meaning::Stat(S::DebuffResistPoison, Op::Add),
        F::Level,
        F::Less,
    )
    .stack(St::UniquePerSource),
    r(
        45,
        4,
        X2,
        2,
        Meaning::Stat(S::DebuffResistPoison, Op::Add),
        F::Level,
        F::Amount,
    )
    .stack(St::UniquePerSource)
    .ok(),
    r(
        45,
        5,
        X1,
        2,
        Meaning::Stat(S::DebuffResistDisease, Op::Add),
        F::Level,
        F::Less,
    )
    .stack(St::UniquePerSource),
    r(
        45,
        5,
        X2,
        2,
        Meaning::Stat(S::DebuffResistDisease, Op::Add),
        F::Level,
        F::Amount,
    )
    .stack(St::UniquePerSource)
    .ok(),
    r(
        46,
        1,
        X1,
        0,
        Meaning::Proc(A::Move(Movement::TeleportRandom)),
        F::None,
        F::None,
    )
    .by_container(),
    r(
        46,
        1,
        X2,
        0,
        Meaning::Proc(A::Move(Movement::TeleportRandom)),
        F::Param,
        F::Param,
    )
    .by_container(),
    r(
        46,
        2,
        X1,
        1,
        Meaning::Proc(A::Move(Movement::JumpOnto)),
        F::Cells,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        46,
        2,
        X2,
        1,
        Meaning::Proc(A::Move(Movement::JumpOnto)),
        F::Cells,
        F::None,
    )
    .by_container(),
    r(46, 3, X1, 4, Meaning::Proc(A::ApplyCard(P::Allies)), F::Cells, F::Card)
        .by_container()
        .ok(),
    r(46, 3, X2, 4, Meaning::Proc(A::ApplyCard(P::Enemies)), F::Cells, F::Card).by_container(),
    r(
        46,
        4,
        X1,
        3,
        Meaning::Proc(A::MonsterHook(MonsterHook::TransformMonsters)),
        F::Monster,
        F::Monster,
    )
    .by_container(),
    r(
        46,
        4,
        X2,
        3,
        Meaning::Proc(A::MonsterHook(MonsterHook::TransformMonsters)),
        F::Monster,
        F::Monster,
    )
    .by_container(),
    r(
        46,
        5,
        X1,
        0,
        Meaning::State(F2::MonsterNoticeOnlyWhenAttacked),
        F::None,
        F::None,
    )
    .ok(),
    r(
        46,
        5,
        X2,
        0,
        Meaning::State(F2::MonsterNoticeOnlyWhenAttacked),
        F::None,
        F::None,
    ),
    r(
        47,
        1,
        X1,
        0,
        Meaning::Proc(A::Special(Sp::QuestSummon)),
        F::None,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        47,
        1,
        X2,
        0,
        Meaning::Proc(A::Special(Sp::QuestSummon)),
        F::None,
        F::None,
    )
    .by_container(),
    r(
        47,
        2,
        X1,
        2,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Holder)),
        F::Amount,
        F::Limit,
    )
    .on(E::Attack),
    r(
        47,
        2,
        X2,
        2,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctOfDamage, P::Holder)),
        F::Amount,
        F::Limit,
    )
    .on(E::Attack)
    .ok(),
    r(
        47,
        3,
        X1,
        1,
        Meaning::Stat(S::SeeHiddenRadius, Op::Add),
        F::Amount,
        F::None,
    )
    .stack(St::Max),
    r(
        47,
        3,
        X2,
        1,
        Meaning::Stat(S::SeeHiddenRadius, Op::Add),
        F::Amount,
        F::None,
    )
    .stack(St::Max),
    r(
        47,
        4,
        X1,
        2,
        Meaning::Stat(S::AdditionalHpPct, Op::Add),
        F::Amount,
        F::Limit,
    )
    .stack(St::UniquePerSource),
    r(
        47,
        4,
        X2,
        2,
        Meaning::Stat(S::AdditionalMpPct, Op::Add),
        F::Amount,
        F::Limit,
    )
    .stack(St::UniquePerSource),
    r(47, 5, X1, 0, Meaning::State(F2::HiddenExceptNear), F::None, F::None),
    r(47, 5, X2, 0, Meaning::State(F2::HiddenExceptNear), F::None, F::None),
    r(48, 1, X1, 0, Meaning::Special(Sp::Bomb), F::Param, F::Monster).ok(),
    r(48, 1, X2, 0, Meaning::Special(Sp::Bomb), F::Param, F::Monster),
    r(48, 2, X1, 0, Meaning::Special(Sp::FireMines), F::Count, F::Monster).ok(),
    r(48, 2, X2, 0, Meaning::Special(Sp::FireMines), F::Count, F::Monster),
    r(48, 3, X1, 0, Meaning::Special(Sp::HolyBreath), F::Param, F::Param),
    r(48, 3, X2, 0, Meaning::Special(Sp::HolyBreath), F::Param, F::Param),
    r(
        48,
        4,
        X1,
        4,
        Meaning::Proc(A::ApplyCard(P::Opponent)),
        F::Chance,
        F::Card,
    )
    .on(E::Defend)
    .ok(),
    r(
        48,
        4,
        X2,
        4,
        Meaning::Proc(A::ApplyCard(P::Opponent)),
        F::Chance,
        F::Card,
    )
    .on(E::Defend),
    r(
        48,
        5,
        X1,
        4,
        Meaning::Proc(A::ApplyCard(P::Opponent)),
        F::Chance,
        F::Card,
    )
    .on(E::Defend)
    .ok(),
    r(
        48,
        5,
        X2,
        4,
        Meaning::Proc(A::ApplyCard(P::Opponent)),
        F::Chance,
        F::Card,
    )
    .on(E::Defend),
    r(49, 1, X1, 0, Meaning::Inert(Inert::Marker), F::None, F::None).ok(),
    r(49, 1, X2, 0, Meaning::Inert(Inert::Marker), F::None, F::None),
    r(49, 2, X1, 0, Meaning::Inert(Inert::Marker), F::None, F::None).ok(),
    r(49, 2, X2, 0, Meaning::Inert(Inert::Marker), F::None, F::None),
    r(49, 3, X1, 7, Meaning::Proc(A::ApplyCard(P::Opponent)), F::Card, F::Card)
        .by_container()
        .ok(),
    r(49, 3, X2, 7, Meaning::Proc(A::ApplyCard(P::Opponent)), F::Card, F::Card).by_container(),
    r(49, 4, X1, 1, Meaning::Stat(S::SpPointsAll, Op::Add), F::Amount, F::None).ok(),
    r(49, 4, X2, 1, Meaning::Stat(S::SpPointsAll, Op::Add), F::Less, F::None),
    r(
        49,
        5,
        X1,
        1,
        Meaning::Stat(S::GainPetTrainerSpXp, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        49,
        5,
        X2,
        1,
        Meaning::Stat(S::GainPetTrainerSpXp, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        50,
        1,
        X1,
        1,
        Meaning::Proc(A::BossScript(BossScript::Snowstorm)),
        F::Param,
        F::None,
    )
    .by_container(),
    r(
        50,
        1,
        X2,
        1,
        Meaning::Proc(A::BossScript(BossScript::Snowstorm)),
        F::Param,
        F::None,
    )
    .by_container(),
    r(
        50,
        2,
        X1,
        1,
        Meaning::Proc(A::BossScript(BossScript::Earthquake)),
        F::Param,
        F::None,
    )
    .by_container(),
    r(
        50,
        2,
        X2,
        1,
        Meaning::Proc(A::BossScript(BossScript::Earthquake)),
        F::Param,
        F::None,
    )
    .by_container(),
    r(
        50,
        3,
        X1,
        1,
        Meaning::Damage(B::TotalPveArea, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::AreaCelestialLair),
    r(
        50,
        3,
        X2,
        1,
        Meaning::Damage(B::TotalReceived, Op::Add),
        F::Less,
        F::None,
    )
    .cond(C::AreaCelestialLair),
    r(
        50,
        4,
        X1,
        1,
        Meaning::Damage(B::TotalVsMonsterType, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::TargetHighLevelDragon),
    r(
        50,
        4,
        X2,
        1,
        Meaning::Damage(B::TotalVsMonsterType, Op::Add),
        F::Less,
        F::None,
    )
    .cond(C::TargetHighLevelDragon),
    r(50, 5, X1, 0, Meaning::State(F2::CannotDie), F::None, F::None),
    r(50, 5, X2, 0, Meaning::State(F2::CannotKill), F::None, F::None),
];
