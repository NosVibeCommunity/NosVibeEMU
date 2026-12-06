//! The items and tattoos of a fixture's character (`fixture.apply`, `docs/spec/toolkit/commands.md` §10), checked
//! against the content: shared by the server's `fixture.apply` and the scenario runner's simulator, which apply the
//! same fixtures by the same rules.

use crate::HostReads;
use content::Content;
use ids::{EquipSlot, ItemVnum, Pocket, Rarity, SkillVnum};
use persistence::{
    ItemLines, ItemPlace, ItemValues, NewItem, StoredOptionLine, StoredRuneLine, StoredRunes, StoredShell,
    StoredShellGrade, StoredShellLine, StoredTattoo,
};
use world::items::{MAX_EQUIPMENT_UPGRADE, POCKET_SLOTS, Tattoo};

/// A shell as a fixture lists it: its grade's name, its level and its lines (option, value).
pub type ShellSpec = (String, u16, Vec<(u8, i32)>);

/// An item a fixture lists, as its front end read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemSpec {
    /// The definition.
    pub vnum: u32,
    /// How many (1 when absent).
    pub amount: Option<u16>,
    /// Its rarity, −2 to 8 (0 when absent).
    pub rarity: Option<i8>,
    /// Its upgrade (0 when absent).
    pub upgrade: Option<u8>,
    /// The worn slot's name (`main_weapon`, `armor`, ...): worn there. Absent: in its definition's pocket.
    pub worn: Option<String>,
    /// The pocket slot (the first free one when absent); not with `worn`.
    pub slot: Option<u8>,
    /// A shell: its grade's name (`c`, `b`, `a`, `s`, `pvp`), its level and its lines (option, value).
    pub shell: Option<ShellSpec>,
    /// Carved runes: the level and the lines (rune, tier).
    pub runes: Option<(u8, Vec<(u16, u8)>)>,
    /// Cellon lines (option, value).
    pub cellons: Vec<(u8, i32)>,
    /// A fairy's element rate beyond its definition's.
    pub fairy: Option<u16>,
}

/// The items of a character: each item's place and values, checked against `content`. In the order listed; an item
/// without a slot takes the first one its pocket has free after the items before it.
///
/// # Errors
/// The reason, in `fixture.apply`'s words: an item that does not exist, an amount of 0 or above its stack (1 for what
/// is worn), a rarity outside −2..8, an upgrade above +13, a worn slot that is not the item's, a pocket slot beyond
/// the pocket or taken twice, a pocket without a free slot, an unknown shell grade.
pub fn fixture_items(content: &Content, specs: &[ItemSpec]) -> Result<Vec<NewItem>, &'static str> {
    let view = content.view::<HostReads>();
    // The pocket slots listed by number, each in its definition's pocket: an item without a slot never takes them.
    let asked: Vec<ItemPlace> = specs
        .iter()
        .filter(|spec| spec.worn.is_none())
        .filter_map(|spec| {
            let pocket = view.item_attributes(ItemVnum::new(spec.vnum))?.pocket;
            Some(ItemPlace::Pocket(pocket, spec.slot?))
        })
        .collect();
    let mut items: Vec<NewItem> = Vec::with_capacity(specs.len());
    for spec in specs {
        let vnum = ItemVnum::new(spec.vnum);
        let (Some(stats), Some(attributes)) = (view.item(vnum), view.item_attributes(vnum)) else {
            return Err("an item of a character does not exist in the content");
        };
        let amount = spec.amount.unwrap_or(1);
        let most = if stats.kind.is_wearable() {
            1
        } else {
            attributes.stack.max(1)
        };
        if amount == 0 || amount > most {
            return Err("an item's amount is 0 or above its stack (1 for what is worn)");
        }
        let rarity = Rarity::new(spec.rarity.unwrap_or(0)).ok_or("an item's rarity is outside -2..8")?;
        let upgrade = spec.upgrade.unwrap_or(0);
        if upgrade > MAX_EQUIPMENT_UPGRADE {
            return Err("an item's upgrade is above +13");
        }
        let place = match (&spec.worn, spec.slot) {
            (Some(_), Some(_)) => return Err("an item is either worn or in a pocket slot"),
            (Some(name), None) => {
                let slot = EquipSlot::from_name(name).ok_or("an item's worn slot has no such name")?;
                if stats.slot != Some(slot) {
                    return Err("an item cannot be worn in that slot");
                }
                ItemPlace::Worn(slot)
            }
            (None, Some(slot)) if slot >= POCKET_SLOTS => return Err("an item's pocket slot is beyond the pocket"),
            (None, Some(slot)) => ItemPlace::Pocket(attributes.pocket, slot),
            (None, None) => ItemPlace::Pocket(attributes.pocket, first_free(&items, &asked, attributes.pocket)?),
        };
        if items.iter().any(|item| item.place == place) {
            return Err("two items of a character take one place");
        }
        items.push(NewItem {
            place,
            values: ItemValues {
                rarity,
                upgrade,
                lines: lines(spec)?,
                ..ItemValues::new(vnum, amount)
            },
        });
    }
    Ok(items)
}

/// The items a new character of `class` starts with: the content's `start.items` (D77), in the file's order, worn
/// ones in their slots and the others in the first free slot of their pockets, with their stated amounts.
///
/// # Errors
/// As [`fixture_items`]: a starting item the content does not define, or that does not fit (the content's checks
/// refuse both, so this does not happen with a checked version).
pub fn starting_items(content: &Content, class: ids::Class) -> Result<Vec<NewItem>, &'static str> {
    let view = content.view::<HostReads>();
    let specs: Vec<ItemSpec> = view
        .world()
        .start_items(class)
        .map(|start| ItemSpec {
            vnum: start.item.get(),
            amount: Some(start.amount),
            worn: start
                .worn
                .then(|| view.item(start.item).and_then(|stats| stats.slot))
                .flatten()
                .map(|slot| slot.name().to_owned()),
            ..ItemSpec::default()
        })
        .collect();
    fixture_items(content, &specs)
}

/// The skills a new character of `class` starts with: the content's `start.skills` (D89), in the file's order.
#[must_use]
pub fn starting_skills(content: &Content, class: ids::Class) -> Vec<u16> {
    content
        .view::<HostReads>()
        .world()
        .start_skills(class)
        .map(ids::SkillVnum::get)
        .collect()
}

/// The first slot of `pocket` that no item placed so far takes and no item listed asks for by number (in that pocket:
/// a slot asked for in another pocket is free here, council P4B Y13).
fn first_free(items: &[NewItem], asked: &[ItemPlace], pocket: Pocket) -> Result<u8, &'static str> {
    (0..POCKET_SLOTS)
        .find(|&slot| {
            let place = ItemPlace::Pocket(pocket, slot);
            !items.iter().any(|item| item.place == place) && !asked.contains(&place)
        })
        .ok_or("a character's pocket has no free slot for an item")
}

fn lines(spec: &ItemSpec) -> Result<ItemLines, &'static str> {
    let shell = match &spec.shell {
        None => None,
        Some((grade, level, lines)) => {
            // The fixture's one grade is every line's.
            let grade = match grade.as_str() {
                "c" => StoredShellGrade::C,
                "b" => StoredShellGrade::B,
                "a" => StoredShellGrade::A,
                "s" => StoredShellGrade::S,
                "pvp" => StoredShellGrade::Pvp,
                _ => return Err("a shell's grade is not c, b, a, s or pvp"),
            };
            Some(StoredShell {
                level: *level,
                lines: lines
                    .iter()
                    .map(|&(option, value)| StoredShellLine {
                        grade,
                        option,
                        value,
                        weight: 0,
                    })
                    .collect(),
                last: None,
                solvent_used: false,
            })
        }
    };
    Ok(ItemLines {
        shell,
        runes: spec.runes.as_ref().map(|(level, lines)| StoredRunes {
            level: *level,
            lines: lines
                .iter()
                .map(|&(rune, tier)| StoredRuneLine { rune, tier })
                .collect(),
            ruined: false,
            solvent_used: false,
        }),
        cellons: spec
            .cellons
            .iter()
            .map(|&(option, value)| StoredOptionLine { option, value })
            .collect(),
        fairy_rate: spec.fairy,
        ..ItemLines::default()
    })
}

/// A character's tattoos, (skill, level) each, checked against `content`: at most two, each a tattoo skill of the
/// content's designs at level 0 to 9, no design twice.
///
/// # Errors
/// The reason, in `fixture.apply`'s words.
pub fn fixture_tattoos(content: &Content, tattoos: &[(u16, u8)]) -> Result<[Option<StoredTattoo>; 2], &'static str> {
    let view = content.view::<HostReads>();
    if tattoos.len() > 2 {
        return Err("a character has at most two tattoos");
    }
    let mut stored = [None; 2];
    let mut designs = Vec::with_capacity(2);
    for (slot, &(skill, level)) in stored.iter_mut().zip(tattoos) {
        let design = view
            .tattoo_of_skill(SkillVnum::new(skill))
            .ok_or("a tattoo's skill is not a tattoo of the content")?;
        if level > Tattoo::MAX_LEVEL {
            return Err("a tattoo's level is above 9");
        }
        if designs.contains(&design.item) {
            return Err("a character has two tattoos of one design");
        }
        designs.push(design.item);
        *slot = Some(StoredTattoo { skill, level });
    }
    Ok(stored)
}

/// A character's stored items and tattoos as the world takes them (`shard::CharacterRecord::items`): what the
/// simulator stores for a fixture's character.
#[must_use]
pub fn stored_items(
    rows: &[persistence::StoredItem],
    tattoos: &[Option<StoredTattoo>; 2],
) -> world::items::ItemsSnapshot {
    world::items::ItemsSnapshot {
        items: rows.iter().map(crate::convert::item_of_row).collect(),
        tattoos: tattoos.map(|tattoo| {
            tattoo.map(|t| Tattoo {
                skill: SkillVnum::new(t.skill),
                level: t.level,
            })
        }),
        events: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn synthetic() -> Content {
        content::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content")).unwrap()
    }

    /// Y13: a slot asked for by number is taken in its own pocket only: a sword asking for equipment slot 0 leaves etc
    /// slot 0 free for a potion without a slot.
    #[test]
    fn a_slot_asked_for_is_reserved_in_its_pocket_only() {
        let specs = [
            ItemSpec {
                vnum: 1002,
                ..ItemSpec::default()
            },
            ItemSpec {
                vnum: 1,
                slot: Some(0),
                ..ItemSpec::default()
            },
            ItemSpec {
                vnum: 1,
                ..ItemSpec::default()
            },
        ];
        let places: Vec<ItemPlace> = fixture_items(&synthetic(), &specs)
            .unwrap()
            .iter()
            .map(|item| item.place)
            .collect();
        assert_eq!(
            places,
            [
                ItemPlace::Pocket(Pocket::Etc, 0),
                ItemPlace::Pocket(Pocket::Equipment, 0),
                ItemPlace::Pocket(Pocket::Equipment, 1),
            ]
        );
    }
}
