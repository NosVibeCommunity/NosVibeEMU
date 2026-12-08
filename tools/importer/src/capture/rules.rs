//! The hand-written inputs of the capture import (`data/importer/capture/`, `docs/spec/content/capture.md` §3): the
//! maps left out and the overrides merged over what the capture gives. Every file is optional; an unknown file or key
//! is refused, so a typo does not silently drop a rule.

use super::parse::{Kind, PlacementKey, PortalKey};
use std::collections::{BTreeMap, BTreeSet};
use toml::{Table, Value};

/// The files of the folder.
pub const FILES: [&str; 5] = [EXCLUDE, PORTALS, SPAWNS, SHOPS, RECIPES];
/// The maps left out.
pub const EXCLUDE: &str = "exclude.toml";
/// Portal destinations.
pub const PORTALS: &str = "portals.toml";
/// Placement defaults and fixes.
pub const SPAWNS: &str = "spawns.toml";
/// Shop names, and shop listings the capture does not show.
pub const SHOPS: &str = "shops.toml";
/// Recipes the capture does not show.
pub const RECIPES: &str = "recipes.toml";

/// A placement's fields set by hand: over the capture's for a placement it has, a whole new one otherwise.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpawnFix {
    /// The monster or NPC (required for a new placement).
    pub vnum: Option<u32>,
    /// The cell (required for a new placement).
    pub x: Option<u16>,
    /// The cell.
    pub y: Option<u16>,
    /// The direction.
    pub dir: Option<u8>,
    /// Whether it walks.
    pub moves: Option<bool>,
    /// A monster's respawn time, tenths of a second.
    pub respawn: Option<u32>,
    /// An NPC's dialog.
    pub dialog: Option<u32>,
    /// An NPC's effect.
    pub effect: Option<u32>,
    /// An NPC's effect delay.
    pub effect_delay: Option<u32>,
    /// The line order in its file, for reports.
    pub order: usize,
}

/// A portal set by hand: where it leads, or the cell it stands on when the capture's is not walkable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortalFix {
    /// The map it leads to instead of the capture's target (a target that is no map of the client); with [`Self::to`].
    pub leads_to: Option<u16>,
    /// The cell it leads to.
    pub to: Option<(u16, u16)>,
    /// The cell it stands on instead of the capture's.
    pub cell: Option<(u16, u16)>,
    /// Its type instead of the capture's (a raid exit written as an ordinary way out).
    pub kind: Option<i8>,
}

/// A shop listing written by hand (`shops.toml` `[[shop]]`): the menu and the item tabs of a shop whose listing the
/// capture never shows (its NPC's `n_inv` is not in it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HandShop {
    /// The menu, over the captured sign's.
    pub menu: Option<u8>,
    /// Each tab's number and items (at their own price), over the capture's tab of that number.
    pub tabs: Vec<(u8, Vec<u32>)>,
}

/// A recipe written by hand (`[[recipe]]` without `id`: numbered after the capture's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HandRecipe {
    /// The item made.
    pub item: u32,
    /// How many.
    pub amount: u16,
    /// Made at an NPC placement.
    pub npc: Option<u32>,
    /// Made at every NPC of a vnum.
    pub npc_vnum: Option<u32>,
    /// Made with a producer item.
    pub producer_item: Option<u32>,
    /// The materials and amounts.
    pub materials: Vec<(u32, u16)>,
}

/// The rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// Every map from this number on is left out (the minilands).
    pub exclude_from: Option<u16>,
    /// The maps left out.
    pub exclude: BTreeSet<u16>,
    /// Portals set by hand, per portal as the capture shows it.
    pub portals: BTreeMap<PortalKey, PortalFix>,
    /// The effect delay written with an NPC's effect.
    pub effect_delay: Option<u32>,
    /// Placement fixes and additions.
    pub spawns: BTreeMap<PlacementKey, SpawnFix>,
    /// Placements left out by hand.
    pub removed: BTreeSet<PlacementKey>,
    /// Shop names, per NPC.
    pub shop_names: BTreeMap<u32, String>,
    /// Shop listings by hand, per NPC.
    pub shop_listings: BTreeMap<u32, HandShop>,
    /// Recipes by hand.
    pub recipes: Vec<HandRecipe>,
}

impl Rules {
    /// Whether the capture's rows on a map are left out.
    #[must_use]
    pub fn excluded(&self, map: u16) -> bool {
        self.exclude.contains(&map) || self.exclude_from.is_some_and(|from| map >= from)
    }

    /// Reads the files (name, text) of the folder.
    ///
    /// # Errors
    /// Every problem of every file: an unknown file or key, a value of the wrong type or range, a key twice.
    pub fn parse(files: &[(&str, &str)]) -> Result<Self, Vec<String>> {
        let mut rules = Self::default();
        let mut errors = Vec::new();
        for (name, text) in files {
            let table = match text.parse::<Table>() {
                Ok(table) => table,
                Err(error) => {
                    errors.push(format!("{name}: {error}"));
                    continue;
                }
            };
            let mut file = File {
                name,
                errors: &mut errors,
            };
            match *name {
                EXCLUDE => rules.read_exclude(&table, &mut file),
                PORTALS => rules.read_portals(&table, &mut file),
                SPAWNS => rules.read_spawns(&table, &mut file),
                SHOPS => rules.read_shops(&table, &mut file),
                RECIPES => rules.read_recipes(&table, &mut file),
                _ => file.error(
                    "",
                    format!("not a file of the capture rules (they are {})", FILES.join(", ")),
                ),
            }
        }
        if errors.is_empty() { Ok(rules) } else { Err(errors) }
    }

    fn read_exclude(&mut self, table: &Table, file: &mut File<'_>) {
        file.keys("", table, &["from", "maps"]);
        self.exclude_from = file.int(table, "", "from", false);
        for (index, value) in file.array(table, "", "maps").iter().enumerate() {
            match value.as_integer().and_then(|map| u16::try_from(map).ok()) {
                Some(map) => {
                    if !self.exclude.insert(map) {
                        file.error("maps", format!("map {map} twice"));
                    }
                }
                None => file.error("maps", format!("entry {} is not a map number", index + 1)),
            }
        }
    }

    fn read_portals(&mut self, table: &Table, file: &mut File<'_>) {
        file.keys("", table, &["portal"]);
        for (index, portal) in file.tables(table, "", "portal").into_iter().enumerate() {
            let at = format!("portal {}", index + 1);
            file.keys(
                &at,
                portal,
                &["map", "x", "y", "to_map", "leads_to", "to_x", "to_y", "cell", "type"],
            );
            let key = (
                file.int::<u16>(portal, &at, "map", true),
                file.int::<u16>(portal, &at, "x", true),
                file.int::<u16>(portal, &at, "y", true),
                file.int::<u16>(portal, &at, "to_map", true),
            );
            let to = match (
                file.int::<u16>(portal, &at, "to_x", false),
                file.int::<u16>(portal, &at, "to_y", false),
            ) {
                (Some(x), Some(y)) => Some((x, y)),
                (None, None) => None,
                _ => {
                    file.error(&at, "`to_x` without `to_y` or the reverse".to_owned());
                    None
                }
            };
            let cell = match portal.get("cell") {
                None => None,
                Some(value) => {
                    let pair = value.as_array().and_then(|pair| match pair.as_slice() {
                        [x, y] => Some((
                            x.as_integer().and_then(|x| u16::try_from(x).ok())?,
                            y.as_integer().and_then(|y| u16::try_from(y).ok())?,
                        )),
                        _ => None,
                    });
                    if pair.is_none() {
                        file.error(&at, "`cell` is not [x, y]".to_owned());
                    }
                    pair
                }
            };
            if to.is_none() && cell.is_none() {
                file.error(&at, "neither a destination nor a cell".to_owned());
            }
            let leads_to = file.int::<u16>(portal, &at, "leads_to", false);
            let kind = file.int::<i8>(portal, &at, "type", false);
            if leads_to.is_some() && to.is_none() {
                file.error(&at, "`leads_to` without `to_x` and `to_y`".to_owned());
            }
            if let (Some(map), Some(x), Some(y), Some(to_map)) = key
                && self
                    .portals
                    .insert(
                        (map, x, y, to_map),
                        PortalFix {
                            leads_to,
                            to,
                            cell,
                            kind,
                        },
                    )
                    .is_some()
            {
                file.error(
                    &at,
                    format!("the portal of map {map} at {x}, {y} to map {to_map} twice"),
                );
            }
        }
    }

    fn read_spawns(&mut self, table: &Table, file: &mut File<'_>) {
        file.keys("", table, &["defaults", "monster", "npc", "remove"]);
        if let Some(defaults) = table.get("defaults") {
            match defaults.as_table() {
                Some(defaults) => {
                    file.keys("defaults", defaults, &["effect_delay"]);
                    self.effect_delay = file.int(defaults, "defaults", "effect_delay", false);
                }
                None => file.error("defaults", "is not a table".to_owned()),
            }
        }
        let mut order = 0;
        for kind in [Kind::Monster, Kind::Npc] {
            let allowed: &[&str] = match kind {
                Kind::Monster => &["map", "id", "vnum", "x", "y", "dir", "moves", "respawn"],
                Kind::Npc => &[
                    "map",
                    "id",
                    "vnum",
                    "x",
                    "y",
                    "dir",
                    "moves",
                    "dialog",
                    "effect",
                    "effect_delay",
                ],
            };
            for (index, entry) in file.tables(table, "", kind.name()).into_iter().enumerate() {
                let at = format!("{} {}", kind.name(), index + 1);
                file.keys(&at, entry, allowed);
                order += 1;
                let fix = SpawnFix {
                    vnum: file.int(entry, &at, "vnum", false),
                    x: file.int(entry, &at, "x", false),
                    y: file.int(entry, &at, "y", false),
                    dir: file.int(entry, &at, "dir", false),
                    moves: file.bool(entry, &at, "moves"),
                    respawn: file.int(entry, &at, "respawn", false),
                    dialog: file.int(entry, &at, "dialog", false),
                    effect: file.int(entry, &at, "effect", false),
                    effect_delay: file.int(entry, &at, "effect_delay", false),
                    order,
                };
                if let (Some(map), Some(id)) = (
                    file.int::<u16>(entry, &at, "map", true),
                    file.int(entry, &at, "id", true),
                ) && self.spawns.insert((kind, map, id), fix).is_some()
                {
                    file.error(&at, format!("{} {id} of map {map} twice", kind.name()));
                }
            }
        }
        for (index, entry) in file.tables(table, "", "remove").into_iter().enumerate() {
            let at = format!("remove {}", index + 1);
            file.keys(&at, entry, &["kind", "map", "id"]);
            let kind = match entry.get("kind").and_then(Value::as_str) {
                Some("monster") => Some(Kind::Monster),
                Some("npc") => Some(Kind::Npc),
                _ => {
                    file.error(&at, "kind is not \"monster\" or \"npc\"".to_owned());
                    None
                }
            };
            if let (Some(kind), Some(map), Some(id)) = (
                kind,
                file.int::<u16>(entry, &at, "map", true),
                file.int(entry, &at, "id", true),
            ) && !self.removed.insert((kind, map, id))
            {
                file.error(&at, format!("{} {id} of map {map} twice", kind.name()));
            }
        }
    }

    fn read_shops(&mut self, table: &Table, file: &mut File<'_>) {
        file.keys("", table, &["names", "shop"]);
        for (index, entry) in file.tables(table, "", "shop").into_iter().enumerate() {
            let at = format!("shop {}", index + 1);
            file.keys(&at, entry, &["npc", "menu", "tab"]);
            let npc = file.int::<u32>(entry, &at, "npc", true);
            let mut shop = HandShop {
                menu: file.int(entry, &at, "menu", false),
                tabs: Vec::new(),
            };
            for (number, tab) in file.tables(entry, &at, "tab").into_iter().enumerate() {
                let at = format!("{at}, tab {}", number + 1);
                file.keys(&at, tab, &["tab", "items"]);
                let Some(tab_number) = file.int::<u8>(tab, &at, "tab", true) else {
                    continue;
                };
                let mut items = Vec::new();
                for item in file.array(tab, &at, "items") {
                    match item.as_integer().and_then(|item| u32::try_from(item).ok()) {
                        Some(item) => items.push(item),
                        None => file.error(&at, "`items` holds a value that is not an item number".to_owned()),
                    }
                }
                if items.is_empty() {
                    file.error(&at, "no items".to_owned());
                }
                if shop.tabs.iter().any(|(other, _)| *other == tab_number) {
                    file.error(&at, format!("tab {tab_number} twice"));
                }
                shop.tabs.push((tab_number, items));
            }
            if shop.tabs.is_empty() {
                file.error(&at, "no tab".to_owned());
            }
            if let Some(npc) = npc
                && self.shop_listings.insert(npc, shop).is_some()
            {
                file.error(&at, format!("npc {npc} twice"));
            }
        }
        let Some(names) = table.get("names") else {
            return;
        };
        let Some(names) = names.as_table() else {
            file.error("names", "is not a table".to_owned());
            return;
        };
        for (npc, name) in names {
            match (npc.parse::<u32>(), name.as_str()) {
                (Ok(npc), Some(name)) if !name.trim().is_empty() && !name.contains('\u{fffd}') => {
                    self.shop_names.insert(npc, name.to_owned());
                }
                (Ok(_), _) => file.error("names", format!("{npc}: not a name")),
                (Err(_), _) => file.error("names", format!("{npc}: not an NPC placement number")),
            }
        }
    }

    fn read_recipes(&mut self, table: &Table, file: &mut File<'_>) {
        file.keys("", table, &["recipe"]);
        for (index, entry) in file.tables(table, "", "recipe").into_iter().enumerate() {
            let at = format!("recipe {}", index + 1);
            file.keys(
                &at,
                entry,
                &["item", "amount", "npc", "npc_vnum", "producer_item", "materials"],
            );
            let mut recipe = HandRecipe {
                item: file.int(entry, &at, "item", true).unwrap_or_default(),
                amount: file.int(entry, &at, "amount", false).unwrap_or(1),
                npc: file.int(entry, &at, "npc", false),
                npc_vnum: file.int(entry, &at, "npc_vnum", false),
                producer_item: file.int(entry, &at, "producer_item", false),
                materials: Vec::new(),
            };
            let producers = [
                recipe.npc.is_some(),
                recipe.npc_vnum.is_some(),
                recipe.producer_item.is_some(),
            ];
            if producers.iter().filter(|set| **set).count() != 1 {
                file.error(&at, "not exactly one of npc, npc_vnum and producer_item".to_owned());
            }
            for (number, material) in file.tables(entry, &at, "materials").into_iter().enumerate() {
                let at = format!("{at}, material {}", number + 1);
                file.keys(&at, material, &["item", "amount"]);
                if let (Some(item), Some(amount)) = (
                    file.int(material, &at, "item", true),
                    file.int(material, &at, "amount", true),
                ) {
                    recipe.materials.push((item, amount));
                }
            }
            if recipe.materials.is_empty() {
                file.error(&at, "no materials".to_owned());
            }
            self.recipes.push(recipe);
        }
    }
}

/// A file being read, and the problems found.
struct File<'a> {
    name: &'a str,
    errors: &'a mut Vec<String>,
}

impl File<'_> {
    fn error(&mut self, at: &str, message: String) {
        if at.is_empty() {
            self.errors.push(format!("{}: {message}", self.name));
        } else {
            self.errors.push(format!("{}: {at}: {message}", self.name));
        }
    }

    fn keys(&mut self, at: &str, table: &Table, allowed: &[&str]) {
        for key in table.keys() {
            if !allowed.contains(&key.as_str()) {
                self.error(at, format!("`{key}` is not a key here ({})", allowed.join(", ")));
            }
        }
    }

    fn int<T: TryFrom<i64>>(&mut self, table: &Table, at: &str, key: &str, required: bool) -> Option<T> {
        match table.get(key) {
            None => {
                if required {
                    self.error(at, format!("`{key}` is missing"));
                }
                None
            }
            Some(value) => {
                let value = value.as_integer().and_then(|value| T::try_from(value).ok());
                if value.is_none() {
                    self.error(at, format!("`{key}` is not a number in range"));
                }
                value
            }
        }
    }

    fn bool(&mut self, table: &Table, at: &str, key: &str) -> Option<bool> {
        let value = table.get(key)?;
        let value = value.as_bool();
        if value.is_none() {
            self.error(at, format!("`{key}` is not true or false"));
        }
        value
    }

    fn array<'t>(&mut self, table: &'t Table, at: &str, key: &str) -> &'t [Value] {
        match table.get(key) {
            None => &[],
            Some(Value::Array(values)) => values,
            Some(_) => {
                self.error(at, format!("`{key}` is not a list"));
                &[]
            }
        }
    }

    fn tables<'t>(&mut self, table: &'t Table, at: &str, key: &str) -> Vec<&'t Table> {
        let mut out = Vec::new();
        for value in self.array(table, at, key) {
            match value.as_table() {
                Some(table) => out.push(table),
                None => self.error(at, format!("`{key}` holds a value that is not a table")),
            }
        }
        out
    }
}
