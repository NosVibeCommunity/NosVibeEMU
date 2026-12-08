//! The `item` kind: every item of the client (`items/<nn>.toml`, `[[item]]`; `docs/spec/content/format.md` §2).
//!
//! Its fields form two parts (`docs/spec/content/reload.md` §2): [`ItemStats`], what the stat sheet and the equip and
//! inventory rules read, and [`ItemAttributes`], what the client draws from its own files or the item window shows.

use crate::kinds::effect::{EffectDoc, Slot, slot};
use crate::kinds::family::FamilyUpgradeItem;
use crate::kinds::names::Name;
use crate::problem::{Location, Problem, Reason};
use crate::table::{Definition, Same};
use effects::{CastType, Container, Coverage, WornSide};
use ids::{Class, EquipSlot, ItemKind, ItemVnum, Pocket};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How many slots a pocket has: 48, the base size (the client's `exts` says 48; backpacks that add more are Phase 6).
///
/// Source: reference server, inventory slots (48 per pocket without extensions).
pub const POCKET_SLOTS: u8 = 48;

/// The most effect slots an item has (`Item.dat`'s `BUFF` row). Source: reference server, its item reader.
pub const ITEM_EFFECTS: usize = 5;

/// How many of a stackable item one inventory slot holds when the item does not say. Source: reference server,
/// inventory component (stacks up to 9,999; items of the equipment, specialist and costume pockets do not stack).
pub const DEFAULT_STACK: u16 = 9999;

/// An item document as written.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ItemDoc {
    /// The item's number (`ItemVnum`).
    pub id: u32,
    /// Its name: a key of `texts/<lang>/item.txt`.
    pub name: u32,
    /// Its description: a key of the same table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<u32>,
    /// The client's icon.
    #[serde(default, skip_serializing_if = "is_default")]
    pub icon: u32,
    /// Its price in gold (in reputation with the flag `price_in_reputation`).
    #[serde(default, skip_serializing_if = "is_default")]
    pub price: u64,
    /// The pocket it goes to.
    pub pocket: Name<Pocket>,
    /// What it is.
    pub kind: Name<ItemKind>,
    /// The client's sub-type within its kind (`Item.dat`'s `INDEX`): what a box, a specialist or a shell is.
    #[serde(default, skip_serializing_if = "is_default")]
    pub sub_kind: u8,
    /// The slot it is worn in: required for a wearable kind, refused for the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<Name<EquipSlot>>,
    /// The classes that may wear it; none: no class (the equip rules do not check it for jewellery, gloves and
    /// boots).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<Name<Class>>,
    /// The sex that may wear it; any when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sex: Option<Sex>,
    /// The level needed (the hero level for a heroic item).
    #[serde(default, skip_serializing_if = "is_default")]
    pub level: u8,
    /// The job level needed.
    #[serde(default, skip_serializing_if = "is_default")]
    pub job_level: u8,
    /// The reputation level needed (specialist cards).
    #[serde(default, skip_serializing_if = "is_default")]
    pub reputation_level: u8,
    /// A heroic item: `level` is a hero level.
    #[serde(default, skip_serializing_if = "is_default")]
    pub heroic: bool,
    /// How many one slot holds; the pocket's default when absent (1 for the equipment, specialist and costume
    /// pockets, else [`DEFAULT_STACK`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<u16>,
    /// The client's flags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<ItemFlag>,
    /// The kind of attack of a weapon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack: Option<AttackKind>,
    /// A weapon's least and most damage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage: Option<[u16; 2]>,
    /// A weapon's hit rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_rate: Option<u16>,
    /// A weapon's critical chance and damage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crit: Option<Crit>,
    /// The upgrade the item comes with (`Item.dat`'s basic upgrade).
    #[serde(default, skip_serializing_if = "is_default")]
    pub upgrade: u8,
    /// Defences of armour and fashion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defence: Option<Defence>,
    /// Resistances (gloves, boots, specialist cards).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resistances: Option<Resistances>,
    /// A fairy's or a partner specialist's element.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<ElementDoc>,
    /// A jewel's cellon slots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cellons: Option<CellonSlots>,
    /// What a specialist card is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specialist: Option<Specialist>,
    /// What a shell item carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<ShellItem>,
    /// HP and MP a potion or food restores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heal: Option<Heal>,
    /// What using it does: the client's effect code and value (boxes, scrolls, special items).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// How long it lasts once created, in seconds; forever when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    /// How many uses it has (amulets that count uses).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uses: Option<u32>,
    /// The look it gives (costumes, wings); -1 (the client's none) on most items.
    #[serde(default, skip_serializing_if = "is_default")]
    pub morph: i32,
    /// Its colour.
    #[serde(default, skip_serializing_if = "is_default")]
    pub color: u8,
    /// A miniland object's points and size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub miniland: Option<Miniland>,
    /// What a family upgrade item is (format 6: the client's `DATA` of the items 9679–9697).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_upgrade: Option<FamilyUpgradeItem>,
    /// Its BCards, at most five.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectDoc>,
    /// The client's values whose meaning no source settles, by row (`data`, `index`, ...): kept, never read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unknown: BTreeMap<String, Vec<i64>>,
}

impl ItemDoc {
    /// An item with these required fields and nothing else.
    #[must_use]
    pub fn new(id: u32, name: u32, pocket: Pocket, kind: ItemKind) -> Self {
        Self {
            id,
            name,
            description: None,
            icon: 0,
            price: 0,
            pocket: Name(pocket),
            kind: Name(kind),
            sub_kind: 0,
            slot: None,
            classes: Vec::new(),
            sex: None,
            level: 0,
            job_level: 0,
            reputation_level: 0,
            heroic: false,
            stack: None,
            flags: Vec::new(),
            attack: None,
            damage: None,
            hit_rate: None,
            crit: None,
            upgrade: 0,
            defence: None,
            resistances: None,
            element: None,
            cellons: None,
            specialist: None,
            shell: None,
            heal: None,
            usage: None,
            duration: None,
            uses: None,
            morph: 0,
            color: 0,
            miniland: None,
            family_upgrade: None,
            effects: Vec::new(),
            unknown: BTreeMap::new(),
        }
    }
}

fn is_default<T: Default + PartialEq + Copy>(value: &T) -> bool {
    *value == T::default()
}

/// The client's values no source explains, by row name (`unknown.<row> = [..]`): kept, never read.
pub type Unknown = Box<[(Box<str>, Box<[i64]>)]>;

/// The unknown values of a document, in row order.
pub fn unknown(rows: &BTreeMap<String, Vec<i64>>) -> Unknown {
    rows.iter()
        .map(|(row, values)| (row.as_str().into(), values.as_slice().into()))
        .collect()
}

/// Who may wear an item.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Sex {
    /// Men only.
    Male,
    /// Women only.
    Female,
}

/// A flag of the client's item data. Source: reference server, item definition and its item reader.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ItemFlag {
    /// Cannot be sold to a shop.
    CannotSell,
    /// Cannot be dropped.
    CannotDrop,
    /// Cannot be traded.
    CannotTrade,
    /// Can be used in the miniland.
    MinilandActionable,
    /// Can be put in the warehouse.
    Warehouse,
    /// The client warns before it is used.
    WarnOnUse,
    /// A time-space reward box.
    TimeSpaceRewardBox,
    /// The client shows its description on hover.
    ShowDescriptionOnHover,
    /// The client makes it follow the mouse when used.
    FollowMouseOnUse,
    /// Bound when worn.
    BoundWhenEquipped,
    /// Can be dyed.
    Colorable,
    /// Its price is in reputation.
    PriceInReputation,
    /// Limited.
    Limited,
    /// The client plays a sound when it is picked up.
    PlaySoundOnPickup,
}

/// The kind of attack of a weapon. Source: reference server, attack type enum.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AttackKind {
    /// `0`.
    Melee,
    /// `1`.
    Ranged,
    /// `2`.
    Magic,
}

/// An element. Source: reference server, element type enum.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Element {
    /// `0`.
    #[default]
    Neutral,
    /// `1`.
    Fire,
    /// `2`.
    Water,
    /// `3`.
    Light,
    /// `4`.
    Shadow,
}

impl Element {
    /// Every element, by code.
    pub const ALL: [Self; 5] = [Self::Neutral, Self::Fire, Self::Water, Self::Light, Self::Shadow];
}

/// A weapon's critical hits.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Crit {
    /// The chance, in percent.
    #[serde(default)]
    pub chance: i16,
    /// The damage added, in percent (a monster's can be negative).
    #[serde(default)]
    pub damage: i16,
}

/// Defences.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Defence {
    /// Against melee attacks.
    #[serde(default)]
    pub melee: u16,
    /// Against ranged attacks.
    #[serde(default)]
    pub ranged: u16,
    /// Against magic.
    #[serde(default)]
    pub magic: u16,
    /// Dodge (the client has one value for melee and ranged).
    #[serde(default)]
    pub dodge: u16,
}

/// Resistances, in percent (a monster's can be negative, or above 100: immune).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Resistances {
    /// Fire.
    #[serde(default)]
    pub fire: i16,
    /// Water.
    #[serde(default)]
    pub water: i16,
    /// Light.
    #[serde(default)]
    pub light: i16,
    /// Shadow.
    #[serde(default)]
    pub dark: i16,
}

/// An element and its rate.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct ElementDoc {
    /// The element.
    pub element: Element,
    /// Its rate, in percent.
    #[serde(default)]
    pub rate: u16,
    /// The highest rate it can reach (fairies).
    #[serde(default)]
    pub max_rate: u16,
}

/// A jewel's cellon slots.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct CellonSlots {
    /// How many cellon lines it can hold.
    pub slots: u8,
    /// The highest cellon level it takes.
    pub level: u8,
}

/// A specialist card's data (decision D76: data only until Phase 7).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Specialist {
    /// A partner's specialist card rather than a player's.
    #[serde(default)]
    pub partner: bool,
    /// The morph the player takes.
    #[serde(default)]
    pub morph: u16,
    /// The specialist points one use costs.
    #[serde(default)]
    pub points: u8,
    /// The speed it gives.
    #[serde(default)]
    pub speed: u8,
    /// Its element (a partner's is written; a player's is its highest resistance).
    #[serde(default)]
    pub element: Element,
    /// Its element rate.
    #[serde(default)]
    pub element_rate: u16,
    /// A partner specialist's partner class.
    #[serde(default)]
    pub partner_class: u8,
    /// The experience table its levels follow (server data; decision D112 of `docs/plan/phase-6.md`).
    #[serde(default, skip_serializing_if = "XpTable::is_normal")]
    pub xp_table: XpTable,
    /// The fairy elements it may be worn with besides none; empty: its own element only (server data, the reference
    /// server's one exception; decision D113).
    #[serde(default, skip_serializing_if = "Elements::is_empty")]
    pub fairy_elements: Elements,
}

impl Specialist {
    /// Whether a fairy of `fairy` may be worn with it while transformed (D113): any with a neutral card, else one of
    /// `fairy_elements`, else its own element. Wearing no fairy is always allowed (the caller's case).
    #[must_use]
    pub const fn accepts_fairy(&self, fairy: Element) -> bool {
        if !self.fairy_elements.is_empty() {
            return self.fairy_elements.contains(fairy);
        }
        matches!(self.element, Element::Neutral) || self.element as u8 == fairy as u8
    }
}

/// The experience table of a specialist card (`specialists.toml` `[experience]`). Source: reference server, the
/// specialist experience tables (normal cards, the fun cards, the side-job cards).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum XpTable {
    /// Most cards.
    #[default]
    Normal,
    /// The fun cards (costume-like cards with a short table).
    Fun,
    /// The side-job cards.
    SideJob,
}

impl XpTable {
    /// Every table, in document order.
    pub const ALL: [Self; 3] = [Self::Normal, Self::Fun, Self::SideJob];

    /// Whether it is [`XpTable::Normal`] (not written).
    #[must_use]
    pub const fn is_normal(&self) -> bool {
        matches!(self, Self::Normal)
    }
}

/// A set of elements, written as a list (`["fire", "light"]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Elements(u8);

impl Elements {
    /// The empty set.
    pub const EMPTY: Self = Self(0);

    /// The set with `element` added.
    #[must_use]
    pub const fn with(self, element: Element) -> Self {
        Self(self.0 | 1 << element as u8)
    }

    /// Whether it holds `element`.
    #[must_use]
    pub const fn contains(self, element: Element) -> bool {
        self.0 & 1 << element as u8 != 0
    }

    /// Whether it holds none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0 == 0
    }

    /// Its elements, in element order.
    pub fn iter(self) -> impl Iterator<Item = Element> {
        Element::ALL.into_iter().filter(move |&element| self.contains(element))
    }
}

impl FromIterator<Element> for Elements {
    fn from_iter<I: IntoIterator<Item = Element>>(iter: I) -> Self {
        iter.into_iter().fold(Self::EMPTY, Self::with)
    }
}

impl Serialize for Elements {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for Elements {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Vec::<Element>::deserialize(deserializer)?.into_iter().collect())
    }
}

/// What a shell item carries. Source: reference server, shell type enum (its armour shells are the weapon types
/// moved up by 50; here `armor` says so).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct ShellItem {
    /// What shell it is.
    pub kind: ShellKind,
    /// An armour shell rather than a weapon shell.
    #[serde(default)]
    pub armor: bool,
    /// The lowest level it is made at.
    #[serde(default)]
    pub min_level: u16,
    /// The highest.
    #[serde(default)]
    pub max_level: u16,
}

/// What a shell is: it decides the draw table of its lines (`upgrades/shells.toml`). Source: reference server, shell
/// type enum (half, full, special, PvP, perfect).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ShellKind {
    /// A half shell.
    Half,
    /// A full shell.
    Full,
    /// A special shell.
    Special,
    /// A PvP shell.
    Pvp,
    /// A perfect shell.
    Perfect,
}

/// HP and MP restored.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Heal {
    /// HP.
    #[serde(default)]
    pub hp: u16,
    /// MP.
    #[serde(default)]
    pub mp: u16,
}

/// What using an item does: the client's effect code and its value (boxes, scrolls, special items).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    /// The effect code.
    pub effect: i32,
    /// Its value.
    #[serde(default)]
    pub value: i32,
}

/// A miniland object.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Miniland {
    /// The points it adds.
    #[serde(default)]
    pub points: u32,
    /// Its width in cells.
    #[serde(default = "one")]
    pub width: u8,
    /// Its height.
    #[serde(default = "one")]
    pub height: u8,
}

const fn one() -> u8 {
    1
}

/// What the stat sheet and the equip rules read of an item ([`crate::reload::ContentPart::ItemStats`]): its kind,
/// slot and wear rules, its stat numbers, upgrade, element, cellon, specialist and shell data, and its effect slots
/// (`docs/spec/content/format.md` §2, `reload.md` §2). Everything else is [`ItemAttributes`].
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ItemStats {
    /// What it is.
    pub kind: ItemKind,
    /// The client's sub-type within its kind.
    pub sub_kind: u8,
    /// The slot it is worn in; none for an item that is not worn.
    pub slot: Option<EquipSlot>,
    /// The classes that may wear it.
    pub classes: Box<[Class]>,
    /// The sex that may wear it; any when none.
    pub sex: Option<Sex>,
    /// The level needed.
    pub level: u8,
    /// The job level needed.
    pub job_level: u8,
    /// The reputation level needed.
    pub reputation_level: u8,
    /// Whether `level` is a hero level.
    pub heroic: bool,
    /// A weapon's kind of attack.
    pub attack: Option<AttackKind>,
    /// A weapon's least and most damage.
    pub damage: Option<[u16; 2]>,
    /// A weapon's hit rate.
    pub hit_rate: u16,
    /// A weapon's critical hits.
    pub crit: Crit,
    /// The upgrade it comes with.
    pub upgrade: u8,
    /// Its defences.
    pub defence: Defence,
    /// Its resistances.
    pub resistances: Resistances,
    /// Its element.
    pub element: Option<ElementDoc>,
    /// A jewel's cellon slots.
    pub cellons: Option<CellonSlots>,
    /// A specialist card's data.
    pub specialist: Option<Specialist>,
    /// A shell item's grade and levels.
    pub shell: Option<ShellItem>,
    /// Its BCards, in slot order, decoded for the slot it is worn in (a consumable's on use).
    pub effects: Box<[Slot]>,
}

/// What the client draws or shows of an item from its own files, where it goes and how it is used, and the shop and
/// trade flags ([`crate::reload::ContentPart::ItemAttributes`]): read at use by the inventory and the commands, never
/// by the stat sheet.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ItemAttributes {
    /// The pocket it goes to.
    pub pocket: Pocket,
    /// How many one slot holds.
    pub stack: u16,
    /// What a potion or food restores.
    pub heal: Option<Heal>,
    /// What using it does.
    pub usage: Option<Usage>,
    /// How long it lasts once created, in seconds.
    pub duration: Option<u32>,
    /// How many uses it has.
    pub uses: Option<u32>,
    /// Its name: a key of the item text table.
    pub name: u32,
    /// Its description.
    pub description: Option<u32>,
    /// The client's icon.
    pub icon: u32,
    /// Its price.
    pub price: u64,
    /// The client's flags, sorted.
    pub flags: Box<[ItemFlag]>,
    /// Its look or morph (-1: none).
    pub morph: i32,
    /// Its colour.
    pub color: u8,
    /// A miniland object's points and size.
    pub miniland: Option<Miniland>,
    /// What a family upgrade item is.
    pub family_upgrade: Option<FamilyUpgradeItem>,
    /// The client's values no source explains, by row.
    pub unknown: Unknown,
}

/// An item definition. Not `Clone`: live state holds its [`ItemVnum`]. Its two parts compare apart
/// ([`ItemStats`], [`ItemAttributes`]); the whole compares only inside the crate, so a reader comparing two versions'
/// values sees no change of a part it did not declare (`docs/spec/content/reload.md` §3).
#[derive(Debug)]
pub struct ItemDef {
    id: ItemVnum,
    stats: ItemStats,
    attributes: ItemAttributes,
}

impl ItemDef {
    /// Its number.
    #[must_use]
    pub const fn id(&self) -> ItemVnum {
        self.id
    }

    /// What the sheet and the rules read.
    #[must_use]
    pub const fn stats(&self) -> &ItemStats {
        &self.stats
    }

    /// What the client shows.
    #[must_use]
    pub const fn attributes(&self) -> &ItemAttributes {
        &self.attributes
    }

    /// Whether the stats part is the same.
    pub fn same_stats(&self, other: &Self) -> bool {
        self.stats == other.stats
    }

    /// Whether the attributes part is the same.
    pub fn same_attributes(&self, other: &Self) -> bool {
        self.attributes == other.attributes
    }

    /// The definition of a document, or its problems (`docs/spec/content/format.md` §3, items).
    pub fn check(
        doc: &ItemDoc,
        location: &Location,
        coverage: &mut Coverage,
        problems: &mut Vec<Problem>,
    ) -> Option<Self> {
        let before = problems.len();
        let mut refuse = |field: &'static str, reason: Reason| {
            problems.push(Problem::new(location.field(field), reason));
        };
        let (Name(pocket), Name(kind)) = (doc.pocket, doc.kind);
        match doc.slot.map(|Name(slot)| slot) {
            None if kind.is_wearable() => refuse("slot", Reason::MissingSlot(kind)),
            Some(slot) if !kind.slots().contains(&slot) => refuse("slot", Reason::SlotNotForKind { kind, slot }),
            _ => {}
        }
        if kind != ItemKind::Weapon {
            for (field, set) in [
                ("damage", doc.damage.is_some()),
                ("hit_rate", doc.hit_rate.is_some()),
                ("crit", doc.crit.is_some()),
                ("attack", doc.attack.is_some()),
            ] {
                if set {
                    refuse(field, Reason::NotForKind(kind));
                }
            }
        }
        if let Some([least, most]) = doc.damage
            && least > most
        {
            refuse(
                "damage",
                Reason::Inverted {
                    min: i64::from(least),
                    max: i64::from(most),
                },
            );
        }
        match (kind == ItemKind::Specialist, doc.specialist.is_some()) {
            (true, false) => refuse("specialist", Reason::Missing),
            (false, true) => refuse("specialist", Reason::NotForKind(kind)),
            _ => {}
        }
        if doc.shell.is_some() && kind != ItemKind::Shell {
            refuse("shell", Reason::NotForKind(kind));
        }
        if let Some(shell) = doc.shell
            && shell.min_level > shell.max_level
        {
            refuse(
                "shell",
                Reason::Inverted {
                    min: i64::from(shell.min_level),
                    max: i64::from(shell.max_level),
                },
            );
        }
        if doc.stack == Some(0) {
            refuse("stack", Reason::Zero);
        }
        if let Some(upgrade) = doc.family_upgrade {
            // Level 1 needs nothing before it; every other level its level below (checked across items by the
            // whole-content check).
            if upgrade.level == 0 || upgrade.min_family_level == 0 {
                refuse("family_upgrade", Reason::Zero);
            }
            if (upgrade.level == 1) == upgrade.requires.is_some() {
                refuse("family_upgrade.requires", Reason::Missing);
            }
        }
        if doc.effects.len() > ITEM_EFFECTS {
            refuse("effects", Reason::TooMany { most: ITEM_EFFECTS });
        }
        if problems.len() != before {
            return None;
        }
        let worn = doc.slot.map(|Name(slot)| slot);
        let mut effects = Vec::with_capacity(doc.effects.len());
        for effect in &doc.effects {
            let container = match worn {
                Some(slot) => Container::Worn {
                    cast: CastType::from_code(effect.cast),
                    side: worn_side(slot),
                },
                None => Container::Consumable,
            };
            let written = (
                effect.bcard.as_str(),
                effect.first,
                effect.second,
                effect.scale,
                effect.second_scale,
            );
            if let Some(decoded) = slot(written, effect.cast, container, location, "effects", coverage, problems) {
                effects.push(decoded);
            }
        }
        if problems.len() != before {
            return None;
        }
        let stack = doc.stack.unwrap_or(match pocket {
            Pocket::Equipment | Pocket::Specialist | Pocket::Costume => 1,
            Pocket::Main | Pocket::Etc | Pocket::Miniland => DEFAULT_STACK,
        });
        let mut flags = doc.flags.clone();
        flags.sort_unstable();
        flags.dedup();
        Some(Self {
            id: ItemVnum::new(doc.id),
            stats: ItemStats {
                kind,
                sub_kind: doc.sub_kind,
                slot: doc.slot.map(|Name(slot)| slot),
                classes: doc.classes.iter().map(|Name(class)| *class).collect(),
                sex: doc.sex,
                level: doc.level,
                job_level: doc.job_level,
                reputation_level: doc.reputation_level,
                heroic: doc.heroic,
                attack: doc.attack,
                damage: doc.damage,
                hit_rate: doc.hit_rate.unwrap_or(0),
                crit: doc.crit.unwrap_or_default(),
                upgrade: doc.upgrade,
                defence: doc.defence.unwrap_or_default(),
                resistances: doc.resistances.unwrap_or_default(),
                element: doc.element,
                cellons: doc.cellons,
                specialist: doc.specialist,
                shell: doc.shell,
                effects: effects.into(),
            },
            attributes: ItemAttributes {
                pocket,
                stack,
                heal: doc.heal,
                usage: doc.usage,
                duration: doc.duration,
                uses: doc.uses,
                name: doc.name,
                description: doc.description,
                icon: doc.icon,
                price: doc.price,
                flags: flags.into(),
                morph: doc.morph,
                color: doc.color,
                miniland: doc.miniland,
                family_upgrade: doc.family_upgrade,
                unknown: unknown(&doc.unknown),
            },
        })
    }
}

/// The side of the hit a worn slot's triggered effects run on. Source: reference server, its trigger dispatch (on
/// attack the weapons, the specialist card and the weapon skin; on defence the armour, the costume suit, the wings and
/// the hat; the other slots only passive), as `effects::WornSide` records it.
#[must_use]
pub const fn worn_side(slot: EquipSlot) -> WornSide {
    match slot {
        EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon | EquipSlot::Specialist | EquipSlot::WeaponSkin => {
            WornSide::Attack
        }
        EquipSlot::Armor | EquipSlot::CostumeSuit | EquipSlot::Wings | EquipSlot::Hat => WornSide::Defence,
        EquipSlot::Gloves
        | EquipSlot::Boots
        | EquipSlot::Necklace
        | EquipSlot::Ring
        | EquipSlot::Bracelet
        | EquipSlot::Mask
        | EquipSlot::Fairy
        | EquipSlot::Amulet
        | EquipSlot::CostumeHat
        | EquipSlot::MiniPet => WornSide::Passive,
    }
}

impl crate::chunk::HeapBytes for ItemDef {
    fn heap_bytes(&self) -> usize {
        size_of_val(&*self.stats.classes)
            + size_of_val(&*self.stats.effects)
            + size_of_val(&*self.attributes.flags)
            + crate::chunk::unknown_bytes(&self.attributes.unknown)
    }
}

impl Definition for ItemDef {
    type Id = ItemVnum;

    fn id(&self) -> ItemVnum {
        self.id
    }
}

impl Same for ItemDef {
    fn same(&self, other: &Self) -> bool {
        self.id == other.id && self.same_stats(other) && self.same_attributes(other)
    }
}

/// A file of item documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemFile {
    #[serde(default)]
    pub item: Vec<toml::Spanned<ItemDoc>>,
}
