//! Decode rows of types 61–70: one row per server id (`x1` then `x2` for each sub-type, in table order).
//!
//! Source: the owner's BCard catalogue (§1 meanings, §2 stats and stacking, §3 buckets, §4 context), the client's
//! value formats and the reference server's audit for the verification marks (`docs/spec/combat/effects.md`).

use super::prelude::*;

pub(super) static ROWS: [Row; 100] = [
    r(61, 1, X1, 1, Meaning::Inert(Inert::Unknown), F::Unknown, F::Unknown).unknown(),
    r(61, 1, X2, 1, Meaning::Inert(Inert::Unknown), F::Unknown, F::Unknown).unknown(),
    r(
        61,
        2,
        X1,
        2,
        Meaning::Damage(B::DotTakenPerDebuff, Op::Add),
        F::Amount,
        F::Limit,
    )
    .cond(C::PerDebuffOnHolder)
    .stack(St::UniquePerSource)
    .ok(),
    r(
        61,
        2,
        X2,
        2,
        Meaning::Damage(B::DotTakenPerDebuff, Op::Add),
        F::Less,
        F::Limit,
    )
    .cond(C::PerDebuffOnHolder)
    .stack(St::UniquePerSource),
    r(
        61,
        3,
        X1,
        3,
        Meaning::Proc(A::Special(Sp::Morph)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(
        61,
        3,
        X2,
        3,
        Meaning::Proc(A::Special(Sp::Morph)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(61, 4, X1, 4, Meaning::Special(Sp::EndsAfterHits), F::Count, F::Card),
    r(61, 4, X2, 4, Meaning::Special(Sp::EndsAfterDamage), F::Amount, F::Card).ok(),
    r(
        61,
        5,
        X1,
        2,
        Meaning::Damage(B::BaseFlatPerBuff, Op::Add),
        F::Amount,
        F::Limit,
    )
    .cond(C::PerBuffOnTarget)
    .stack(St::UniquePerSource),
    r(
        61,
        5,
        X2,
        2,
        Meaning::Damage(B::BaseFlatPerBuff, Op::Add),
        F::Amount,
        F::Limit,
    )
    .cond(C::PerDebuffOnTarget)
    .stack(St::UniquePerSource),
    r(62, 1, X1, 0, Meaning::State(F2::HpNoLoss), F::None, F::None),
    r(62, 1, X2, 0, Meaning::State(F2::HpNoRecovery), F::None, F::None),
    r(
        62,
        2,
        X1,
        2,
        Meaning::Damage(B::PhysicalRange, Op::Add),
        F::Amount,
        F::Param,
    )
    .cond(C::ByDistance),
    r(
        62,
        2,
        X2,
        2,
        Meaning::Damage(B::PhysicalRange, Op::Add),
        F::Amount,
        F::Param,
    )
    .cond(C::ByDistance),
    r(
        62,
        3,
        X1,
        2,
        Meaning::Stat(S::DebuffResistPerOwnBuff, Op::Add),
        F::Amount,
        F::Level,
    )
    .cond(C::PerBuffOnHolder)
    .stack(St::UniquePerSource),
    r(
        62,
        3,
        X2,
        2,
        Meaning::Stat(S::DebuffResistPerOwnBuff, Op::Add),
        F::Less,
        F::Level,
    )
    .cond(C::PerBuffOnHolder)
    .stack(St::UniquePerSource),
    r(
        62,
        4,
        X1,
        2,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PerBuff, P::Holder)),
        F::Amount,
        F::Limit,
    )
    .by_container(),
    r(
        62,
        4,
        X2,
        2,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PerBuff, P::Holder)),
        F::Less,
        F::Limit,
    )
    .by_container(),
    r(62, 5, X1, 1, Meaning::Special(Sp::TargetEffectLevel), F::Level, F::None),
    r(62, 5, X2, 1, Meaning::Special(Sp::TargetDebuffLevel), F::Level, F::None),
    r(
        63,
        1,
        X1,
        1,
        Meaning::Proc(A::MonsterHook(MonsterHook::TauntArea)),
        F::Cells,
        F::None,
    )
    .by_container(),
    r(
        63,
        1,
        X2,
        1,
        Meaning::Proc(A::MonsterHook(MonsterHook::TauntArea)),
        F::Cells,
        F::None,
    )
    .by_container(),
    r(63, 2, X1, 2, Meaning::Inert(Inert::Unknown), F::Unknown, F::Unknown).unknown(),
    r(63, 2, X2, 2, Meaning::Inert(Inert::Unknown), F::Unknown, F::Unknown).unknown(),
    r(
        63,
        3,
        X1,
        1,
        Meaning::Stat(S::GainCookingXp, Op::Add),
        F::Amount,
        F::None,
    ),
    r(63, 3, X2, 1, Meaning::Stat(S::GainCookingXp, Op::Add), F::Less, F::None),
    r(
        63,
        4,
        X1,
        1,
        Meaning::Stat(S::CookingGreatSuccess, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        63,
        4,
        X2,
        1,
        Meaning::Stat(S::CookingGreatSuccess, Op::Add),
        F::Less,
        F::None,
    ),
    r(
        63,
        5,
        X1,
        1,
        Meaning::Stat(S::CookingExtraIngredients, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        63,
        5,
        X2,
        1,
        Meaning::Stat(S::CookingExtraMeal, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        64,
        1,
        X1,
        1,
        Meaning::Proc(A::Reflect(Reflect::MaxNoDamage)),
        F::Limit,
        F::None,
    )
    .on(E::Defend)
    .ok(),
    r(
        64,
        1,
        X2,
        1,
        Meaning::Proc(A::Reflect(Reflect::MaxNoDamage)),
        F::Limit,
        F::None,
    )
    .on(E::Defend)
    .ok(),
    r(
        64,
        2,
        X1,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalProcAttack)),
        F::Amount,
        F::Chance,
    )
    .on(E::Defend),
    r(
        64,
        2,
        X2,
        2,
        Meaning::Proc(A::ModifyHit(B::TotalProcAttack)),
        F::Less,
        F::Chance,
    )
    .on(E::Defend),
    r(64, 3, X1, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card)
        .on(E::Kill)
        .cond(C::Skill),
    r(64, 3, X2, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card)
        .on(E::Kill)
        .cond(C::Skill),
    r(
        64,
        4,
        X1,
        4,
        Meaning::Proc(A::ApplyCard(P::Opponent)),
        F::Chance,
        F::Card,
    )
    .by_container()
    .cond(C::TargetKnockedDown),
    r(
        64,
        4,
        X2,
        4,
        Meaning::Proc(A::ApplyCard(P::Opponent)),
        F::Chance,
        F::Card,
    )
    .by_container()
    .cond(C::TargetNormal),
    r(
        64,
        5,
        X1,
        1,
        Meaning::Stat(S::DebuffReflectChance, Op::Add),
        F::Param,
        F::None,
    ),
    r(
        64,
        5,
        X2,
        1,
        Meaning::Stat(S::DebuffReflectChance, Op::Add),
        F::Param,
        F::None,
    ),
    r(65, 1, X1, 4, Meaning::Stat(S::AoeRadius, Op::Add), F::Amount, F::Card).stack(St::UniquePerSource),
    r(
        65,
        1,
        X2,
        4,
        Meaning::Stat(S::AoeRadius, Op::Add),
        F::Unknown,
        F::Unknown,
    ),
    r(65, 2, X1, 1, Meaning::Special(Sp::ArenaFlinch), F::Count, F::None),
    r(65, 2, X2, 1, Meaning::Special(Sp::ArenaFlinch), F::Count, F::None),
    r(
        65,
        3,
        X1,
        0,
        Meaning::Proc(A::Special(Sp::TeleportFishingSpot)),
        F::None,
        F::None,
    )
    .by_container()
    .ok(),
    r(
        65,
        3,
        X2,
        0,
        Meaning::Proc(A::Special(Sp::TeleportFishingSpot)),
        F::None,
        F::None,
    )
    .by_container(),
    r(
        65,
        4,
        X1,
        2,
        Meaning::Special(Sp::StoreSkillDamage),
        F::Amount,
        F::Limit,
    )
    .ok(),
    r(
        65,
        4,
        X2,
        2,
        Meaning::Special(Sp::StoreSkillDamage),
        F::Amount,
        F::Limit,
    )
    .ok(),
    r(
        65,
        5,
        X1,
        1,
        Meaning::Damage(B::TotalSkill, Op::Add),
        F::Amount,
        F::None,
    )
    .cond(C::SkillFuryOrFrenzy),
    r(65, 5, X2, 1, Meaning::Damage(B::TotalSkill, Op::Add), F::Less, F::None).cond(C::SkillFuryOrFrenzy),
    r(
        66,
        1,
        X1,
        2,
        Meaning::Special(Sp::VolcanoFireSkills),
        F::Amount,
        F::Param,
    ),
    r(
        66,
        1,
        X2,
        2,
        Meaning::Special(Sp::VolcanoFireSkills),
        F::Amount,
        F::Param,
    ),
    r(
        66,
        2,
        X1,
        1,
        Meaning::Stat(S::EnemyAttackBuffsReduced, Op::Add),
        F::Param,
        F::None,
    ),
    r(
        66,
        2,
        X2,
        1,
        Meaning::Stat(S::EnemyAttackBuffsReduced, Op::Add),
        F::Param,
        F::None,
    ),
    r(
        66,
        3,
        X1,
        1,
        Meaning::Proc(A::Special(Sp::EvadeBuff)),
        F::Param,
        F::None,
    )
    .on(E::Dodge),
    r(
        66,
        3,
        X2,
        1,
        Meaning::Proc(A::Special(Sp::EvadeBuff)),
        F::Param,
        F::None,
    )
    .on(E::Dodge),
    r(
        66,
        4,
        X1,
        1,
        Meaning::Stat(S::CritReceivedDamageFlatDefence, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        66,
        4,
        X2,
        1,
        Meaning::Stat(S::CritReceivedDamageFlatDefence, Op::Add),
        F::Amount,
        F::None,
    ),
    r(
        66,
        5,
        X1,
        2,
        Meaning::Damage(B::SetterCritCapReceived, Op::Cap),
        F::Amount,
        F::Stacks,
    )
    .stack(St::UniquePerSource),
    r(
        66,
        5,
        X2,
        2,
        Meaning::Damage(B::SetterCritCapReceived, Op::Cap),
        F::Amount,
        F::Stacks,
    )
    .stack(St::UniquePerSource),
    r(67, 1, X1, 2, Meaning::Special(Sp::SacrificeShare), F::Amount, F::Amount),
    r(67, 1, X2, 2, Meaning::Special(Sp::SacrificeShare), F::Amount, F::Amount),
    r(
        67,
        2,
        X1,
        2,
        Meaning::Special(Sp::SacrificeShareMore),
        F::Amount,
        F::None,
    ),
    r(67, 2, X2, 2, Meaning::Special(Sp::SacrificeShareMore), F::Less, F::None),
    r(67, 3, X1, 1, Meaning::Stat(S::HpRegenPct, Op::Add), F::Amount, F::None).ok(),
    r(67, 3, X2, 1, Meaning::Stat(S::HpRegenPct, Op::Add), F::Less, F::None).ok(),
    r(
        67,
        4,
        X1,
        2,
        Meaning::Damage(B::PhysicalComboTaken, Op::Add),
        F::Amount,
        F::Param,
    )
    .cond(C::AttackCombo)
    .ok(),
    r(
        67,
        4,
        X2,
        2,
        Meaning::Damage(B::PhysicalComboTaken, Op::Add),
        F::Amount,
        F::Param,
    )
    .cond(C::AttackCombo),
    r(67, 5, X1, 1, Meaning::Proc(A::Reflect(Reflect::Max)), F::Limit, F::None)
        .on(E::Defend)
        .ok(),
    r(67, 5, X2, 1, Meaning::Proc(A::Reflect(Reflect::Max)), F::Limit, F::None).on(E::Defend),
    r(
        68,
        1,
        X1,
        6,
        Meaning::Proc(A::Special(Sp::FollowUpSkill)),
        F::Chance,
        F::Skill,
    )
    .by_container()
    .ok(),
    r(
        68,
        1,
        X2,
        6,
        Meaning::Proc(A::Special(Sp::FollowUpSkill)),
        F::Chance,
        F::Skill,
    )
    .by_container(),
    r(68, 2, X1, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card).by_container(),
    r(68, 2, X2, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card).by_container(),
    r(68, 3, X1, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card).by_container(),
    r(68, 3, X2, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card).by_container(),
    r(68, 4, X1, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card).by_container(),
    r(68, 4, X2, 4, Meaning::Proc(A::ApplyCard(P::Holder)), F::Chance, F::Card).by_container(),
    r(
        68,
        5,
        X1,
        4,
        Meaning::Proc(A::Special(Sp::SacrificeLink)),
        F::Chance,
        F::Card,
    )
    .by_container()
    .ok(),
    r(
        68,
        5,
        X2,
        4,
        Meaning::Proc(A::Special(Sp::SacrificeLink)),
        F::Chance,
        F::Card,
    )
    .by_container(),
    r(
        69,
        1,
        X1,
        3,
        Meaning::Proc(A::Summon(Summon::AtLocation)),
        F::Chance,
        F::Monster,
    )
    .by_container()
    .ok(),
    r(
        69,
        1,
        X2,
        3,
        Meaning::Proc(A::Summon(Summon::AtLocation)),
        F::Chance,
        F::Monster,
    )
    .by_container(),
    r(69, 2, X1, 1, Meaning::State(F2::HiddenVanish), F::Param, F::None),
    r(69, 2, X2, 1, Meaning::State(F2::HiddenVanish), F::Param, F::None),
    r(69, 3, X1, 1, Meaning::State(F2::HiddenAmbush), F::Param, F::None).ok(),
    r(69, 3, X2, 1, Meaning::State(F2::HiddenAmbush), F::Param, F::None),
    r(69, 4, X1, 1, Meaning::Special(Sp::FalconFollow), F::Param, F::None).ok(),
    r(69, 4, X2, 1, Meaning::Special(Sp::FalconFollow), F::Param, F::None),
    r(69, 5, X1, 1, Meaning::Special(Sp::FalconLowestHp), F::Param, F::None).ok(),
    r(69, 5, X2, 1, Meaning::Special(Sp::FalconLowestHp), F::Param, F::None),
    r(
        70,
        1,
        X1,
        2,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Holder)),
        F::Chance,
        F::Amount,
    )
    .on(E::Defend)
    .ok(),
    r(
        70,
        1,
        X2,
        2,
        Meaning::Proc(A::Restore(Pool::Hp, Basis::PctOfDamage, P::Holder)),
        F::Chance,
        F::Less,
    )
    .on(E::Defend),
    r(70, 2, X1, 1, Meaning::Inert(Inert::Empty), F::None, F::None),
    r(70, 2, X2, 1, Meaning::Inert(Inert::Empty), F::None, F::None),
    r(70, 3, X1, 4, Meaning::Inert(Inert::Empty), F::None, F::None),
    r(70, 3, X2, 4, Meaning::Inert(Inert::Empty), F::None, F::None),
    r(
        70,
        4,
        X1,
        6,
        Meaning::Damage(B::TotalSkill, Op::Add),
        F::Amount,
        F::Skill,
    )
    .cond(C::Skill)
    .stack(St::UniquePerSource),
    r(70, 4, X2, 6, Meaning::Damage(B::TotalSkill, Op::Add), F::Less, F::Skill)
        .cond(C::Skill)
        .stack(St::UniquePerSource),
    r(70, 5, X1, 6, Meaning::Stat(S::CritChance, Op::Add), F::Amount, F::Skill)
        .cond(C::Skill)
        .stack(St::UniquePerSource)
        .ok(),
    r(70, 5, X2, 6, Meaning::Stat(S::CritChance, Op::Add), F::Less, F::Skill)
        .cond(C::Skill)
        .stack(St::UniquePerSource),
];
