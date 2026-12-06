//! Decode rows of types 51–60: one row per server id (`x1` then `x2` for each sub-type, in table order).
//!
//! Source: the owner's BCard catalogue (§1 meanings, §2 stats and stacking, §3 buckets, §4 context), the client's
//! value formats and the reference server's audit for the verification marks (`docs/spec/combat/effects.md`).

use super::prelude::*;

pub(super) static ROWS: [Row; 100] = [
    r(51, 1, X1, 1, Meaning::Inert(Inert::Marker), F::None, F::None),
    r(51, 1, X2, 1, Meaning::Inert(Inert::Marker), F::None, F::None),
    r(
        51,
        2,
        X1,
        1,
        Meaning::Proc(A::Drain(Pool::Hp, Basis::Flat)),
        F::Amount,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        51,
        2,
        X2,
        1,
        Meaning::Proc(A::Drain(Pool::Hp, Basis::Flat)),
        F::Amount,
        F::None,
    )
    .by_container(),
    r(
        51,
        3,
        X1,
        2,
        Meaning::Proc(A::Special(Sp::SunWolfExtendDebuff)),
        F::Chance,
        F::Stacks,
    )
    .on(E::Defend)
    .cond(C::FromSunWolf)
    .ok(),
    r(
        51,
        3,
        X2,
        2,
        Meaning::Proc(A::Special(Sp::SunWolfExtendDebuff)),
        F::Chance,
        F::Stacks,
    )
    .on(E::Defend)
    .cond(C::FromSunWolf),
    r(51, 4, X1, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card)
        .on(E::Defend)
        .cond(C::FromSunWolf)
        .ok(),
    r(51, 4, X2, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card)
        .on(E::Defend)
        .cond(C::FromSunWolf),
    r(
        51,
        5,
        X1,
        1,
        Meaning::Damage(B::TotalReceived, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::FromSunWolf),
    r(
        51,
        5,
        X2,
        1,
        Meaning::Damage(B::TotalReceived, Op::Add),
        F::Less,
        F::None,
    )
    .cond(C::FromSunWolf),
    r(
        52,
        1,
        X1,
        2,
        Meaning::Proc(A::BossScript(BossScript::DistanceDamage)),
        F::Cells,
        F::Amount,
    )
    .by_container()
    .ok(),
    r(
        52,
        1,
        X2,
        2,
        Meaning::Proc(A::BossScript(BossScript::DistanceDamage)),
        F::Cells,
        F::Amount,
    )
    .by_container(),
    r(52, 2, X1, 2, Meaning::Special(Sp::SunWolfShield), F::Amount, F::Limit),
    r(52, 2, X2, 2, Meaning::Special(Sp::SunWolfShield), F::Amount, F::Limit),
    r(52, 3, X1, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card)
        .by_container()
        .ok(),
    r(52, 3, X2, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card).by_container(),
    r(
        52,
        4,
        X1,
        1,
        Meaning::Proc(A::Special(Sp::SunWolfResurrect)),
        F::Amount,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        52,
        4,
        X2,
        1,
        Meaning::Proc(A::Special(Sp::SunWolfResurrect)),
        F::Amount,
        F::None,
    )
    .by_container(),
    r(
        52,
        5,
        X1,
        2,
        Meaning::Damage(B::TotalCommon, Op::Add),
        F::Threshold,
        F::Amount,
    )
    .cond(C::SunWolfHpAbove)
    .stack(St::UniquePerSource),
    r(
        52,
        5,
        X2,
        2,
        Meaning::Damage(B::TotalCommon, Op::Add),
        F::Threshold,
        F::Amount,
    )
    .cond(C::SunWolfHpAbove)
    .stack(St::UniquePerSource),
    r(
        53,
        1,
        X1,
        1,
        Meaning::Proc(A::BossScript(BossScript::LaneDamage)),
        F::Amount,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        53,
        1,
        X2,
        1,
        Meaning::Proc(A::BossScript(BossScript::LaneDamage)),
        F::Amount,
        F::None,
    )
    .by_container(),
    r(53, 2, X1, 6, Meaning::Proc(A::CastSkill), F::Chance, F::Skill).by_container(),
    r(53, 2, X2, 6, Meaning::Proc(A::CastSkill), F::Chance, F::Skill).by_container(),
    r(
        53,
        3,
        X1,
        2,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Holder)),
        F::Amount,
        F::Limit,
    )
    .on(E::Defend)
    .ok(),
    r(
        53,
        3,
        X2,
        2,
        Meaning::Proc(A::Restore(Pool::Mp, Basis::PctOfDamage, P::Holder)),
        F::Amount,
        F::Limit,
    )
    .on(E::Defend)
    .ok(),
    r(
        53,
        4,
        X1,
        1,
        Meaning::Damage(B::SetterCapDealt, Op::Cap),
        F::Amount,
        F::None,
    )
    .stack(St::UniquePerSource),
    r(
        53,
        4,
        X2,
        1,
        Meaning::Damage(B::SetterCapDealt, Op::Cap),
        F::Amount,
        F::None,
    )
    .stack(St::UniquePerSource),
    r(
        53,
        5,
        X1,
        6,
        Meaning::Stat(S::CritReceivedChance, Op::Add),
        F::Amount,
        F::Skill,
    )
    .cond(C::Skill)
    .stack(St::UniquePerSource)
    .ok(),
    r(
        53,
        5,
        X2,
        6,
        Meaning::Stat(S::CritReceivedChance, Op::Add),
        F::Amount,
        F::Skill,
    )
    .cond(C::Skill)
    .stack(St::UniquePerSource),
    r(
        54,
        1,
        X1,
        1,
        Meaning::Proc(A::BossScript(BossScript::DragonLanes)),
        F::Param,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        54,
        1,
        X2,
        1,
        Meaning::Proc(A::BossScript(BossScript::DragonLanes)),
        F::Param,
        F::None,
    )
    .by_container(),
    r(
        54,
        2,
        X1,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::Dragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(
        54,
        2,
        X2,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::Dragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(
        54,
        3,
        X1,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::FireDragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(
        54,
        3,
        X2,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::FireDragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(
        54,
        4,
        X1,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::IceDragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(
        54,
        4,
        X2,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::IceDragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(
        54,
        5,
        X1,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::MoonDragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(
        54,
        5,
        X2,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::MoonDragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(55, 1, X1, 0, Meaning::Special(Sp::EndsOnDamage), F::None, F::None),
    r(55, 1, X2, 0, Meaning::Special(Sp::EndsAfterDamage), F::Card, F::Amount),
    r(55, 2, X1, 0, Meaning::Inert(Inert::Empty), F::None, F::None),
    r(55, 2, X2, 0, Meaning::Inert(Inert::Empty), F::None, F::None),
    r(55, 3, X1, 0, Meaning::Inert(Inert::Marker), F::None, F::None),
    r(55, 3, X2, 0, Meaning::Inert(Inert::Marker), F::None, F::None),
    r(55, 4, X1, 0, Meaning::Special(Sp::LifeAndDeath), F::None, F::None).ok(),
    r(55, 4, X2, 0, Meaning::Special(Sp::LifeAndDeath), F::None, F::None),
    r(
        55,
        5,
        X1,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::LightDragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(
        55,
        5,
        X2,
        2,
        Meaning::Proc(A::ExtraHit(ExtraHit::LightDragon)),
        F::Chance,
        F::Amount,
    )
    .on(E::Attack),
    r(
        56,
        1,
        X1,
        2,
        Meaning::Proc(A::BossScript(BossScript::AreaPctDamage)),
        F::Cells,
        F::Amount,
    )
    .by_container()
    .ok(),
    r(
        56,
        1,
        X2,
        2,
        Meaning::Proc(A::BossScript(BossScript::AreaPctDamage)),
        F::Cells,
        F::Amount,
    )
    .by_container(),
    r(56, 2, X1, 1, Meaning::Special(Sp::RageHeal), F::Amount, F::None),
    r(56, 2, X2, 1, Meaning::Special(Sp::RageHeal), F::Amount, F::None),
    r(
        56,
        3,
        X1,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctCurrent, P::Holder)),
        F::Less,
        F::None,
    )
    .on(E::AttackSkill)
    .ok(),
    r(
        56,
        3,
        X2,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctCurrent, P::Holder)),
        F::Less,
        F::None,
    )
    .on(E::AttackSkill),
    r(
        56,
        4,
        X1,
        1,
        Meaning::Stat(S::ResistancePvpAll, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        56,
        4,
        X2,
        1,
        Meaning::Stat(S::ResistancePvpAll, Op::Add),
        F::Less,
        F::None,
    ),
    r(56, 5, X1, 0, Meaning::State(F2::HiddenPersistent), F::None, F::None),
    r(56, 5, X2, 0, Meaning::State(F2::HiddenPersistent), F::None, F::None),
    r(
        57,
        1,
        X1,
        2,
        Meaning::Proc(A::MonsterHook(MonsterHook::SummonsAttack)),
        F::Param,
        F::Param,
    )
    .by_container(),
    r(
        57,
        1,
        X2,
        2,
        Meaning::Proc(A::MonsterHook(MonsterHook::SummonsAttack)),
        F::Param,
        F::Param,
    )
    .by_container(),
    r(
        57,
        2,
        X1,
        2,
        Meaning::Proc(A::Cleanse(Cl::RandomBad, P::Holder)),
        F::Level,
        F::Chance,
    )
    .on(E::Defend)
    .ok(),
    r(
        57,
        2,
        X2,
        2,
        Meaning::Proc(A::Cleanse(Cl::RandomBad, P::Holder)),
        F::Level,
        F::Chance,
    )
    .on(E::Defend),
    r(
        57,
        3,
        X1,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Holder)),
        F::Param,
        F::None,
    )
    .on(E::Attack)
    .cond(C::ByMissingHp)
    .ok(),
    r(
        57,
        3,
        X2,
        1,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Holder)),
        F::Param,
        F::None,
    )
    .on(E::Attack)
    .cond(C::ByMissingHp),
    r(57, 4, X1, 0, Meaning::State(F2::HpMpNoLoss), F::None, F::None),
    r(57, 4, X2, 0, Meaning::State(F2::HpMpNoRecovery), F::None, F::None),
    r(57, 5, X1, 2, Meaning::Special(Sp::SpeedRamp), F::Amount, F::Limit),
    r(57, 5, X2, 2, Meaning::Special(Sp::SpeedRamp), F::Less, F::Limit),
    r(58, 1, X1, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Amount, F::None),
    r(58, 1, X2, 1, Meaning::Stat(S::HpMaxPct, Op::Add), F::Less, F::None),
    r(58, 2, X1, 1, Meaning::Inert(Inert::Empty), F::None, F::None),
    r(58, 2, X2, 1, Meaning::Inert(Inert::Empty), F::None, F::None),
    r(58, 3, X1, 1, Meaning::Stat(S::MpMaxPct, Op::Add), F::Amount, F::None),
    r(58, 3, X2, 1, Meaning::Stat(S::MpMaxPct, Op::Add), F::Less, F::None),
    r(
        58,
        4,
        X1,
        2,
        Meaning::Special(Sp::StoredDamageNextSkill),
        F::Limit,
        F::Limit,
    )
    .ok(),
    r(
        58,
        4,
        X2,
        2,
        Meaning::Special(Sp::StoredDamageNextSkill),
        F::Limit,
        F::Limit,
    )
    .ok(),
    r(
        58,
        5,
        X1,
        3,
        Meaning::Damage(B::TotalReceived, Op::Add),
        F::Amount,
        F::Monster,
    )
    .cond(C::HolderMonster)
    .stack(St::UniquePerSource)
    .also(Meaning::Special(Sp::Morph), F::None, F::Monster, C::HolderPlayer),
    r(
        58,
        5,
        X2,
        3,
        Meaning::Damage(B::TotalReceived, Op::Add),
        F::Amount,
        F::Monster,
    )
    .cond(C::HolderMonster)
    .stack(St::UniquePerSource)
    .also(Meaning::Special(Sp::Morph), F::None, F::Monster, C::HolderPlayer),
    r(
        59,
        1,
        X1,
        3,
        Meaning::Proc(A::Summon(Summon::Monster)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(
        59,
        1,
        X2,
        3,
        Meaning::Proc(A::Summon(Summon::Monster)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(
        59,
        2,
        X1,
        3,
        Meaning::Proc(A::Summon(Summon::Monster)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(
        59,
        2,
        X2,
        3,
        Meaning::Proc(A::Summon(Summon::Monster)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(
        59,
        3,
        X1,
        3,
        Meaning::Proc(A::Summon(Summon::Monster)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(
        59,
        3,
        X2,
        3,
        Meaning::Proc(A::Summon(Summon::Timed)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(59, 4, X1, 1, Meaning::Special(Sp::BearForm), F::Param, F::None).ok(),
    r(59, 4, X2, 1, Meaning::Special(Sp::BearForm), F::Param, F::None).ok(),
    r(
        59,
        5,
        X1,
        2,
        Meaning::Damage(B::TotalSkill, Op::Add),
        F::Amount,
        F::Param,
    )
    .cond(C::ByRage)
    .stack(St::UniquePerSource)
    .ok(),
    r(
        59,
        5,
        X2,
        2,
        Meaning::Damage(B::TotalSkill, Op::Add),
        F::Amount,
        F::Param,
    )
    .cond(C::ByRage)
    .stack(St::UniquePerSource),
    r(
        60,
        1,
        X1,
        1,
        Meaning::Proc(A::BossScript(BossScript::LocationDamage)),
        F::Amount,
        F::None,
    )
    .by_container(),
    r(
        60,
        1,
        X2,
        1,
        Meaning::Proc(A::BossScript(BossScript::LocationDamage)),
        F::Amount,
        F::None,
    )
    .by_container(),
    r(60, 2, X1, 1, Meaning::Proc(A::Resource(Bar::Rage)), F::Amount, F::None)
        .by_container()
        .ok(),
    r(60, 2, X2, 1, Meaning::Proc(A::Resource(Bar::Rage)), F::Less, F::None).by_container(),
    r(
        60,
        3,
        X1,
        1,
        Meaning::Proc(A::ResetCooldown(P::Opponent)),
        F::Chance,
        F::None,
    )
    .on(E::SkillHitTaken),
    r(
        60,
        3,
        X2,
        1,
        Meaning::Proc(A::ResetCooldown(P::Opponent)),
        F::Chance,
        F::None,
    )
    .on(E::SkillHitTaken),
    // The bar's points × the value, added to the flat attack before defence with the "all attacks" bonuses
    // (reference server: the rage bonus joins the final attack, not a damage percent).
    r(
        60,
        4,
        X1,
        1,
        Meaning::Stat(S::AttackFlatAll, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::ByRage)
    .ok(),
    r(60, 4, X2, 1, Meaning::Stat(S::AttackFlatAll, Op::Add), F::Less, F::None).cond(C::ByRage),
    r(60, 5, X1, 1, Meaning::Proc(A::Resource(Bar::Rage)), F::Amount, F::None).by_container(),
    r(60, 5, X2, 1, Meaning::Proc(A::Resource(Bar::Rage)), F::Less, F::None).by_container(),
];
