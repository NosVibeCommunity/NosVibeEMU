//! The worn specialist card of a transformed player (task 6.3, D110; `docs/spec/stats/sheet.md` §3.7,
//! `docs/spec/specialists/points.md`): its definition's resistances and speed, its effects, the free points its level
//! and upgrade give, what each kind's effective level gives (the effect tables and the fixed bonuses of
//! `specialists.toml`), and its perfection values (D139, `[perfection_effects]`). Untransformed, a worn card adds
//! nothing (D76).
//!
//! It runs after every other source: a kind's effective level reads the sheet's `sp_points.<kind>` and
//! `sp_points.all` totals (BCards and buffs added, the weapon shells' higher value per option).
//!
//! Source: reference server, the specialist statistics (the effective level of each kind: the points spent turned into
//! a level by its cost table, plus the weapon shell's and the BCards' specialist points, capped by the upgrade; the
//! bonuses at fixed levels) and the player's statistics while transformed (attack's damage, defence's defences, the
//! element's rate, the HP and MP percent, the card's resistances and speed).

use content::{LevelBonus, PointKind, Specialists};
use effects::{Bucket, StatId};

use crate::stats::input::{StatsContent, Transformed};
use crate::stats::sheet::{ProfileField as P, Source, SpecialistPart, SpecialistProfile, StatSheet, Target, TextRef};

/// The `sp_points` stat of each kind (`PointKind::ALL` order).
const KIND_STATS: [StatId; 4] = [
    StatId::SpPointsAttack,
    StatId::SpPointsDefence,
    StatId::SpPointsElement,
    StatId::SpPointsHpMp,
];

/// The effective level of each kind of a card at `upgrade` with `spent` points: each turned into a level by its cost
/// table, plus `added` (the sheet's `sp_points.<kind>` and `sp_points.all`), within 0 and the upgrade's cap.
#[must_use]
pub fn effective_levels(rules: &Specialists, upgrade: u8, spent: [u16; 4], added: [i32; 4]) -> [u16; 4] {
    let cap = i64::from(rules.level_cap(upgrade));
    let mut levels = [0u16; 4];
    for ((level, kind), (points, added)) in levels.iter_mut().zip(PointKind::ALL).zip(spent.into_iter().zip(added)) {
        let raw = i64::from(rules.level_of(kind, points)) + i64::from(added);
        *level = u16::try_from(raw.clamp(0, cap)).unwrap_or(0);
    }
    levels
}

/// The points a card of `level` at `upgrade` with `spent` points may still spend (0 when it spent more, as a game
/// master may set).
#[must_use]
pub fn free_points(rules: &Specialists, level: u8, upgrade: u8, spent: [u16; 4]) -> u32 {
    let spent: u32 = spent.iter().map(|&points| u32::from(points)).sum();
    rules.free_points(level, upgrade).saturating_sub(spent)
}

/// Adds the card `card` worn by a transformed holder.
pub(super) fn add(sheet: &mut StatSheet, card: Transformed, content: &dyn StatsContent) {
    // An inert card (its definition removed) adds nothing (D67).
    let Some(def) = content.item(card.vnum) else {
        return;
    };
    let rules = content.specialists();
    let source = |part| Source::Specialist {
        instance: card.instance,
        vnum: card.vnum,
        part,
    };
    let definition = source(SpecialistPart::Definition);
    let resistances = def.resistances;
    for (stat, value) in [
        (StatId::ResistanceFire, resistances.fire),
        (StatId::ResistanceWater, resistances.water),
        (StatId::ResistanceLight, resistances.light),
        (StatId::ResistanceShadow, resistances.dark),
    ] {
        sheet.number(definition, Target::Stat(stat), i32::from(value));
    }
    let specialist = def.specialist.unwrap_or_default();
    sheet.number(
        definition,
        Target::Stat(StatId::MoveSpeedFlat),
        i32::from(specialist.speed),
    );
    let level = sheet.holder.level;
    for (index, slot) in (0u8..).zip(def.effects.iter()) {
        let text = TextRef::BCard { raw: slot.raw, level };
        for effect in slot.decoded.effects() {
            sheet.effect(source(SpecialistPart::Effect { index }), effect, text);
        }
    }

    let table = rules.free_points_table();
    let by_level = u32::from(card.level.saturating_sub(table.from_level)) * u32::from(table.per_level);
    let by_upgrade = rules.free_points(card.level, card.upgrade).saturating_sub(by_level);
    let free = Target::Profile(P::SpecialistFreePoints);
    sheet.number(source(SpecialistPart::Level), free, clamp(i64::from(by_level)));
    sheet.number(source(SpecialistPart::Upgrade), free, clamp(i64::from(by_upgrade)));

    let all = counted(sheet, StatId::SpPointsAll);
    let added = KIND_STATS.map(|stat| counted(sheet, stat).saturating_add(all));
    let levels = effective_levels(rules, card.upgrade, card.points, added);
    sheet.specialist = Some(SpecialistProfile {
        instance: card.instance,
        vnum: card.vnum,
        element: specialist.element,
        spent: card.points,
        added,
        levels,
        cap: rules.level_cap(card.upgrade),
    });
    for (kind, level) in PointKind::ALL.into_iter().zip(levels) {
        let value = clamp(rules.effect_of(kind, level));
        let points = source(SpecialistPart::Points { kind });
        match kind {
            PointKind::Attack => sheet.number(points, Target::Stat(StatId::AttackFlatAll), value),
            PointKind::Defence => sheet.number(points, Target::Stat(StatId::DefenceFlatAll), value),
            PointKind::Element => sheet.number(points, Target::Stat(StatId::ElementFairy), value),
            PointKind::HpMp => {
                sheet.number(points, Target::Profile(P::HpSpecialistPct), value);
                sheet.number(points, Target::Profile(P::MpSpecialistPct), value);
            }
        }
        for bonus in rules
            .bonuses(kind)
            .iter()
            .take_while(|bonus| u16::from(bonus.level) <= level)
        {
            add_bonus(
                sheet,
                source(SpecialistPart::Bonus {
                    kind,
                    level: bonus.level,
                }),
                bonus,
            );
        }
    }
    add_perfection(sheet, rules, card.perfection, |value| {
        source(SpecialistPart::Perfection { value })
    });
}

/// The most a perfection value counts for (D139: none passes 50; a value stored above it, which no attempt makes,
/// counts as 50).
pub const PERFECTION_CAP: u8 = 50;

/// The card's perfection values, each times its `[perfection_effects]` multiplier: attack the damage, defence the
/// three defences, element the element rate, HP/MP the maximum HP and MP, each resistance its own. A value of 0 adds
/// nothing.
///
/// Source: reference server, the player's statistics while transformed (`SpDamage × 10` damage, `SpDefence × 10`
/// defence, `SpElement` element rate, `SpHP × 100` HP and MP, each `Sp<resistance>` its resistance).
fn add_perfection(sheet: &mut StatSheet, rules: &Specialists, values: [u8; 8], source: impl Fn(u8) -> Source) {
    let effects = rules.cards().perfection_effects.in_order();
    let stat = |stat| Target::Stat(stat);
    let targets: [&[Target]; 8] = [
        &[stat(StatId::AttackFlatAll)],
        &[stat(StatId::DefenceFlatAll)],
        &[stat(StatId::ElementFairy)],
        &[Target::Profile(P::HpSpecialist), Target::Profile(P::MpSpecialist)],
        &[stat(StatId::ResistanceFire)],
        &[stat(StatId::ResistanceWater)],
        &[stat(StatId::ResistanceLight)],
        &[stat(StatId::ResistanceShadow)],
    ];
    for (index, ((value, effect), targets)) in (0u8..).zip(values.into_iter().zip(effects).zip(targets)) {
        let total = i32::from(value.min(PERFECTION_CAP)) * i32::from(effect);
        if total == 0 {
            continue;
        }
        for &target in targets {
            sheet.number(source(index), target, total);
        }
    }
}

/// The `sp_points` stat's value as the card reads it: the weapon shells give the higher of the two weapons' values,
/// not their sum; every other source (BCards, buffs) adds. Each line stays a contribution of its own on the sheet.
///
/// Source: reference server, the specialist statistics (each shell option's highest value on the two weapons).
fn counted(sheet: &StatSheet, stat: StatId) -> i32 {
    let target = Target::Stat(stat);
    let main = sheet.weapon_share(target, 0);
    let secondary = sheet.weapon_share(target, 1);
    sheet
        .raw_total(stat)
        .saturating_sub(main)
        .saturating_sub(secondary)
        .saturating_add(main.max(secondary))
}

/// One fixed bonus of a kind's level, each value a contribution of its own. The critical dodge is left out: the
/// reference server computes it and never reads it (`docs/spec/specialists/points.md`, question 2).
fn add_bonus(sheet: &mut StatSheet, source: Source, bonus: &LevelBonus) {
    let stat = |stat| Target::Stat(stat);
    for (target, value) in [
        (stat(StatId::AttackFlatAll), i32::from(bonus.damage)),
        // Source: reference server, the hit rate of a melee or ranged attack only (not a mage's concentration).
        (stat(StatId::HitFlatMelee), i32::from(bonus.hit_rate)),
        (stat(StatId::HitFlatRanged), i32::from(bonus.hit_rate)),
        (stat(StatId::CritChance), i32::from(bonus.crit_chance)),
        (Target::Bucket(Bucket::PhysicalCritDamage), i32::from(bonus.crit_damage)),
        (stat(StatId::DodgeFlatAll), i32::from(bonus.dodge)),
        (stat(StatId::DefenceFlatAll), i32::from(bonus.defence)),
        (stat(StatId::DefenceFlatMagic), i32::from(bonus.magic_defence)),
        (stat(StatId::ResistanceAll), i32::from(bonus.resistances)),
        (stat(StatId::ElementFairy), i32::from(bonus.element_rate)),
        (Target::Profile(P::HpSpecialist), clamp(i64::from(bonus.hp))),
        (Target::Profile(P::MpSpecialist), clamp(i64::from(bonus.mp))),
    ] {
        sheet.number(source, target, value);
    }
}

fn clamp(value: i64) -> i32 {
    i32::try_from(value.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}
