//! A worn item: its definition's own numbers and effects, its rarity bonus and its upgrade; its lines through
//! [`super::shell`], [`super::rune`], [`super::cellon`] and [`super::fairy`].
//!
//! Source: the reference server's player statistics (`docs/spec/stats/sheet.md` §3.2): each weapon's damage, hit rate
//! and critical values count for its own attack; the armour's and every other worn item's defences and dodge, and
//! every worn item's resistances, count for the character.

use effects::StatId;
use ids::{EquipSlot, ItemKind};

use crate::stats::input::{StatsContent, WornItem, WornLines};
use crate::stats::sheet::{ItemPart, ProfileField as P, Source, StatSheet, Target, TextRef};

/// Adds the item worn in `slot`. An item whose definition the content no longer has is inert (D67), a specialist
/// card adds nothing here: transformed, [`super::specialist`] adds it (D110); untransformed, nothing (D76).
pub(super) fn add(
    sheet: &mut StatSheet,
    slot: EquipSlot,
    worn: WornItem,
    lines: &dyn WornLines,
    content: &dyn StatsContent,
) {
    let Some(def) = content.item(worn.vnum) else {
        return;
    };
    if slot == EquipSlot::Specialist || def.kind == ItemKind::Specialist {
        return;
    }
    let source = |part| Source::Item {
        slot,
        instance: worn.instance,
        vnum: worn.vnum,
        part,
    };
    let (definition, rarity, upgrade) = (
        source(ItemPart::Definition),
        source(ItemPart::Rarity),
        source(ItemPart::Upgrade),
    );
    let bonus = worn.bonus;
    match slot {
        EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon => {
            let main = slot == EquipSlot::MainWeapon;
            let [min, max, hit, crit_chance, crit_damage, upgrade_field] = if main {
                [
                    P::MainMin,
                    P::MainMax,
                    P::MainHit,
                    P::MainCritChance,
                    P::MainCritDamage,
                    P::MainUpgrade,
                ]
            } else {
                [
                    P::SecondaryMin,
                    P::SecondaryMax,
                    P::SecondaryHit,
                    P::SecondaryCritChance,
                    P::SecondaryCritDamage,
                    P::SecondaryUpgrade,
                ]
            };
            let [least, most] = def.damage.map_or([0, 0], |damage| damage.map(i32::from));
            for (field, value) in [
                (min, least),
                (max, most),
                (hit, i32::from(def.hit_rate)),
                (crit_chance, i32::from(def.crit.chance)),
                (crit_damage, i32::from(def.crit.damage)),
            ] {
                sheet.number(definition, Target::Profile(field), value);
            }
            for (field, value) in [(min, bonus.min_damage), (max, bonus.max_damage), (hit, bonus.hit_rate)] {
                sheet.number(rarity, Target::Profile(field), value);
            }
            sheet.number(upgrade, Target::Profile(upgrade_field), i32::from(worn.upgrade));
            if let Some(weapon) = sheet.weapons.get_mut(usize::from(!main)) {
                *weapon = Some((worn.instance, worn.vnum));
            }
        }
        _ => {
            let defence = def.defence;
            let own = [
                i32::from(defence.melee),
                i32::from(defence.ranged),
                i32::from(defence.magic),
                i32::from(defence.dodge),
            ];
            let added = [
                bonus.melee_defence,
                bonus.ranged_defence,
                bonus.magic_defence,
                bonus.dodge,
            ];
            for (part, [melee, ranged, magic, dodge]) in [(definition, own), (rarity, added)] {
                for (stat, value) in [
                    (StatId::DefenceFlatMelee, melee),
                    (StatId::DefenceFlatRanged, ranged),
                    (StatId::DefenceFlatMagic, magic),
                    (StatId::DodgeFlatMelee, dodge),
                    (StatId::DodgeFlatRanged, dodge),
                ] {
                    sheet.number(part, Target::Stat(stat), value);
                }
            }
            if slot == EquipSlot::Armor {
                sheet.number(upgrade, Target::Profile(P::ArmorUpgrade), i32::from(worn.upgrade));
                let numbers = [0, 1, 2, 3].map(|at| {
                    own.get(at)
                        .copied()
                        .unwrap_or(0)
                        .saturating_add(added.get(at).copied().unwrap_or(0))
                });
                sheet.armour = Some((worn.instance, worn.vnum, numbers));
            }
        }
    }
    let resistances = def.resistances;
    for (stat, value) in [
        (StatId::ResistanceFire, resistances.fire),
        (StatId::ResistanceWater, resistances.water),
        (StatId::ResistanceLight, resistances.light),
        (StatId::ResistanceShadow, resistances.dark),
    ] {
        sheet.number(definition, Target::Stat(stat), i32::from(value));
    }
    if worn.resistances != [0; 4] {
        let fused = source(ItemPart::Sum);
        let stats = [
            StatId::ResistanceFire,
            StatId::ResistanceWater,
            StatId::ResistanceLight,
            StatId::ResistanceShadow,
        ];
        for (stat, value) in stats.into_iter().zip(worn.resistances) {
            sheet.number(fused, Target::Stat(stat), i32::from(value));
        }
    }
    let level = sheet.holder.level;
    for (index, effect_slot) in (0u8..).zip(def.effects.iter()) {
        let text = TextRef::BCard {
            raw: effect_slot.raw,
            level,
        };
        for effect in effect_slot.decoded.effects() {
            sheet.effect(source(ItemPart::Effect { index }), effect, text);
        }
    }
    if lines.has_lines() {
        super::shell::add(sheet, &source, lines, content);
        super::rune::add(sheet, &source, lines, content);
        super::cellon::add(sheet, &source, lines, content);
    }
    if slot == EquipSlot::Fairy {
        super::fairy::add(sheet, def, worn, &source);
    }
}
