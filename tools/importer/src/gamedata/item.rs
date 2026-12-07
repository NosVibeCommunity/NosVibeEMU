//! `Item.dat` rows to `[[item]]` documents (`docs/spec/content/import.md` §4). Source of every position's meaning:
//! the reference server's item reader (its item adapter: INDEX, TYPE, FLAG, DATA by item type, BUFF), unless said.

use super::block::Block;
use super::slots::{self, Slot, Stored};
use crate::dat::{DataError, Notes, Take};
use content::AttackKind;
use content::{
    CellonSlots, Crit, Defence, EffectDoc, Element, ElementDoc, Elements, FamilyUpgradeItem, FamilyUpgradeKind, Heal,
    ItemDoc, ItemFlag, Miniland, Name, Resistances, Sex, ShellItem, ShellKind, Specialist, Usage, XpTable,
};
use ids::{Class, EquipSlot, ItemKind, Pocket};

/// The file.
pub const FILE: &str = "Item.dat";

/// The flags of `FLAG`'s positions (3–24) the content names; the others are kept when set (`unknown.flag`).
const FLAGS: [(usize, ItemFlag); 13] = [
    (3, ItemFlag::CannotSell),
    (4, ItemFlag::CannotDrop),
    (5, ItemFlag::CannotTrade),
    (6, ItemFlag::MinilandActionable),
    (7, ItemFlag::Warehouse),
    (8, ItemFlag::WarnOnUse),
    (9, ItemFlag::TimeSpaceRewardBox),
    (10, ItemFlag::ShowDescriptionOnHover),
    (12, ItemFlag::FollowMouseOnUse),
    (13, ItemFlag::BoundWhenEquipped),
    (14, ItemFlag::Colorable),
    (18, ItemFlag::PlaySoundOnPickup),
    (22, ItemFlag::Limited),
];

/// The class bits of `TYPE`'s second value.
const CLASSES: [(i64, Class); 5] = [
    (1, Class::Adventurer),
    (2, Class::Swordsman),
    (4, Class::Archer),
    (8, Class::Mage),
    (16, Class::MartialArtist),
];

/// An item's document from its block.
///
/// # Errors
///
/// A row that is missing or not numbers.
pub fn item(mut block: Block<'_>, notes: &mut Notes) -> Result<ItemDoc, DataError> {
    let start = block.line();
    let mut vnum = block.take("VNUM")?;
    let id = vnum.get(0);
    let id = u32::try_from(id).map_err(|_| block.error(start, format!("item number {id}")))?;
    let price: u64 = vnum.int(1);
    let Some((name, _)) = block.key("NAME") else {
        return Err(block.error(start, format!("item {id} has no name key")));
    };
    let mut index = block.take("INDEX")?;
    let tab = index.get(0);
    let (pocket, tab_is_pocket) = pocket(tab);
    let kind_code = index.get(1);
    let kind =
        kind(pocket, kind_code).ok_or_else(|| block.error(start, format!("item {id}: kind {tab}/{kind_code}")))?;
    if !tab_is_pocket {
        index.keep();
    }
    let mut doc = ItemDoc::new(id, name, pocket, kind);
    doc.price = price;
    doc.sub_kind = index.int(2);
    let slot = index.get(3);
    if kind.is_wearable() {
        match u8::try_from(slot).ok().and_then(EquipSlot::from_code) {
            Some(slot) if kind.slots().contains(&slot) => doc.slot = Some(Name(slot)),
            _ => return Err(block.error(start, format!("item {id}: slot {slot} for a {}", kind.name()))),
        }
    } else if slot != 0 {
        index.keep();
    }
    doc.icon = index.int(4);
    doc.morph = index.int(5);
    let mut kind_row = block.take("TYPE")?;
    if kind == ItemKind::Weapon {
        doc.attack = match kind_row.get(0) {
            0 => Some(AttackKind::Melee),
            1 => Some(AttackKind::Ranged),
            2 => Some(AttackKind::Magic),
            _ => {
                kind_row.keep();
                None
            }
        };
    }
    let mask = kind_row.get(1);
    doc.classes = CLASSES
        .iter()
        .filter(|(bit, _)| mask & bit != 0)
        .map(|&(_, class)| Name(class))
        .collect();
    if mask & !31 != 0 {
        kind_row.keep();
    }
    let mut flag = block.take("FLAG")?;
    for (at, item_flag) in FLAGS {
        match flag.get(at) {
            0 => {}
            1 => doc.flags.push(item_flag),
            _ => flag.keep(),
        }
    }
    doc.sex = match (flag.get(15), flag.get(16)) {
        (0, 0) => None,
        (1, 0) => Some(Sex::Female),
        (0, 1) => Some(Sex::Male),
        _ => {
            flag.keep();
            None
        }
    };
    // Two-valued flags: anything but 0 or 1 has no field and keeps the row.
    match flag.get(19) {
        0 => {}
        1 => doc.flags.push(ItemFlag::PriceInReputation),
        _ => flag.keep(),
    }
    match flag.get(20) {
        0 => {}
        1 => doc.heroic = true,
        _ => flag.keep(),
    }
    let mut data = block.take("DATA")?;
    let index_morph = doc.morph;
    fill_data(&mut doc, &mut data);
    // A special item's morph from `DATA` (effect 305) replaces `INDEX`'s: one that differs (and is not the
    // client's none, -1 or 0) keeps the `INDEX` row.
    if doc.morph != index_morph && !matches!(index_morph, 0 | -1) {
        index.keep();
    }
    let mut buff = block.take("BUFF")?;
    doc.effects = effects(&mut buff);
    let mut line_desc = block.take("LINEDESC")?;
    let lines = line_desc.get(0);
    let description = block.texts().first().copied();
    match description {
        Some((_, text)) if lines > 0 => match crate::dat::text_key(text) {
            Some(key) => {
                doc.description = Some(key);
                if lines != 1 {
                    line_desc.keep();
                }
            }
            None => line_desc.keep(),
        },
        None if lines == 0 => {}
        _ => line_desc.keep(),
    }
    for take in [vnum, index, kind_row, flag, data, buff, line_desc] {
        take.finish(&mut doc.unknown, notes);
    }
    block.finish(&mut doc.unknown, notes)?;
    Ok(doc)
}

/// The pocket of the client's inventory tab, and whether the tab is the pocket's own code. Tabs 4 and 8 are
/// equipment, 9 main, 10 etc (reference server: its item reader reads them so); no source says what tells them apart,
/// so they are kept (`unknown.index`).
fn pocket(tab: i64) -> (Pocket, bool) {
    match tab {
        1 => (Pocket::Main, true),
        2 => (Pocket::Etc, true),
        3 => (Pocket::Miniland, true),
        9 => (Pocket::Main, false),
        10 => (Pocket::Etc, false),
        0 => (Pocket::Equipment, true),
        _ => (Pocket::Equipment, false),
    }
}

/// The kind of a pocket and the client's item type: the pocket's code and the type as two digits (`1` and `4` make
/// 14, special); -1 is a weapon (reference server: its item reader).
fn kind(pocket: Pocket, code: i64) -> Option<ItemKind> {
    if code == -1 {
        return Some(ItemKind::Weapon);
    }
    let code = i64::from(pocket.code()) * 10 + code;
    ItemKind::from_code(u8::try_from(code).ok()?)
}

/// The `DATA` row by the item's kind and slot.
fn fill_data(doc: &mut ItemDoc, data: &mut Take) {
    let Name(kind) = doc.kind;
    let slot = doc.slot.map(|Name(slot)| slot);
    match kind {
        ItemKind::Weapon => {
            doc.level = data.int(0);
            doc.damage = Some([data.int(1), data.int(2)]);
            doc.hit_rate = Some(data.int(3));
            doc.crit = Some(Crit {
                chance: data.int(4),
                damage: data.int(5),
            });
            doc.upgrade = data.int(8);
        }
        ItemKind::Armor => {
            doc.level = data.int(0);
            doc.defence = Some(defence(data));
            doc.upgrade = data.int(8);
        }
        ItemKind::Fashion => {
            doc.level = data.int(0);
            doc.defence = defence(data).nonzero();
            if matches!(
                slot,
                Some(EquipSlot::CostumeHat | EquipSlot::CostumeSuit | EquipSlot::WeaponSkin)
            ) {
                doc.duration = hours(data.get(11), data);
            }
        }
        ItemKind::Jewelry => jewel(doc, slot, data),
        ItemKind::Specialist => specialist(doc, data),
        ItemKind::Shell => shell(doc, data),
        ItemKind::Box => {
            doc.usage = usage(data.int(0), data.int(1));
            doc.level = data.int(2);
            // A speed booster box (sub-type 7) also lasts as many hours.
            if doc.sub_kind == 7 {
                doc.duration = hours(data.peek(2), data);
            }
        }
        ItemKind::Food | ItemKind::Potion | ItemKind::Snack => {
            let heal = Heal {
                hp: data.int(0),
                mp: data.int(2),
            };
            doc.heal = (heal != Heal::default()).then_some(heal);
        }
        ItemKind::Event => doc.usage = usage(data.int(0), data.int(1)),
        ItemKind::Magical => {
            let effect: i32 = data.int(0);
            if effect == 99 {
                doc.level = data.int(2);
                doc.usage = usage(effect, data.int(3));
            } else {
                doc.usage = usage(effect, data.int(2));
            }
        }
        ItemKind::Special if FAMILY_UPGRADES.contains(&doc.id) => doc.family_upgrade = family_upgrade(data),
        ItemKind::Special => {
            let effect: i32 = data.int(0);
            if effect == 305 {
                doc.usage = usage(effect, data.int(3));
                doc.morph = data.int(2);
            } else {
                doc.usage = usage(effect, data.int(2));
            }
        }
        ItemKind::Upgrade
        | ItemKind::Main
        | ItemKind::Production
        | ItemKind::Map
        | ItemKind::PetPartnerItem
        | ItemKind::Fish => doc.usage = usage(data.int(0), data.int(2)),
        _ => {}
    }
    let Name(pocket) = doc.pocket;
    if pocket == Pocket::Miniland {
        // The client stores 0 for a one-cell side; the reference server reads 0 as 1 (import.md §4).
        let side = |value: u8| value.max(1);
        doc.miniland = Some(Miniland {
            points: data.int(0),
            width: side(data.int(7)),
            height: side(data.int(8)),
        });
        let value: i32 = data.int(6);
        if value != 0 {
            doc.usage = Some(Usage { effect: 0, value });
        }
    }
    // Gloves and boots of the equipment pocket have resistances; dark is the tenth value, not the ninth.
    if matches!(slot, Some(EquipSlot::Gloves | EquipSlot::Boots)) && doc.pocket == Name(Pocket::Equipment) {
        let resistances = Resistances {
            fire: data.int(5),
            water: data.int(6),
            light: data.int(7),
            dark: data.int(9),
        };
        doc.resistances = (resistances != Resistances::default()).then_some(resistances);
    }
}

/// The family upgrades Salim sells (research: the client's items 9679–9697 with `INDEX 1 4` and the reference servers'
/// family upgrade buy handler, which reads their `DATA`; their icons 2501–2506 are the six kinds'). Nothing else in
/// `Item.dat` marks them: the range is the client's.
pub const FAMILY_UPGRADES: core::ops::RangeInclusive<u32> = 9679..=9697;

/// A family upgrade's `DATA`: `[minFamilyLevel, previousVnum, type, level]` (reference servers: the family upgrade
/// buy handler reads `Data[0]` as the family level, `Data[1]` as the upgrade bought before, `Data[2]` as the
/// `FamilyUpgradeType`, `Data[3]` as the level from 0). A kind no code names keeps the row (`unknown.data`).
fn family_upgrade(data: &mut Take) -> Option<FamilyUpgradeItem> {
    let min_family_level: u8 = data.int(0);
    let requires: u32 = data.int(1);
    let kind = FamilyUpgradeKind::from_code(data.get(2));
    let level: u8 = data.int(3);
    let Some(kind) = kind else {
        data.keep();
        return None;
    };
    Some(FamilyUpgradeItem {
        min_family_level,
        requires: (requires != 0).then_some(requires),
        kind,
        level: level.saturating_add(1),
    })
}

fn defence(data: &mut Take) -> Defence {
    Defence {
        melee: data.int(1),
        ranged: data.int(2),
        magic: data.int(3),
        dodge: data.int(4),
    }
}

trait NonZero: Sized {
    fn nonzero(self) -> Option<Self>;
}

impl NonZero for Defence {
    fn nonzero(self) -> Option<Self> {
        (self != Self::default()).then_some(self)
    }
}

fn usage(effect: i32, value: i32) -> Option<Usage> {
    (effect != 0 || value != 0).then_some(Usage { effect, value })
}

/// Hours to seconds; 0 is forever.
fn hours(hours: i64, data: &mut Take) -> Option<u32> {
    if hours == 0 {
        return None;
    }
    let seconds = u32::try_from(hours).ok().and_then(|hours| hours.checked_mul(3600));
    if seconds.is_none() {
        data.keep();
    }
    seconds
}

/// Jewels: amulets (level, uses or time), fairies (element and rate), mini pets (level, time), the others (level,
/// cellon slots).
fn jewel(doc: &mut ItemDoc, slot: Option<EquipSlot>, data: &mut Take) {
    match slot {
        Some(EquipSlot::Amulet) => {
            doc.level = data.int(0);
            let left = data.get(2);
            // What the amulet counts: 100 uses, 1000 and above hours (the twelfth value), else tenths of a second.
            if left == 100 {
                doc.uses = Some(data.int(1));
            } else if left >= 1000 {
                doc.duration = hours(data.get(11), data);
            } else {
                let tenths: u32 = data.int(1);
                if !tenths.is_multiple_of(10) {
                    data.keep();
                }
                doc.duration = (tenths != 0).then_some(tenths / 10);
            }
            if left != 0 && left != 100 {
                // The kind of count is not a field: kept.
                data.keep();
            }
        }
        Some(EquipSlot::Fairy) => {
            let element = element(data.get(0), data);
            let rate: u16 = data.int(1);
            doc.element = Some(ElementDoc {
                element,
                rate,
                max_rate: fairy_max_rate(doc.id, rate),
            });
        }
        Some(EquipSlot::MiniPet) => {
            doc.level = data.int(0);
            let left = data.get(2);
            if left >= 1000 {
                // Not multiplied by 3600, unlike an amulet's (reference server); a duration in seconds as stored.
                doc.duration = Some(data.int(11));
            }
            if left != 0 {
                data.keep();
            }
        }
        _ => {
            doc.level = data.int(0);
            let cellons = CellonSlots {
                slots: data.int(2),
                level: data.int(1),
            };
            doc.cellons = (cellons != CellonSlots::default()).then_some(cellons);
        }
    }
}

/// A fairy's highest element rate: server-side data (reference server: its item reader's table by item and rate).
fn fairy_max_rate(id: u32, rate: u16) -> u16 {
    if id <= 256 {
        return 50;
    }
    match rate {
        0 if (800..=804).contains(&id) => 50,
        0 => 70,
        30 => 30,
        35 => 35,
        40 => 70,
        50 => 80,
        80 => 110,
        _ => 0,
    }
}

fn element(code: i64, data: &mut Take) -> Element {
    match code {
        0 => Element::Neutral,
        1 => Element::Fire,
        2 => Element::Water,
        3 => Element::Light,
        4 => Element::Shadow,
        _ => {
            data.keep();
            Element::Neutral
        }
    }
}

/// Specialist cards: a partner's (sub-type 4) has its element, class and level; a player's its job and reputation
/// levels. Both: speed, points, morph, resistances.
fn specialist(doc: &mut ItemDoc, data: &mut Take) {
    let partner = doc.sub_kind == 4;
    let mut card = Specialist {
        partner,
        speed: data.int(3),
        points: data.int(11),
        ..Specialist::default()
    };
    let morph: u16 = data.int(12);
    if !partner {
        card.xp_table = xp_table(doc.id);
        card.fairy_elements = fairy_elements(doc.id);
    }
    if partner {
        card.element = element(data.get(1), data);
        card.element_rate = data.int(2);
        card.partner_class = data.int(17);
        doc.level = data.int(18);
        // A partner's morph is the stored value plus 1 (reference server).
        card.morph = morph + 1;
    } else {
        doc.job_level = data.int(18);
        doc.reputation_level = data.int(19);
        card.morph = morph;
    }
    let resistances = Resistances {
        fire: data.int(13),
        water: data.int(14),
        light: data.int(15),
        dark: data.int(16),
    };
    doc.resistances = (resistances != Resistances::default()).then_some(resistances);
    if !partner {
        card.element = forced_element(doc.id).unwrap_or_else(|| highest_resistance(resistances));
    }
    doc.specialist = Some(card);
}

/// A player card's element: its highest resistance, the first of fire, water, light and shadow on a tie, neutral when
/// none is above 0 (reference server, its specialist reader).
fn highest_resistance(resistances: Resistances) -> Element {
    let mut best = (Element::Neutral, 0);
    for (element, value) in [
        (Element::Fire, resistances.fire),
        (Element::Water, resistances.water),
        (Element::Light, resistances.light),
        (Element::Shadow, resistances.dark),
    ] {
        if value > best.1 {
            best = (element, value);
        }
    }
    best.0
}

/// The player cards whose element is not their highest resistance: server-side data, the reference server's forced
/// elements (`docs/spec/content/import.md` §4).
pub const FORCED_ELEMENTS: [(u32, Element); 4] = [
    (901, Element::Fire),
    (903, Element::Water),
    (906, Element::Light),
    (909, Element::Light),
];

fn forced_element(id: u32) -> Option<Element> {
    FORCED_ELEMENTS
        .iter()
        .find(|&&(card, _)| card == id)
        .map(|&(_, element)| element)
}

/// The fun cards (the pyjama, the chicken and the pirate): server-side data, the reference server's card lists.
pub const FUN_CARDS: [u32; 3] = [900, 907, 4099];

/// The side-job cards (the angler and the chef, and their limited copies): server-side data, as `FUN_CARDS`.
pub const SIDE_JOB_CARDS: [u32; 4] = [4562, 4575, 8429, 8438];

fn xp_table(id: u32) -> XpTable {
    if FUN_CARDS.contains(&id) {
        XpTable::Fun
    } else if SIDE_JOB_CARDS.contains(&id) {
        XpTable::SideJob
    } else {
        XpTable::Normal
    }
}

/// The card that may be worn with a light or a shadow fairy (the renegade): server-side data, the reference server's
/// one exception to the fairy element rule (decision D113 of `docs/plan/phase-6.md`).
pub const RENEGADE: u32 = 4489;

fn fairy_elements(id: u32) -> Elements {
    if id == RENEGADE {
        Elements::EMPTY.with(Element::Light).with(Element::Shadow)
    } else {
        Elements::EMPTY
    }
}

/// Shells: the levels and the shell type (sub-type 1: an armour shell).
fn shell(doc: &mut ItemDoc, data: &mut Take) {
    let kind = match data.get(3) {
        0 => ShellKind::Half,
        1 => ShellKind::Full,
        2 => ShellKind::Special,
        3 => ShellKind::Pvp,
        4 => ShellKind::Perfect,
        _ => {
            data.keep();
            ShellKind::Half
        }
    };
    doc.shell = Some(ShellItem {
        kind,
        armor: doc.sub_kind == 1,
        min_level: data.int(1),
        max_level: data.int(2),
    });
}

/// The `BUFF` row: five slots of (type, first, second, sub-type, cast). The row is kept when it is not written exactly:
/// a slot not written exactly, an empty slot that holds anything, a gap before a slot.
fn effects(buff: &mut Take) -> Vec<EffectDoc> {
    let mut effects = Vec::new();
    // A slot after an empty one: the list cannot say where it was.
    let mut gap = false;
    for slot in 0..5 {
        let at = slot * 5;
        let stored = Stored {
            kind: buff.get(at),
            first: buff.get(at + 1),
            second: buff.get(at + 2),
            sub: buff.get(at + 3),
            cast: buff.get(at + 4),
        };
        match slots::convert(stored) {
            Slot::Empty => gap = true,
            Slot::Effect { written, exact } => {
                if !exact {
                    buff.keep();
                }
                if gap {
                    buff.keep();
                }
                effects.push(EffectDoc {
                    bcard: written.bcard,
                    first: written.first,
                    second: written.second,
                    scale: written.scale,
                    second_scale: written.second_scale,
                    cast: written.cast,
                });
            }
            Slot::Unwritable => buff.keep(),
        }
    }
    effects
}

#[cfg(test)]
mod tests {
    use super::{fairy_elements, forced_element, highest_resistance, xp_table};
    use content::{Element, Resistances, XpTable};

    #[test]
    fn a_player_cards_element_is_its_highest_resistance_or_forced() {
        let resist = |fire, water, light, dark| Resistances {
            fire,
            water,
            light,
            dark,
        };
        assert_eq!(highest_resistance(resist(0, 0, 0, 0)), Element::Neutral);
        assert_eq!(highest_resistance(resist(-5, 0, 0, 0)), Element::Neutral);
        assert_eq!(highest_resistance(resist(3, 5, 5, 1)), Element::Water);
        assert_eq!(highest_resistance(resist(0, 0, 0, 2)), Element::Shadow);
        assert_eq!(forced_element(909), Some(Element::Light));
        assert_eq!(forced_element(910), None);
        assert_eq!(xp_table(907), XpTable::Fun);
        assert_eq!(xp_table(8438), XpTable::SideJob);
        assert_eq!(xp_table(901), XpTable::Normal);
        assert_eq!(
            fairy_elements(4489).iter().collect::<Vec<_>>(),
            [Element::Light, Element::Shadow]
        );
        assert!(fairy_elements(901).is_empty());
    }
}
