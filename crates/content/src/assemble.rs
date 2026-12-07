//! From documents to checked tables: the step of [`crate::prepare`] that validates a whole candidate version, whatever
//! its files came from (a folder, content built in code, a change set), so all refuse the same things
//! (`docs/spec/content/format.md` §3).

use crate::data::Data;
use crate::grid::{CellPos, Grid};
use crate::kinds::map::{MapDef, MapDoc};
use crate::kinds::portal::{PortalDef, PortalDoc};
use crate::kinds::world::{WorldDoc, WorldSettings};
use crate::problem::{Located, Location, Problem, Reason, Refused};
use crate::reload::ContentKind;
use crate::source::WORLD_FILE;
use crate::table::Table;
use ids::{Class, EquipSlot, ItemVnum, MapId};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The grid of a client map, read or not.
#[derive(Debug)]
pub(crate) enum GridSlot {
    /// Read and parsed.
    Ready(Arc<Grid>),
    /// Its file was refused; the problem is already listed, so maps on it add none.
    Refused,
}

/// The world document, read or not.
#[derive(Debug, Default)]
pub(crate) enum WorldSlot<'a> {
    /// No world document: the assembly reports it missing.
    #[default]
    Missing,
    /// Its file was refused (not a world document); the problem is already listed.
    Refused,
    /// Read.
    Ready(&'a Located<WorldDoc>),
}

/// Everything read before the checks: the documents in file order, the grids by client map, and the problems found
/// while reading.
#[derive(Debug, Default)]
pub(crate) struct Sources<'a> {
    pub maps: Vec<&'a Located<MapDoc>>,
    pub portals: Vec<&'a Located<PortalDoc>>,
    pub world: WorldSlot<'a>,
    pub grids: BTreeMap<MapId, GridSlot>,
    pub problems: Vec<Problem>,
    /// The game-data tables, each file checked alone.
    pub data: Data,
    /// The gaps of the version the candidate is made from; none for content read from scratch.
    pub base_gaps: Option<Arc<crate::data::Gaps>>,
    /// The placements and maps of the version the candidate is made from, when its monsters are the candidate's: what
    /// they hold unchanged passed the placement checks there.
    pub base_spawns: Option<(Arc<crate::kinds::spawn::Spawns>, Arc<Table<MapDef>>)>,
    /// Whether `data` was reused wholesale from `base` with no game-data file changed (so reference checks already
    /// passed and `data.gaps` is already current).
    pub data_unchanged: bool,
}

impl Default for Data {
    fn default() -> Self {
        Self::empty()
    }
}

/// The tables of a version, checked.
#[derive(Debug)]
pub(crate) struct Tables {
    pub maps: Table<MapDef>,
    pub portals: Table<PortalDef>,
    pub world: WorldSettings,
    pub data: Data,
}

/// Checks everything and builds the tables, or lists every problem.
pub(crate) fn assemble(sources: Sources<'_>) -> Result<Tables, Refused> {
    let Sources {
        maps,
        portals,
        world,
        grids,
        mut problems,
        mut data,
        base_gaps,
        base_spawns,
        data_unchanged,
    } = sources;
    let maps = map_table(maps, &grids, &mut problems);
    let portals = portal_table(portals, &maps, &mut problems);
    server_data(&data, &maps, base_spawns.as_ref(), &mut problems);
    let world = match world {
        WorldSlot::Ready(world) => world_settings(world, &maps, &data, &mut problems),
        WorldSlot::Refused => None,
        WorldSlot::Missing => {
            problems.push(Problem::new(Location::file(WORLD_FILE), Reason::MissingWorld));
            None
        }
    };
    if !data_unchanged {
        let gaps = crate::references::check(&data, base_gaps.as_deref(), &mut problems);
        data.gaps = std::sync::Arc::new(gaps);
    }
    match world {
        Some(world) if problems.is_empty() => Ok(Tables {
            maps,
            portals: Table::from_sorted(portals),
            world,
            data,
        }),
        _ => Err(Refused::new(problems)),
    }
}

/// The whole-candidate checks of the server data that read the maps: the placements (map, cells, vnums, IDs across
/// files) and the maps of the map drops.
fn server_data(
    data: &Data,
    maps: &Table<MapDef>,
    base: Option<&(Arc<crate::kinds::spawn::Spawns>, Arc<Table<MapDef>>)>,
    problems: &mut Vec<Problem>,
) {
    let monsters = &data.monsters;
    let base = base.map(|(spawns, maps)| (&**spawns, &**maps));
    data.spawns
        .check_all(base, maps, &|vnum| monsters.contains(vnum), problems);
    for drop in data.map_drops.all() {
        for &map in drop.maps.iter().filter(|&&map| !maps.contains(map)) {
            let location = Location::file(crate::source::MAP_DROPS_FILE).field("drop.maps");
            problems.push(Problem::new(location, Reason::UnknownMap(map)));
        }
    }
}

/// The map table: one map per ID, each with its client map's grid. An ID is a duplicate when any definition before it
/// had it, built or refused: a refused first definition does not let a second one in.
fn map_table(
    docs: Vec<&Located<MapDoc>>,
    grids: &BTreeMap<MapId, GridSlot>,
    problems: &mut Vec<Problem>,
) -> Table<MapDef> {
    let mut rows: BTreeMap<MapId, MapDef> = BTreeMap::new();
    let mut seen: BTreeSet<MapId> = BTreeSet::new();
    let mut links: Vec<(MapId, MapId, Location)> = Vec::new();
    for Located { location, doc } in docs {
        let id = MapId::new(doc.id);
        if !seen.insert(id) {
            let reason = Reason::Duplicate {
                kind: ContentKind::Map,
                id: u32::from(doc.id),
            };
            problems.push(Problem::new(location.field("id"), reason));
            continue;
        }
        if let Some(linked) = doc.linked {
            links.push((id, MapId::new(linked), location.field("linked")));
        }
        let client_map = MapId::new(doc.client_map.unwrap_or(doc.id));
        match grids.get(&client_map) {
            Some(GridSlot::Ready(grid)) => {
                rows.insert(id, MapDef::new(doc, Arc::clone(grid)));
            }
            Some(GridSlot::Refused) => {}
            None => {
                let field = if doc.client_map.is_some() { "client_map" } else { "id" };
                problems.push(Problem::new(location.field(field), Reason::MissingGrid(client_map)));
            }
        }
    }
    let table = Table::from_sorted(rows.into_values().collect());
    check_links(&links, &table, problems);
    table
}

/// The links between maps: each names another map that exists, is a base map like itself, and names it back. A map
/// refused for another problem is not reported again here.
fn check_links(links: &[(MapId, MapId, Location)], maps: &Table<MapDef>, problems: &mut Vec<Problem>) {
    for (map, linked, location) in links {
        let Some(def) = maps.get(*map) else {
            continue;
        };
        let reason = if map == linked {
            Reason::LinkedToItself
        } else if let Some(other) = maps.get(*linked) {
            if other.linked() != Some(*map) {
                Reason::LinkNotMutual {
                    map: *map,
                    linked: *linked,
                }
            } else if !def.flags().is_base() {
                Reason::LinkedNotBase(*map)
            } else {
                continue;
            }
        } else {
            Reason::UnknownMap(*linked)
        };
        problems.push(Problem::new(location.clone(), reason));
    }
}

/// The portals: one per ID (a duplicate of any definition before it, built or refused), standing on a walkable cell
/// of a known map, leading to a known map (and a walkable cell when the destination is fixed).
fn portal_table(docs: Vec<&Located<PortalDoc>>, maps: &Table<MapDef>, problems: &mut Vec<Problem>) -> Vec<PortalDef> {
    let mut rows: BTreeMap<u32, PortalDef> = BTreeMap::new();
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    for Located { location, doc } in docs {
        if !seen.insert(doc.id) {
            let reason = Reason::Duplicate {
                kind: ContentKind::Portal,
                id: doc.id,
            };
            problems.push(Problem::new(location.field("id"), reason));
            continue;
        }
        let before = problems.len();
        let at = CellPos::new(doc.x, doc.y);
        check_cell(maps, MapId::new(doc.map), Some(at), location, ["map", "x"], problems);
        let to = match (doc.to_x, doc.to_y) {
            (Some(x), Some(y)) => Some(CellPos::new(x, y)),
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => {
                let field = if doc.to_x.is_none() { "to_x" } else { "to_y" };
                problems.push(Problem::new(location.field(field), Reason::HalfDestination));
                None
            }
        };
        check_cell(maps, MapId::new(doc.to_map), to, location, ["to_map", "to_x"], problems);
        if problems.len() == before {
            rows.insert(doc.id, PortalDef::new(doc));
        }
    }
    rows.into_values().collect()
}

/// The world settings: every place on a walkable cell of a known map, every speed and period above zero.
fn world_settings(
    world: &Located<WorldDoc>,
    maps: &Table<MapDef>,
    data: &Data,
    problems: &mut Vec<Problem>,
) -> Option<WorldSettings> {
    let (doc, location) = (&world.doc, &world.location);
    let before = problems.len();
    let start = CellPos::new(doc.start.x, doc.start.y);
    check_place(
        maps,
        MapId::new(doc.start.map),
        start,
        location,
        ["start.map", "start.x"],
        problems,
    );
    let safe = CellPos::new(doc.safe.x, doc.safe.y);
    check_place(
        maps,
        MapId::new(doc.safe.map),
        safe,
        location,
        ["safe.map", "safe.x"],
        problems,
    );
    let speed = &doc.base_speed;
    let positive = [
        ("base_speed.adventurer", u32::from(speed.adventurer)),
        ("base_speed.swordsman", u32::from(speed.swordsman)),
        ("base_speed.archer", u32::from(speed.archer)),
        ("base_speed.mage", u32::from(speed.mage)),
        ("base_speed.martial_artist", u32::from(speed.martial_artist)),
        ("walk.cell_ms_at_speed_1", doc.walk.cell_ms_at_speed_1),
        ("saves.interval_seconds", doc.saves.interval_seconds),
    ];
    for (field, value) in positive {
        if value == 0 {
            problems.push(Problem::new(location.field(field), Reason::Zero));
        }
    }
    economy(doc, location, problems);
    full_potions(doc, location, data, problems);
    start_items(doc, location, data, problems);
    start_skills(doc, location, data, problems);
    respawns(doc, maps, location, problems);
    chat_links(doc, maps, location, problems);
    (problems.len() == before).then(|| WorldSettings::new(doc))
}

/// `[[chat_links]]` (format 6): both maps known, not the same map, each pair once.
fn chat_links(doc: &WorldDoc, maps: &Table<MapDef>, location: &Location, problems: &mut Vec<Problem>) {
    let at = location.field("chat_links");
    let mut seen = std::collections::BTreeSet::new();
    for link in &doc.chat_links {
        for map in [link.from, link.to].map(MapId::new) {
            if !maps.contains(map) {
                problems.push(Problem::new(at.clone(), Reason::UnknownMap(map)));
            }
        }
        if link.from == link.to {
            problems.push(Problem::new(at.clone(), Reason::LinkedToItself));
        }
        if !seen.insert((link.from, link.to)) {
            let name = format!("chat link {} to {}", link.from, link.to);
            problems.push(Problem::new(at.clone(), Reason::DuplicateName(name)));
        }
    }
}

/// The most `[economy] durable_retry_ms` takes: an hour (council P7A N12; the reference: 10,000).
pub const MAX_DURABLE_RETRY_MS: u32 = 3_600_000;

/// `[economy]` (council P7A N12): the durable retry from 1 ms to an hour, the sale divisor and each tax percent above
/// 0, the gold limit within a signed 64-bit balance (the gold log stores `i64`).
fn economy(doc: &WorldDoc, location: &Location, problems: &mut Vec<Problem>) {
    let economy = &doc.economy;
    let range = |value: u64, least: i64, most: i64| Reason::OutOfRange {
        value: i64::try_from(value).unwrap_or(i64::MAX),
        least,
        most,
    };
    if !(1..=MAX_DURABLE_RETRY_MS).contains(&economy.durable_retry_ms) {
        let reason = range(u64::from(economy.durable_retry_ms), 1, i64::from(MAX_DURABLE_RETRY_MS));
        problems.push(Problem::new(location.field("economy.durable_retry_ms"), reason));
    }
    if economy.sell_divisor == 0 {
        problems.push(Problem::new(location.field("economy.sell_divisor"), Reason::Zero));
    }
    if economy.tax.iter().any(|row| row.percent == 0) {
        problems.push(Problem::new(location.field("economy.tax"), Reason::Zero));
    }
    if i64::try_from(economy.max_gold).is_err() {
        // The value does not fit the reason's own number: the most it may be is shown instead.
        let reason = range(economy.max_gold, 0, i64::MAX);
        problems.push(Problem::new(location.field("economy.max_gold"), reason));
    }
}

/// `[[full_potion]]` (council P7A N8): each a potion of the content, once, filling at least one pool.
fn full_potions(doc: &WorldDoc, location: &Location, data: &Data, problems: &mut Vec<Problem>) {
    let mut seen = BTreeSet::new();
    for potion in &doc.full_potion {
        let field = location.field("full_potion.item");
        match data.items.get(ItemVnum::new(potion.item)) {
            None => problems.push(Problem::new(
                field,
                Reason::Unknown {
                    kind: ContentKind::Item,
                    id: potion.item,
                },
            )),
            Some(item) if item.stats().kind != ids::ItemKind::Potion => {
                problems.push(Problem::new(field, Reason::NotForKind(item.stats().kind)));
            }
            Some(_) if !seen.insert(potion.item) => problems.push(Problem::new(
                field,
                Reason::Duplicate {
                    kind: ContentKind::Item,
                    id: potion.item,
                },
            )),
            Some(_) if !potion.hp && !potion.mp => {
                problems.push(Problem::new(location.field("full_potion.hp"), Reason::Missing));
            }
            Some(_) => {}
        }
    }
}

/// The starting skills (D89): each a skill of the content.
fn start_skills(doc: &WorldDoc, location: &Location, data: &Data, problems: &mut Vec<Problem>) {
    let skills = &doc.start.skills;
    for list in [
        &skills.adventurer,
        &skills.swordsman,
        &skills.archer,
        &skills.mage,
        &skills.martial_artist,
    ] {
        for &skill in list {
            if data.skills.get(ids::SkillVnum::new(skill)).is_none() {
                let reason = Reason::Unknown {
                    kind: ContentKind::Skill,
                    id: u32::from(skill),
                };
                problems.push(Problem::new(location.field("start.skills"), reason));
            }
        }
    }
}

/// The save points (`docs/spec/combat/death.md` §2): each on a walkable cell of a known map, each listed map known and
/// listed once.
fn respawns(doc: &WorldDoc, maps: &Table<MapDef>, location: &Location, problems: &mut Vec<Problem>) {
    let mut listed = BTreeSet::new();
    for respawn in &doc.respawn {
        let cell = CellPos::new(respawn.x, respawn.y);
        check_place(
            maps,
            MapId::new(respawn.map),
            cell,
            location,
            ["respawn.map", "respawn.x"],
            problems,
        );
        for &map in &respawn.maps {
            let field = location.field("respawn.maps");
            if maps.get(MapId::new(map)).is_none() {
                problems.push(Problem::new(field, Reason::UnknownMap(MapId::new(map))));
            } else if !listed.insert(map) {
                let reason = Reason::Duplicate {
                    kind: ContentKind::Map,
                    id: u32::from(map),
                };
                problems.push(Problem::new(field, reason));
            }
        }
        if respawn.percent > 100 {
            problems.push(Problem::new(
                location.field("respawn.percent"),
                Reason::TooMany { most: 100 },
            ));
        }
    }
}

/// The starting items (D77): each an item of the content, 1 to its stack of it (1 for a wearable), a worn one with a
/// slot and the only one of its class worn in that slot, and the others of a class fitting their pockets (each takes
/// a slot of its own): so every class's starting items can be placed (council P4B, Y10).
fn start_items(doc: &WorldDoc, location: &Location, data: &Data, problems: &mut Vec<Problem>) {
    let mut worn: BTreeSet<(Class, EquipSlot)> = BTreeSet::new();
    let mut carried: std::collections::BTreeMap<(Class, ids::Pocket), usize> = std::collections::BTreeMap::new();
    for start in &doc.start.items {
        let field = location.field("start.items");
        let vnum = ItemVnum::new(start.item);
        let Some(item) = data.items.get(vnum) else {
            let reason = Reason::Unknown {
                kind: ContentKind::Item,
                id: start.item,
            };
            problems.push(Problem::new(field, reason));
            continue;
        };
        let stats = item.stats();
        // One of a wearable at a time, as an item is made (`item.create`, the starting items' placement).
        let stack = if stats.kind.is_wearable() {
            1
        } else {
            item.attributes().stack
        };
        if start.amount == 0 {
            problems.push(Problem::new(field.clone(), Reason::Zero));
        } else if start.amount > stack {
            problems.push(Problem::new(field.clone(), Reason::Stack { most: stack }));
        }
        if !start.worn {
            let count = carried.entry((start.class.0, item.attributes().pocket)).or_default();
            *count += 1;
            if *count == usize::from(crate::POCKET_SLOTS) + 1 {
                let most = usize::from(crate::POCKET_SLOTS);
                problems.push(Problem::new(field.clone(), Reason::TooMany { most }));
            }
        }
        if start.worn {
            let free = stats.slot.is_some_and(|slot| worn.insert((start.class.0, slot)));
            if !free {
                problems.push(Problem::new(field.clone(), Reason::NotWorn(vnum)));
            }
            if let Some(rule) = stats.slot.and_then(|_| start_wear_refusal(stats, start.class.0)) {
                let reason = Reason::CannotStartWorn {
                    item: vnum,
                    class: start.class.0,
                    rule,
                };
                problems.push(Problem::new(field, reason));
            }
        }
    }
}

/// The equip rule a new character (level 1, job level 1, hero level 0, either sex) of `class` fails for an item, if
/// any: the class (not checked for jewellery, gloves and boots), the level, the hero level, the job level, and a sex
/// the item asks for (a new character may be of either). Source: plan phase 4, "Equip rules" (the reference server's
/// equip handler); D77.
fn start_wear_refusal(stats: &crate::kinds::item::ItemStats, class: Class) -> Option<&'static str> {
    let class_free =
        stats.kind == ids::ItemKind::Jewelry || matches!(stats.slot, Some(EquipSlot::Gloves | EquipSlot::Boots));
    if !class_free && !stats.classes.contains(&class) {
        Some("class")
    } else if stats.heroic && stats.level > 0 {
        Some("hero level")
    } else if !stats.heroic && stats.level > 1 {
        Some("level")
    } else if stats.job_level > 1 {
        Some("job level")
    } else if stats.sex.is_some() {
        Some("sex")
    } else {
        None
    }
}

/// Checks that a place the world puts players on (the start, the safe place) is a walkable cell of a base map: positions
/// are saved only on base maps (`docs/spec/world/saves.md`).
fn check_place(
    maps: &Table<MapDef>,
    map: MapId,
    cell: CellPos,
    location: &Location,
    fields: [&'static str; 2],
    problems: &mut Vec<Problem>,
) {
    check_cell(maps, map, Some(cell), location, fields, problems);
    if maps.get(map).is_some_and(|def| !def.flags().is_base()) {
        problems.push(Problem::new(location.field(fields[0]), Reason::NotBase(map)));
    }
}

/// Checks that `map` exists and, when a cell is given, that a player can stand on it. `fields` name the map and the
/// cell in the document.
fn check_cell(
    maps: &Table<MapDef>,
    map: MapId,
    cell: Option<CellPos>,
    location: &Location,
    [map_field, cell_field]: [&'static str; 2],
    problems: &mut Vec<Problem>,
) {
    let Some(def) = maps.get(map) else {
        problems.push(Problem::new(location.field(map_field), Reason::UnknownMap(map)));
        return;
    };
    let Some(cell) = cell else { return };
    let reason = match def.grid().cell(cell) {
        None => Reason::OutsideGrid { map, cell },
        Some(flags) if !flags.is_walkable() => Reason::NotWalkable { map, cell },
        Some(_) => return,
    };
    problems.push(Problem::new(location.field(cell_field), reason));
}
