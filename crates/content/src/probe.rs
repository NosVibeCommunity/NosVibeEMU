//! The probe's mutations (`docs/spec/content/reload.md` §3, decision D47): one change set per part, built on the files
//! of a version's source (documents edited by key, grid bytes by offset), so applying them also runs
//! [`crate::prepare`]. Every mutation is accepted by `prepare` and changes exactly its part.
//!
//! They pick their place generically ([`focus`]), so they run on the synthetic content and on the full content alike.

use crate::grid::{CellFlags, CellPos, Grid};
use crate::kinds::effect::Slot;
use crate::kinds::item::ItemDef;
use crate::kinds::map::MapDef;
use crate::kinds::portal::Destination;
use crate::kinds::spawn::MapSpawns;
use crate::kinds::text::Lang;
use crate::reload::ContentPart;
use crate::source::{
    BAZAAR_FILE, CARDS_FOLDER, CELLONS_FILE, CLASSES_FILE, COMPANIONS_FILE, ChangeSet, DIALOGS_FILE, EQUIPMENT_FILE,
    FAMILIES_FILE, FORMULA_FILE, GRIDS_FOLDER, ITEMS_FOLDER, MAP_DROPS_FILE, MAPS_FOLDER, MONSTER_DROPS_FOLDER,
    MONSTERS_FOLDER, PORTALS_FOLDER, PROGRESSION_FILE, RECIPES_FILE, RUNES_FILE, SHELLS_FILE, SKILLS_FOLDER,
    SOCIAL_FILE, SPECIALISTS_FILE, Source, TATTOOS_FILE, WORLD_FILE, grid_path, shops_path, spawns_path, text_path,
};
use crate::version::Content;
use core::fmt;
use effects::Reference;
use ids::{CardId, Class, ItemKind, ItemVnum, MapId, PortalId, SkillVnum, TextTable};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Where the mutations act: a base map with a portal, a walkable 3×3 square on it that no portal, destination or
/// world place uses (the probe puts its players there; [`mutation`] of [`ContentPart::MapGrid`] blocks it), and the
/// class whose base speed [`ContentPart::BaseSpeed`] changes (the probe players').
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Focus {
    /// The map.
    pub map: MapId,
    /// The top left cell of the square.
    pub square: CellPos,
    /// The probe players' class.
    pub class: Class,
}

impl Focus {
    /// The 9 cells of the square, row after row.
    pub fn cells(&self) -> impl Iterator<Item = CellPos> + '_ {
        (0..3).flat_map(move |dy| (0..3).map(move |dx| CellPos::new(self.square.x + dx, self.square.y + dy)))
    }

    /// Whether a cell is in the square.
    #[must_use]
    pub const fn contains(&self, cell: CellPos) -> bool {
        cell.x >= self.square.x && cell.x < self.square.x + 3 && cell.y >= self.square.y && cell.y < self.square.y + 3
    }
}

/// Why a mutation cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeError {
    /// No document of the source defines it.
    NoDocument {
        /// `map` or `portal`.
        kind: &'static str,
        /// Its ID.
        id: u32,
    },
    /// A file of the source is not the document it should be (cannot happen for a checked version).
    BadFile(String),
    /// The content does not allow it (the reason).
    NotPossible(&'static str),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDocument { kind, id } => write!(f, "no document defines {kind} {id}"),
            Self::BadFile(path) => write!(f, "{path} is not a document the probe can edit"),
            Self::NotPossible(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for ProbeError {}

/// The focus of the mutations: the first base map (in ID order) with a portal and a walkable 3×3 square whose cells no
/// portal stands on or leads to and no world place uses, on any map drawn on the same grid.
#[must_use]
pub fn focus(content: &Content, class: Class) -> Option<Focus> {
    content
        .maps()
        .iter()
        .filter(|map| map.flags().is_base() && content.portals_on(map.id()).len() > 0)
        .find_map(|map| {
            let grid = map.grid();
            let pinned = pinned_on_grid(content, map.client_map());
            let fits = |x: u16, y: u16| {
                (0..3).all(|dy| {
                    (0..3).all(|dx| {
                        let cell = CellPos::new(x + dx, y + dy);
                        grid.is_walkable(cell) && !pinned.contains(&cell)
                    })
                })
            };
            let (width, height) = (grid.width(), grid.height());
            (0..height.saturating_sub(2))
                .flat_map(|y| (0..width.saturating_sub(2)).map(move |x| (x, y)))
                .find(|&(x, y)| fits(x, y))
                .map(|(x, y)| Focus {
                    map: map.id(),
                    square: CellPos::new(x, y),
                    class,
                })
        })
}

/// The change set that changes `part` around `focus` (an exhaustive match: a new part does not compile without its
/// mutation):
///
/// - `MapGrid`: the square's cells blocked in the focus map's grid, and the client map of another map changed
///   ([`client_map_swap`]) when one can be;
/// - `MapAttributes`: the focus map's music, and its link ([`link_partner`]): taken out when it has one, made when it
///   has none;
/// - `Portals`: on the focus map, a portal added, one moved, one disabled or enabled, and one removed (with fewer than
///   three portals, the first is moved and flipped, and the second removed);
/// - `WorldSettings`: the portal cooldown;
/// - `BaseSpeed`: the focus class's base speed;
/// - the game data's parts: [`game_data`]; the server data's (`Spawns`, `Drops`, `Progression`, `SpecialistRules`,
///   `CompanionRules`): [`server_data`]; the economy data's (`Dialogs`, `Shops`, `Recipes`, `UpgradeRules`):
///   [`economy_data`]; the social and economy rules' (`SocialRules`, `FamilyRules`, `BazaarRules`): [`social_data`].
///
/// # Errors
///
/// [`ProbeError`] when the content's files do not hold what the mutation edits.
pub fn mutation(part: ContentPart, content: &Content, focus: &Focus) -> Result<ChangeSet, ProbeError> {
    let mut edits = Edits::new(content.source());
    match part {
        ContentPart::MapGrid => {
            let map = content.map(focus.map).ok_or(ProbeError::NoDocument {
                kind: "map",
                id: u32::from(focus.map.get()),
            })?;
            let path = grid_path(map.client_map());
            let mut bytes = map.grid().to_bytes();
            let width = usize::from(map.grid().width());
            for cell in focus.cells() {
                let index = Grid::HEADER_LEN + usize::from(cell.y) * width + usize::from(cell.x);
                if let Some(byte) = bytes.get_mut(index) {
                    *byte |= CellFlags::NOT_WALKABLE;
                }
            }
            edits.raw.write(path, bytes);
            if let Some((swapped, client_map)) = client_map_swap(content, focus) {
                let new_grid = grid_path(client_map);
                if content.source().file(&new_grid).is_none()
                    && let Some(own) = content
                        .map(swapped)
                        .and_then(|map| content.source().file(&grid_path(map.client_map())))
                {
                    // A copy of its own grid under the new number, sharing the bytes.
                    edits.raw.write(new_grid, Arc::clone(own));
                }
                let entry = edits.entry(MAPS_FOLDER, "map", u32::from(swapped.get()))?;
                entry.insert("client_map".into(), toml::Value::Integer(i64::from(client_map.get())));
            }
        }
        ContentPart::MapAttributes => {
            let entry = edits.entry(MAPS_FOLDER, "map", u32::from(focus.map.get()))?;
            let music = entry.get("music").and_then(toml::Value::as_integer).unwrap_or(0);
            entry.insert(
                "music".into(),
                toml::Value::Integer(other_value(music, i64::from(u32::MAX))),
            );
            // The link: taken out when the focus map has one, else made with its partner (both sides name each other).
            let linked = content.map(focus.map).and_then(MapDef::linked);
            if let Some(partner) = link_partner(content, focus) {
                for (map, other) in [(focus.map, partner), (partner, focus.map)] {
                    let entry = edits.entry(MAPS_FOLDER, "map", u32::from(map.get()))?;
                    if linked.is_some() {
                        entry.remove("linked");
                    } else {
                        entry.insert("linked".into(), toml::Value::Integer(i64::from(other.get())));
                    }
                }
            }
        }
        ContentPart::Portals => portals(&mut edits, content, focus)?,
        ContentPart::WorldSettings => {
            let portals = edits.table(WORLD_FILE, "portals")?;
            let cooldown = portals
                .get("cooldown_ms")
                .and_then(toml::Value::as_integer)
                .unwrap_or(0);
            portals.insert(
                "cooldown_ms".into(),
                toml::Value::Integer(other_value(cooldown, i64::from(u32::MAX))),
            );
        }
        ContentPart::BaseSpeed => {
            let speeds = edits.table(WORLD_FILE, "base_speed")?;
            let key = class_key(focus.class);
            let speed = speeds.get(key).and_then(toml::Value::as_integer).unwrap_or(1);
            speeds.insert(key.into(), toml::Value::Integer(other_value(speed, i64::from(u8::MAX))));
        }
        ContentPart::Formula => {
            // The whole document, written from the current constants (the content may have no `formula.toml`), with
            // the +15 changed.
            let mut doc = content.formula().to_doc();
            doc.base.bonus = i32::try_from(other_value(i64::from(doc.base.bonus), 1000)).unwrap_or(0);
            let text = toml::to_string(&doc).map_err(|_| ProbeError::BadFile(FORMULA_FILE.to_owned()))?;
            edits.raw.write(FORMULA_FILE, text.into_bytes());
        }
        ContentPart::ItemStats
        | ContentPart::ItemAttributes
        | ContentPart::Cards
        | ContentPart::Skills
        | ContentPart::Texts
        | ContentPart::Monsters
        | ContentPart::Shells
        | ContentPart::Runes
        | ContentPart::Cellons
        | ContentPart::Tattoos
        | ContentPart::BaseStats => game_data(part, &mut edits, content, focus)?,
        ContentPart::Spawns
        | ContentPart::Drops
        | ContentPart::Progression
        | ContentPart::SpecialistRules
        | ContentPart::CompanionRules => {
            server_data(part, &mut edits, content, focus)?;
        }
        ContentPart::Dialogs | ContentPart::Shops | ContentPart::Recipes | ContentPart::UpgradeRules => {
            economy_data(part, &mut edits, content)?;
        }
        ContentPart::SocialRules | ContentPart::FamilyRules | ContentPart::BazaarRules => {
            social_data(part, &mut edits)?;
        }
    }
    edits.finish()
}

/// The mutations of the economy parts (format 5, see [`mutation`]):
///
/// - `Dialogs`: the first dialog with a run loses its first run (a run a request then lacks), else the first dialog's
///   first shopping tab;
/// - `Shops`: the first item shop's first row gets a price one above (or below) what it costs now (a price read by a
///   buy);
/// - `Recipes`: the first recipe's first material amount;
/// - `UpgradeRules`: the first normal upgrade row's failure rate (a rate read by an attempt).
fn economy_data(part: ContentPart, edits: &mut Edits<'_>, content: &Content) -> Result<(), ProbeError> {
    let none = |what| ProbeError::NotPossible(what);
    match part {
        ContentPart::Dialogs => {
            let dialogs = content.dialogs().all();
            let dialog = dialogs
                .iter()
                .find(|dialog| !dialog.runs.is_empty())
                .or_else(|| dialogs.iter().find(|dialog| !dialog.shopping.is_empty()))
                .ok_or(none("the content has no dialog with a button"))?;
            let entry = edits.entry_in(DIALOGS_FILE, "dialog", dialog.id)?;
            let key = if dialog.runs.is_empty() { "shopping" } else { "run" };
            if let Some(list) = entry.get_mut(key).and_then(toml::Value::as_array_mut)
                && !list.is_empty()
            {
                list.remove(0);
            }
        }
        ContentPart::Shops => {
            let (map, shop) = content
                .shops()
                .iter()
                .find(|(_, shop)| !shop.items.is_empty())
                .ok_or(none("the content has no item shop"))?;
            let row = shop.items.first().ok_or(none("the content has no item shop"))?;
            let price = row
                .price
                .or_else(|| content.item(row.item).map(|item| item.attributes().price))
                .unwrap_or(1);
            let path = shops_path(map);
            let entry = edits.entry_keyed(&path, "shop", "npc", shop.npc.get())?;
            let first = entry
                .get_mut("tab")
                .and_then(toml::Value::as_array_mut)
                .and_then(|tabs| tabs.first_mut())
                .and_then(|tab| tab.get_mut("items"))
                .and_then(toml::Value::as_array_mut)
                .and_then(|items| items.first_mut())
                .and_then(toml::Value::as_table_mut)
                .ok_or(ProbeError::BadFile(path))?;
            let other = other_value(i64::try_from(price).unwrap_or(i64::MAX), i64::from(u32::MAX)).max(1);
            first.insert("price".into(), toml::Value::Integer(other));
        }
        ContentPart::Recipes => {
            let recipe = content
                .recipes()
                .all()
                .first()
                .ok_or(none("the content has no recipe"))?;
            let entry = edits.entry_in(RECIPES_FILE, "recipe", recipe.id)?;
            let material = entry
                .get_mut("materials")
                .and_then(toml::Value::as_array_mut)
                .and_then(|materials| materials.first_mut())
                .and_then(toml::Value::as_table_mut)
                .ok_or(none("the first recipe has no material"))?;
            bump_within(material, "amount", i64::from(u16::MAX));
        }
        ContentPart::UpgradeRules => {
            let rules = content.upgrade_rules();
            let row = rules
                .doc()
                .upgrade
                .first()
                .ok_or(none("the content has no upgrade row"))?;
            let most = i64::from(crate::kinds::cost::RATE_UNIT - row.fixed);
            let upgrade = row.upgrade;
            let entry = edits.entry_keyed(EQUIPMENT_FILE, "upgrade", "upgrade", u32::from(upgrade))?;
            let fail = entry.get("fail").and_then(toml::Value::as_integer).unwrap_or(0);
            entry.insert("fail".into(), toml::Value::Integer(other_value(fail, most)));
        }
        _ => return Err(none("not an economy part")),
    }
    Ok(())
}

/// The mutations of the social and economy rules (format 6, see [`mutation`]), each a value its system reads at use:
///
/// - `SocialRules`: `[chat] say_max_chars` (map chat's cut);
/// - `FamilyRules`: `[create] fee` (the founding's gold);
/// - `BazaarRules`: `[without_medal] max_listings` (a registration's limit).
fn social_data(part: ContentPart, edits: &mut Edits<'_>) -> Result<(), ProbeError> {
    let (file, table, key, most) = match part {
        ContentPart::SocialRules => (
            SOCIAL_FILE,
            "chat",
            "say_max_chars",
            i64::from(crate::kinds::social::MAX_CHAT_CHARS),
        ),
        ContentPart::FamilyRules => (FAMILIES_FILE, "create", "fee", i64::MAX),
        ContentPart::BazaarRules => (BAZAAR_FILE, "without_medal", "max_listings", i64::from(u16::MAX)),
        _ => return Err(ProbeError::NotPossible("not a social part")),
    };
    bump_within(edits.table(file, table)?, key, most);
    Ok(())
}

/// The item the game-data mutations change and the probe players wear: the first weapon, in ID order, else the first
/// item.
#[must_use]
pub fn probe_item(content: &Content) -> Option<ItemVnum> {
    let items = content.items();
    items
        .iter()
        .find(|item| item.stats().kind == ItemKind::Weapon)
        .or_else(|| items.iter().next())
        .map(ItemDef::id)
}

/// The change set that removes an item definition (while the probe players wear it: its instances become inert,
/// plan phase 4, D67), the tattoo designs it is, the starting items that give it (`world.toml`'s
/// `[[start.items]]`, which must name an item that exists), and the drops that drop it.
///
/// # Errors
///
/// [`ProbeError`] when the files do not hold it.
pub fn remove_item(content: &Content, item: ItemVnum) -> Result<ChangeSet, ProbeError> {
    let mut edits = Edits::new(content.source());
    edits.remove_entry(ITEMS_FOLDER, "item", item.get())?;
    if content.tattoos().design(item).is_some() {
        edits.document(TATTOOS_FILE)?;
        edits.edited.insert(TATTOOS_FILE.to_owned());
        edits
            .entries(TATTOOS_FILE, "tattoo")?
            .retain(|entry| entry.get("item").and_then(toml::Value::as_integer) != Some(i64::from(item.get())));
    }
    let gives =
        |entry: &toml::Value| entry.get("item").and_then(toml::Value::as_integer) == Some(i64::from(item.get()));
    let starts = edits
        .document(WORLD_FILE)?
        .get_mut("start")
        .and_then(|start| start.get_mut("items"))
        .and_then(toml::Value::as_array_mut);
    if let Some(starts) = starts
        && starts.iter().any(gives)
    {
        starts.retain(|entry| !gives(entry));
        edits.edited.insert(WORLD_FILE.to_owned());
    }
    for list in content
        .drops()
        .iter()
        .filter(|list| list.drops.iter().any(|drop| drop.item == item))
    {
        let entry = edits.entry(MONSTER_DROPS_FOLDER, "monster", list.monster.get())?;
        if let Some(drops) = entry.get_mut("drops").and_then(toml::Value::as_array_mut) {
            drops.retain(|drop| !gives(drop));
        }
    }
    if content.map_drops().all().iter().any(|drop| drop.drop.item == item) {
        edits.edited.insert(MAP_DROPS_FILE.to_owned());
        edits.entries(MAP_DROPS_FILE, "drop")?.retain(|drop| !gives(drop));
    }
    // Shop rows that sell it (a tab left empty goes, and a shop left without a tab), and recipes that make or spend it.
    for (map, _) in content
        .shops()
        .iter()
        .filter(|(_, shop)| shop.items.iter().any(|row| row.item == item))
    {
        let path = shops_path(map);
        edits.edited.insert(path.clone());
        for shop in edits.entries(&path, "shop")?.iter_mut() {
            if let Some(tabs) = shop.get_mut("tab").and_then(toml::Value::as_array_mut) {
                for tab in tabs.iter_mut() {
                    if let Some(rows) = tab.get_mut("items").and_then(toml::Value::as_array_mut) {
                        rows.retain(|row| !gives(row));
                    }
                }
                tabs.retain(|tab| {
                    tab.get("items")
                        .and_then(toml::Value::as_array)
                        .is_none_or(|rows| !rows.is_empty())
                });
            }
        }
        edits.entries(&path, "shop")?.retain(|shop| {
            shop.get("tab")
                .and_then(toml::Value::as_array)
                .is_some_and(|tabs| !tabs.is_empty())
        });
    }
    let names = |recipe: &crate::kinds::recipe::RecipeDef| {
        recipe.item == item
            || recipe.materials.iter().any(|material| material.vnum() == item)
            || recipe.producer == crate::kinds::recipe::Producer::Item(item)
    };
    if content.recipes().all().iter().any(names) {
        let gone: Vec<i64> = content
            .recipes()
            .all()
            .iter()
            .filter(|recipe| names(recipe))
            .map(|recipe| i64::from(recipe.id))
            .collect();
        edits.edited.insert(RECIPES_FILE.to_owned());
        edits
            .entries(RECIPES_FILE, "recipe")?
            .retain(|recipe| !gone.contains(&recipe.get("id").and_then(toml::Value::as_integer).unwrap_or(-1)));
    }
    edits.finish()
}

/// The mutations of the game-data parts (see [`mutation`]):
///
/// - `ItemStats`: the [`probe_item`]'s most damage (a weapon's attack), else its level;
/// - `ItemAttributes`: the probe item's price;
/// - `Cards`: the card a probe item's slot names (a worn item's proc), else the first card: its duration;
/// - `Skills`: the first tattoo design's first skill (a tattoo's effect), else the first skill: its first slot that
///   names no definition, its first value moved away from 0, else its cooldown;
/// - `Texts`: the positive text of the first BCard template, in `uk`, gets a mark at its end;
/// - `Monsters`: the level of the probe partner's monster ([`partner_monster`]);
/// - `Shells`: the first shell option's first range, its most value;
/// - `Runes`: the first rune's first value at tier 1;
/// - `Cellons`: the first cellon option's range at level 1, its most value;
/// - `Tattoos`: the first design's skills, the first moved to the end (a design's skill per level);
/// - `BaseStats`: the focus class's melee attack constant.
fn game_data(part: ContentPart, edits: &mut Edits<'_>, content: &Content, focus: &Focus) -> Result<(), ProbeError> {
    let none = |what| ProbeError::NotPossible(what);
    match part {
        ContentPart::ItemStats => {
            let item = probe_item(content).ok_or(none("the content has no item"))?;
            let entry = edits.entry(ITEMS_FOLDER, "item", item.get())?;
            if let Some(damage) = entry.get_mut("damage").and_then(toml::Value::as_array_mut)
                && let Some(most) = damage.get_mut(1)
            {
                let value = most.as_integer().unwrap_or(0);
                *most = toml::Value::Integer(other_value(value, i64::from(u16::MAX)));
            } else {
                bump(entry, "level", i64::from(u8::MAX));
            }
        }
        ContentPart::ItemAttributes => {
            let item = probe_item(content).ok_or(none("the content has no item"))?;
            bump(edits.entry(ITEMS_FOLDER, "item", item.get())?, "price", i64::MAX);
        }
        ContentPart::Cards => {
            let card = probe_card(content).ok_or(none("the content has no card"))?;
            bump(
                edits.entry(CARDS_FOLDER, "card", u32::from(card.get()))?,
                "duration",
                i64::from(i32::MAX),
            );
        }
        ContentPart::Skills => {
            let skill = probe_skill(content).ok_or(none("the content has no skill"))?;
            let def = content.skill(skill).ok_or(none("the content has no skill"))?;
            let slot = def.effects.iter().position(|slot| slot.references().next().is_none());
            let entry = edits.entry(SKILLS_FOLDER, "skill", u32::from(skill.get()))?;
            let effect = slot.and_then(|index| {
                entry
                    .get_mut("effects")
                    .and_then(toml::Value::as_array_mut)
                    .and_then(|effects| effects.get_mut(index))
                    .and_then(toml::Value::as_table_mut)
            });
            match effect {
                Some(effect) => {
                    let first = effect.get("first").and_then(toml::Value::as_integer).unwrap_or(0);
                    let moved = if first < 0 { first - 1 } else { first + 1 };
                    effect.insert("first".into(), toml::Value::Integer(moved));
                }
                None => bump(entry, "cooldown", i64::from(u16::MAX)),
            }
        }
        ContentPart::Texts => {
            let template = content
                .texts()
                .templates()
                .all()
                .first()
                .ok_or(none("the content has no BCard template"))?;
            let path = text_path(Lang::Uk, TextTable::BCard);
            let bytes = content
                .source()
                .file(&path)
                .ok_or_else(|| ProbeError::BadFile(path.clone()))?;
            let text = core::str::from_utf8(bytes).map_err(|_| ProbeError::BadFile(path.clone()))?;
            let prefix = format!("{}\t", template.text);
            let mut edited = String::with_capacity(text.len() + 8);
            for line in text.split_inclusive('\n') {
                match line.strip_prefix(&prefix) {
                    Some(rest) => {
                        let body = rest.trim_end_matches(['\r', '\n']);
                        edited.push_str(&prefix);
                        edited.push_str(body);
                        edited.push_str(" (probe)");
                        edited.push_str(&rest[body.len()..]);
                    }
                    None => edited.push_str(line),
                }
            }
            edits.raw.write(path, edited.into_bytes());
        }
        ContentPart::Monsters => {
            let monster = partner_monster(content).ok_or(none("the content has no monster"))?;
            bump(
                edits.entry(MONSTERS_FOLDER, "monster", monster.id.get())?,
                "level",
                i64::from(u8::MAX),
            );
        }
        ContentPart::Shells => {
            let option = content
                .shells()
                .options()
                .first()
                .ok_or(none("the content has no shell option"))?;
            let entry = edits.entry_in(SHELLS_FILE, "option", u32::from(option.id.get()))?;
            let ranges = entry
                .get_mut("ranges")
                .and_then(toml::Value::as_table_mut)
                .ok_or(none("the first shell option has no range"))?;
            let range = ranges
                .iter_mut()
                .find_map(|(_, range)| range.as_array_mut())
                .ok_or(none("the first shell option has no range"))?;
            bump_at(range, 1);
        }
        ContentPart::Runes => {
            let rune = content.runes().runes().first().ok_or(none("the content has no rune"))?;
            let entry = edits.entry_in(RUNES_FILE, "rune", u32::from(rune.id.get()))?;
            let first = entry
                .get_mut("first")
                .and_then(toml::Value::as_array_mut)
                .ok_or(none("the first rune has no values"))?;
            bump_at(first, 0);
        }
        ContentPart::Cellons => {
            let option = content
                .cellons()
                .options()
                .first()
                .ok_or(none("the content has no cellon option"))?;
            let entry = edits.entry_in(CELLONS_FILE, "option", u32::from(option.id.get()))?;
            let range = entry
                .get_mut("ranges")
                .and_then(toml::Value::as_array_mut)
                .and_then(|ranges| ranges.first_mut())
                .and_then(toml::Value::as_array_mut)
                .ok_or(none("the first cellon option has no range"))?;
            bump_at(range, 1);
        }
        ContentPart::Tattoos => {
            let design = content
                .tattoos()
                .designs()
                .first()
                .ok_or(none("the content has no tattoo design"))?;
            if design.skills.len() < 2 {
                return Err(none("the first tattoo design has one skill"));
            }
            let entry = edits.entry_keyed(TATTOOS_FILE, "tattoo", "item", design.item.get())?;
            if let Some(skills) = entry.get_mut("skills").and_then(toml::Value::as_array_mut) {
                skills.rotate_left(1);
            }
        }
        ContentPart::BaseStats => {
            if content.classes().get(focus.class).is_none() {
                return Err(none("the content has no class constants"));
            }
            let entry = edits.entry_keyed_text(CLASSES_FILE, "class", "class", class_key(focus.class))?;
            if !entry.contains_key("attack") {
                entry.insert("attack".into(), toml::Value::Table(toml::Table::new()));
            }
            if let Some(attack) = entry.get_mut("attack").and_then(toml::Value::as_table_mut) {
                bump(attack, "melee", i64::from(i32::MAX));
            }
        }
        ContentPart::MapGrid
        | ContentPart::MapAttributes
        | ContentPart::Portals
        | ContentPart::WorldSettings
        | ContentPart::BaseSpeed
        | ContentPart::Spawns
        | ContentPart::Drops
        | ContentPart::Progression
        | ContentPart::SpecialistRules
        | ContentPart::CompanionRules
        | ContentPart::Dialogs
        | ContentPart::Shops
        | ContentPart::Recipes
        | ContentPart::UpgradeRules
        | ContentPart::SocialRules
        | ContentPart::FamilyRules
        | ContentPart::BazaarRules
        | ContentPart::Formula => return Err(none("not a game-data part")),
    }
    Ok(())
}

/// The map whose placements the `Spawns` mutation changes: the focus map when it has monster placements, else the
/// first map (in ID order) that has.
#[must_use]
pub fn probe_spawn_map(content: &Content, focus: &Focus) -> Option<MapId> {
    let spawns = content.spawns();
    let has_monsters = |map: MapId| spawns.on(map).is_some_and(|on| !on.monsters().is_empty());
    if has_monsters(focus.map) {
        return Some(focus.map);
    }
    spawns.iter().map(MapSpawns::map).find(|&map| has_monsters(map))
}

/// The mutations of the server data (see [`mutation`]):
///
/// - `Spawns`: on [`probe_spawn_map`], the first monster placement moved to the first walkable cell (row after row)
///   that no placement, portal or world place of the map uses (and outside the focus square on the focus map); the
///   second removed, when there is one;
/// - `Drops`: the first monster drop list's first chance, else the first map drop's chance (one more, or one less at
///   its unit);
/// - `Progression`: the experience a level-1 character needs;
/// - `SpecialistRules`: the drain's interval and the attack cost table's first step (a drain read by a tick, a cost
///   read by a transformed sheet);
/// - `CompanionRules`: a partner's share of a kill's experience (one ten-thousandth more, or less at the most).
fn server_data(part: ContentPart, edits: &mut Edits<'_>, content: &Content, focus: &Focus) -> Result<(), ProbeError> {
    let none = |what| ProbeError::NotPossible(what);
    match part {
        ContentPart::Spawns => {
            let map = probe_spawn_map(content, focus).ok_or(none("the content places no monster"))?;
            let spawns = content.spawns().on(map).ok_or(none("the content places no monster"))?;
            let def = content.map(map).ok_or(ProbeError::NoDocument {
                kind: "map",
                id: u32::from(map.get()),
            })?;
            let mut taken = pinned_on_map(content, map);
            taken.extend(spawns.all().iter().map(|spawn| spawn.cell));
            let grid = def.grid();
            let to = (0..grid.height())
                .flat_map(|y| (0..grid.width()).map(move |x| CellPos::new(x, y)))
                .find(|&cell| {
                    grid.is_walkable(cell) && !taken.contains(&cell) && !(map == focus.map && focus.contains(cell))
                })
                .ok_or(none("the map has no free walkable cell"))?;
            let path = spawns_path(map);
            let mut monsters = spawns.monsters().iter();
            let moved = monsters.next().ok_or(none("the content places no monster"))?;
            let entry = edits.entry_in(&path, "monster", moved.id.get())?;
            entry.insert("x".into(), toml::Value::Integer(i64::from(to.x)));
            entry.insert("y".into(), toml::Value::Integer(i64::from(to.y)));
            if let Some(removed) = monsters.next() {
                let id = removed.id.get();
                edits.entries(&path, "monster")?.retain(|entry| !has_id(entry, id));
            }
        }
        ContentPart::Drops => {
            let first = content
                .drops()
                .iter()
                .find_map(|list| list.drops.first().map(|drop| (list.monster, drop)));
            if let Some((monster, drop)) = first {
                let entry = edits.entry(MONSTER_DROPS_FOLDER, "monster", monster.get())?;
                let chance = entry
                    .get_mut("drops")
                    .and_then(toml::Value::as_array_mut)
                    .and_then(|drops| drops.first_mut())
                    .and_then(toml::Value::as_table_mut)
                    .ok_or(none("the first drop list has no drop"))?;
                bump_within(chance, "chance", i64::from(drop.chance_in));
            } else {
                let drop = content
                    .map_drops()
                    .all()
                    .first()
                    .ok_or(none("the content has no drop"))?;
                let entry = edits.entry_in(MAP_DROPS_FILE, "drop", drop.id)?;
                bump_within(entry, "chance", i64::from(drop.drop.chance_in));
            }
        }
        ContentPart::Progression => {
            if !content.progression().is_present() {
                return Err(none("the content has no progression.toml"));
            }
            let experience = edits.table(PROGRESSION_FILE, "experience")?;
            let level = experience
                .get_mut("level")
                .and_then(toml::Value::as_array_mut)
                .ok_or(none("progression.toml has no level table"))?;
            bump_at(level, 0);
        }
        ContentPart::SpecialistRules => {
            if !content.specialists().is_present() {
                return Err(none("the content has no specialists.toml"));
            }
            let points = edits.table(SPECIALISTS_FILE, "points")?;
            bump(
                points,
                "drain_interval_ms",
                i64::from(crate::kinds::specialist::MAX_TIMING_MS),
            );
            let costs = edits.table(SPECIALISTS_FILE, "costs")?;
            let first = costs
                .get_mut("attack")
                .and_then(toml::Value::as_array_mut)
                .and_then(|rows| rows.first_mut())
                .and_then(toml::Value::as_table_mut)
                .ok_or(none("specialists.toml has no attack cost table"))?;
            bump_within(first, "step", i64::from(u16::MAX));
        }
        ContentPart::CompanionRules => {
            if !content.companions().is_present() {
                return Err(none("the content has no companions.toml"));
            }
            let experience = edits.table(COMPANIONS_FILE, "experience")?;
            let share = experience
                .get_mut("share")
                .and_then(toml::Value::as_table_mut)
                .ok_or(none("companions.toml has no experience share"))?;
            let now = content.companions().experience().share.partner.ten_thousandths();
            let other = if now < crate::kinds::companion::MAX_FACTOR.ten_thousandths() {
                now + 1
            } else {
                now - 1
            };
            #[allow(clippy::cast_precision_loss)]
            let value = other as f64 / crate::kinds::companion::Decimal::ONE as f64;
            share.insert("partner".into(), toml::Value::Float(value));
        }
        _ => return Err(none("not a server-data part")),
    }
    Ok(())
}

/// Sets an integer field between 1 and `max` to another value in that range.
fn bump_within(table: &mut toml::Table, key: &str, max: i64) {
    let value = table.get(key).and_then(toml::Value::as_integer).unwrap_or(1);
    let other = if value < max { value + 1 } else { value - 1 };
    table.insert(key.into(), toml::Value::Integer(other.max(1)));
}

/// The card the `Cards` mutation changes: the first card a [`probe_item`]'s slot names (its proc), else the first.
#[must_use]
pub fn probe_card(content: &Content) -> Option<CardId> {
    let named = probe_item(content)
        .and_then(|item| content.item(item))
        .into_iter()
        .flat_map(|item| item.stats().effects.iter())
        .flat_map(Slot::references)
        .find_map(|reference| match reference {
            Reference::Card(card) if content.card(card).is_some() => Some(card),
            _ => None,
        });
    named.or_else(|| content.cards().iter().next().map(|card| card.id))
}

/// The card of the probe players' buff: the first card with a proc that applies a card when its holder attacks (a
/// traced hit shows its roll with its text, which names that card: combat's read of the cards), else the first card
/// with a fixed, non-zero flat attack (a modifier in any hit), else the first card.
#[must_use]
pub fn buff_card(content: &Content) -> Option<CardId> {
    use effects::{Action, Activation, EffectKind, StatId, TriggerEvent, Value};
    let with = |test: fn(&effects::Effect) -> bool| {
        move |card: &&crate::CardDef| card.effects.iter().any(|slot| slot.effect.decoded.effects().any(test))
    };
    let names_a_card = with(|effect| {
        matches!(
            effect.what,
            EffectKind::Proc {
                action: Action::ApplyCard(_),
                ..
            }
        ) && matches!(
            effect.when,
            Activation::Trigger(TriggerEvent::Attack | TriggerEvent::BasicAttack | TriggerEvent::AttackSkill)
        )
    });
    let attack = with(|effect| {
        matches!(
            effect.what,
            EffectKind::Stat {
                stat: StatId::AttackFlatAll,
                value: Value::Flat(amount),
                ..
            } if amount != 0
        )
    });
    let cards = content.cards();
    cards
        .iter()
        .find(names_a_card)
        .or_else(|| cards.iter().find(attack))
        .or_else(|| cards.iter().next())
        .map(|card| card.id)
}

/// The cheapest partner skill (in MP, the first on a tie) of the card skills `upgrade_type` that debuffs its enemies
/// and applies a card: the probe partner's card learns it in its first slot at rank 1 and casts it, so combat reads
/// the ranked card its debuff lands as (`CompanionRules`).
#[must_use]
pub fn ranked_debuff(content: &Content, upgrade_type: u16) -> Option<&crate::SkillDef> {
    let applies_card = |skill: &&crate::SkillDef| {
        skill.effects.iter().any(|slot| {
            slot.decoded.effects().any(|effect| {
                matches!(
                    effect.what,
                    effects::EffectKind::Proc {
                        action: effects::Action::ApplyCard(_),
                        ..
                    }
                )
            })
        })
    };
    content
        .skills()
        .iter()
        .filter(|skill| {
            skill.kind == crate::SkillKind::Partner
                && skill.upgrade_type == upgrade_type
                && skill.affects == crate::SkillAffects::DebuffForEnemies
        })
        .filter(applies_card)
        .min_by_key(|skill| skill.mp_cost)
}

/// The partner card the probe's partner wears: the one whose [`ranked_debuff`] costs the least MP (the first on a
/// tie), with that debuff; else the first partner card, without one.
#[must_use]
pub fn partner_card(content: &Content) -> Option<(&ItemDef, Option<&crate::SkillDef>)> {
    let partner_card = |item: &&ItemDef| {
        item.stats().slot == Some(ids::EquipSlot::Specialist)
            && item.stats().specialist.is_some_and(|card| card.partner)
    };
    let debuff_of = |item: &ItemDef| ranked_debuff(content, item.stats().specialist.map_or(0, |card| card.morph));
    content
        .items()
        .iter()
        .filter(partner_card)
        .filter_map(|item| Some((item, debuff_of(item)?)))
        .min_by_key(|(_, debuff)| debuff.mp_cost)
        .map(|(item, debuff)| (item, Some(debuff)))
        .or_else(|| content.items().iter().find(partner_card).map(|item| (item, None)))
}

/// The monster the probe's partner is, whose level the `Monsters` mutation changes (a companion's definition changed
/// while it stands on the map): the first monster with HP and its own MP at least its card's debuff's cost (a partner's
/// MP at level 1 is its race's few points and its own; a monster without HP is a placeholder), else the first with HP,
/// else the first.
#[must_use]
pub fn partner_monster(content: &Content) -> Option<&crate::MonsterDef> {
    let cost = partner_card(content)
        .and_then(|(_, debuff)| debuff)
        .map_or(0, |debuff| i32::from(debuff.mp_cost));
    let monsters = content.monsters();
    monsters
        .iter()
        .find(|monster| monster.hp > 0 && monster.mp >= cost)
        .or_else(|| monsters.iter().find(|monster| monster.hp > 0))
        .or_else(|| monsters.iter().next())
}

/// The skill the `Skills` mutation changes: the first tattoo design's first skill, else the first skill.
#[must_use]
pub fn probe_skill(content: &Content) -> Option<SkillVnum> {
    content
        .tattoos()
        .designs()
        .first()
        .and_then(|design| design.skills.first().copied())
        .filter(|&skill| content.skill(skill).is_some())
        .or_else(|| content.skills().iter().next().map(|skill| skill.id))
}

/// Sets an integer field to another value ([`other_value`]); an absent field counts as 0.
fn bump(table: &mut toml::Table, key: &str, max: i64) {
    let value = table.get(key).and_then(toml::Value::as_integer).unwrap_or(0);
    table.insert(key.into(), toml::Value::Integer(other_value(value, max)));
}

/// Raises the integer at `index` of a list by one (the probe's values are far below the limits).
fn bump_at(list: &mut [toml::Value], index: usize) {
    if let Some(value) = list.get_mut(index) {
        let number = value.as_integer().unwrap_or(0);
        *value = toml::Value::Integer(number.saturating_add(1));
    }
}

/// The map [`mutation`] of [`ContentPart::MapAttributes`] unlinks from the focus map or links to it: its linked map
/// when it has one, else the first base map (in ID order) other than the focus map, with no link, and not the map of
/// the start or the safe place (links join base maps, both naming each other: `format.md` §3).
#[must_use]
pub fn link_partner(content: &Content, focus: &Focus) -> Option<MapId> {
    if let Some(linked) = content.map(focus.map)?.linked() {
        return Some(linked);
    }
    let world = content.world();
    content
        .maps()
        .iter()
        .find(|map| {
            map.id() != focus.map
                && map.flags().is_base()
                && map.linked().is_none()
                && map.id() != world.start().map
                && map.id() != world.safe().map
        })
        .map(MapDef::id)
}

/// The map whose client map [`mutation`] of [`ContentPart::MapGrid`] changes, and its new client map: the first map
/// (in ID order) not drawn on the focus map's grid, with another grid file of the version of the same size, not the
/// focus map's, on which every cell the map's portals, the destinations into it and the world places use is walkable;
/// when the version has no such grid for any map (a grid no map uses is not read, `format.md` §1), the first such map
/// drawn on a copy of its own grid under the first client map number that has no grid file and no map
/// ([`mutation`] writes the copy).
#[must_use]
pub fn client_map_swap(content: &Content, focus: &Focus) -> Option<(MapId, MapId)> {
    let focus_client_map = content.map(focus.map)?.client_map();
    let grids: Vec<(MapId, Grid)> = content
        .source()
        .files()
        .filter_map(|(path, bytes)| {
            let number = path
                .strip_prefix(GRIDS_FOLDER)?
                .strip_prefix('/')?
                .strip_suffix(".bin")?;
            let client_map = MapId::new(number.parse().ok()?);
            let grid = Grid::from_file(Arc::clone(bytes)).ok()?;
            Some((client_map, grid))
        })
        .collect();
    let mut candidates = content
        .maps()
        .iter()
        .filter(|map| map.id() != focus.map && map.client_map() != focus_client_map);
    let other_grid = candidates.clone().find_map(|map| {
        let pinned = pinned_on_map(content, map.id());
        grids
            .iter()
            .find(|(client_map, grid)| {
                *client_map != map.client_map()
                    && *client_map != focus_client_map
                    && (grid.width(), grid.height()) == (map.grid().width(), map.grid().height())
                    && pinned.iter().all(|cell| grid.is_walkable(*cell))
            })
            .map(|(client_map, _)| (map.id(), *client_map))
    });
    other_grid.or_else(|| {
        let map = candidates.next()?;
        // No grid file, no map drawn as it, and no map of that number (which is drawn as itself by default).
        let free = (1..=u16::MAX).map(MapId::new).find(|&number| {
            content.source().file(&grid_path(number)).is_none()
                && !content.maps().contains(number)
                && content.maps().iter().all(|other| other.client_map() != number)
        })?;
        Some((map.id(), free))
    })
}

/// The change set that removes a map: its document, the portals on it and into it, the links and chat links to it, its
/// placements file, and the map from the map drops (a drop left with no map goes too).
///
/// # Errors
///
/// [`ProbeError::NotPossible`] when the start or the safe place is on it; [`ProbeError`] when the files do not hold
/// what it edits.
pub fn remove_map(content: &Content, map: MapId) -> Result<ChangeSet, ProbeError> {
    let world = content.world();
    if world.start().map == map || world.safe().map == map {
        return Err(ProbeError::NotPossible("the start or the safe place is on the map"));
    }
    let mut edits = Edits::new(content.source());
    edits.remove_entry(MAPS_FOLDER, "map", u32::from(map.get()))?;
    // The save points: none may stand on the map; the map leaves the lists of those that name it.
    let number = i64::from(map.get());
    let respawns = edits
        .document(WORLD_FILE)?
        .get_mut("respawn")
        .and_then(toml::Value::as_array_mut);
    if let Some(respawns) = respawns {
        if respawns
            .iter()
            .any(|respawn| respawn.get("map").and_then(toml::Value::as_integer) == Some(number))
        {
            return Err(ProbeError::NotPossible("a save point is on the map"));
        }
        let mut edited = false;
        for respawn in respawns.iter_mut() {
            if let Some(maps) = respawn.get_mut("maps").and_then(toml::Value::as_array_mut) {
                let before = maps.len();
                maps.retain(|listed| listed.as_integer() != Some(number));
                edited |= maps.len() != before;
            }
        }
        respawns.retain(|respawn| {
            respawn
                .get("maps")
                .and_then(toml::Value::as_array)
                .is_some_and(|maps| !maps.is_empty())
        });
        if edited {
            edits.edited.insert(WORLD_FILE.to_owned());
        }
    }
    // The chat links from or to the map go with it (format 6).
    let chat_links = edits
        .document(WORLD_FILE)?
        .get_mut("chat_links")
        .and_then(toml::Value::as_array_mut);
    if let Some(links) = chat_links {
        let before = links.len();
        links.retain(|link| {
            ["from", "to"]
                .iter()
                .all(|key| link.get(key).and_then(toml::Value::as_integer) != Some(number))
        });
        if links.len() != before {
            edits.edited.insert(WORLD_FILE.to_owned());
        }
    }
    for other in content.maps().iter().filter(|other| other.linked() == Some(map)) {
        edits
            .entry(MAPS_FOLDER, "map", u32::from(other.id().get()))?
            .remove("linked");
    }
    for portal in content
        .portals()
        .iter()
        .filter(|portal| portal.map() == map || portal.destination().map() == map)
    {
        edits.remove_entry(PORTALS_FOLDER, "portal", portal.id().get())?;
    }
    if content.spawns().on(map).is_some() {
        edits.raw.remove(spawns_path(map));
    }
    if content.shops().on(map).is_some() {
        edits.raw.remove(shops_path(map));
    }
    // The recipes made at the map's NPCs go with them.
    let npcs: Vec<u32> = content
        .spawns()
        .on(map)
        .map(|file| file.npcs().iter().map(|npc| npc.id.get()).collect())
        .unwrap_or_default();
    let at_map = |recipe: &toml::Value| {
        recipe
            .get("npc")
            .and_then(toml::Value::as_integer)
            .is_some_and(|npc| npcs.iter().any(|&own| i64::from(own) == npc))
    };
    if content
        .recipes()
        .all()
        .iter()
        .any(|recipe| matches!(recipe.producer, crate::kinds::recipe::Producer::Npc(npc) if npcs.contains(&npc.get())))
    {
        edits.edited.insert(RECIPES_FILE.to_owned());
        edits.entries(RECIPES_FILE, "recipe")?.retain(|recipe| !at_map(recipe));
    }
    if content.map_drops().on(map).next().is_some() {
        edits.edited.insert(MAP_DROPS_FILE.to_owned());
        let number = i64::from(map.get());
        let drops = edits.entries(MAP_DROPS_FILE, "drop")?;
        for drop in drops.iter_mut() {
            if let Some(maps) = drop.get_mut("maps").and_then(toml::Value::as_array_mut) {
                maps.retain(|listed| listed.as_integer() != Some(number));
            }
        }
        drops.retain(|drop| {
            drop.get("maps")
                .and_then(toml::Value::as_array)
                .is_some_and(|maps| !maps.is_empty())
        });
    }
    edits.finish()
}

/// The portal mutation (see [`mutation`]).
fn portals(edits: &mut Edits<'_>, content: &Content, focus: &Focus) -> Result<(), ProbeError> {
    let on: Vec<PortalId> = content.portals_on(focus.map).map(|portal| portal.id()).collect();
    let (&first, rest) = on
        .split_first()
        .ok_or(ProbeError::NotPossible("the focus map has no portal"))?;
    let grid = content
        .map(focus.map)
        .map(|map| map.grid())
        .ok_or(ProbeError::NoDocument {
            kind: "map",
            id: u32::from(focus.map.get()),
        })?;
    let taken: BTreeSet<CellPos> = content.portals_on(focus.map).map(|portal| portal.cell()).collect();
    let mut free = (0..grid.height())
        .flat_map(|y| (0..grid.width()).map(move |x| CellPos::new(x, y)))
        .filter(|&cell| grid.is_walkable(cell) && !taken.contains(&cell) && !focus.contains(cell));
    let (Some(added_at), Some(moved_to)) = (free.next(), free.next()) else {
        return Err(ProbeError::NotPossible("the focus map has no free walkable cell"));
    };
    let (flipped, removed) = match rest {
        [] => (first, None),
        [second] => (first, Some(*second)),
        [second, third, ..] => (*second, Some(*third)),
    };
    let path = edits.find(PORTALS_FOLDER, "portal", first.get())?;
    let id = content
        .portals()
        .iter()
        .map(|portal| portal.id().get())
        .max()
        .unwrap_or(0)
        + 1;
    let mut added = toml::Table::new();
    for (key, value) in [
        ("id", i64::from(id)),
        ("map", i64::from(focus.map.get())),
        ("x", i64::from(added_at.x)),
        ("y", i64::from(added_at.y)),
        ("to_map", i64::from(focus.map.get())),
        ("type", -1),
    ] {
        added.insert(key.into(), toml::Value::Integer(value));
    }
    edits.push_entry(&path, "portal", added)?;
    let moved = edits.entry(PORTALS_FOLDER, "portal", first.get())?;
    moved.insert("x".into(), toml::Value::Integer(i64::from(moved_to.x)));
    moved.insert("y".into(), toml::Value::Integer(i64::from(moved_to.y)));
    let flip = edits.entry(PORTALS_FOLDER, "portal", flipped.get())?;
    let disabled = flip.get("disabled").and_then(toml::Value::as_bool).unwrap_or(false);
    flip.insert("disabled".into(), toml::Value::Boolean(!disabled));
    if let Some(removed) = removed {
        edits.remove_entry(PORTALS_FOLDER, "portal", removed.get())?;
    }
    Ok(())
}

/// The cells of a map that must stay walkable: those its portals stand on, those portals lead to, the start and safe
/// places on it, and those its monsters and NPCs are placed on.
fn pinned_on_map(content: &Content, map: MapId) -> BTreeSet<CellPos> {
    let mut cells: BTreeSet<CellPos> = content.portals_on(map).map(|portal| portal.cell()).collect();
    for portal in content.portals() {
        if let Destination::Cell { map: to, cell } = portal.destination()
            && to == map
        {
            cells.insert(cell);
        }
    }
    let world = content.world();
    for (on, cell) in [
        (world.start().map, world.start().cell),
        (world.safe().map, world.safe().cell),
    ] {
        if on == map {
            cells.insert(cell);
        }
    }
    // The save points on it (each map's: the start point's when none is listed).
    for listed in content.maps().iter() {
        let place = world.respawn(listed.id()).place;
        if place.map == map {
            cells.insert(place.cell);
        }
    }
    if let Some(spawns) = content.spawns().on(map) {
        cells.extend(spawns.all().iter().map(|spawn| spawn.cell));
    }
    cells
}

/// [`pinned_on_map`] of every map drawn on a client map's grid.
fn pinned_on_grid(content: &Content, client_map: MapId) -> BTreeSet<CellPos> {
    content
        .maps()
        .iter()
        .filter(|map| map.client_map() == client_map)
        .flat_map(|map| pinned_on_map(content, map.id()))
        .collect()
}

/// Another value than `value`, within `0..=max`: one more, or one less at the top.
const fn other_value(value: i64, max: i64) -> i64 {
    if value < max { value + 1 } else { value - 1 }
}

/// A class's key in `[base_speed]`.
const fn class_key(class: Class) -> &'static str {
    match class {
        Class::Adventurer => "adventurer",
        Class::Swordsman => "swordsman",
        Class::Archer => "archer",
        Class::Mage => "mage",
        Class::MartialArtist => "martial_artist",
    }
}

/// Documents of a source being edited: each file parsed once, written back once.
struct Edits<'s> {
    source: &'s Source,
    documents: BTreeMap<String, toml::Table>,
    /// The documents edited.
    edited: BTreeSet<String>,
    /// Files changed as bytes (grids).
    raw: ChangeSet,
}

impl<'s> Edits<'s> {
    fn new(source: &'s Source) -> Self {
        Self {
            source,
            documents: BTreeMap::new(),
            edited: BTreeSet::new(),
            raw: ChangeSet::new(),
        }
    }

    /// A document, parsed the first time.
    fn document(&mut self, path: &str) -> Result<&mut toml::Table, ProbeError> {
        if !self.documents.contains_key(path) {
            let bad = || ProbeError::BadFile(path.to_owned());
            let bytes = self.source.file(path).ok_or_else(bad)?;
            let text = core::str::from_utf8(bytes).map_err(|_| bad())?;
            let table: toml::Table = toml::from_str(text).map_err(|_| bad())?;
            self.documents.insert(path.to_owned(), table);
        }
        self.documents
            .get_mut(path)
            .ok_or_else(|| ProbeError::BadFile(path.to_owned()))
    }

    /// A table of a document (`[portals]` of `world.toml`).
    fn table(&mut self, path: &str, key: &str) -> Result<&mut toml::Table, ProbeError> {
        self.edited.insert(path.to_owned());
        self.document(path)?
            .get_mut(key)
            .and_then(toml::Value::as_table_mut)
            .ok_or_else(|| ProbeError::BadFile(path.to_owned()))
    }

    /// The entries (`[[map]]`, `[[portal]]`) of a document.
    fn entries(&mut self, path: &str, key: &str) -> Result<&mut Vec<toml::Value>, ProbeError> {
        let document = self.document(path)?;
        if !document.contains_key(key) {
            document.insert(key.into(), toml::Value::Array(Vec::new()));
        }
        document
            .get_mut(key)
            .and_then(toml::Value::as_array_mut)
            .ok_or_else(|| ProbeError::BadFile(path.to_owned()))
    }

    /// The path of the document of `folder` that defines entry `id`.
    fn find(&mut self, folder: &str, key: &str, id: u32) -> Result<String, ProbeError> {
        let prefix = format!("{folder}/");
        let paths: Vec<String> = self
            .source
            .files()
            .map(|(path, _)| path)
            .filter(|path| path.starts_with(&prefix) && path.ends_with(".toml"))
            .map(str::to_owned)
            .collect();
        for path in paths {
            if self.entries(&path, key)?.iter().any(|entry| has_id(entry, id)) {
                return Ok(path);
            }
        }
        let kind = match key {
            "map" => "map",
            "portal" => "portal",
            "item" => "item",
            "monster" => "monster",
            "card" => "card",
            "skill" => "skill",
            _ => "entry",
        };
        Err(ProbeError::NoDocument { kind, id })
    }

    /// The entry `id` of `folder`'s documents.
    fn entry(&mut self, folder: &str, key: &str, id: u32) -> Result<&mut toml::Table, ProbeError> {
        let path = self.find(folder, key, id)?;
        self.edited.insert(path.clone());
        self.entries(&path, key)?
            .iter_mut()
            .find(|entry| has_id(entry, id))
            .and_then(toml::Value::as_table_mut)
            .ok_or(ProbeError::BadFile(path))
    }

    /// The entry `id` of the document `path`.
    fn entry_in(&mut self, path: &str, key: &str, id: u32) -> Result<&mut toml::Table, ProbeError> {
        self.entry_keyed(path, key, "id", id)
    }

    /// The entry of the document `path` whose `field` is `id`.
    fn entry_keyed(&mut self, path: &str, key: &str, field: &str, id: u32) -> Result<&mut toml::Table, ProbeError> {
        self.edited.insert(path.to_owned());
        self.entries(path, key)?
            .iter_mut()
            .find(|entry| entry.get(field).and_then(toml::Value::as_integer) == Some(i64::from(id)))
            .and_then(toml::Value::as_table_mut)
            .ok_or(ProbeError::NoDocument { kind: "entry", id })
    }

    /// The entry of the document `path` whose `field` is the text `name`.
    fn entry_keyed_text(
        &mut self,
        path: &str,
        key: &str,
        field: &str,
        name: &str,
    ) -> Result<&mut toml::Table, ProbeError> {
        self.edited.insert(path.to_owned());
        self.entries(path, key)?
            .iter_mut()
            .find(|entry| entry.get(field).and_then(toml::Value::as_str) == Some(name))
            .and_then(toml::Value::as_table_mut)
            .ok_or_else(|| ProbeError::BadFile(path.to_owned()))
    }

    /// Removes the entry `id` of `folder`'s documents.
    fn remove_entry(&mut self, folder: &str, key: &str, id: u32) -> Result<(), ProbeError> {
        let path = self.find(folder, key, id)?;
        self.edited.insert(path.clone());
        self.entries(&path, key)?.retain(|entry| !has_id(entry, id));
        Ok(())
    }

    /// Adds an entry at the end of a document.
    fn push_entry(&mut self, path: &str, key: &str, entry: toml::Table) -> Result<(), ProbeError> {
        self.edited.insert(path.to_owned());
        self.entries(path, key)?.push(toml::Value::Table(entry));
        Ok(())
    }

    /// Every edited file.
    fn finish(self) -> Result<ChangeSet, ProbeError> {
        let mut changes = self.raw;
        for (path, document) in self.documents {
            if !self.edited.contains(&path) {
                continue;
            }
            let text = toml::to_string(&document).map_err(|_| ProbeError::BadFile(path.clone()))?;
            changes.write(path, text.into_bytes());
        }
        Ok(changes)
    }
}

/// Whether an entry has this `id`.
fn has_id(entry: &toml::Value, id: u32) -> bool {
    entry.get("id").and_then(toml::Value::as_integer) == Some(i64::from(id))
}
