//! [`Diff`]: what changed between two versions, per part, with the maps each part touches
//! (`docs/spec/content/reload.md` §2). Made by [`crate::prepare`] from the comparison of the tables; it is the dry run's
//! content section, `importer diff`'s output and the reconcilers' input.

use crate::chunk;
use crate::data::Data;
use crate::kinds::map::MapDef;
use crate::kinds::portal::PortalDef;
use crate::kinds::shop::{ShopDef, Shops};
use crate::kinds::spawn::{SpawnDef, Spawns};
use crate::kinds::world::WorldSettings;
use crate::reload::ContentPart;
use crate::table::{Definition, Table};
use crate::version::Content;
use core::fmt;
use effects::BCardId;
use ids::{
    CardId, CellonOptionId, Class, ItemVnum, MapId, MonsterVnum, PortalId, RuneId, ShellOptionId, SkillVnum, SpawnId,
    TextKey,
};
use std::sync::Arc;

/// Every class, in code order.
const CLASSES: [Class; 5] = [
    Class::Adventurer,
    Class::Swordsman,
    Class::Archer,
    Class::Mage,
    Class::MartialArtist,
];

/// The IDs a part added, removed and changed, each list in ID order.
#[derive(Debug, PartialEq, Eq)]
pub struct Changes<I> {
    added: Box<[I]>,
    removed: Box<[I]>,
    changed: Box<[I]>,
}

impl<I: Copy + Ord> Changes<I> {
    /// The changes of two sorted lists of definitions, each by its ID.
    fn of_lists<D: PartialEq>(old: &[D], new: &[D], id: impl Fn(&D) -> I) -> Self {
        let (mut added, mut removed, mut changed) = (Vec::new(), Vec::new(), Vec::new());
        let (mut a, mut b) = (old.iter().peekable(), new.iter().peekable());
        loop {
            match (a.peek(), b.peek()) {
                (None, None) => break,
                (Some(x), Some(y)) if id(x) == id(y) => {
                    if x != y {
                        changed.push(id(x));
                    }
                    a.next();
                    b.next();
                }
                (Some(x), y) if y.is_none_or(|y| id(x) < id(y)) => {
                    removed.push(id(x));
                    a.next();
                }
                (_, Some(y)) => {
                    added.push(id(y));
                    b.next();
                }
                (Some(_), None) => break,
            }
        }
        Self {
            added: added.into(),
            removed: removed.into(),
            changed: changed.into(),
        }
    }
}

impl<I> Changes<I> {
    fn none() -> Self {
        Self {
            added: Box::new([]),
            removed: Box::new([]),
            changed: Box::new([]),
        }
    }

    /// The IDs only the new version defines.
    #[must_use]
    pub fn added(&self) -> &[I] {
        &self.added
    }

    /// The IDs only the old version defines.
    #[must_use]
    pub fn removed(&self) -> &[I] {
        &self.removed
    }

    /// The IDs both versions define, differently.
    #[must_use]
    pub fn changed(&self) -> &[I] {
        &self.changed
    }

    /// How many IDs, all lists together.
    #[must_use]
    pub fn len(&self) -> usize {
        self.added.len() + self.removed.len() + self.changed.len()
    }

    /// Whether nothing was added, removed or changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The maps a part's change touches: the live instances a reconciler of the part has work on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touched<'d> {
    /// None: the part did not change.
    None,
    /// Every map (a world setting).
    All,
    /// These maps, in ID order.
    Maps(&'d [MapId]),
}

/// What changed between two versions, per part (`docs/spec/content/reload.md` §2):
///
/// | Part | Changed when | Maps touched |
/// |---|---|---|
/// | `MapGrid` | a map is added or removed; its client map changes; its grid's cells change | those maps |
/// | `MapAttributes` | a map's name, music, flags or linked map change | those maps |
/// | `Portals` | a portal is added, removed or changes | the maps it stands on, before and after |
/// | `WorldSettings` | any world setting but the base speeds | all |
/// | `BaseSpeed` | a class's base speed | all |
///
/// The parts of the game data (`docs/plan/phase-4.md`, "Parts, the diff and the reconcile table") touch every map
/// (`Touched::All`: any map may hold a wearer); their reconcilers check their players against the changed IDs:
///
/// | Part | Changed when |
/// |---|---|
/// | `ItemStats` | an item is added or removed, or its stats change (an added or removed item is a stats change only) |
/// | `ItemAttributes` | an item both versions define changes its name, description, price, icon, flags or look |
/// | `Cards` | a buff card is added, removed or changes |
/// | `Skills` | a skill is added, removed or changes |
/// | `Monsters` | a monster is added, removed or changes |
/// | `Shells` | a shell option is added, removed or changes; a category or draw table changes |
/// | `Runes` | a rune is added, removed or changes; a carving step or a side's limits change |
/// | `Cellons` | a cellon option is added, removed or changes |
/// | `Tattoos` | a tattoo design is added, removed or changes |
/// | `BaseStats` | a class's constants (the diff lists the classes) |
/// | `Formula` | any constant or switch of the damage pipeline |
/// | `Texts` | a text of any language is added, removed or changes (by key); a BCard template changes (by sub-type) |
///
/// The server data of format 3 (`docs/plan/phase-5.md`, "Reload"):
///
/// | Part | Changed when | Maps touched |
/// |---|---|---|
/// | `Spawns` | a placement is added, removed, or changes (its map, vnum, cell, direction, movement, respawn) | the maps of the changed files, before and after |
/// | `Drops` | a monster's drop list is added, removed or changes (by vnum); a map drop (by its number) | all |
/// | `Progression` | any value of `progression.toml` | all |
///
/// The server data of format 4 (`docs/plan/phase-6.md`, "Reload"):
///
/// | Part | Changed when | Maps touched |
/// |---|---|---|
/// | `SpecialistRules` | any value of `specialists.toml` | all |
/// | `CompanionRules` | any value of `companions.toml` | all |
///
/// The economy data of format 5 (`docs/plan/phase-7.md`, "Reload"):
///
/// | Part | Changed when | Maps touched |
/// |---|---|---|
/// | `Dialogs` | a dialog is added, removed or changes its runs or shopping tabs (by its number); a shop sign is added, removed or changes its services (by its number) | all |
/// | `Shops` | an NPC's shop is added, removed or changes (by its placement) | the maps of the changed shops, before and after |
/// | `Recipes` | a recipe is added, removed or changes (by its number) | all |
/// | `UpgradeRules` | any value of `upgrades/equipment.toml` | all |
///
/// The social and economy rules of format 6 (`docs/plan/phase-8.md`, "Content and Reload"):
///
/// | Part | Changed when | Maps touched |
/// |---|---|---|
/// | `SocialRules` | any value of `social.toml` | all |
/// | `FamilyRules` | any value of `families.toml` | all |
/// | `BazaarRules` | any value of `bazaar.toml` | all |
///
/// Format 6's `[groups]` of `progression.toml` is a `Progression` change, its `[[chat_links]]` of `world.toml` a
/// `WorldSettings` change and an item's `family_upgrade` an `ItemAttributes` change.
///
/// The cost tables format 5 adds to the upgrade files change their file's part (`Shells`, `Runes`, `Cellons`,
/// `Tattoos`); an option's `upgrade_bonus` is a change of that option.
#[derive(Debug, PartialEq, Eq)]
pub struct Diff {
    map_grid: Changes<MapId>,
    map_attributes: Changes<MapId>,
    portals: Changes<PortalId>,
    world_settings: bool,
    base_speed: Box<[Class]>,
    /// The maps `map_grid` names, in ID order.
    grid_maps: Box<[MapId]>,
    /// The maps the portals of `portals` stand on, before and after, in ID order.
    portal_maps: Box<[MapId]>,
    item_stats: Changes<ItemVnum>,
    item_attributes: Changes<ItemVnum>,
    cards: Changes<CardId>,
    skills: Changes<SkillVnum>,
    monsters: Changes<MonsterVnum>,
    shells: Changes<ShellOptionId>,
    shell_draws: bool,
    runes: Changes<RuneId>,
    rune_levels: bool,
    cellons: Changes<CellonOptionId>,
    tattoos: Changes<ItemVnum>,
    base_stats: Box<[Class]>,
    formula: bool,
    texts: Changes<TextKey>,
    templates: Changes<BCardId>,
    spawns: Changes<SpawnId>,
    /// The maps of the placement files that changed, before and after, in ID order.
    spawn_maps: Box<[MapId]>,
    drops: Changes<MonsterVnum>,
    map_drops: Changes<u32>,
    progression: bool,
    specialists: bool,
    companions: bool,
    /// The cellons' or tattoos' cost tables changed (format 5).
    cellon_costs: bool,
    tattoo_costs: bool,
    dialogs: Changes<u32>,
    /// The shop signs (`dialogs.toml` `[[sign]]`): their services gate `n_run` like a dialog's buttons.
    signs: Changes<u8>,
    shops: Changes<SpawnId>,
    /// The maps of the shops that changed, before and after, in ID order.
    shop_maps: Box<[MapId]>,
    recipes: Changes<u32>,
    upgrade_rules: bool,
    social_rules: bool,
    family_rules: bool,
    bazaar_rules: bool,
}

impl Diff {
    /// What changed from `old` to `new`. Tables `new` shares with `old` are not compared.
    #[must_use]
    pub fn between(old: &Content, new: &Content) -> Self {
        Self::of(
            Some((old.maps_arc(), old.portals_arc(), old.world_arc(), old.data())),
            (new.maps_arc(), new.portals_arc(), new.world_arc(), new.data()),
        )
    }

    /// The diff of two sets of tables; no old tables means everything was added.
    pub(crate) fn of(old: Option<Tables<'_>>, new: Tables<'_>) -> Self {
        let (new_maps, new_portals, new_world, new_data) = new;
        let first = old.is_none();
        let (no_maps, no_portals, no_data) = (Table::empty(), Table::empty(), Data::empty());
        let old_data = old.map_or(&no_data, |(_, _, _, data)| data);
        let (maps, portals, world) = match old {
            Some((old_maps, old_portals, old_world, _)) => (
                (!Arc::ptr_eq(old_maps, new_maps)).then_some(&**old_maps),
                (!Arc::ptr_eq(old_portals, new_portals)).then_some(&**old_portals),
                (!Arc::ptr_eq(old_world, new_world)).then_some(Some(&**old_world)),
            ),
            None => (Some(&no_maps), Some(&no_portals), Some(None)),
        };
        let (map_grid, map_attributes) =
            maps.map_or_else(|| (Changes::none(), Changes::none()), |old| map_changes(old, new_maps));
        let (portals, portal_maps) = portals.map_or_else(
            || (Changes::none(), Box::default()),
            |old| portal_changes(old, new_portals),
        );
        let (world_settings, base_speed) = match world {
            None => (false, Box::default()),
            Some(None) => (true, CLASSES.into()),
            Some(Some(old)) => (
                !old.same_but_base_speed(new_world),
                CLASSES
                    .into_iter()
                    .filter(|&class| old.base_speed(class) != new_world.base_speed(class))
                    .collect(),
            ),
        };
        let grid_maps = sorted(
            map_grid
                .added
                .iter()
                .chain(&map_grid.removed)
                .chain(&map_grid.changed)
                .copied(),
        );
        let (item_stats, item_attributes) = item_changes(old_data, new_data);
        let monsters = chunk_changes(&old_data.monsters, &new_data.monsters);
        let cards = chunk_changes(&old_data.cards, &new_data.cards);
        let skills = chunk_changes(&old_data.skills, &new_data.skills);
        let (texts, templates) = if Arc::ptr_eq(&old_data.texts, &new_data.texts) {
            (Changes::none(), Changes::none())
        } else {
            (
                text_changes(&old_data.texts, &new_data.texts),
                Changes::of_lists(
                    old_data.texts.templates().all(),
                    new_data.texts.templates().all(),
                    |template| template.id,
                ),
            )
        };
        let (old_shells, new_shells) = (&old_data.shells, &new_data.shells);
        let shells = Changes::of_lists(old_shells.options(), new_shells.options(), |option| option.id);
        let shell_draws = old_shells.categories() != new_shells.categories()
            || old_shells.draws() != new_shells.draws()
            || old_shells.rules() != new_shells.rules();
        let (old_runes, new_runes) = (&old_data.runes, &new_data.runes);
        let runes = Changes::of_lists(old_runes.runes(), new_runes.runes(), |rune| rune.id);
        let rune_levels = old_runes.levels() != new_runes.levels()
            || [false, true]
                .iter()
                .any(|&armor| old_runes.limits(armor) != new_runes.limits(armor))
            || old_runes.carving() != new_runes.carving();
        let cellon_costs = old_data.cellons.costs() != new_data.cellons.costs();
        let tattoo_costs = old_data.tattoos.costs() != new_data.tattoos.costs();
        let cellons = Changes::of_lists(old_data.cellons.options(), new_data.cellons.options(), |option| {
            option.id
        });
        let tattoos = Changes::of_lists(old_data.tattoos.designs(), new_data.tattoos.designs(), |design| {
            design.item
        });
        let base_stats = CLASSES
            .into_iter()
            .filter(|&class| old_data.classes.get(class).copied() != new_data.classes.get(class).copied())
            .collect();
        let (spawns, spawn_maps) = spawn_changes(&old_data.spawns, &new_data.spawns);
        let drops = chunk_changes(&old_data.drops, &new_data.drops);
        let map_drops = if Arc::ptr_eq(&old_data.map_drops, &new_data.map_drops) {
            Changes::none()
        } else {
            Changes::of_lists(old_data.map_drops.all(), new_data.map_drops.all(), |drop| drop.id)
        };
        let progression = !Arc::ptr_eq(&old_data.progression, &new_data.progression)
            && *old_data.progression != *new_data.progression;
        let specialists = !Arc::ptr_eq(&old_data.specialists, &new_data.specialists)
            && *old_data.specialists != *new_data.specialists;
        let companions =
            !Arc::ptr_eq(&old_data.companions, &new_data.companions) && *old_data.companions != *new_data.companions;
        let formula = first || old_data.formula != new_data.formula;
        let (dialogs, signs) = if Arc::ptr_eq(&old_data.dialogs, &new_data.dialogs) {
            (Changes::none(), Changes::none())
        } else {
            (
                Changes::of_lists(old_data.dialogs.all(), new_data.dialogs.all(), |dialog| dialog.id),
                Changes::of_lists(old_data.dialogs.signs(), new_data.dialogs.signs(), |sign| sign.id),
            )
        };
        let (shops, shop_maps) = shop_changes(&old_data.shops, &new_data.shops);
        let recipes = if Arc::ptr_eq(&old_data.recipes, &new_data.recipes) {
            Changes::none()
        } else {
            Changes::of_lists(old_data.recipes.all(), new_data.recipes.all(), |recipe| recipe.id)
        };
        let upgrade_rules = !Arc::ptr_eq(&old_data.upgrade_rules, &new_data.upgrade_rules)
            && *old_data.upgrade_rules != *new_data.upgrade_rules;
        let social_rules = !Arc::ptr_eq(&old_data.social_rules, &new_data.social_rules)
            && *old_data.social_rules != *new_data.social_rules;
        let family_rules = !Arc::ptr_eq(&old_data.family_rules, &new_data.family_rules)
            && *old_data.family_rules != *new_data.family_rules;
        let bazaar_rules = !Arc::ptr_eq(&old_data.bazaar_rules, &new_data.bazaar_rules)
            && *old_data.bazaar_rules != *new_data.bazaar_rules;
        Self {
            map_grid,
            map_attributes,
            portals,
            world_settings,
            base_speed,
            grid_maps,
            portal_maps,
            item_stats,
            item_attributes,
            cards,
            skills,
            monsters,
            shells,
            shell_draws,
            runes,
            rune_levels,
            cellons,
            tattoos,
            base_stats,
            formula,
            texts,
            templates,
            spawns,
            spawn_maps,
            drops,
            map_drops,
            progression,
            specialists,
            companions,
            cellon_costs,
            tattoo_costs,
            dialogs,
            signs,
            shops,
            shop_maps,
            recipes,
            upgrade_rules,
            social_rules,
            family_rules,
            bazaar_rules,
        }
    }

    /// Whether no part changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        ContentPart::ALL.into_iter().all(|part| !self.changed(part))
    }

    /// Whether a part changed.
    #[must_use]
    pub fn changed(&self, part: ContentPart) -> bool {
        match part {
            ContentPart::MapGrid => !self.map_grid.is_empty(),
            ContentPart::MapAttributes => !self.map_attributes.is_empty(),
            ContentPart::Portals => !self.portals.is_empty(),
            ContentPart::WorldSettings => self.world_settings,
            ContentPart::BaseSpeed => !self.base_speed.is_empty(),
            ContentPart::ItemStats => !self.item_stats.is_empty(),
            ContentPart::ItemAttributes => !self.item_attributes.is_empty(),
            ContentPart::Cards => !self.cards.is_empty(),
            ContentPart::Skills => !self.skills.is_empty(),
            ContentPart::Monsters => !self.monsters.is_empty(),
            ContentPart::Shells => !self.shells.is_empty() || self.shell_draws,
            ContentPart::Runes => !self.runes.is_empty() || self.rune_levels,
            ContentPart::Cellons => !self.cellons.is_empty() || self.cellon_costs,
            ContentPart::Tattoos => !self.tattoos.is_empty() || self.tattoo_costs,
            ContentPart::BaseStats => !self.base_stats.is_empty(),
            ContentPart::Formula => self.formula,
            ContentPart::Texts => !self.texts.is_empty() || !self.templates.is_empty(),
            ContentPart::Spawns => !self.spawns.is_empty(),
            ContentPart::Drops => !self.drops.is_empty() || !self.map_drops.is_empty(),
            ContentPart::Progression => self.progression,
            ContentPart::SpecialistRules => self.specialists,
            ContentPart::CompanionRules => self.companions,
            ContentPart::Dialogs => !self.dialogs.is_empty() || !self.signs.is_empty(),
            ContentPart::Shops => !self.shops.is_empty(),
            ContentPart::Recipes => !self.recipes.is_empty(),
            ContentPart::UpgradeRules => self.upgrade_rules,
            ContentPart::SocialRules => self.social_rules,
            ContentPart::FamilyRules => self.family_rules,
            ContentPart::BazaarRules => self.bazaar_rules,
        }
    }

    /// The parts that changed, in [`ContentPart::ALL`] order.
    pub fn parts(&self) -> impl Iterator<Item = ContentPart> + '_ {
        ContentPart::ALL.into_iter().filter(|&part| self.changed(part))
    }

    /// The maps a part's change touches.
    #[must_use]
    pub fn maps(&self, part: ContentPart) -> Touched<'_> {
        if !self.changed(part) {
            return Touched::None;
        }
        match part {
            ContentPart::MapGrid => Touched::Maps(&self.grid_maps),
            ContentPart::MapAttributes => Touched::Maps(&self.map_attributes.changed),
            ContentPart::Portals => Touched::Maps(&self.portal_maps),
            ContentPart::Spawns => Touched::Maps(&self.spawn_maps),
            ContentPart::Shops => Touched::Maps(&self.shop_maps),
            ContentPart::WorldSettings
            | ContentPart::BaseSpeed
            | ContentPart::ItemStats
            | ContentPart::ItemAttributes
            | ContentPart::Cards
            | ContentPart::Skills
            | ContentPart::Monsters
            | ContentPart::Shells
            | ContentPart::Runes
            | ContentPart::Cellons
            | ContentPart::Tattoos
            | ContentPart::BaseStats
            | ContentPart::Formula
            | ContentPart::Texts
            | ContentPart::Drops
            | ContentPart::Progression
            | ContentPart::SpecialistRules
            | ContentPart::CompanionRules
            | ContentPart::Dialogs
            | ContentPart::Recipes
            | ContentPart::UpgradeRules
            | ContentPart::SocialRules
            | ContentPart::FamilyRules
            | ContentPart::BazaarRules => Touched::All,
        }
    }

    /// The maps whose grid part changed: added, removed, or another client map or other cells.
    #[must_use]
    pub const fn map_grid(&self) -> &Changes<MapId> {
        &self.map_grid
    }

    /// The maps whose attributes changed (only maps both versions define: an added or removed map is a grid change).
    #[must_use]
    pub const fn map_attributes(&self) -> &Changes<MapId> {
        &self.map_attributes
    }

    /// The portals added, removed and changed.
    #[must_use]
    pub const fn portals(&self) -> &Changes<PortalId> {
        &self.portals
    }

    /// Whether a world setting other than the base speeds changed.
    #[must_use]
    pub const fn world_settings(&self) -> bool {
        self.world_settings
    }

    /// The classes whose base speed changed, in code order.
    #[must_use]
    pub fn base_speed(&self) -> &[Class] {
        &self.base_speed
    }

    /// The items added, removed, and whose stats changed.
    #[must_use]
    pub const fn item_stats(&self) -> &Changes<ItemVnum> {
        &self.item_stats
    }

    /// The items whose attributes changed (only items both versions define).
    #[must_use]
    pub const fn item_attributes(&self) -> &Changes<ItemVnum> {
        &self.item_attributes
    }

    /// The buff cards added, removed and changed.
    #[must_use]
    pub const fn cards(&self) -> &Changes<CardId> {
        &self.cards
    }

    /// The skills added, removed and changed.
    #[must_use]
    pub const fn skills(&self) -> &Changes<SkillVnum> {
        &self.skills
    }

    /// The text keys added (in no language before), removed (in none after) or changed (in any language).
    #[must_use]
    pub const fn texts(&self) -> &Changes<TextKey> {
        &self.texts
    }

    /// The BCard templates added, removed and changed, by sub-type.
    #[must_use]
    pub const fn templates(&self) -> &Changes<BCardId> {
        &self.templates
    }

    /// The monsters and NPCs added, removed and changed.
    #[must_use]
    pub const fn monsters(&self) -> &Changes<MonsterVnum> {
        &self.monsters
    }

    /// The shell options added, removed and changed.
    #[must_use]
    pub const fn shells(&self) -> &Changes<ShellOptionId> {
        &self.shells
    }

    /// Whether a shell category or draw table changed.
    #[must_use]
    pub const fn shell_draws(&self) -> bool {
        self.shell_draws
    }

    /// The runes added, removed and changed.
    #[must_use]
    pub const fn runes(&self) -> &Changes<RuneId> {
        &self.runes
    }

    /// Whether what carving gives at a level changed.
    #[must_use]
    pub const fn rune_levels(&self) -> bool {
        self.rune_levels
    }

    /// The cellon options added, removed and changed.
    #[must_use]
    pub const fn cellons(&self) -> &Changes<CellonOptionId> {
        &self.cellons
    }

    /// The tattoo designs added, removed and changed, by their item.
    #[must_use]
    pub const fn tattoos(&self) -> &Changes<ItemVnum> {
        &self.tattoos
    }

    /// The placements added, removed and changed (a placement moved to another map's file is changed).
    #[must_use]
    pub const fn spawns(&self) -> &Changes<SpawnId> {
        &self.spawns
    }

    /// The monsters whose drop list was added, removed or changed.
    #[must_use]
    pub const fn drops(&self) -> &Changes<MonsterVnum> {
        &self.drops
    }

    /// The map drops added, removed and changed, by number.
    #[must_use]
    pub const fn map_drops(&self) -> &Changes<u32> {
        &self.map_drops
    }

    /// Whether any value of `progression.toml` changed.
    #[must_use]
    pub const fn progression(&self) -> bool {
        self.progression
    }

    /// Whether any value of `specialists.toml` changed.
    #[must_use]
    pub const fn specialists(&self) -> bool {
        self.specialists
    }

    /// Whether any value of `companions.toml` changed.
    #[must_use]
    pub const fn companions(&self) -> bool {
        self.companions
    }

    /// The dialogs added, removed and changed, by number.
    #[must_use]
    pub const fn dialogs(&self) -> &Changes<u32> {
        &self.dialogs
    }

    /// The shop signs added, removed and changed, by number.
    #[must_use]
    pub const fn signs(&self) -> &Changes<u8> {
        &self.signs
    }

    /// The shops added, removed and changed, by NPC placement.
    #[must_use]
    pub const fn shops(&self) -> &Changes<SpawnId> {
        &self.shops
    }

    /// The recipes added, removed and changed, by number.
    #[must_use]
    pub const fn recipes(&self) -> &Changes<u32> {
        &self.recipes
    }

    /// Whether any value of `upgrades/equipment.toml` changed.
    #[must_use]
    pub const fn upgrade_rules(&self) -> bool {
        self.upgrade_rules
    }

    /// Whether any value of `social.toml` changed.
    #[must_use]
    pub const fn social_rules(&self) -> bool {
        self.social_rules
    }

    /// Whether any value of `families.toml` changed.
    #[must_use]
    pub const fn family_rules(&self) -> bool {
        self.family_rules
    }

    /// Whether any value of `bazaar.toml` changed.
    #[must_use]
    pub const fn bazaar_rules(&self) -> bool {
        self.bazaar_rules
    }

    /// The classes whose base-stat constants changed, in code order.
    #[must_use]
    pub fn base_stats(&self) -> &[Class] {
        &self.base_stats
    }

    /// Whether a constant or switch of the damage pipeline changed.
    #[must_use]
    pub const fn formula(&self) -> bool {
        self.formula
    }
}

/// The changes of two tables of a large kind; the chunks both share are not compared.
fn chunk_changes<D: crate::table::Definition + crate::table::Same>(
    old: &Arc<chunk::ChunkedTable<D>>,
    new: &Arc<chunk::ChunkedTable<D>>,
) -> Changes<D::Id>
where
    D::Id: chunk::NumberedId,
{
    if Arc::ptr_eq(old, new) {
        return Changes::none();
    }
    let (mut added, mut removed, mut changed) = (Vec::new(), Vec::new(), Vec::new());
    chunk::join(old, new, |id, old, new| match (old, new) {
        (None, Some(_)) => added.push(id),
        (Some(_), None) => removed.push(id),
        (Some(old), Some(new)) if !old.same(new) => changed.push(id),
        _ => {}
    });
    Changes {
        added: added.into(),
        removed: removed.into(),
        changed: changed.into(),
    }
}

/// The changes of two shop tables by NPC placement, and the maps of the changed shops, before and after.
fn shop_changes(old: &Arc<Shops>, new: &Arc<Shops>) -> (Changes<SpawnId>, Box<[MapId]>) {
    if Arc::ptr_eq(old, new) {
        return (Changes::none(), Box::default());
    }
    fn rows(shops: &Shops) -> Vec<(SpawnId, MapId, &ShopDef)> {
        let mut rows: Vec<(SpawnId, MapId, &ShopDef)> = shops.iter().map(|(map, shop)| (shop.npc, map, shop)).collect();
        rows.sort_by_key(|&(id, _, _)| id);
        rows
    }
    let (old_rows, new_rows) = (rows(old), rows(new));
    let changes = Changes::of_lists(&old_rows, &new_rows, |&(id, _, _)| id);
    let mut maps = Vec::new();
    for rows in [&old_rows, &new_rows] {
        for &(id, map, _) in rows {
            let touched = changes.added.contains(&id) || changes.removed.contains(&id) || changes.changed.contains(&id);
            if touched {
                maps.push(map);
            }
        }
    }
    (changes, sorted(maps.into_iter()))
}

/// The changes of two placement tables, and the maps of the files that changed, before and after; the files both
/// share are not compared. A placement is keyed by its ID across files, so one moved to another map is changed.
fn spawn_changes(old: &Arc<Spawns>, new: &Arc<Spawns>) -> (Changes<SpawnId>, Box<[MapId]>) {
    if Arc::ptr_eq(old, new) {
        return (Changes::none(), Box::default());
    }
    /// The placements of the files of `spawns` that `other` does not share, by ID; their maps go to `maps`.
    fn rows<'s>(spawns: &'s Spawns, other: &Spawns, maps: &mut Vec<MapId>) -> Vec<(SpawnId, MapId, &'s SpawnDef)> {
        let mut rows = Vec::new();
        for file in spawns.files() {
            if other.on_arc(file.map()).is_some_and(|theirs| Arc::ptr_eq(file, theirs)) {
                continue;
            }
            maps.push(file.map());
            rows.extend(file.all().iter().map(|row| (row.id, file.map(), row)));
        }
        rows.sort_unstable_by_key(|&(id, _, _)| id);
        rows
    }
    let mut maps: Vec<MapId> = Vec::new();
    let (before, after) = (rows(old, new, &mut maps), rows(new, old, &mut maps));
    let changes = Changes::of_lists(&before, &after, |&(id, _, _)| id);
    (changes, sorted(maps.into_iter()))
}

/// The text keys that differ between two versions' texts, in any language; the files both share are not compared.
fn text_changes(old: &crate::kinds::text::Texts, new: &crate::kinds::text::Texts) -> Changes<TextKey> {
    use crate::kinds::text::Lang;
    let mut differing: Vec<TextKey> = Vec::new();
    let files = |texts: &'_ crate::kinds::text::Texts| texts.files().iter().map(|(at, _)| *at).collect::<Vec<_>>();
    let mut places = files(old);
    places.extend(files(new));
    places.sort_unstable();
    places.dedup();
    for (lang, table) in places {
        let (a, b) = (old.file(lang, table), new.file(lang, table));
        if let (Some(a), Some(b)) = (a, b)
            && Arc::ptr_eq(a, b)
        {
            continue;
        }
        let mut keys: Vec<u32> = a.iter().chain(b.iter()).flat_map(|chunk| chunk.keys()).collect();
        keys.sort_unstable();
        keys.dedup();
        for number in keys {
            if a.and_then(|chunk| chunk.get(number)) != b.and_then(|chunk| chunk.get(number)) {
                differing.push(TextKey::new(table, number));
            }
        }
    }
    differing.sort_unstable();
    differing.dedup();
    let anywhere = |texts: &crate::kinds::text::Texts, key: TextKey| {
        Lang::ALL.into_iter().any(|lang| {
            texts
                .file(lang, key.table())
                .is_some_and(|chunk| chunk.get(key.number()).is_some())
        })
    };
    let (mut added, mut removed, mut changed) = (Vec::new(), Vec::new(), Vec::new());
    for key in differing {
        match (anywhere(old, key), anywhere(new, key)) {
            (false, true) => added.push(key),
            (true, false) => removed.push(key),
            _ => changed.push(key),
        }
    }
    Changes {
        added: added.into(),
        removed: removed.into(),
        changed: changed.into(),
    }
}

/// The stats and attribute changes of two item tables; the chunks both share are not compared.
fn item_changes(old: &Data, new: &Data) -> (Changes<ItemVnum>, Changes<ItemVnum>) {
    if Arc::ptr_eq(&old.items, &new.items) {
        return (Changes::none(), Changes::none());
    }
    let (mut added, mut removed, mut stats, mut attributes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    chunk::join(&old.items, &new.items, |id, old, new| match (old, new) {
        (None, Some(_)) => added.push(id),
        (Some(_), None) => removed.push(id),
        (Some(old), Some(new)) => {
            if !old.same_stats(new) {
                stats.push(id);
            }
            if !old.same_attributes(new) {
                attributes.push(id);
            }
        }
        (None, None) => {}
    });
    (
        Changes {
            added: added.into(),
            removed: removed.into(),
            changed: stats.into(),
        },
        Changes {
            changed: attributes.into(),
            ..Changes::none()
        },
    )
}

/// The tables a diff compares.
pub(crate) type Tables<'a> = (
    &'a Arc<Table<MapDef>>,
    &'a Arc<Table<PortalDef>>,
    &'a Arc<WorldSettings>,
    &'a Data,
);

/// Calls `each` with every ID of either table and its definitions, in ID order.
fn join<'a, D: Definition>(
    old: &'a Table<D>,
    new: &'a Table<D>,
    mut each: impl FnMut(D::Id, Option<&'a D>, Option<&'a D>),
) {
    let (mut old, mut new) = (old.iter().peekable(), new.iter().peekable());
    loop {
        match (old.peek(), new.peek()) {
            (None, None) => return,
            (Some(a), Some(b)) if a.id() == b.id() => {
                each(a.id(), Some(a), Some(b));
                old.next();
                new.next();
            }
            (Some(a), b) if b.is_none_or(|b| a.id() < b.id()) => {
                each(a.id(), Some(a), None);
                old.next();
            }
            (_, Some(b)) => {
                each(b.id(), None, Some(b));
                new.next();
            }
            (Some(_), None) => return,
        }
    }
}

/// The grid and attribute changes of two map tables.
fn map_changes(old: &Table<MapDef>, new: &Table<MapDef>) -> (Changes<MapId>, Changes<MapId>) {
    let (mut added, mut removed, mut grid, mut attributes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    join(old, new, |id, old, new| match (old, new) {
        (None, Some(_)) => added.push(id),
        (Some(_), None) => removed.push(id),
        (Some(old), Some(new)) => {
            if !old.same_grid(new) {
                grid.push(id);
            }
            if !old.same_attributes(new) {
                attributes.push(id);
            }
        }
        (None, None) => {}
    });
    (
        Changes {
            added: added.into(),
            removed: removed.into(),
            changed: grid.into(),
        },
        Changes {
            changed: attributes.into(),
            ..Changes::none()
        },
    )
}

/// The changes of two portal tables, and the maps they stand on before and after.
fn portal_changes(old: &Table<PortalDef>, new: &Table<PortalDef>) -> (Changes<PortalId>, Box<[MapId]>) {
    let (mut added, mut removed, mut changed, mut maps) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    join(old, new, |id, old, new| match (old, new) {
        (None, Some(new)) => {
            added.push(id);
            maps.push(new.map());
        }
        (Some(old), None) => {
            removed.push(id);
            maps.push(old.map());
        }
        (Some(old), Some(new)) if old != new => {
            changed.push(id);
            maps.extend([old.map(), new.map()]);
        }
        _ => {}
    });
    let changes = Changes {
        added: added.into(),
        removed: removed.into(),
        changed: changed.into(),
    };
    (changes, sorted(maps.into_iter()))
}

/// The maps, sorted, each once.
fn sorted(maps: impl Iterator<Item = MapId>) -> Box<[MapId]> {
    let mut maps: Vec<MapId> = maps.collect();
    maps.sort_unstable();
    maps.dedup();
    maps.into()
}

/// The most IDs a list shows; the rest are counted.
const SHOWN: usize = 20;

/// A list of IDs: `none`, or the first [`SHOWN`] and how many more.
struct Ids<'a, I>(&'a [I]);

impl<I: fmt::Display> fmt::Display for Ids<'_, I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("none");
        }
        for (index, id) in self.0.iter().take(SHOWN).enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{id}")?;
        }
        if self.0.len() > SHOWN {
            write!(f, " and {} more", self.0.len() - SHOWN)?;
        }
        Ok(())
    }
}

/// The line of a part's added, removed and changed IDs, when it has any.
fn write_changes<I: fmt::Display>(
    f: &mut fmt::Formatter<'_>,
    line: &mut dyn FnMut(&mut fmt::Formatter<'_>) -> fmt::Result,
    name: &str,
    changes: &Changes<I>,
) -> fmt::Result {
    if changes.is_empty() {
        return Ok(());
    }
    line(f)?;
    write!(
        f,
        "{name}: added {}; removed {}; changed {}",
        Ids(&changes.added),
        Ids(&changes.removed),
        Ids(&changes.changed)
    )
}

/// One line per changed part, `no change` when none did:
///
/// ```text
/// map grid: added 12; removed none; changed 1, 5
/// map attributes: changed 3
/// portals: added 475; removed 9; changed none; on maps 1, 2
/// world settings: changed
/// base speed: Adventurer, Mage
/// item stats: added 4129; removed none; changed 1
/// item attributes: changed 2
/// shells: added none; removed none; changed 1
/// shell draws: changed
/// base stats: Swordsman
/// ```
impl fmt::Display for Diff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut lines = 0;
        let mut line = |f: &mut fmt::Formatter<'_>| {
            lines += 1;
            if lines > 1 { f.write_str("\n") } else { Ok(()) }
        };
        if !self.map_grid.is_empty() {
            line(f)?;
            let grid = &self.map_grid;
            write!(
                f,
                "map grid: added {}; removed {}; changed {}",
                Ids(&grid.added),
                Ids(&grid.removed),
                Ids(&grid.changed)
            )?;
        }
        if !self.map_attributes.is_empty() {
            line(f)?;
            write!(f, "map attributes: changed {}", Ids(&self.map_attributes.changed))?;
        }
        if !self.portals.is_empty() {
            line(f)?;
            let portals = &self.portals;
            write!(
                f,
                "portals: added {}; removed {}; changed {}; on maps {}",
                Ids(&portals.added),
                Ids(&portals.removed),
                Ids(&portals.changed),
                Ids(&self.portal_maps)
            )?;
        }
        if self.world_settings {
            line(f)?;
            f.write_str("world settings: changed")?;
        }
        if !self.base_speed.is_empty() {
            line(f)?;
            f.write_str("base speed: ")?;
            for (index, class) in self.base_speed.iter().enumerate() {
                if index > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{class:?}")?;
            }
        }
        write_changes(f, &mut line, "item stats", &self.item_stats)?;
        if !self.item_attributes.is_empty() {
            line(f)?;
            write!(f, "item attributes: changed {}", Ids(&self.item_attributes.changed))?;
        }
        write_changes(f, &mut line, "cards", &self.cards)?;
        write_changes(f, &mut line, "skills", &self.skills)?;
        write_changes(f, &mut line, "monsters", &self.monsters)?;
        write_changes(f, &mut line, "shells", &self.shells)?;
        if self.shell_draws {
            line(f)?;
            f.write_str("shell draws: changed")?;
        }
        write_changes(f, &mut line, "runes", &self.runes)?;
        if self.rune_levels {
            line(f)?;
            f.write_str("rune levels: changed")?;
        }
        write_changes(f, &mut line, "cellons", &self.cellons)?;
        write_changes(f, &mut line, "tattoos", &self.tattoos)?;
        if !self.base_stats.is_empty() {
            line(f)?;
            f.write_str("base stats: ")?;
            for (index, class) in self.base_stats.iter().enumerate() {
                if index > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{class:?}")?;
            }
        }
        if self.formula {
            line(f)?;
            f.write_str("formula: changed")?;
        }
        write_changes(f, &mut line, "texts", &self.texts)?;
        write_changes(f, &mut line, "bcard templates", &self.templates)?;
        if !self.spawns.is_empty() {
            line(f)?;
            let spawns = &self.spawns;
            write!(
                f,
                "spawns: added {}; removed {}; changed {}; on maps {}",
                Ids(&spawns.added),
                Ids(&spawns.removed),
                Ids(&spawns.changed),
                Ids(&self.spawn_maps)
            )?;
        }
        write_changes(f, &mut line, "drops", &self.drops)?;
        write_changes(f, &mut line, "map drops", &self.map_drops)?;
        if self.progression {
            line(f)?;
            f.write_str("progression: changed")?;
        }
        if self.specialists {
            line(f)?;
            f.write_str("specialists: changed")?;
        }
        if self.companions {
            line(f)?;
            f.write_str("companions: changed")?;
        }
        if self.cellon_costs {
            line(f)?;
            f.write_str("cellon costs: changed")?;
        }
        if self.tattoo_costs {
            line(f)?;
            f.write_str("tattoo costs: changed")?;
        }
        write_changes(f, &mut line, "dialogs", &self.dialogs)?;
        write_changes(f, &mut line, "signs", &self.signs)?;
        if !self.shops.is_empty() {
            line(f)?;
            let shops = &self.shops;
            write!(
                f,
                "shops: added {}; removed {}; changed {}; on maps {}",
                Ids(&shops.added),
                Ids(&shops.removed),
                Ids(&shops.changed),
                Ids(&self.shop_maps)
            )?;
        }
        write_changes(f, &mut line, "recipes", &self.recipes)?;
        for (changed, text) in [
            (self.upgrade_rules, "upgrade rules: changed"),
            (self.social_rules, "social rules: changed"),
            (self.family_rules, "family rules: changed"),
            (self.bazaar_rules, "bazaar rules: changed"),
        ] {
            if changed {
                line(f)?;
                f.write_str(text)?;
            }
        }
        if lines == 0 {
            f.write_str("no change")?;
        }
        Ok(())
    }
}
