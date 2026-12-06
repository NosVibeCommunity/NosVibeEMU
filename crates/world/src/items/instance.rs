//! [`ItemInstance`]: one item a character owns, and the values it carries beyond its definition
//! (`docs/spec/items/instances.md`).

use content::ShellGrade;
use ids::{CellonOptionId, CharacterId, ItemInstanceId, ItemVnum, Rarity, RuneId, ShellOptionId};

/// The highest upgrade of equipment (weapons and armour): +13, as the official game has it since Act 10.
///
/// Source: the official game (+11, +12 and +13 add 220 %, 245 % and 300 %: +11 read in game by the owner, 2026-12-06;
/// +12, +13 the Act 10 patch notes); the reference server
/// stops at +10, and the official game wins (`docs/plan/phase-4.md`, Sources).
pub const MAX_EQUIPMENT_UPGRADE: u8 = 13;

/// An item: its definition, how many, and the values this one carries. Live state holds the definition's number
/// only; a definition removed from the content leaves its instances inert, never gone (D67).
///
/// Its values are not checked against the definition here (that needs the content, and a definition may change
/// under a worn item): the rules that create and change instances do it (`docs/spec/items/instances.md` §2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemInstance {
    /// Its number: unique for audits, never reused.
    pub id: ItemInstanceId,
    /// Its definition.
    pub vnum: ItemVnum,
    /// How many: 1 for wearables, up to the definition's stack size otherwise. Never 0.
    pub amount: u16,
    /// Its rarity, −2 to 8.
    pub rarity: Rarity,
    /// Its upgrade, 0 to the definition's maximum ([`MAX_EQUIPMENT_UPGRADE`] for equipment).
    pub upgrade: u8,
    /// What its rarity added when it was made.
    pub bonus: RarityBonus,
    /// The character it is bound to, if any.
    pub bound: Option<CharacterId>,
    /// Its shell, rune, cellon and fairy lines, if it has any: boxed, since most items have none.
    pub lines: Option<Box<Lines>>,
    /// When it expires, if it is a timed item: stored and shown; expiry is Phase 6.
    pub expires_at: Option<WallTime>,
}

impl ItemInstance {
    /// An ordinary item: rarity 0, no upgrade, no bonus, lines, binding or expiry.
    #[must_use]
    pub const fn new(id: ItemInstanceId, vnum: ItemVnum, amount: u16) -> Self {
        Self {
            id,
            vnum,
            amount,
            rarity: Rarity::NORMAL,
            upgrade: 0,
            bonus: RarityBonus::NONE,
            bound: None,
            lines: None,
            expires_at: None,
        }
    }

    /// Whether `other` is the same kind of item with the same values, so the two may share one stack: the same
    /// definition, rarity, upgrade, bonus, binding and expiry, and neither has lines. Its number and amount do not
    /// count.
    #[must_use]
    pub fn stacks_with(&self, other: &Self) -> bool {
        self.vnum == other.vnum
            && self.rarity == other.rarity
            && self.upgrade == other.upgrade
            && self.bonus == other.bonus
            && self.bound == other.bound
            && self.expires_at == other.expires_at
            && self.lines.is_none()
            && other.lines.is_none()
    }

    /// The bytes it holds on the heap: its lines.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.lines
            .as_deref()
            .map_or(0, |lines| size_of::<Lines>() + lines.heap_bytes())
    }
}

/// What an item's rarity added when it was made: a weapon's damage and hit rate, armour's defences and dodge. Rolled
/// once at creation and kept, so a later change of the rules or the content does not change an item someone owns.
///
/// Source: reference server, item instance (its weapon and armour "additional values", set by its rarity roll).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RarityBonus {
    /// Least damage added.
    pub min_damage: i32,
    /// Most damage added.
    pub max_damage: i32,
    /// Hit rate added.
    pub hit_rate: i32,
    /// Melee defence added.
    pub melee_defence: i32,
    /// Ranged defence added.
    pub ranged_defence: i32,
    /// Magic defence added.
    pub magic_defence: i32,
    /// Dodge added.
    pub dodge: i32,
}

impl RarityBonus {
    /// Nothing added.
    pub const NONE: Self = Self {
        min_damage: 0,
        max_damage: 0,
        hit_rate: 0,
        melee_defence: 0,
        ranged_defence: 0,
        magic_defence: 0,
        dodge: 0,
    };

    /// Whether it adds nothing.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }
}

/// A point in wall-clock time as the database stores it: microseconds since the Unix epoch. The world never compares
/// it with a clock (it has none, `AGENTS.md` §1.6): it carries it from the database and back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WallTime(pub i64);

/// An item's lines: what the upgrade systems added (Phase 6 makes them; game masters set them by command until then).
///
/// Source: reference server, item instance (its equipment options: shell lines with their type, level and value,
/// carved rune lines, cellon lines; its shell rarity, carved rune upgrade and element rate).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    /// The shell applied to a weapon or armour.
    pub shell: Option<ShellLines>,
    /// The carved runes of a weapon or armour.
    pub runes: Option<RuneLines>,
    /// A jewel's cellon lines, in the order they were added.
    pub cellons: Box<[CellonLine]>,
    /// A fairy's element rate beyond its definition's, in percent.
    pub fairy_rate: Option<u16>,
}

impl Lines {
    /// Whether it holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shell.is_none() && self.runes.is_none() && self.cellons.is_empty() && self.fairy_rate.is_none()
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.shell.as_ref().map_or(0, |shell| size_of_val(&*shell.lines))
            + self.runes.as_ref().map_or(0, |runes| size_of_val(&*runes.lines))
            + size_of_val(&*self.cellons)
    }
}

/// A shell's lines: the shell's level, and each line's grade, option and value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellLines {
    /// The shell's level.
    pub level: u16,
    /// Its lines, in order.
    pub lines: Box<[ShellLine]>,
}

/// One shell line: each has its own grade (category), drawn per line (a shell mixes grades: a draw table names a
/// category per line), and shown with its own rank (`docs/spec/items/packets.md` §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShellLine {
    /// The grade its value was drawn (or set) at.
    pub grade: ShellGrade,
    /// The option (`upgrades/shells.toml`).
    pub option: ShellOptionId,
    /// Its value.
    pub value: i32,
}

/// Carved runes: the carving level and the lines it gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuneLines {
    /// The carved rune level, from 1.
    pub level: u8,
    /// Its lines, in order.
    pub lines: Box<[RuneLine]>,
}

/// One carved rune line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RuneLine {
    /// The rune (`upgrades/runes.toml`).
    pub rune: RuneId,
    /// The tier of its values (`RuneDef::at_tier`), from 1.
    pub tier: u8,
}

/// One cellon line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellonLine {
    /// The option (`upgrades/cellons.toml`).
    pub option: CellonOptionId,
    /// Its value.
    pub value: i32,
}
