//! The `spawn` kind: the fixed points where monsters and NPCs stand on a map (`spawns/<map>.toml`, `[[monster]]` and
//! `[[npc]]`; `docs/spec/content/format.md` §2, decision D80 of `docs/plan/phase-5.md`). One file per map: a one-map
//! edit reads one file (D58). Each file is checked alone when it is read; the map, the cells, the vnums and the IDs
//! across files are checked with the whole candidate ([`Spawns::check_all`]).

use crate::assemble::Located;
use crate::chunk::HeapBytes;
use crate::digest::Fnv1a;
use crate::grid::CellPos;
use crate::kinds::map::MapDef;
use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use crate::table::{Same, Table};
use core::fmt::Write as _;
use ids::{MapId, MonsterVnum, SpawnId, SpawnKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The direction a monster faces when none is written (the reference data's default).
pub const MONSTER_DIR: u8 = 2;
/// The highest direction: the client's eight, 0 to 7.
pub const MAX_DIR: u8 = 7;

/// A monster placement as written.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MonsterSpawnDoc {
    /// Its number, unique among monster placements of every map.
    pub id: u32,
    /// The monster.
    pub vnum: u32,
    /// Its cell.
    pub x: u16,
    /// Its cell.
    pub y: u16,
    /// The direction it faces, 0–7 (default 2).
    #[serde(default = "monster_dir", skip_serializing_if = "is_monster_dir")]
    pub dir: u8,
    /// Whether it walks around its spawn (default true).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub moves: bool,
    /// Its respawn time in tenths of a second, when it is not the monster's own (`ai.respawn_time`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub respawn: Option<u32>,
}

/// An NPC placement as written.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NpcSpawnDoc {
    /// Its number, unique among NPC placements of every map.
    pub id: u32,
    /// The NPC (a `monster.dat` definition).
    pub vnum: u32,
    /// Its cell.
    pub x: u16,
    /// Its cell.
    pub y: u16,
    /// The direction it faces, 0–7 (default 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dir: u8,
    /// Whether it walks around its spawn (default false).
    #[serde(default, skip_serializing_if = "is_no")]
    pub moves: bool,
    /// Its dialog (Phase 9 reads it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog: Option<u32>,
    /// The effect it shows (Phase 9 reads it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<u32>,
    /// How often it shows the effect (Phase 9 reads it; its unit is that phase's question).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect_delay: Option<u32>,
}

const fn monster_dir() -> u8 {
    MONSTER_DIR
}

const fn yes() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_monster_dir(dir: &u8) -> bool {
    *dir == MONSTER_DIR
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_yes(value: &bool) -> bool {
    *value
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_no(value: &bool) -> bool {
    !*value
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero(value: &u8) -> bool {
    *value == 0
}

/// A file of placements: the map's monsters and NPCs.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnFileDoc {
    /// Its monsters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monster: Vec<MonsterSpawnDoc>,
    /// Its NPCs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub npc: Vec<NpcSpawnDoc>,
}

/// A file of placements as read, each entry with its place.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SpawnFile {
    #[serde(default)]
    pub monster: Vec<toml::Spanned<MonsterSpawnDoc>>,
    #[serde(default)]
    pub npc: Vec<toml::Spanned<NpcSpawnDoc>>,
}

/// What an NPC placement keeps for later phases (dialogs and effects: Phase 9); read by nothing in Phase 5.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NpcExtras {
    /// Its dialog.
    pub dialog: Option<u32>,
    /// The effect it shows.
    pub effect: Option<u32>,
    /// How often it shows it.
    pub effect_delay: Option<u32>,
}

/// One placement, checked ([`crate::reload::ContentPart::Spawns`]): a monster or an NPC standing on a cell of its map.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpawnDef {
    /// Its ID: its kind and number.
    pub id: SpawnId,
    /// The monster or NPC.
    pub vnum: MonsterVnum,
    /// Its cell.
    pub cell: CellPos,
    /// The direction it faces, 0–7.
    pub dir: u8,
    /// Whether it walks around its spawn.
    pub moves: bool,
    /// Its respawn time in tenths of a second when not the monster's own (monsters only).
    pub respawn: Option<u32>,
    /// What an NPC keeps for later phases (none for a monster).
    pub npc: NpcExtras,
}

/// The placements of one map: one file, checked alone; shared by every version that holds the file unchanged.
#[derive(Debug)]
pub struct MapSpawns {
    /// The file.
    pub(crate) path: Arc<str>,
    map: MapId,
    /// Monsters then NPCs, each kind in ID order.
    rows: Box<[SpawnDef]>,
    /// Where the monsters end and the NPCs begin.
    npcs_from: usize,
    lines: Box<[u32]>,
    digest: u64,
}

impl MapSpawns {
    /// The map.
    #[must_use]
    pub const fn map(&self) -> MapId {
        self.map
    }

    /// Its monster placements, in ID order.
    #[must_use]
    pub fn monsters(&self) -> &[SpawnDef] {
        self.rows.get(..self.npcs_from).unwrap_or_default()
    }

    /// Its NPC placements, in ID order.
    #[must_use]
    pub fn npcs(&self) -> &[SpawnDef] {
        self.rows.get(self.npcs_from..).unwrap_or_default()
    }

    /// Every placement: the monsters, then the NPCs, each in ID order.
    #[must_use]
    pub fn all(&self) -> &[SpawnDef] {
        &self.rows
    }

    /// A placement of this map.
    #[must_use]
    pub fn get(&self, id: SpawnId) -> Option<&SpawnDef> {
        let rows = match id.kind() {
            SpawnKind::Monster => self.monsters(),
            SpawnKind::Npc => self.npcs(),
        };
        rows.binary_search_by_key(&id, |row| row.id)
            .ok()
            .and_then(|index| rows.get(index))
    }

    /// Each placement with the line it was written on.
    fn located(&self) -> impl Iterator<Item = (&SpawnDef, usize)> {
        self.rows.iter().zip(
            self.lines
                .iter()
                .map(|&line| usize::try_from(line).unwrap_or(usize::MAX)),
        )
    }

    /// Reads a file's entries, each checked alone: its fields in range, its ID once in the file. The map, the
    /// cell, the vnum and the IDs across files are the whole candidate's checks.
    pub(crate) fn read(
        path: &str,
        map: MapId,
        monsters: Vec<Located<MonsterSpawnDoc>>,
        npcs: Vec<Located<NpcSpawnDoc>>,
        problems: &mut Vec<Problem>,
    ) -> Option<Self> {
        let before = problems.len();
        let mut seen: BTreeSet<SpawnId> = BTreeSet::new();
        let mut rows: Vec<(SpawnDef, u32)> = Vec::with_capacity(monsters.len() + npcs.len());
        let mut add = |def: SpawnDef, location: &Location, problems: &mut Vec<Problem>| {
            if !seen.insert(def.id) {
                problems.push(Problem::new(location.field("id"), Reason::DuplicateSpawn(def.id)));
                return;
            }
            if def.dir > MAX_DIR {
                let reason = Reason::OutOfRange {
                    value: i64::from(def.dir),
                    least: 0,
                    most: i64::from(MAX_DIR),
                };
                problems.push(Problem::new(location.field("dir"), reason));
            }
            if def.respawn == Some(0) {
                problems.push(Problem::new(location.field("respawn"), Reason::Zero));
            }
            let line = location.line.and_then(|line| u32::try_from(line).ok()).unwrap_or(0);
            rows.push((def, line));
        };
        for Located { location, doc } in monsters {
            let def = SpawnDef {
                id: SpawnId::monster(doc.id),
                vnum: MonsterVnum::new(doc.vnum),
                cell: CellPos::new(doc.x, doc.y),
                dir: doc.dir,
                moves: doc.moves,
                respawn: doc.respawn,
                npc: NpcExtras::default(),
            };
            add(def, &location, problems);
        }
        for Located { location, doc } in npcs {
            let def = SpawnDef {
                id: SpawnId::npc(doc.id),
                vnum: MonsterVnum::new(doc.vnum),
                cell: CellPos::new(doc.x, doc.y),
                dir: doc.dir,
                moves: doc.moves,
                respawn: None,
                npc: NpcExtras {
                    dialog: doc.dialog,
                    effect: doc.effect,
                    effect_delay: doc.effect_delay,
                },
            };
            add(def, &location, problems);
        }
        if problems.len() != before {
            return None;
        }
        rows.sort_by_key(|(row, _)| row.id);
        let npcs_from = rows.partition_point(|(row, _)| row.id.kind() == SpawnKind::Monster);
        let mut digest = Fnv1a::new();
        let _ = write!(digest, "spawns {map} ");
        for (row, _) in &rows {
            let _ = write!(digest, "{row:?} ");
        }
        let (rows, lines): (Vec<SpawnDef>, Vec<u32>) = rows.into_iter().unzip();
        Some(Self {
            path: path.into(),
            map,
            rows: rows.into(),
            npcs_from,
            lines: lines.into(),
            digest: digest.finish(),
        })
    }
}

impl Same for MapSpawns {
    /// The same placements on the same lines.
    fn same(&self, other: &Self) -> bool {
        self.map == other.map && self.rows == other.rows && self.lines == other.lines
    }
}

impl HeapBytes for MapSpawns {
    fn heap_bytes(&self) -> usize {
        size_of_val(&*self.rows) + size_of_val(&*self.lines) + self.path.len()
    }
}

/// Every map's placements ([`crate::reload::ContentPart::Spawns`]): one [`MapSpawns`] per file, in map order, and the
/// index of every placement's map by its ID.
#[derive(Debug, Default)]
pub struct Spawns {
    maps: Box<[Arc<MapSpawns>]>,
    /// Every placement's ID and map, in ID order.
    by_id: Box<[(SpawnId, MapId)]>,
    digest: u64,
}

impl Spawns {
    /// The table of files of distinct maps, in any order (the whole-candidate checks ran before: IDs are unique).
    pub(crate) fn new(mut maps: Vec<Arc<MapSpawns>>) -> Self {
        maps.sort_by_key(|spawns| spawns.map);
        let mut by_id: Vec<(SpawnId, MapId)> = maps
            .iter()
            .flat_map(|spawns| spawns.rows.iter().map(|row| (row.id, spawns.map)))
            .collect();
        by_id.sort_unstable();
        let mut digest = Fnv1a::new();
        for spawns in &maps {
            let _ = write!(digest, "{:016x} ", spawns.digest);
        }
        Self {
            maps: maps.into(),
            by_id: by_id.into(),
            digest: digest.finish(),
        }
    }

    /// A map's placements (none when its file is absent).
    #[must_use]
    pub fn on(&self, map: MapId) -> Option<&MapSpawns> {
        self.maps
            .binary_search_by_key(&map, |spawns| spawns.map)
            .ok()
            .and_then(|index| self.maps.get(index))
            .map(|spawns| &**spawns)
    }

    /// A placement and its map.
    #[must_use]
    pub fn get(&self, id: SpawnId) -> Option<(MapId, &SpawnDef)> {
        let index = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        let &(_, map) = self.by_id.get(index)?;
        self.on(map).and_then(|spawns| spawns.get(id)).map(|def| (map, def))
    }

    /// Every map's placements, in map order.
    pub fn iter(&self) -> impl Iterator<Item = &MapSpawns> {
        self.maps.iter().map(|spawns| &**spawns)
    }

    /// How many placements, every map together.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    pub(crate) fn files(&self) -> &[Arc<MapSpawns>] {
        &self.maps
    }

    pub(crate) const fn digest(&self) -> u64 {
        self.digest
    }

    /// Whether both hold the very same files (the same allocations).
    pub(crate) fn same_files(&self, other: &Self) -> bool {
        self.maps.len() == other.maps.len() && self.maps.iter().zip(&other.maps).all(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// This table with every file equal to `other`'s of the same map replaced by `other`'s.
    pub(crate) fn sharing(&self, other: &Self) -> Self {
        let maps = self
            .maps
            .iter()
            .map(|spawns| match other.on_arc(spawns.map) {
                Some(theirs) if Arc::ptr_eq(spawns, theirs) || (spawns.path == theirs.path && spawns.same(theirs)) => {
                    Arc::clone(theirs)
                }
                _ => Arc::clone(spawns),
            })
            .collect();
        Self::new(maps)
    }

    /// A map's file.
    pub(crate) fn on_arc(&self, map: MapId) -> Option<&Arc<MapSpawns>> {
        self.maps
            .binary_search_by_key(&map, |spawns| spawns.map)
            .ok()
            .and_then(|index| self.maps.get(index))
    }

    /// The bytes of its index.
    pub(crate) fn index_bytes(&self) -> usize {
        size_of_val(&*self.maps) + size_of_val(&*self.by_id)
    }

    /// Whether `files` are its very files (the same allocations), in any order.
    pub(crate) fn files_are(&self, files: &[Arc<MapSpawns>]) -> bool {
        files.len() == self.maps.len()
            && files
                .iter()
                .all(|file| self.on_arc(file.map).is_some_and(|own| Arc::ptr_eq(own, file)))
    }

    /// The whole candidate's checks of the files: each file's map exists; each placement's cell is inside the map's
    /// grid and walkable; its vnum is a definition of `monster.dat`; its ID is in no other file. A refusal names the
    /// file, the line and the field.
    ///
    /// `base` is the version the candidate is made from (its placements and maps) when its monsters are the
    /// candidate's very chunks: a file it holds unchanged, on a map drawn on the same grid, passed these checks there
    /// and is not checked again (a one-portal reload of the full content checks no placement).
    pub(crate) fn check_all(
        &self,
        base: Option<(&Self, &Table<MapDef>)>,
        maps: &Table<MapDef>,
        monster: &dyn Fn(MonsterVnum) -> bool,
        problems: &mut Vec<Problem>,
    ) {
        let unchanged = |spawns: &Arc<MapSpawns>| {
            base.is_some_and(|(spawns_before, maps_before)| {
                spawns_before
                    .on_arc(spawns.map)
                    .is_some_and(|before| Arc::ptr_eq(before, spawns))
                    && match (maps_before.get(spawns.map), maps.get(spawns.map)) {
                        (Some(before), Some(now)) => core::ptr::eq(before.grid(), now.grid()),
                        _ => false,
                    }
            })
        };
        for spawns in self.maps.iter().filter(|spawns| !unchanged(spawns)) {
            let def = maps.get(spawns.map);
            if def.is_none() {
                problems.push(Problem::new(
                    Location::file(&*spawns.path),
                    Reason::UnknownMap(spawns.map),
                ));
            }
            for (row, line) in spawns.located() {
                let at = |field| Location::line(&*spawns.path, Some(line)).field(field);
                if !monster(row.vnum) {
                    let reason = Reason::Unknown {
                        kind: ContentKind::Monster,
                        id: row.vnum.get(),
                    };
                    problems.push(Problem::new(at("vnum"), reason));
                }
                let Some(def) = def else { continue };
                let reason = match def.grid().cell(row.cell) {
                    None => Reason::OutsideGrid {
                        map: spawns.map,
                        cell: row.cell,
                    },
                    Some(flags) if !flags.is_walkable() => Reason::NotWalkable {
                        map: spawns.map,
                        cell: row.cell,
                    },
                    Some(_) => continue,
                };
                problems.push(Problem::new(at("x"), reason));
            }
        }
        // IDs across files: the sorted index holds each ID once unless a later file repeats it; only then are the
        // files walked again, in map order, to name each repeat's line.
        if base.is_some_and(|(before, _)| core::ptr::eq(before, self)) {
            return;
        }
        if self.by_id.windows(2).all(|pair| pair[0].0 != pair[1].0) {
            return;
        }
        let mut seen: BTreeSet<SpawnId> = BTreeSet::new();
        for spawns in &self.maps {
            for (row, line) in spawns.located() {
                if !seen.insert(row.id) {
                    let at = Location::line(&*spawns.path, Some(line)).field("id");
                    problems.push(Problem::new(at, Reason::DuplicateSpawn(row.id)));
                }
            }
        }
    }
}
