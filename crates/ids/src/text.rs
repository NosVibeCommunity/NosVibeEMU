//! Keys of the client's texts.

use core::fmt;

/// A table of the client's texts: one `_code_<lang>_<table>.txt` file per language, or the client's constant
/// strings (`NScliData`).
///
/// The client numbers its texts per file (`zts3e` is an item name in one file and a card text in another), so a
/// key names its table (`docs/plan/phase-4.md`, D59).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextTable {
    /// `_code_<lang>_Item.txt`: item names and descriptions.
    Item,
    /// `_code_<lang>_Card.txt`: buff card names and descriptions.
    Card,
    /// `_code_<lang>_Skill.txt`: skill names and descriptions.
    Skill,
    /// `_code_<lang>_monster.txt`: monster and NPC names.
    Monster,
    /// `_code_<lang>_BCard.txt`: the BCard templates (positive and negative text per sub-type).
    BCard,
    /// The client's constant strings (`NScliData_<lang>`): shell and cellon option texts among them.
    Client,
}

impl TextTable {
    /// Every table, in a fixed order.
    pub const ALL: [Self; 6] = [
        Self::Item,
        Self::Card,
        Self::Skill,
        Self::Monster,
        Self::BCard,
        Self::Client,
    ];

    /// The table's name in content file names (`texts/<lang>/<name>.txt`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Item => "item",
            Self::Card => "card",
            Self::Skill => "skill",
            Self::Monster => "monster",
            Self::BCard => "bcard",
            Self::Client => "client",
        }
    }

    /// The table of a content file name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|table| table.name() == name)
    }
}

impl fmt::Display for TextTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One of the client's texts: its table and its number there (`zts<number>e`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextKey {
    table: TextTable,
    number: u32,
}

impl TextKey {
    /// The key of text `number` of `table`.
    #[must_use]
    pub const fn new(table: TextTable, number: u32) -> Self {
        Self { table, number }
    }

    /// The table.
    #[must_use]
    pub const fn table(self) -> TextTable {
        self.table
    }

    /// The number in its table (`zts<number>e`).
    #[must_use]
    pub const fn number(self) -> u32 {
        self.number
    }
}

impl fmt::Display for TextKey {
    /// `item:zts3e`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:zts{}e", self.table, self.number)
    }
}
