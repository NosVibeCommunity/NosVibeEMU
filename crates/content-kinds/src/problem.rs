//! What is wrong with content: every [`Problem`] has a place (file, line, field) and a [`Reason`].

use crate::grid::{CellPos, GridError};
use crate::kinds::format::FORMAT;
use crate::reload::ContentKind;
use core::fmt;
use ids::{Class, EquipSlot, ItemKind, ItemVnum, MapId};
use std::io;
use std::path::PathBuf;

/// Where a problem is: the file, the line when known, the field when one is to blame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// The file, relative to the content root.
    pub file: PathBuf,
    /// The line, from 1.
    pub line: Option<usize>,
    /// The field, as written in the document (`to_x`, `start.map`).
    pub field: Option<&'static str>,
}

impl Location {
    /// A whole file.
    #[must_use]
    pub fn file(file: impl Into<PathBuf>) -> Self {
        Self {
            file: file.into(),
            line: None,
            field: None,
        }
    }

    /// A line of a file.
    #[must_use]
    pub fn line(file: impl Into<PathBuf>, line: Option<usize>) -> Self {
        Self {
            file: file.into(),
            line,
            field: None,
        }
    }

    /// The same place, narrowed to a field.
    #[must_use]
    pub fn field(&self, field: &'static str) -> Self {
        Self {
            field: Some(field),
            ..self.clone()
        }
    }
}

/// A document and where it was written.
#[derive(Debug)]
pub struct Located<T> {
    pub location: Location,
    pub doc: T,
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file.display())?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        if let Some(field) = self.field {
            write!(f, " ({field})")?;
        }
        Ok(())
    }
}

/// Why content is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The file or folder could not be read (`InvalidData`: a document that is not UTF-8).
    Read(io::ErrorKind),
    /// `content.toml` is missing, or names another format than the one this server reads: nothing else is checked,
    /// since the files may follow another format.
    Format {
        /// The number it names, if any.
        found: Option<i64>,
    },
    /// A path of a change set that is not a relative path inside the content folder.
    BadPath,
    /// The document is not valid TOML for its kind (a wrong type, a missing or unknown field). The text is the
    /// parser's.
    Syntax(String),
    /// A file in a content folder that is not of the folder's kind (a wrong extension, a grid not named by a map
    /// number).
    UnexpectedFile,
    /// The content has no world settings (`world.toml`).
    MissingWorld,
    /// A second definition with an ID already taken.
    Duplicate {
        /// The kind.
        kind: ContentKind,
        /// The ID's number.
        id: u32,
    },
    /// No grid file for the client map a map uses.
    MissingGrid(MapId),
    /// The grid file is not a grid.
    Grid(GridError),
    /// A reference to a map the content does not define.
    UnknownMap(MapId),
    /// A cell outside its map's grid.
    OutsideGrid {
        /// The map.
        map: MapId,
        /// The cell.
        cell: CellPos,
    },
    /// A cell a player must stand on is blocked.
    NotWalkable {
        /// The map.
        map: MapId,
        /// The cell.
        cell: CellPos,
    },
    /// A portal destination with one coordinate: both, or neither for a random cell.
    HalfDestination,
    /// A value that must be above zero is zero.
    Zero,
    /// The start or the safe place is on a map without the `base` flag, where positions are not saved: a character
    /// put there would come back to its previous saved place, or a new one would never be saved.
    NotBase(MapId),
    /// A map linked to itself.
    LinkedToItself,
    /// A map links to another that does not link back to it: a link is mutual.
    LinkNotMutual {
        /// The map that links.
        map: MapId,
        /// The map it names.
        linked: MapId,
    },
    /// A linked map without the `base` flag: only base maps' players hear each other.
    LinkedNotBase(MapId),
    /// A value that must be written is not.
    Missing,
    /// A starting item marked worn that is not worn (no slot), or a second worn one for the same class and slot.
    NotWorn(ItemVnum),
    /// A starting item marked worn that a new character of its class cannot wear by the equip rules.
    CannotStartWorn {
        /// The item.
        item: ItemVnum,
        /// The class it starts with.
        class: Class,
        /// The rule it fails: `class`, `level`, `hero level`, `job level` or `sex`.
        rule: &'static str,
    },
    /// More than one slot of the item holds.
    Stack {
        /// The item's stack.
        most: u16,
    },
    /// A definition of a large kind in a file of another thousands.
    WrongFile {
        /// Its ID's number.
        id: u32,
        /// The file it belongs in.
        file: String,
    },
    /// A reference to a definition the content does not hold.
    Unknown {
        /// The kind.
        kind: ContentKind,
        /// The ID's number.
        id: u32,
    },
    /// A `bcard` that is not a sub-type of the client's table.
    BCard(String),
    /// A slot the decode table refuses (a value it types as an ID that is not one; an option code the game does not
    /// have): the decoder's message.
    Decode(String),
    /// More entries than the client has room for.
    TooMany {
        /// The most there may be.
        most: usize,
    },
    /// An effect slot number outside its row.
    Slot {
        /// The slot written.
        slot: u8,
        /// The row's last slot.
        most: u8,
    },
    /// A least value above its most.
    Inverted {
        /// The least.
        min: i64,
        /// The most.
        max: i64,
    },
    /// A wearable item without a slot.
    MissingSlot(ItemKind),
    /// A slot an item of this kind cannot be worn in (or any slot for a kind that is not worn).
    SlotNotForKind {
        /// The item's kind.
        kind: ItemKind,
        /// The slot written.
        slot: EquipSlot,
    },
    /// A field an item of this kind does not have.
    NotForKind(ItemKind),
    /// `upgrade_of` on a skill that is not an upgrade.
    NotForSkill,
    /// A line of a text file that is not `<number>\t<text>`.
    TextLine,
    /// A text a definition names that `uk` does not have (every other language falls back to `uk`).
    MissingText(ids::TextKey),
    /// A name used twice where names are unique.
    DuplicateName(String),
    /// A name that names nothing.
    UnknownName(String),
    /// A shell option listed in a category of a grade it has no range for.
    NoRange {
        /// The option's code.
        option: u32,
    },
    /// A rune without values, or with second values of another length than its first values.
    Tiers {
        /// The rune's number.
        id: u32,
        /// How many first values it has.
        tiers: u8,
    },
    /// A draw that cannot draw: every weight is 0.
    NoDraw,
    /// A list of weights of another length than its options.
    Weights {
        /// How many weights.
        weights: usize,
        /// How many options.
        options: usize,
    },
    /// `classes.toml` without the constants of a class.
    MissingClass(Class),
    /// A specialist skill whose `upgrade_type` is the morph of no specialist card of its kind (player or partner).
    NoCard {
        /// The morph it names.
        morph: u16,
    },
    /// A chance in percent outside 1–100.
    Chance(u32),
    /// Rates that share one roll summing above 10,000 (the unit of the economy tables).
    Rates {
        /// Their sum.
        sum: u32,
    },
    /// A placement whose ID another placement of its kind already has (in this file or another map's).
    DuplicateSpawn(ids::SpawnId),
    /// A map drop that lists no map, or a map twice.
    MapList(u32),
    /// A number outside the range the server takes for it.
    OutOfRange {
        /// The number written.
        value: i64,
        /// The least taken.
        least: i64,
        /// The most taken.
        most: i64,
    },
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(kind) => write!(f, "cannot be read: {kind}"),
            Self::Format { found: Some(found) } => write!(
                f,
                "this server reads content format {FORMAT}; the content says format {found}"
            ),
            Self::Format { found: None } => write!(
                f,
                "this server reads content format {FORMAT}: the content needs content.toml with `format = {FORMAT}`"
            ),
            Self::BadPath => f.write_str("is not a relative path inside the content folder"),
            Self::Syntax(message) => write!(f, "{}", message.trim_end()),
            Self::UnexpectedFile => f.write_str("is not a file of this folder's kind"),
            Self::MissingWorld => f.write_str("the content has no world settings (world.toml)"),
            Self::Duplicate { kind, id } => write!(f, "{} {id} is defined twice", kind.name()),
            Self::MissingGrid(map) => write!(f, "there is no grid for client map {map} (grids/{map}.bin)"),
            Self::Grid(error) => write!(f, "{error}"),
            Self::UnknownMap(map) => write!(f, "there is no map {map}"),
            Self::OutsideGrid { map, cell } => write!(f, "cell {cell} is outside the grid of map {map}"),
            Self::NotWalkable { map, cell } => write!(f, "cell {cell} of map {map} is not walkable"),
            Self::HalfDestination => {
                f.write_str("a destination has both to_x and to_y, or neither (a random walkable cell)")
            }
            Self::Zero => f.write_str("must be above zero"),
            Self::NotBase(map) => write!(
                f,
                "map {map} is not a base map (flag `base`): positions there are not saved"
            ),
            Self::LinkedToItself => f.write_str("a map cannot be linked to itself"),
            Self::LinkNotMutual { map, linked } => {
                write!(f, "map {map} is linked to map {linked}, which does not link back to it")
            }
            Self::LinkedNotBase(map) => write!(
                f,
                "map {map} is not a base map (flag `base`): only base maps are linked"
            ),
            Self::Missing => f.write_str("is required"),
            Self::NotWorn(item) => write!(
                f,
                "item {} cannot start worn: it has no slot, or the class already starts with an item worn in its slot",
                item.get()
            ),
            Self::CannotStartWorn { item, class, rule } => write!(
                f,
                "item {} cannot start worn by a new {}: its {rule} rule refuses it",
                item.get(),
                crate::kinds::names::class_name(*class)
            ),
            Self::Stack { most } => write!(f, "is more than the item's stack of {most}"),
            Self::WrongFile { id, file } => write!(f, "ID {id} belongs in {file}"),
            Self::Unknown { kind, id } => write!(f, "there is no {} {id}", kind.name()),
            Self::BCard(text) => write!(
                f,
                "`{text}` is not a BCard of the client: `<type>.<sub-type>`, type 1-132, sub-type 1-5 (1 for type 132)"
            ),
            Self::Decode(message) => f.write_str(message),
            Self::TooMany { most } => write!(f, "has more than {most} entries"),
            Self::Slot { slot, most } => write!(f, "slot {slot} is not a slot of this row (1-{most}, each once)"),
            Self::Inverted { min, max } => write!(f, "the least value {min} is above the most {max}"),
            Self::MissingSlot(kind) => write!(f, "an item of kind `{}` is worn: it needs a slot", kind.name()),
            Self::SlotNotForKind { kind, slot } => {
                write!(
                    f,
                    "an item of kind `{}` cannot be worn in slot `{}`",
                    kind.name(),
                    slot.name()
                )
            }
            Self::NotForKind(kind) => write!(f, "an item of kind `{}` does not have this field", kind.name()),
            Self::NotForSkill => f.write_str("only a skill of kind `upgrade` names the skill it upgrades"),
            Self::TextLine => f.write_str("is not a text line: `<number>`, a tab, then the text"),
            Self::MissingText(key) => write!(f, "text {key} is missing in uk"),
            Self::DuplicateName(name) => write!(f, "`{name}` is defined twice"),
            Self::UnknownName(name) => write!(f, "nothing is named `{name}`"),
            Self::NoRange { option } => write!(f, "shell option {option} has no range at the category's grade"),
            Self::Tiers { id, tiers } => write!(
                f,
                "rune {id} has {tiers} first values: it needs at least one, and as many second values, if any"
            ),
            Self::NoDraw => f.write_str("cannot draw: every weight is 0"),
            Self::Weights { weights, options } => write!(f, "{weights} weights for {options} options"),
            Self::MissingClass(class) => write!(f, "the constants of class {} are missing", crate::class_name(*class)),
            Self::NoCard { morph } => write!(f, "no specialist card of its kind has morph {morph}"),
            Self::Chance(chance) => write!(f, "a chance of {chance} %; a chance is 1 to 100"),
            Self::Rates { sum } => write!(f, "rates summing to {sum}, above 10000"),
            Self::DuplicateSpawn(id) => write!(f, "spawn {id} is defined twice"),
            Self::MapList(id) => write!(f, "map drop {id} must list at least one map, each once"),
            Self::OutOfRange { value, least, most } => write!(f, "{value} is outside {least} to {most}"),
        }
    }
}

/// One thing wrong with content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Where.
    pub location: Location,
    /// Why.
    pub reason: Reason,
}

impl Problem {
    /// A problem at a place.
    #[must_use]
    pub fn new(location: Location, reason: Reason) -> Self {
        Self { location, reason }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.location, self.reason)
    }
}

/// Content that was refused, with every problem found (not only the first): those of reading the files (the format
/// first, alone when it is wrong; then the world settings, maps, portals and grids, each in path order), then those of
/// maps, portals and the world settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    problems: Vec<Problem>,
}

impl Refused {
    /// Refused for these problems; there is at least one.
    pub fn new(problems: Vec<Problem>) -> Self {
        debug_assert!(!problems.is_empty());
        Self { problems }
    }

    /// Every problem.
    #[must_use]
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.problems.len();
        let plural = if count == 1 { "" } else { "s" };
        write!(f, "the content is refused ({count} problem{plural}):")?;
        for problem in &self.problems {
            write!(f, "\n  {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Refused {}
