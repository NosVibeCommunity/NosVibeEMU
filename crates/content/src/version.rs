//! [`Content`]: one immutable version of all game content (`docs/spec/content/reload.md` §1).

use crate::chunk::ChunkedTable;
use crate::data::{Data, DataDigests};
use crate::digest::{self, TableDigests};
use crate::index::{PortalsByMap, PortalsOn};
use crate::kinds::bazaar::BazaarRules;
use crate::kinds::card::CardDef;
use crate::kinds::class::Classes;
use crate::kinds::companion::Companions;
use crate::kinds::dialog::Dialogs;
use crate::kinds::drop::{MapDrops, MonsterDrops};
use crate::kinds::family::FamilyRules;
use crate::kinds::formula::Formula;
use crate::kinds::item::ItemDef;
use crate::kinds::map::MapDef;
use crate::kinds::monster::MonsterDef;
use crate::kinds::portal::PortalDef;
use crate::kinds::progression::Progression;
use crate::kinds::recipe::Recipes;
use crate::kinds::rules::UpgradeRules;
use crate::kinds::shop::Shops;
use crate::kinds::skill::SkillDef;
use crate::kinds::social::SocialRules;
use crate::kinds::spawn::Spawns;
use crate::kinds::specialist::Specialists;
use crate::kinds::text::Texts;
use crate::kinds::upgrade::{Cellons, Runes, Shells, TattooEffects, Tattoos};
use crate::kinds::world::WorldSettings;
use crate::reload::ContentKind;
use crate::source::Source;
use crate::table::{Same, Table};
use core::fmt;
use effects::Coverage;
use ids::{CardId, ItemVnum, MapId, MonsterVnum, PortalId, SkillVnum};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The number of a content version: 1 for the content a server starts with, one more for each committed change. A
/// rollback is a change too: it gets a new number (decision D43).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContentVersion(u64);

impl ContentVersion {
    /// The content a server starts with.
    pub const FIRST: Self = Self(1);

    /// The version of a number.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The version after this one.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

impl fmt::Display for ContentVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// One version of the content: its number, its digest, the files it was built from ([`Source`]), a table per kind and
/// the derived indexes, each table and index in an `Arc` that a later version shares when it is equal
/// ([`crate::prepare`]). Everything in it is checked ([`crate::Problem`] lists what is refused), immutable and not
/// `Clone`: code reads definitions by borrowing them for one step (through a [`crate::View`]) and keeps only their
/// IDs. Its debug text is its number and digest: what it holds is read through a view.
pub struct Content {
    version: ContentVersion,
    source: Source,
    maps: Arc<Table<MapDef>>,
    portals: Arc<Table<PortalDef>>,
    world: Arc<WorldSettings>,
    portals_by_map: Arc<PortalsByMap>,
    digests: TableDigests,
    data: Data,
    data_digests: DataDigests,
    /// [`Content::digest`], computed when the version is made, off the shard threads.
    digest: u64,
}

/// The parts [`Content::new`] puts together.
pub(crate) struct Parts {
    pub version: ContentVersion,
    pub source: Source,
    pub maps: Arc<Table<MapDef>>,
    pub portals: Arc<Table<PortalDef>>,
    pub world: Arc<WorldSettings>,
    pub portals_by_map: Arc<PortalsByMap>,
    pub digests: TableDigests,
    pub data: Data,
    pub data_digests: DataDigests,
}

impl fmt::Debug for Content {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Content")
            .field("version", &self.version)
            .field("digest", &format_args!("{:016x}", self.digest))
            .finish_non_exhaustive()
    }
}

impl Content {
    pub(crate) fn new(parts: Parts) -> Self {
        let Parts {
            version,
            source,
            maps,
            portals,
            world,
            portals_by_map,
            digests,
            data,
            data_digests,
        } = parts;
        Self {
            version,
            source,
            maps,
            portals,
            world,
            portals_by_map,
            digest: digest::version(&digests, &data_digests),
            digests,
            data,
            data_digests,
        }
    }

    /// Another version object of the same number holding the same files, tables and indexes (every `Arc` shared,
    /// nothing copied): for a host that starts the same content several times (the scenario runner's two runs) and
    /// must let each start's version go with that start, as [`crate::Versions`] lets released versions go.
    #[must_use]
    pub fn share(&self) -> Self {
        Self {
            version: self.version,
            source: self.source.share(),
            maps: Arc::clone(&self.maps),
            portals: Arc::clone(&self.portals),
            world: Arc::clone(&self.world),
            portals_by_map: Arc::clone(&self.portals_by_map),
            digests: self.digests,
            data: Data {
                items: Arc::clone(&self.data.items),
                cards: Arc::clone(&self.data.cards),
                skills: Arc::clone(&self.data.skills),
                monsters: Arc::clone(&self.data.monsters),
                shells: Arc::clone(&self.data.shells),
                runes: Arc::clone(&self.data.runes),
                cellons: Arc::clone(&self.data.cellons),
                tattoos: Arc::clone(&self.data.tattoos),
                classes: Arc::clone(&self.data.classes),
                formula: Arc::clone(&self.data.formula),
                texts: Arc::clone(&self.data.texts),
                spawns: Arc::clone(&self.data.spawns),
                drops: Arc::clone(&self.data.drops),
                map_drops: Arc::clone(&self.data.map_drops),
                progression: Arc::clone(&self.data.progression),
                specialists: Arc::clone(&self.data.specialists),
                companions: Arc::clone(&self.data.companions),
                dialogs: Arc::clone(&self.data.dialogs),
                shops: Arc::clone(&self.data.shops),
                recipes: Arc::clone(&self.data.recipes),
                upgrade_rules: Arc::clone(&self.data.upgrade_rules),
                social_rules: Arc::clone(&self.data.social_rules),
                family_rules: Arc::clone(&self.data.family_rules),
                bazaar_rules: Arc::clone(&self.data.bazaar_rules),
                coverage: Arc::clone(&self.data.coverage),
                tattoo_effects: Arc::clone(&self.data.tattoo_effects),
                gaps: Arc::clone(&self.data.gaps),
            },
            data_digests: self.data_digests,
            digest: self.digest,
        }
    }

    /// Its version.
    #[must_use]
    pub const fn version(&self) -> ContentVersion {
        self.version
    }

    /// The files it was built from.
    #[must_use]
    pub const fn source(&self) -> &Source {
        &self.source
    }

    /// Every map.
    #[must_use]
    pub fn maps(&self) -> &Table<MapDef> {
        &self.maps
    }

    /// A map.
    #[must_use]
    pub fn map(&self, id: MapId) -> Option<&MapDef> {
        self.maps.get(id)
    }

    /// Every portal, in ID order.
    #[must_use]
    pub fn portals(&self) -> &Table<PortalDef> {
        &self.portals
    }

    /// A portal.
    #[must_use]
    pub fn portal(&self, id: PortalId) -> Option<&PortalDef> {
        self.portals.get(id)
    }

    /// The portals that stand on a map, in ID order (the index [`PortalsByMap`]).
    #[must_use]
    pub fn portals_on(&self, map: MapId) -> PortalsOn<'_> {
        PortalsOn::new(&self.portals, self.portals_by_map.on(map))
    }

    /// The world settings.
    #[must_use]
    pub fn world(&self) -> &WorldSettings {
        &self.world
    }

    /// Every item, in ID order.
    #[must_use]
    pub fn items(&self) -> &ChunkedTable<ItemDef> {
        &self.data.items
    }

    /// An item.
    #[must_use]
    pub fn item(&self, id: ItemVnum) -> Option<&ItemDef> {
        self.data.items.get(id)
    }

    /// Every buff card, in ID order.
    #[must_use]
    pub fn cards(&self) -> &ChunkedTable<CardDef> {
        &self.data.cards
    }

    /// A buff card.
    #[must_use]
    pub fn card(&self, id: CardId) -> Option<&CardDef> {
        self.data.cards.get(id)
    }

    /// Every skill, in ID order.
    #[must_use]
    pub fn skills(&self) -> &ChunkedTable<SkillDef> {
        &self.data.skills
    }

    /// A skill.
    #[must_use]
    pub fn skill(&self, id: SkillVnum) -> Option<&SkillDef> {
        self.data.skills.get(id)
    }

    /// Every language's texts and the BCard templates.
    #[must_use]
    pub fn texts(&self) -> &Texts {
        &self.data.texts
    }

    /// The coverage report: how often the content's effect slots use each server id (items, cards, skills, monsters,
    /// runes), and what the decode table makes of each.
    #[must_use]
    pub fn coverage(&self) -> &Coverage {
        &self.data.coverage
    }

    /// What the definitions name and the content lacks (texts `uk` lacks, definitions effect slots name): reported,
    /// not refused (`docs/spec/content/format.md` §3, "Gaps").
    #[must_use]
    pub fn gaps(&self) -> &crate::data::Gaps {
        &self.data.gaps
    }

    /// Every monster and NPC, in ID order.
    #[must_use]
    pub fn monsters(&self) -> &ChunkedTable<MonsterDef> {
        &self.data.monsters
    }

    /// A monster or NPC.
    #[must_use]
    pub fn monster(&self, id: MonsterVnum) -> Option<&MonsterDef> {
        self.data.monsters.get(id)
    }

    /// The shell options and draw tables.
    #[must_use]
    pub fn shells(&self) -> &Shells {
        &self.data.shells
    }

    /// The carved runes.
    #[must_use]
    pub fn runes(&self) -> &Runes {
        &self.data.runes
    }

    /// The cellon options.
    #[must_use]
    pub fn cellons(&self) -> &Cellons {
        &self.data.cellons
    }

    /// The tattoo designs.
    #[must_use]
    pub fn tattoos(&self) -> &Tattoos {
        &self.data.tattoos
    }

    /// The tattoo skills' effect slots decoded as tattoos (passive while held, procs by cast type): what the stat sheet
    /// reads for a worn tattoo, rather than the skill's per-cast [`SkillDef::effects`].
    #[must_use]
    pub fn tattoo_effects(&self) -> &TattooEffects {
        &self.data.tattoo_effects
    }

    /// The class constants (none when the content has no `classes.toml`).
    #[must_use]
    pub fn classes(&self) -> &Classes {
        &self.data.classes
    }

    /// Every map's placements of monsters and NPCs.
    #[must_use]
    pub fn spawns(&self) -> &Spawns {
        &self.data.spawns
    }

    /// The monsters' drop lists, in vnum order.
    #[must_use]
    pub fn drops(&self) -> &ChunkedTable<MonsterDrops> {
        &self.data.drops
    }

    /// The map drops.
    #[must_use]
    pub fn map_drops(&self) -> &MapDrops {
        &self.data.map_drops
    }

    /// The progression tables and constants (empty when the content has no `progression.toml`).
    #[must_use]
    pub fn progression(&self) -> &Progression {
        &self.data.progression
    }

    /// The specialist cards' rules and tables (empty when the content has no `specialists.toml`).
    #[must_use]
    pub fn specialists(&self) -> &Specialists {
        &self.data.specialists
    }

    /// The companions' rules and tables (empty when the content has no `companions.toml`).
    #[must_use]
    pub fn companions(&self) -> &Companions {
        &self.data.companions
    }

    /// What each NPC dialog's buttons send (empty when the content has no `dialogs.toml`).
    #[must_use]
    pub fn dialogs(&self) -> &Dialogs {
        &self.data.dialogs
    }

    /// The NPC shops.
    #[must_use]
    pub fn shops(&self) -> &Shops {
        &self.data.shops
    }

    /// The crafting recipes (empty when the content has no `recipes.toml`).
    #[must_use]
    pub fn recipes(&self) -> &Recipes {
        &self.data.recipes
    }

    /// The equipment upgrade rules (empty when the content has no `upgrades/equipment.toml`).
    #[must_use]
    pub fn upgrade_rules(&self) -> &UpgradeRules {
        &self.data.upgrade_rules
    }

    /// Chat, groups, friends and notes (the official values when the content has no `social.toml`).
    #[must_use]
    pub fn social_rules(&self) -> &SocialRules {
        &self.data.social_rules
    }

    /// Families (the official values when the content has no `families.toml`).
    #[must_use]
    pub fn family_rules(&self) -> &FamilyRules {
        &self.data.family_rules
    }

    /// NosBazaar (the official values when the content has no `bazaar.toml`).
    #[must_use]
    pub fn bazaar_rules(&self) -> &BazaarRules {
        &self.data.bazaar_rules
    }

    /// The damage pipeline's constants and switches (the defaults when the content has no `formula.toml`).
    #[must_use]
    pub fn formula(&self) -> &Formula {
        &self.data.formula
    }

    /// A digest of everything this version defines (decision D50): FNV-1a over the digests of its tables (maps, with
    /// the digest of each map's grid; portals; the world settings). Two versions that differ in any definition or any
    /// cell have different digests (but for a 64-bit collision); the same content has the same one, whether it was
    /// loaded, built in code or reached by any sequence of changes. A recording names the content it was made on
    /// with it (`docs/spec/toolkit/recorder.md`).
    ///
    /// Each table's digest is computed once, when the table is made (a table a version shares keeps its digest), and
    /// each grid's once, when its file is read; tables hash the debug text of their definitions, so the digest is
    /// deterministic within a build and a rename of a field changes it, as it changes a recording's `<` lines.
    #[must_use]
    pub const fn digest(&self) -> u64 {
        self.digest
    }

    /// The bytes of grid cells this version holds, each client map's grid counted once (maps of one client map share
    /// it): what maps cost before any of them runs (plan §11, "cold map").
    #[must_use]
    pub fn grid_bytes(&self) -> usize {
        let grids: BTreeMap<MapId, usize> = self
            .maps
            .iter()
            .map(|map| (map.client_map(), map.grid().heap_bytes()))
            .collect();
        grids.values().sum()
    }

    /// Whether this version shares a kind's table with `other` (the same `Arc`, not only equal definitions).
    #[must_use]
    pub fn shares_table_with(&self, other: &Self, kind: ContentKind) -> bool {
        match kind {
            ContentKind::Map => Arc::ptr_eq(&self.maps, &other.maps),
            ContentKind::Portal => Arc::ptr_eq(&self.portals, &other.portals),
            ContentKind::World => Arc::ptr_eq(&self.world, &other.world),
            ContentKind::Item => Arc::ptr_eq(&self.data.items, &other.data.items),
            ContentKind::Card => Arc::ptr_eq(&self.data.cards, &other.data.cards),
            ContentKind::Skill => Arc::ptr_eq(&self.data.skills, &other.data.skills),
            ContentKind::Text => Arc::ptr_eq(&self.data.texts, &other.data.texts),
            ContentKind::Monster => Arc::ptr_eq(&self.data.monsters, &other.data.monsters),
            ContentKind::ShellOption => Arc::ptr_eq(&self.data.shells, &other.data.shells),
            ContentKind::Rune => Arc::ptr_eq(&self.data.runes, &other.data.runes),
            ContentKind::CellonOption => Arc::ptr_eq(&self.data.cellons, &other.data.cellons),
            ContentKind::Tattoo => Arc::ptr_eq(&self.data.tattoos, &other.data.tattoos),
            ContentKind::ClassStats => Arc::ptr_eq(&self.data.classes, &other.data.classes),
            ContentKind::Spawn => Arc::ptr_eq(&self.data.spawns, &other.data.spawns),
            ContentKind::Drop => {
                Arc::ptr_eq(&self.data.drops, &other.data.drops)
                    && Arc::ptr_eq(&self.data.map_drops, &other.data.map_drops)
            }
            ContentKind::Progression => Arc::ptr_eq(&self.data.progression, &other.data.progression),
            ContentKind::Specialists => Arc::ptr_eq(&self.data.specialists, &other.data.specialists),
            ContentKind::Companions => Arc::ptr_eq(&self.data.companions, &other.data.companions),
            ContentKind::Dialog => Arc::ptr_eq(&self.data.dialogs, &other.data.dialogs),
            ContentKind::Shop => Arc::ptr_eq(&self.data.shops, &other.data.shops),
            ContentKind::Recipe => Arc::ptr_eq(&self.data.recipes, &other.data.recipes),
            ContentKind::UpgradeRules => Arc::ptr_eq(&self.data.upgrade_rules, &other.data.upgrade_rules),
            ContentKind::SocialRules => Arc::ptr_eq(&self.data.social_rules, &other.data.social_rules),
            ContentKind::FamilyRules => Arc::ptr_eq(&self.data.family_rules, &other.data.family_rules),
            ContentKind::BazaarRules => Arc::ptr_eq(&self.data.bazaar_rules, &other.data.bazaar_rules),
            ContentKind::Formula => Arc::ptr_eq(&self.data.formula, &other.data.formula),
        }
    }

    /// An estimate of the heap bytes this version holds: its files' bytes, their parsed documents, its tables, its
    /// indexes and the map of its files, each shared allocation counted once (allocator overhead is not counted).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.own_bytes() + self.pieces().values().sum::<usize>()
    }

    /// What [`Content::heap_bytes`] counts that `other` does not share with it: the cost of keeping this version
    /// beside `other` (`content_version_unshared_bytes`, decision D53).
    #[must_use]
    pub fn unshared_bytes(&self, other: &Self) -> usize {
        let theirs: BTreeSet<usize> = other.pieces().into_keys().collect();
        self.own_bytes()
            + self
                .pieces()
                .into_iter()
                .filter(|(address, _)| !theirs.contains(address))
                .map(|(_, bytes)| bytes)
                .sum::<usize>()
    }

    /// The bytes that are this version's alone: the map of its files.
    fn own_bytes(&self) -> usize {
        self.source.len() * (size_of::<Arc<str>>() + size_of::<usize>() * 2)
    }

    /// Every shared allocation it holds: its address and its bytes.
    fn pieces(&self) -> BTreeMap<usize, usize> {
        let mut pieces = BTreeMap::new();
        let mut add = |address: usize, bytes: usize| {
            pieces.insert(address, bytes);
        };
        for (path, file) in self.source.entries() {
            add(address(path), path.len());
            add(address(file), size_of_val(&**file) + file.parsed_bytes());
            add(address(&file.bytes), file.bytes.len());
            if let Some(Ok(grid)) = file.grid_if_read() {
                add(address(grid), size_of_val(&**grid) + grid.index_bytes());
            }
        }
        add(address(&self.maps), self.maps.len() * size_of::<MapDef>());
        add(address(&self.portals), self.portals.len() * size_of::<PortalDef>());
        add(address(&self.world), size_of::<WorldSettings>());
        add(address(&self.portals_by_map), self.portals_by_map.heap_bytes());
        self.data.pieces(&mut add);
        pieces
    }

    /// Takes `other`'s table wherever it is equal to this version's (and an index whose inputs are all shared then),
    /// and `other`'s files when this version has the same ones (a rollback): the files and the tables then hold the
    /// same allocations, a grid's bytes included.
    pub(crate) fn share_tables_of(&mut self, other: &Self) {
        if self.source.same_files(&other.source) {
            self.source = Source::from_files(other.source.entries().clone());
        }
        if self.maps.same(&other.maps) {
            self.maps = Arc::clone(&other.maps);
            self.digests.maps = other.digests.maps;
        }
        if self.portals.same(&other.portals) {
            self.portals = Arc::clone(&other.portals);
            self.digests.portals = other.digests.portals;
            self.portals_by_map = Arc::clone(&other.portals_by_map);
        }
        if self.world.same(&other.world) {
            self.world = Arc::clone(&other.world);
            self.digests.world = other.digests.world;
        }
        self.data
            .share_with(&other.data, &mut self.data_digests, other.data_digests);
    }

    pub(crate) const fn maps_arc(&self) -> &Arc<Table<MapDef>> {
        &self.maps
    }

    pub(crate) const fn portals_arc(&self) -> &Arc<Table<PortalDef>> {
        &self.portals
    }

    pub(crate) const fn world_arc(&self) -> &Arc<WorldSettings> {
        &self.world
    }

    pub(crate) const fn portals_by_map_arc(&self) -> &Arc<PortalsByMap> {
        &self.portals_by_map
    }

    pub(crate) const fn digests(&self) -> TableDigests {
        self.digests
    }

    pub(crate) const fn data(&self) -> &Data {
        &self.data
    }

    pub(crate) const fn data_digests(&self) -> DataDigests {
        self.data_digests
    }
}

/// The address of an `Arc`'s allocation: what tells a shared allocation from an equal one.
fn address<T: ?Sized>(arc: &Arc<T>) -> usize {
    Arc::as_ptr(arc).cast::<u8>().addr()
}
