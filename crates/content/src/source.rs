//! [`Source`]: every file a content version was built from; [`ChangeSet`]: whole files changed, added or removed
//! (`docs/spec/content/reload.md` §1, decision D35).
//!
//! Paths are relative to the content root, `/` between folders (`maps/town.toml`), the same on every machine; maps of
//! paths iterate in byte order, so everything built from them is deterministic.

use crate::chunk::{Chunk, IDS_PER_FILE, NumberedId};
use crate::grid::{Grid, GridError};
use crate::kinds::bazaar::{BazaarRules, BazaarRulesDoc};
use crate::kinds::card::{CardDef, CardFile};
use crate::kinds::class::{Classes, ClassesDoc};
use crate::kinds::companion::{Companions, CompanionsDoc};
use crate::kinds::dialog::{Dialogs, DialogsDoc};
use crate::kinds::drop::{MapDrops, MapDropsDoc, MonsterDrops, MonsterDropsFile};
use crate::kinds::family::{FamilyRules, FamilyRulesDoc};
use crate::kinds::format::{FORMAT, FormatDoc};
use crate::kinds::formula::{Formula, FormulaDoc};
use crate::kinds::item::{ItemDef, ItemFile};
use crate::kinds::map::MapDoc;
use crate::kinds::monster::{MonsterDef, MonsterFile};
use crate::kinds::portal::PortalDoc;
use crate::kinds::progression::{Progression, ProgressionDoc};
use crate::kinds::recipe::{Recipes, RecipesDoc};
use crate::kinds::rules::{UpgradeRules, UpgradeRulesDoc};
use crate::kinds::shop::{MapShops, ShopFileDoc};
use crate::kinds::skill::{SkillDef, SkillFile};
use crate::kinds::social::{SocialRules, SocialRulesDoc};
use crate::kinds::spawn::{MapSpawns, SpawnFile};
use crate::kinds::specialist::{Specialists, SpecialistsDoc};
use crate::kinds::text::{Lang, Templates, TemplatesDoc, TextChunk};
use crate::kinds::upgrade::{Cellons, CellonsDoc, Runes, RunesDoc, Shells, ShellsDoc, Tattoos, TattoosDoc};
use crate::kinds::world::WorldDoc;
use crate::problem::Located;
use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use crate::table::Definition;
use core::fmt;
use effects::Coverage;
use ids::{MapId, TextTable};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, OnceLock};
use toml::Spanned;

/// The file that names the content format.
pub const FORMAT_FILE: &str = "content.toml";
/// The world settings file.
pub const WORLD_FILE: &str = "world.toml";
/// The folder of map documents.
pub const MAPS_FOLDER: &str = "maps";
/// The folder of portal documents.
pub const PORTALS_FOLDER: &str = "portals";
/// The folder of grids.
pub const GRIDS_FOLDER: &str = "grids";
/// The extension of a grid file.
pub const GRID_EXTENSION: &str = "bin";
/// The extension of a document.
const DOCUMENT_EXTENSION: &str = ".toml";
/// The folder of item documents, one file per thousand IDs (`items/00.toml`).
pub const ITEMS_FOLDER: &str = "items";
/// The folder of buff card documents, one file per thousand IDs.
pub const CARDS_FOLDER: &str = "cards";
/// The folder of skill documents, one file per thousand IDs.
pub const SKILLS_FOLDER: &str = "skills";
/// The folder of monster documents, one file per thousand IDs.
pub const MONSTERS_FOLDER: &str = "monsters";
/// The folder of texts: `texts/<lang>/<table>.txt`.
pub const TEXTS_FOLDER: &str = "texts";
/// The extension of a text file.
pub const TEXT_EXTENSION: &str = "txt";
/// The BCard templates: the text keys and value format of each sub-type.
pub const TEMPLATES_FILE: &str = "bcards.toml";
/// The folder of the upgrade files.
pub const UPGRADES_FOLDER: &str = "upgrades";
/// The shell options and draw tables.
pub const SHELLS_FILE: &str = "upgrades/shells.toml";
/// The carved runes.
pub const RUNES_FILE: &str = "upgrades/runes.toml";
/// The cellon options.
pub const CELLONS_FILE: &str = "upgrades/cellons.toml";
/// The tattoo designs.
pub const TATTOOS_FILE: &str = "upgrades/tattoos.toml";
/// The class constants.
pub const CLASSES_FILE: &str = "classes.toml";
/// The damage pipeline's constants and switches.
pub const FORMULA_FILE: &str = "formula.toml";
/// The folder of placements: `spawns/<map>.toml`, one file per map.
pub const SPAWNS_FOLDER: &str = "spawns";
/// The folder of drop lists.
pub const DROPS_FOLDER: &str = "drops";
/// The folder of monster drop lists, one file per thousand monster vnums (`drops/monsters/00.toml`).
pub const MONSTER_DROPS_FOLDER: &str = "drops/monsters";
/// The map drops.
pub const MAP_DROPS_FILE: &str = "drops/maps.toml";
/// The progression tables and constants.
pub const PROGRESSION_FILE: &str = "progression.toml";
/// The specialist cards' rules and tables (format 4).
pub const SPECIALISTS_FILE: &str = "specialists.toml";
/// The companions' rules and tables (format 4).
pub const COMPANIONS_FILE: &str = "companions.toml";
/// What each NPC dialog's buttons send (format 5).
pub const DIALOGS_FILE: &str = "dialogs.toml";
/// The folder of NPC shops: `shops/<map>.toml`, one file per map (format 5).
pub const SHOPS_FOLDER: &str = "shops";
/// Crafting recipes (format 5).
pub const RECIPES_FILE: &str = "recipes.toml";
/// The equipment upgrade rules (format 5).
pub const EQUIPMENT_FILE: &str = "upgrades/equipment.toml";
/// Chat, groups, friends and notes (format 6).
pub const SOCIAL_FILE: &str = "social.toml";
/// Families (format 6).
pub const FAMILIES_FILE: &str = "families.toml";
/// NosBazaar (format 6).
pub const BAZAAR_FILE: &str = "bazaar.toml";

/// The path of the shops file of a map: `shops/<map>.toml`, the map's number without leading zeros.
#[must_use]
pub fn shops_path(map: MapId) -> String {
    format!("{SHOPS_FOLDER}/{map}{DOCUMENT_EXTENSION}")
}

/// The path of the placements file of a map: `spawns/<map>.toml`, the map's number without leading zeros.
#[must_use]
pub fn spawns_path(map: MapId) -> String {
    format!("{SPAWNS_FOLDER}/{map}{DOCUMENT_EXTENSION}")
}

/// The path of the file of a large kind's folder that holds `id`: `items/13.toml` for item 13,042.
#[must_use]
pub fn chunk_path(folder: &str, thousand: u32) -> String {
    format!("{folder}/{thousand:02}{DOCUMENT_EXTENSION}")
}

/// What a path of a content folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileKind {
    /// `content.toml`.
    Format,
    /// `world.toml`.
    World,
    /// `maps/<name>.toml`.
    Maps,
    /// `portals/<name>.toml`.
    Portals,
    /// `grids/<n>.bin`: the grid of client map `n`.
    Grid(MapId),
    /// `items/<nn>.toml`: the items of a thousands.
    Items(u32),
    /// `cards/<nn>.toml`: the buff cards of a thousands.
    Cards(u32),
    /// `skills/<nn>.toml`: the skills of a thousands.
    Skills(u32),
    /// `monsters/<nn>.toml`: the monsters of a thousands.
    Monsters(u32),
    /// `upgrades/shells.toml`.
    Shells,
    /// `upgrades/runes.toml`.
    Runes,
    /// `upgrades/cellons.toml`.
    Cellons,
    /// `upgrades/tattoos.toml`.
    Tattoos,
    /// `classes.toml`.
    Classes,
    /// `spawns/<map>.toml`: the placements of a map.
    Spawns(MapId),
    /// `drops/monsters/<nn>.toml`: the drop lists of a thousands of monsters.
    MonsterDrops(u32),
    /// `drops/maps.toml`.
    MapDrops,
    /// `progression.toml`.
    Progression,
    /// `specialists.toml`.
    Specialists,
    /// `companions.toml`.
    Companions,
    /// `dialogs.toml`.
    Dialogs,
    /// `shops/<map>.toml`: the shops of a map's NPCs.
    Shops(MapId),
    /// `recipes.toml`.
    Recipes,
    /// `upgrades/equipment.toml`.
    UpgradeRules,
    /// `social.toml`.
    SocialRules,
    /// `families.toml`.
    FamilyRules,
    /// `bazaar.toml`.
    BazaarRules,
    /// `formula.toml`.
    Formula,
    /// `bcards.toml`.
    Templates,
    /// `texts/<lang>/<table>.txt`.
    Text(Lang, TextTable),
    /// Another file in a content folder (another extension, a badly named grid or thousands file, a subfolder's
    /// file, an unknown upgrade file).
    Unexpected,
    /// Not part of the content: another entry of the root (a README, `drawings/`), or a hidden name (`.` first).
    Other,
    /// Not a relative path inside the content folder (empty, absolute, `.` or `..`, a backslash).
    Bad,
}

impl FileKind {
    /// The kind of a path.
    pub fn of(path: &str) -> Self {
        let valid = !path.is_empty()
            && !path.contains('\\')
            && path
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..");
        if !valid {
            return Self::Bad;
        }
        match path {
            FORMAT_FILE => return Self::Format,
            WORLD_FILE => return Self::World,
            CLASSES_FILE => return Self::Classes,
            FORMULA_FILE => return Self::Formula,
            TEMPLATES_FILE => return Self::Templates,
            SHELLS_FILE => return Self::Shells,
            RUNES_FILE => return Self::Runes,
            CELLONS_FILE => return Self::Cellons,
            TATTOOS_FILE => return Self::Tattoos,
            MAP_DROPS_FILE => return Self::MapDrops,
            PROGRESSION_FILE => return Self::Progression,
            SPECIALISTS_FILE => return Self::Specialists,
            COMPANIONS_FILE => return Self::Companions,
            DIALOGS_FILE => return Self::Dialogs,
            RECIPES_FILE => return Self::Recipes,
            EQUIPMENT_FILE => return Self::UpgradeRules,
            SOCIAL_FILE => return Self::SocialRules,
            FAMILIES_FILE => return Self::FamilyRules,
            BAZAAR_FILE => return Self::BazaarRules,
            _ => {}
        }
        let Some((folder, name)) = path.split_once('/') else {
            return Self::Other;
        };
        // A hidden file or folder at any depth is not content, as a folder load does not list it.
        if name.split('/').any(|part| part.starts_with('.')) {
            return Self::Other;
        }
        let nested = name.contains('/');
        if folder == DROPS_FOLDER {
            return match name.split_once('/') {
                Some(("monsters", file)) if !file.contains('/') => {
                    thousand_number(file).map_or(Self::Unexpected, Self::MonsterDrops)
                }
                _ => Self::Unexpected,
            };
        }
        match folder {
            MAPS_FOLDER if !nested && name.ends_with(DOCUMENT_EXTENSION) => Self::Maps,
            PORTALS_FOLDER if !nested && name.ends_with(DOCUMENT_EXTENSION) => Self::Portals,
            GRIDS_FOLDER if !nested => grid_number(name).map_or(Self::Unexpected, Self::Grid),
            ITEMS_FOLDER if !nested => thousand_number(name).map_or(Self::Unexpected, Self::Items),
            CARDS_FOLDER if !nested => thousand_number(name).map_or(Self::Unexpected, Self::Cards),
            SKILLS_FOLDER if !nested => thousand_number(name).map_or(Self::Unexpected, Self::Skills),
            MONSTERS_FOLDER if !nested => thousand_number(name).map_or(Self::Unexpected, Self::Monsters),
            SPAWNS_FOLDER if !nested => spawn_number(name).map_or(Self::Unexpected, Self::Spawns),
            SHOPS_FOLDER if !nested => spawn_number(name).map_or(Self::Unexpected, Self::Shops),
            TEXTS_FOLDER => text_file(name).map_or(Self::Unexpected, |(lang, table)| Self::Text(lang, table)),
            MAPS_FOLDER | PORTALS_FOLDER | GRIDS_FOLDER | ITEMS_FOLDER | CARDS_FOLDER | SKILLS_FOLDER
            | MONSTERS_FOLDER | UPGRADES_FOLDER | SPAWNS_FOLDER | SHOPS_FOLDER => Self::Unexpected,
            _ => Self::Other,
        }
    }
}

/// The order of problems across files: the format, the world, then the files of maps, portals and grids (of any
/// kind: a wrong file of `maps/` comes with the maps), then the game data (items, monsters, upgrades, classes), then
/// the server data (spawns, drops, progression, specialists, companions, dialogs, shops, recipes), then anything
/// else.
pub(crate) fn rank(path: &str) -> u8 {
    let folder = path.split_once('/').map_or(path, |(folder, _)| folder);
    match folder {
        FORMAT_FILE => 0,
        WORLD_FILE => 1,
        MAPS_FOLDER => 2,
        PORTALS_FOLDER => 3,
        GRIDS_FOLDER => 4,
        ITEMS_FOLDER => 5,
        CARDS_FOLDER => 6,
        SKILLS_FOLDER => 7,
        MONSTERS_FOLDER => 8,
        UPGRADES_FOLDER => 9,
        CLASSES_FILE | FORMULA_FILE => 10,
        TEMPLATES_FILE => 11,
        TEXTS_FOLDER => 12,
        SPAWNS_FOLDER => 13,
        DROPS_FOLDER => 14,
        PROGRESSION_FILE => 15,
        SPECIALISTS_FILE => 16,
        COMPANIONS_FILE => 17,
        DIALOGS_FILE => 18,
        SHOPS_FOLDER => 19,
        RECIPES_FILE => 20,
        SOCIAL_FILE | FAMILIES_FILE | BAZAAR_FILE => 21,
        _ => 22,
    }
}

/// The language and table a text file is named for: `<lang>/<table>.txt`.
fn text_file(name: &str) -> Option<(Lang, TextTable)> {
    let (lang, file) = name.split_once('/')?;
    let table = file.strip_suffix(TEXT_EXTENSION)?.strip_suffix('.')?;
    Some((Lang::from_code(lang)?, TextTable::from_name(table)?))
}

/// The path of the text file of a language and table.
#[must_use]
pub fn text_path(lang: Lang, table: TextTable) -> String {
    format!("{TEXTS_FOLDER}/{}/{}.{TEXT_EXTENSION}", lang.code(), table.name())
}

/// The thousands a file of a large kind is named for: `<nn>.toml`, `nn` the thousands in decimal with at least two
/// digits (`00.toml`, `13.toml`, `100.toml`).
fn thousand_number(name: &str) -> Option<u32> {
    let stem = name.strip_suffix(DOCUMENT_EXTENSION)?;
    let number: u32 = stem
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| stem.parse().ok())
        .flatten()?;
    (format!("{number:02}") == stem && number <= u32::MAX / IDS_PER_FILE).then_some(number)
}

/// The client map a grid file is named for: `<n>.bin`, `n` a map number written without leading zeros.
fn grid_number(name: &str) -> Option<MapId> {
    let stem = name.strip_suffix(GRID_EXTENSION)?.strip_suffix('.')?;
    let canonical =
        !stem.is_empty() && stem.bytes().all(|byte| byte.is_ascii_digit()) && (stem == "0" || !stem.starts_with('0'));
    canonical.then(|| stem.parse().ok().map(MapId::new)).flatten()
}

/// The map a placements file is named for: `<n>.toml`, `n` a map number written without leading zeros.
fn spawn_number(name: &str) -> Option<MapId> {
    let stem = name.strip_suffix(DOCUMENT_EXTENSION)?;
    let canonical =
        !stem.is_empty() && stem.bytes().all(|byte| byte.is_ascii_digit()) && (stem == "0" || !stem.starts_with('0'));
    canonical.then(|| stem.parse().ok().map(MapId::new)).flatten()
}

/// The path of the grid file of a client map.
#[must_use]
pub fn grid_path(client_map: MapId) -> String {
    format!("{GRIDS_FOLDER}/{client_map}.{GRID_EXTENSION}")
}

/// A file of map documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapFile {
    #[serde(default)]
    map: Vec<Spanned<MapDoc>>,
}

/// A file of portal documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PortalFile {
    #[serde(default)]
    portal: Vec<Spanned<PortalDoc>>,
}

/// A file of a version's source: its bytes, and what they were read as. Shared by every version whose file has the
/// same bytes, so a document is parsed once while its file does not change.
#[derive(Debug)]
pub(crate) struct SourceFile {
    pub bytes: Arc<[u8]>,
    pub parsed: Parsed,
}

/// What a file was read as.
#[derive(Debug)]
pub(crate) enum Parsed {
    /// `content.toml`, of the format this server reads.
    Format,
    /// `world.toml` (boxed: the largest document by far).
    World(Box<Located<WorldDoc>>),
    /// A file of map documents, in file order.
    Maps(Box<[Located<MapDoc>]>),
    /// A file of portal documents, in file order.
    Portals(Box<[Located<PortalDoc>]>),
    /// A grid file, read the first time a map uses it (a grid no map uses is never read: `format.md` §1).
    Grid(OnceLock<Result<Arc<Grid>, GridError>>),
    /// A file of items: its chunk (D58).
    Items(Arc<Chunk<ItemDef>>),
    /// A file of buff cards: its chunk.
    Cards(Arc<Chunk<CardDef>>),
    /// A file of skills: its chunk.
    Skills(Arc<Chunk<SkillDef>>),
    /// A file of monsters: its chunk.
    Monsters(Arc<Chunk<MonsterDef>>),
    /// `upgrades/shells.toml`, checked alone.
    Shells(Arc<Shells>),
    /// `upgrades/runes.toml`, checked alone.
    Runes(Arc<Runes>),
    /// `upgrades/cellons.toml`, checked alone.
    Cellons(Arc<Cellons>),
    /// `upgrades/tattoos.toml`, checked alone.
    Tattoos(Arc<Tattoos>),
    /// `classes.toml`, checked alone.
    Classes(Arc<Classes>),
    /// A placements file, checked alone.
    Spawns(Arc<MapSpawns>),
    /// A file of monster drop lists: its chunk.
    MonsterDrops(Arc<Chunk<MonsterDrops>>),
    /// `drops/maps.toml`, checked alone.
    MapDrops(Arc<MapDrops>),
    /// `progression.toml`, checked alone.
    Progression(Arc<Progression>),
    /// `specialists.toml`, checked alone.
    Specialists(Arc<Specialists>),
    /// `companions.toml`, checked alone.
    Companions(Arc<Companions>),
    /// `dialogs.toml`, checked alone.
    Dialogs(Arc<Dialogs>),
    /// A shops file, checked alone.
    Shops(Arc<MapShops>),
    /// `recipes.toml`, checked alone.
    Recipes(Arc<Recipes>),
    /// `upgrades/equipment.toml`, checked alone.
    UpgradeRules(Arc<UpgradeRules>),
    /// `social.toml`, checked alone.
    SocialRules(Arc<SocialRules>),
    /// `families.toml`, checked alone.
    FamilyRules(Arc<FamilyRules>),
    /// `bazaar.toml`, checked alone.
    BazaarRules(Arc<BazaarRules>),
    /// `formula.toml`, checked alone.
    Formula(Arc<Formula>),
    /// `bcards.toml`, checked alone.
    Templates(Arc<Templates>),
    /// A text file: its index over its bytes.
    Text(Lang, TextTable, Arc<TextChunk>),
}

impl SourceFile {
    /// Reads a file of a known kind, or lists why it is refused. A grid is only kept: it is read when a map uses it.
    pub fn read(path: &str, kind: FileKind, bytes: Arc<[u8]>) -> Result<Self, Vec<Problem>> {
        let parsed = match kind {
            FileKind::Grid(_) => Parsed::Grid(OnceLock::new()),
            FileKind::Format => {
                read_format(path, &bytes)?;
                Parsed::Format
            }
            FileKind::World => {
                let (_, doc) = document::<WorldDoc>(path, &bytes)?;
                Parsed::World(Box::new(Located {
                    location: Location::file(path),
                    doc,
                }))
            }
            FileKind::Maps => {
                let (text, file) = document::<MapFile>(path, &bytes)?;
                let mut lines = Lines::new(text);
                Parsed::Maps(file.map.into_iter().map(|map| located(path, &mut lines, map)).collect())
            }
            FileKind::Portals => {
                let (text, file) = document::<PortalFile>(path, &bytes)?;
                let mut lines = Lines::new(text);
                Parsed::Portals(
                    file.portal
                        .into_iter()
                        .map(|portal| located(path, &mut lines, portal))
                        .collect(),
                )
            }
            FileKind::Items(thousand) => {
                let (text, file) = document::<ItemFile>(path, &bytes)?;
                Parsed::Items(chunk(
                    path,
                    text,
                    thousand,
                    ContentKind::Item,
                    file.item,
                    |doc| doc.id,
                    ItemDef::check,
                )?)
            }
            FileKind::Cards(thousand) => {
                let (text, file) = document::<CardFile>(path, &bytes)?;
                Parsed::Cards(chunk(
                    path,
                    text,
                    thousand,
                    ContentKind::Card,
                    file.card,
                    |doc| u32::from(doc.id),
                    CardDef::check,
                )?)
            }
            FileKind::Skills(thousand) => {
                let (text, file) = document::<SkillFile>(path, &bytes)?;
                Parsed::Skills(chunk(
                    path,
                    text,
                    thousand,
                    ContentKind::Skill,
                    file.skill,
                    |doc| u32::from(doc.id),
                    SkillDef::check,
                )?)
            }
            FileKind::Templates => Parsed::Templates(single::<TemplatesDoc, _>(path, &bytes, Templates::check)?),
            FileKind::Text(lang, table) => {
                Parsed::Text(lang, table, Arc::new(TextChunk::read(path, Arc::clone(&bytes))?))
            }
            FileKind::Monsters(thousand) => {
                let (text, file) = document::<MonsterFile>(path, &bytes)?;
                Parsed::Monsters(chunk(
                    path,
                    text,
                    thousand,
                    ContentKind::Monster,
                    file.monster,
                    |doc| doc.id,
                    MonsterDef::check,
                )?)
            }
            FileKind::Shells => Parsed::Shells(single::<ShellsDoc, _>(path, &bytes, Shells::check)?),
            FileKind::Runes => Parsed::Runes(single::<RunesDoc, _>(path, &bytes, Runes::check)?),
            FileKind::Cellons => Parsed::Cellons(single::<CellonsDoc, _>(path, &bytes, Cellons::check)?),
            FileKind::Tattoos => Parsed::Tattoos(single::<TattoosDoc, _>(path, &bytes, Tattoos::check)?),
            FileKind::Classes => Parsed::Classes(single::<ClassesDoc, _>(path, &bytes, Classes::check)?),
            FileKind::Spawns(map) => {
                let (text, file) = document::<SpawnFile>(path, &bytes)?;
                let mut lines = Lines::new(text);
                let monsters = file
                    .monster
                    .into_iter()
                    .map(|entry| located(path, &mut lines, entry))
                    .collect();
                let npcs = file
                    .npc
                    .into_iter()
                    .map(|entry| located(path, &mut lines, entry))
                    .collect();
                let mut problems = Vec::new();
                match MapSpawns::read(path, map, monsters, npcs, &mut problems) {
                    Some(spawns) => Parsed::Spawns(Arc::new(spawns)),
                    None => return Err(problems),
                }
            }
            FileKind::MonsterDrops(thousand) => {
                let (text, file) = document::<MonsterDropsFile>(path, &bytes)?;
                if file.chance_in == 0 {
                    return Err(vec![Problem::new(
                        Location::file(path).field("chance_in"),
                        Reason::Zero,
                    )]);
                }
                let chance_in = file.chance_in;
                Parsed::MonsterDrops(chunk(
                    path,
                    text,
                    thousand,
                    ContentKind::Drop,
                    file.monster,
                    |doc| doc.id,
                    |doc, location, coverage, problems| {
                        MonsterDrops::check(doc, chance_in, location, coverage, problems)
                    },
                )?)
            }
            FileKind::MapDrops => Parsed::MapDrops(single::<MapDropsDoc, _>(path, &bytes, MapDrops::check)?),
            FileKind::Progression => {
                Parsed::Progression(single::<ProgressionDoc, _>(path, &bytes, Progression::check)?)
            }
            FileKind::Specialists => {
                Parsed::Specialists(single::<SpecialistsDoc, _>(path, &bytes, Specialists::check)?)
            }
            FileKind::Companions => Parsed::Companions(single::<CompanionsDoc, _>(path, &bytes, Companions::check)?),
            FileKind::Dialogs => Parsed::Dialogs(single::<DialogsDoc, _>(path, &bytes, Dialogs::check)?),
            FileKind::Shops(map) => {
                let (_, doc) = document::<ShopFileDoc>(path, &bytes)?;
                let mut problems = Vec::new();
                match MapShops::read(path, map, &doc, &mut problems) {
                    Some(shops) => Parsed::Shops(Arc::new(shops)),
                    None => return Err(problems),
                }
            }
            FileKind::Recipes => Parsed::Recipes(single::<RecipesDoc, _>(path, &bytes, Recipes::check)?),
            FileKind::UpgradeRules => {
                Parsed::UpgradeRules(single::<UpgradeRulesDoc, _>(path, &bytes, UpgradeRules::check)?)
            }
            FileKind::SocialRules => {
                Parsed::SocialRules(single::<SocialRulesDoc, _>(path, &bytes, SocialRules::check)?)
            }
            FileKind::FamilyRules => {
                Parsed::FamilyRules(single::<FamilyRulesDoc, _>(path, &bytes, FamilyRules::check)?)
            }
            FileKind::BazaarRules => {
                Parsed::BazaarRules(single::<BazaarRulesDoc, _>(path, &bytes, BazaarRules::check)?)
            }
            FileKind::Formula => Parsed::Formula(single::<FormulaDoc, _>(path, &bytes, Formula::check)?),
            FileKind::Unexpected | FileKind::Other => {
                return Err(vec![Problem::new(Location::file(path), Reason::UnexpectedFile)]);
            }
            FileKind::Bad => return Err(vec![Problem::new(Location::file(path), Reason::BadPath)]),
        };
        Ok(Self { bytes, parsed })
    }

    /// The grid of a grid file, read now if it was not yet.
    pub fn grid(&self) -> Option<&Result<Arc<Grid>, GridError>> {
        match &self.parsed {
            Parsed::Grid(grid) => Some(grid.get_or_init(|| Grid::from_file(Arc::clone(&self.bytes)).map(Arc::new))),
            _ => None,
        }
    }

    /// A rough count of the heap bytes its parsed documents hold (not its file's bytes), for the memory estimate.
    pub fn parsed_bytes(&self) -> usize {
        let per = |count: usize, size: usize| count * size;
        match &self.parsed {
            Parsed::Format => 0,
            Parsed::World(_) => size_of::<Located<WorldDoc>>(),
            Parsed::Maps(maps) => {
                per(maps.len(), size_of::<Located<MapDoc>>())
                    + maps
                        .iter()
                        .map(|map| map.doc.flags.len() + map.location.file.as_os_str().len())
                        .sum::<usize>()
            }
            Parsed::Portals(portals) => {
                per(portals.len(), size_of::<Located<PortalDoc>>())
                    + portals
                        .iter()
                        .map(|portal| portal.location.file.as_os_str().len())
                        .sum::<usize>()
            }
            Parsed::Grid(_)
            | Parsed::Items(_)
            | Parsed::Cards(_)
            | Parsed::Skills(_)
            | Parsed::Templates(_)
            | Parsed::Text(..)
            | Parsed::Monsters(_)
            | Parsed::Shells(_)
            | Parsed::Runes(_)
            | Parsed::Cellons(_)
            | Parsed::Tattoos(_)
            | Parsed::Classes(_)
            | Parsed::Spawns(_)
            | Parsed::MonsterDrops(_)
            | Parsed::MapDrops(_)
            | Parsed::Progression(_)
            | Parsed::Specialists(_)
            | Parsed::Companions(_)
            | Parsed::Dialogs(_)
            | Parsed::Shops(_)
            | Parsed::Recipes(_)
            | Parsed::UpgradeRules(_)
            | Parsed::SocialRules(_)
            | Parsed::FamilyRules(_)
            | Parsed::BazaarRules(_)
            | Parsed::Formula(_) => 0,
        }
    }

    /// The grid of a grid file, if a map has used it yet.
    pub fn grid_if_read(&self) -> Option<&Result<Arc<Grid>, GridError>> {
        match &self.parsed {
            Parsed::Grid(grid) => grid.get(),
            _ => None,
        }
    }
}

/// Checks `content.toml`: it parses, and names the format this server reads. Another number is one problem, not a
/// list of field problems (`format.md` §1).
fn read_format(path: &str, bytes: &[u8]) -> Result<(), Vec<Problem>> {
    let text = utf8(path, bytes)?;
    let table: toml::Table = toml::from_str(text).map_err(|error| vec![syntax(path, text, &error)])?;
    let found = table.get("format").and_then(toml::Value::as_integer);
    if found != Some(i64::from(FORMAT)) {
        let reason = Reason::Format { found };
        return Err(vec![Problem::new(Location::file(path).field("format"), reason)]);
    }
    toml::from_str::<FormatDoc>(text).map_err(|error| vec![syntax(path, text, &error)])?;
    Ok(())
}

/// The text of a document.
fn utf8<'b>(path: &str, bytes: &'b [u8]) -> Result<&'b str, Vec<Problem>> {
    core::str::from_utf8(bytes).map_err(|_| {
        vec![Problem::new(
            Location::file(path),
            Reason::Read(io::ErrorKind::InvalidData),
        )]
    })
}

/// A document parsed, or its syntax problem.
fn document<'b, T: DeserializeOwned>(path: &str, bytes: &'b [u8]) -> Result<(&'b str, T), Vec<Problem>> {
    let text = utf8(path, bytes)?;
    let doc = toml::from_str(text).map_err(|error| vec![syntax(path, text, &error)])?;
    Ok((text, doc))
}

/// The syntax problem of a document, at its line.
fn syntax(path: &str, text: &str, error: &toml::de::Error) -> Problem {
    let line = error.span().map(|span| line_of(text, span.start));
    Problem::new(Location::line(path, line), Reason::Syntax(error.message().to_owned()))
}

/// An entry of a document, with the line it starts on.
fn located<T>(path: &str, lines: &mut Lines<'_>, entry: Spanned<T>) -> Located<T> {
    let line = lines.at(entry.span().start);
    Located {
        location: Location::line(path, Some(line)),
        doc: entry.into_inner(),
    }
}

/// A one-document file read and checked alone into its table.
fn single<D: DeserializeOwned, T>(
    path: &str,
    bytes: &[u8],
    check: fn(&D, &Location, &mut Vec<Problem>) -> Option<T>,
) -> Result<Arc<T>, Vec<Problem>> {
    let (_, doc) = document::<D>(path, bytes)?;
    let mut problems = Vec::new();
    match check(&doc, &Location::file(path), &mut problems) {
        Some(table) if problems.is_empty() => Ok(Arc::new(table)),
        _ => Err(problems),
    }
}

/// The chunk of a file of a large kind: every entry checked alone, its ID once in the file and in the file's
/// thousands (`format.md` §3: an ID twice, a row in the wrong thousands file). An ID counts as seen as written
/// (`doc_id`), before its entry's check: a second entry of an ID whose first was refused is a duplicate too.
fn chunk<Doc, D: Definition + fmt::Debug>(
    path: &str,
    text: &str,
    thousand: u32,
    kind: ContentKind,
    entries: Vec<Spanned<Doc>>,
    doc_id: fn(&Doc) -> u32,
    check: impl Fn(&Doc, &Location, &mut Coverage, &mut Vec<Problem>) -> Option<D>,
) -> Result<Arc<Chunk<D>>, Vec<Problem>>
where
    D::Id: NumberedId,
{
    let mut problems = Vec::new();
    let mut coverage = Coverage::new();
    let mut rows: Vec<(D, u32)> = Vec::with_capacity(entries.len());
    let mut seen = std::collections::BTreeSet::new();
    let mut lines = Lines::new(text);
    for entry in entries {
        let Located { location, doc } = located(path, &mut lines, entry);
        let line = location.line.and_then(|line| u32::try_from(line).ok()).unwrap_or(0);
        let number = doc_id(&doc);
        if !seen.insert(number) {
            problems.push(Problem::new(
                location.field("id"),
                Reason::Duplicate { kind, id: number },
            ));
            continue;
        }
        let Some(def) = check(&doc, &location, &mut coverage, &mut problems) else {
            continue;
        };
        let id = def.id();
        if id.thousand() != thousand {
            let reason = Reason::WrongFile {
                id: number,
                file: chunk_path(path.rsplit_once('/').map_or(path, |(folder, _)| folder), id.thousand()),
            };
            problems.push(Problem::new(location.field("id"), reason));
        } else {
            rows.push((def, line));
        }
    }
    if problems.is_empty() {
        Ok(Arc::new(Chunk::new(path.into(), thousand, rows, coverage)))
    } else {
        Err(problems)
    }
}

/// The line, from 1, of a byte offset.
fn line_of(text: &str, offset: usize) -> usize {
    Lines::new(text).at(offset)
}

/// The lines of offsets met in file order: each counts on from the last, so a file's entries cost one pass over it,
/// not one each (a file of a thousand items is 400 KB).
struct Lines<'t> {
    text: &'t [u8],
    offset: usize,
    line: usize,
}

impl<'t> Lines<'t> {
    const fn new(text: &'t str) -> Self {
        Self {
            text: text.as_bytes(),
            offset: 0,
            line: 1,
        }
    }

    /// The line, from 1, of a byte offset; an offset before the last one counts again from the start.
    fn at(&mut self, offset: usize) -> usize {
        if offset < self.offset {
            *self = Self {
                offset: 0,
                line: 1,
                ..*self
            };
        }
        let end = offset.min(self.text.len());
        self.line += self
            .text
            .get(self.offset..end)
            .map_or(0, |between| between.iter().filter(|&&byte| byte == b'\n').count());
        self.offset = end;
        self.line
    }
}

/// Every file a content version was built from: path → bytes, each with what it was read as.
///
/// Files that are not content (`FileKind::Other`) are never in it. Two versions share every file whose bytes did not
/// change (the same `Arc`), and with it the parsed documents and the grid.
#[derive(Default)]
pub struct Source {
    files: BTreeMap<Arc<str>, Arc<SourceFile>>,
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Source").field("files", &self.files.len()).finish()
    }
}

impl Source {
    pub(crate) const fn from_files(files: BTreeMap<Arc<str>, Arc<SourceFile>>) -> Self {
        Self { files }
    }

    /// The same files, each `Arc` shared.
    pub(crate) fn share(&self) -> Self {
        Self {
            files: self.files.clone(),
        }
    }

    pub(crate) const fn entries(&self) -> &BTreeMap<Arc<str>, Arc<SourceFile>> {
        &self.files
    }

    /// Whether both hold the same paths with the same bytes.
    pub(crate) fn same_files(&self, other: &Self) -> bool {
        self.files.len() == other.files.len()
            && self
                .files
                .iter()
                .zip(&other.files)
                .all(|((path, file), (other_path, other_file))| {
                    path == other_path && same_bytes(&file.bytes, &other_file.bytes)
                })
    }

    /// How many files.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The bytes of a file.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<&Arc<[u8]>> {
        self.files.get(path).map(|file| &file.bytes)
    }

    /// The map documents of the file `path` as this source parsed them, when it holds that file with `bytes`.
    pub(crate) fn parsed_maps(&self, path: &str, bytes: &Arc<[u8]>) -> Option<&[Located<MapDoc>]> {
        match self.files.get(path) {
            Some(file) if same_bytes(&file.bytes, bytes) => match &file.parsed {
                Parsed::Maps(maps) => Some(maps),
                _ => None,
            },
            _ => None,
        }
    }

    /// Every file and its bytes, in path order.
    pub fn files(&self) -> impl Iterator<Item = (&str, &Arc<[u8]>)> {
        self.files.iter().map(|(path, file)| (&**path, &file.bytes))
    }

    /// The bytes of every file together.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.files.values().map(|file| file.bytes.len()).sum()
    }
}

/// Whole files changed, added (path → their bytes) or removed (path → `None`), atomic across kinds.
///
/// A change set comes from a folder ([`crate::read_folder`] gives every file; [`ChangeSet::relative_to`] keeps what
/// differs from a version), from files sent to the server (the development overlay), or from a rollback
/// ([`ChangeSet::between`] two versions' sources). [`crate::prepare`] applies it to a version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    files: BTreeMap<Arc<str>, Option<Arc<[u8]>>>,
}

impl ChangeSet {
    /// No change.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The file at `path` has these bytes (added or changed).
    pub fn write(&mut self, path: impl Into<Arc<str>>, bytes: impl Into<Arc<[u8]>>) -> &mut Self {
        self.files.insert(path.into(), Some(bytes.into()));
        self
    }

    /// The file at `path` is removed.
    pub fn remove(&mut self, path: impl Into<Arc<str>>) -> &mut Self {
        self.files.insert(path.into(), None);
        self
    }

    /// Takes back the change of a path: it does not change any more.
    pub(crate) fn forget(&mut self, path: &str) {
        self.files.remove(path);
    }

    /// Every change, owned.
    pub(crate) fn into_entries(self) -> impl Iterator<Item = (Arc<str>, Option<Arc<[u8]>>)> {
        self.files.into_iter()
    }

    /// The change of a path: its new bytes, `Some(None)` when it is removed, `None` when it does not change.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<Option<&Arc<[u8]>>> {
        self.files.get(path).map(Option::as_ref)
    }

    /// Every change in path order: the new bytes, or `None` for a removal.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Option<&Arc<[u8]>>)> {
        self.files.iter().map(|(path, bytes)| (&**path, bytes.as_ref()))
    }

    /// How many paths change.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether nothing changes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The bytes it writes, every file together.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.files.values().flatten().map(|bytes| bytes.len()).sum()
    }

    /// Lays `over` on top: each of its changes replaces this one's for the same path.
    pub fn layer(&mut self, over: &Self) -> &mut Self {
        for (path, bytes) in &over.files {
            self.files.insert(Arc::clone(path), bytes.clone());
        }
        self
    }

    /// Taking this change set as every file a folder holds (its writes; a removal means the file is not there), what
    /// differs from `source`: the files added or with other bytes, and a removal for every file of `source` not here.
    /// A removal of a path that is not a relative path inside the folder, or of a file of the wrong kind in one of its
    /// folders, is kept, so [`crate::prepare`] refuses it as it refuses such a write.
    #[must_use]
    pub fn relative_to(&self, source: &Source) -> Self {
        let mut changes = Self::new();
        for (path, bytes) in &self.files {
            let keep = match bytes {
                Some(bytes) => source.file(path).is_none_or(|old| !same_bytes(old, bytes)),
                None => matches!(FileKind::of(path), FileKind::Bad | FileKind::Unexpected),
            };
            if keep {
                changes.files.insert(Arc::clone(path), bytes.clone());
            }
        }
        for path in source.files.keys() {
            if self.files.get(path).is_none_or(Option::is_none) {
                changes.files.insert(Arc::clone(path), None);
            }
        }
        changes
    }

    /// What turns the files of `from` into those of `to` (a rollback): `to`'s bytes are shared, not copied.
    #[must_use]
    pub fn between(from: &Source, to: &Source) -> Self {
        let mut changes = Self::new();
        for (path, file) in &to.files {
            if from.file(path).is_none_or(|old| !same_bytes(old, &file.bytes)) {
                changes.files.insert(Arc::clone(path), Some(Arc::clone(&file.bytes)));
            }
        }
        for path in from.files.keys() {
            if !to.files.contains_key(path) {
                changes.files.insert(Arc::clone(path), None);
            }
        }
        changes
    }
}

/// Whether two files have the same bytes.
pub(crate) fn same_bytes(a: &Arc<[u8]>, b: &Arc<[u8]>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}
