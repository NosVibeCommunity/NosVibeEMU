//! The maps of the content (`maps/maps.toml`): one per grid of the client (`data/client/maps/`), named from the
//! client's `MapIDData.dat`, with the importer's overrides (`data/importer/maps.toml`) merged over them.

/// The client's file of map names (`data/client/dat/`).
pub const MAP_IDS_FILE: &str = "MapIDData.dat";

/// The map document `importer build` writes.
pub const MAPS_FILE: &str = "maps/maps.toml";

/// The keys of a map in the order they are written.
const MAP_KEYS: &[&str] = &["id", "client_map", "name_id", "music", "flags", "linked"];

/// A row of `MapIDData.dat`: the maps `from..=to`, its fourth column, its name text (`zts<n>e`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapIdRow {
    /// The first map of the range.
    pub from: u32,
    /// The last map of the range.
    pub to: u32,
    /// The fourth column: -1 on the rows whose maps the content names with text 0.
    pub fourth: i64,
    /// The text number of its name.
    pub text: u32,
}

/// The rows of `MapIDData.dat` (its rows, each ending in `\n`): `<from> <to> <third> <fourth> zts<n>e`; comments (`#`),
/// `DATA` rows and blank rows are skipped.
#[must_use]
pub fn map_id_rows(rows: &str) -> Vec<MapIdRow> {
    rows.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let [from, to, _, fourth, text] = fields.as_slice() else {
                return None;
            };
            Some(MapIdRow {
                from: from.parse().ok()?,
                to: to.parse().ok()?,
                fourth: fourth.parse().ok()?,
                text: crate::dat::text_key(text)?,
            })
        })
        .collect()
}

/// The name text of a map: that of the first row whose range holds it, 0 when its fourth column is -1 or no row holds
/// it. Checked on today's content: the rule gives every one of its 779 maps' `name_id`.
#[must_use]
pub fn name_id(rows: &[MapIdRow], map: u16) -> u32 {
    rows.iter()
        .find(|row| (row.from..=row.to).contains(&u32::from(map)))
        .filter(|row| row.fourth != -1)
        .map_or(0, |row| row.text)
}

/// Each map's music from what the capture's `at` packets gave it (per map, each track and how often): the most
/// frequent, the lowest of equals; and a line for each map given several.
#[must_use]
pub fn music(
    heard: &std::collections::BTreeMap<u16, std::collections::BTreeMap<u32, usize>>,
) -> (std::collections::BTreeMap<u16, u32>, Vec<String>) {
    let mut chosen = std::collections::BTreeMap::new();
    let mut conflicts = Vec::new();
    for (map, tracks) in heard {
        let Some((track, _)) = tracks
            .iter()
            .max_by_key(|(track, count)| (**count, std::cmp::Reverse(**track)))
        else {
            continue;
        };
        chosen.insert(*map, *track);
        if tracks.len() > 1 {
            let shown: Vec<String> = tracks
                .iter()
                .map(|(track, count)| format!("{track} ({count})"))
                .collect();
            conflicts.push(format!("map {map}: {} (kept {track})", shown.join(", ")));
        }
    }
    (chosen, conflicts)
}

/// What the capture gives the maps: each map's music, and whether a map is an instance (no base map).
pub struct FromCapture<'a> {
    /// The music of the maps the capture entered.
    pub music: &'a std::collections::BTreeMap<u16, u32>,
    /// Whether a map is an instance (a miniland, a raid or dungeon, the capture's excluded maps).
    pub instance: &'a dyn Fn(u16) -> bool,
}

/// `maps/maps.toml`: one map per grid of the client (`maps`, in number order), named from `MapIDData.dat`, its music
/// the capture's (0 for a map it never entered), flag `base` unless it is an instance; the rows of `overrides`
/// (`data/importer/maps.toml`: `[[map]]` tables with an `id`) merged over them by ID, key by key (a row of a map
/// without a grid is added).
///
/// # Errors
///
/// Every problem: an override that is not a `[[map]]` table with an `id`, an ID twice, a map that is not a map
/// document after the merge.
pub fn maps_document(
    header: &str,
    grids: &[u16],
    map_ids: &[MapIdRow],
    captured: &FromCapture<'_>,
    overrides: Option<&str>,
) -> Result<String, Vec<String>> {
    use toml::{Table, Value};
    let mut problems = Vec::new();
    let mut maps: std::collections::BTreeMap<u16, Table> = grids
        .iter()
        .map(|&map| {
            let mut table = Table::new();
            table.insert("id".into(), Value::Integer(i64::from(map)));
            table.insert("name_id".into(), Value::Integer(i64::from(name_id(map_ids, map))));
            let music = captured.music.get(&map).copied().unwrap_or(0);
            table.insert("music".into(), Value::Integer(i64::from(music)));
            if !(captured.instance)(map) {
                table.insert("flags".into(), Value::Array(vec![Value::String("base".into())]));
            }
            (map, table)
        })
        .collect();
    if let Some(text) = overrides {
        match toml::from_str::<Table>(text) {
            Ok(mut document) => {
                let rows = match document.remove("map") {
                    Some(Value::Array(rows)) => rows,
                    None => Vec::new(),
                    Some(_) => {
                        problems.push("map: not a list of [[map]] tables".to_owned());
                        Vec::new()
                    }
                };
                for key in document.keys() {
                    problems.push(format!("{key}: not a key of the overrides (only [[map]])"));
                }
                let mut seen = std::collections::BTreeSet::new();
                for row in rows {
                    let Value::Table(row) = row else {
                        problems.push("map: a row that is not a table".to_owned());
                        continue;
                    };
                    let Some(id) = row
                        .get("id")
                        .and_then(Value::as_integer)
                        .and_then(|id| u16::try_from(id).ok())
                    else {
                        problems.push("map: a row without a map number (id)".to_owned());
                        continue;
                    };
                    if !seen.insert(id) {
                        problems.push(format!("map {id}: twice"));
                        continue;
                    }
                    let merged = maps.entry(id).or_default();
                    for (key, value) in row {
                        merged.insert(key, value);
                    }
                }
            }
            Err(error) => problems.push(error.to_string()),
        }
    }
    for (id, table) in &maps {
        if let Err(error) = Value::Table(table.clone()).try_into::<content::MapDoc>() {
            problems.push(format!("map {id}: {error}"));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let tables: Vec<Table> = maps.into_values().collect();
    Ok(crate::gamedata::write::tables("map", header, &tables, MAP_KEYS))
}
