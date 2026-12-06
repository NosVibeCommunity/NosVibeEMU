//! [`prepare`]: a change set applied to a version gives the next version, checked, and what changed
//! (`docs/spec/content/reload.md` §1, decision D35).
//!
//! Only the changed files are read; every table is assembled from the parsed documents and the whole candidate is
//! validated; a table equal to the current one is dropped and the current `Arc` kept (with its digest); an index whose
//! inputs did not change is kept. Pure and deterministic (paths in byte order); it has no thread of its own: the host
//! runs it on a blocking thread, the simulator inline.

use crate::assemble::{GridSlot, Sources, Tables, WorldSlot, assemble};
use crate::data::{Data, DataSources};
use crate::diff::Diff;
use crate::digest::{self, TableDigests};
use crate::index::{IndexDecl, PortalsByMap};
use crate::problem::{Location, Problem, Reason, Refused};
use crate::reload::ContentKind;
use crate::source::{ChangeSet, FORMAT_FILE, FileKind, Parsed, Source, SourceFile, grid_path, rank, same_bytes};
use crate::table::Same;
use crate::version::{Content, ContentVersion, Parts};
use ids::MapId;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A version made by [`prepare`], not yet committed: the content, what changed from the version it was made from,
/// and the change set that made it (the files whose bytes changed, nothing else).
#[derive(Debug)]
pub struct Prepared {
    content: Content,
    diff: Diff,
    base: Option<Base>,
    changes: ChangeSet,
    timings: Timings,
    data_reused: bool,
}

/// The version a [`Prepared`] was made from, as it can be told from another: its number, its digest and where it
/// lives. Two stores both have a version 1; the same number in another store, or a version made again with other
/// content, is another base (council P3A r2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Base {
    version: ContentVersion,
    digest: u64,
    address: usize,
}

impl Base {
    fn of(content: &Content) -> Self {
        Self {
            version: content.version(),
            digest: content.digest(),
            address: core::ptr::from_ref(content).addr(),
        }
    }
}

/// How long each stage of [`prepare`] took. The only part of a [`Prepared`] that is not deterministic: reports show
/// it, transcripts and recordings do not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timings {
    /// Reading the changed files.
    pub parse: Duration,
    /// Assembling and validating every table.
    pub validate: Duration,
    /// Comparing the tables with the current ones, the digests and the indexes.
    pub diff: Duration,
}

impl Prepared {
    /// The new version.
    #[must_use]
    pub const fn content(&self) -> &Content {
        &self.content
    }

    /// What changed from the version it was made from.
    #[must_use]
    pub const fn diff(&self) -> &Diff {
        &self.diff
    }

    /// The version it was made from; none for content read from scratch (a folder at start, content built in code).
    #[must_use]
    pub const fn base(&self) -> Option<ContentVersion> {
        match self.base {
            Some(base) => Some(base.version),
            None => None,
        }
    }

    /// Whether it was made from `content` itself: the same version of the same store, not only one of the same
    /// number (what [`crate::Versions`] checks before it stages or commits it).
    #[must_use]
    pub fn prepared_from(&self, content: &Content) -> bool {
        self.base == Some(Base::of(content))
    }

    /// The files whose bytes changed: what a recording keeps of the change.
    #[must_use]
    pub const fn changes(&self) -> &ChangeSet {
        &self.changes
    }

    /// How long each stage took.
    #[must_use]
    pub const fn timings(&self) -> Timings {
        self.timings
    }

    /// Whether the new version took the base's game data as it is (no data file was written or removed, so the data
    /// was neither rebuilt nor checked again: a change to portals, maps, grids or the world settings only).
    #[must_use]
    pub const fn data_reused(&self) -> bool {
        self.data_reused
    }

    /// The new version alone.
    #[must_use]
    pub fn into_content(self) -> Content {
        self.content
    }

    /// The new version, the diff and the change set.
    #[must_use]
    pub fn into_parts(self) -> (Content, Diff, ChangeSet) {
        (self.content, self.diff, self.changes)
    }

    /// Shares every table of `other` that is equal to this version's: a rollback to `other` gets its tables back
    /// rather than equal copies.
    pub(crate) fn share_tables_of(&mut self, other: &Content) {
        let content = &mut self.content;
        content.share_tables_of(other);
    }
}

/// Applies `changes` to `current`: the next version ([`ContentVersion::next`]), checked, with what changed, or every
/// problem of the candidate. A path that is not content (a README) is ignored; a write of the same bytes changes
/// nothing.
///
/// # Errors
///
/// [`Refused`] with every problem of the candidate version: `current` is not changed whatever happens.
pub fn prepare(current: &Content, changes: ChangeSet) -> Result<Prepared, Refused> {
    prepare_as(Some(current), changes, current.version().next())
}

/// [`prepare`] for a return to `target`, a version this store accepted: the slot gaps it had are allowed again (its
/// gaps, not the current version's, are the ones a change may not widen; `format.md` §3, "Gaps").
pub(crate) fn prepare_rollback(current: &Content, changes: ChangeSet, target: &Content) -> Result<Prepared, Refused> {
    prepare_from(
        Some(current),
        changes,
        current.version().next(),
        Some(Arc::clone(&target.data().gaps)),
    )
}

/// [`prepare`] for a change a recording says was committed (a replay, `docs/spec/toolkit/recorder.md`): the version
/// it gives was accepted live under the rule of its origin, which a recording does not keep: an ordinary change may not
/// open or widen a slot gap, a rollback may bring back the gaps of the version it returns to (`format.md` §3, "Gaps").
/// A rollback's target is the version it gives, so the candidate may keep its own gaps: the rollback rule with the
/// recorded version as target. The caller then requires the recorded digest, which only that version has; every other
/// check is [`prepare`]'s (review of PR #11).
///
/// # Errors
///
/// [`Refused`] with every problem of the candidate version: `current` is not changed whatever happens.
pub fn prepare_recorded(current: &Content, changes: ChangeSet) -> Result<Prepared, Refused> {
    prepare_from(Some(current), changes, current.version().next(), None)
}

/// Loads content from scratch without building a [`Diff`] (the initial folder load and [`crate::ContentBuilder`]).
pub(crate) fn load_content(changes: ChangeSet, version: ContentVersion) -> Result<Content, Refused> {
    let (content, _, _, _, _) = prepare_core(None, changes, version, None, false)?;
    Ok(content)
}

/// [`prepare`] from `base`, or from nothing, as `version`.
pub(crate) fn prepare_as(
    base: Option<&Content>,
    changes: ChangeSet,
    version: ContentVersion,
) -> Result<Prepared, Refused> {
    let gaps = base.map(|base| Arc::clone(&base.data().gaps));
    prepare_from(base, changes, version, gaps)
}

/// [`prepare_as`] with the slot gaps the candidate may keep (`base`'s, or a rollback target's; none from scratch or for
/// a recorded change: then it keeps its own).
fn prepare_from(
    base: Option<&Content>,
    changes: ChangeSet,
    version: ContentVersion,
    allowed_gaps: Option<Arc<crate::data::Gaps>>,
) -> Result<Prepared, Refused> {
    let (content, diff, effective, timings, data_reused) = prepare_core(base, changes, version, allowed_gaps, true)?;
    Ok(Prepared {
        content,
        diff: diff.expect("want_diff was true"),
        base: base.map(Base::of),
        changes: effective,
        timings,
        data_reused,
    })
}

/// Whether a file kind feeds into [`Data`] (anything other than format, world, maps, portals, grids, or ignored).
const fn is_data_kind(kind: FileKind) -> bool {
    !matches!(
        kind,
        FileKind::Format | FileKind::World | FileKind::Maps | FileKind::Portals | FileKind::Grid(_) | FileKind::Other
    )
}

/// Shared implementation of [`prepare_from`] and [`load_content`].
fn prepare_core(
    base: Option<&Content>,
    changes: ChangeSet,
    version: ContentVersion,
    allowed_gaps: Option<Arc<crate::data::Gaps>>,
    want_diff: bool,
) -> Result<(Content, Option<Diff>, ChangeSet, Timings, bool), Refused> {
    let started = Instant::now();
    let mut files = base.map_or_else(BTreeMap::new, |base| base.source().entries().clone());
    let mut effective = ChangeSet::new();
    let mut failed: Vec<(u8, Arc<str>, Vec<Problem>)> = Vec::new();
    let mut to_read: Vec<(Arc<str>, FileKind, Arc<[u8]>)> = Vec::new();
    let mut data_touched = false;
    for (path, bytes) in changes.into_entries() {
        let kind = FileKind::of(&path);
        if kind == FileKind::Other {
            continue;
        }
        let Some(bytes) = bytes else {
            // A removal's path is checked as a write's: a path outside the folder, or a file of the wrong kind in
            // one of its folders, is refused.
            let refused = match kind {
                FileKind::Bad => Some(Reason::BadPath),
                FileKind::Unexpected => Some(Reason::UnexpectedFile),
                _ => None,
            };
            if let Some(reason) = refused {
                let problem = Problem::new(Location::file(&*path), reason);
                failed.push((rank(&path), path, vec![problem]));
            } else if files.remove(&path).is_some() {
                data_touched |= is_data_kind(kind);
                effective.remove(path);
            }
            continue;
        };
        if files.get(&path).is_some_and(|file| same_bytes(&file.bytes, &bytes)) {
            continue;
        }
        data_touched |= is_data_kind(kind);
        to_read.push((Arc::clone(&path), kind, Arc::clone(&bytes)));
        effective.write(path, bytes);
    }
    if to_read.len() >= 8 {
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4)
            .min(to_read.len());
        let mut results: Vec<Option<Result<Arc<SourceFile>, Vec<Problem>>>> =
            (0..to_read.len()).map(|_| None).collect();
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers.saturating_sub(1));
            for worker in 1..workers {
                let slice = &to_read;
                handles.push(scope.spawn(move || {
                    let mut local = Vec::new();
                    let mut idx = worker;
                    while idx < slice.len() {
                        let (path, kind, bytes) = &slice[idx];
                        local.push((idx, SourceFile::read(path, *kind, Arc::clone(bytes)).map(Arc::new)));
                        idx += workers;
                    }
                    local
                }));
            }
            // Worker 0 runs on the calling thread to avoid an extra OS thread and allocator arena.
            let mut idx = 0;
            while idx < to_read.len() {
                let (path, kind, bytes) = &to_read[idx];
                results[idx] = Some(SourceFile::read(path, *kind, Arc::clone(bytes)).map(Arc::new));
                idx += workers;
            }
            for handle in handles {
                if let Ok(local) = handle.join() {
                    for (idx, res) in local {
                        results[idx] = Some(res);
                    }
                }
            }
        });
        for ((path, _, _), res) in to_read.into_iter().zip(results) {
            match res.expect("every entry read") {
                Ok(file) => {
                    files.insert(path, file);
                }
                Err(problems) => {
                    files.remove(&path);
                    failed.push((rank(&path), path, problems));
                }
            }
        }
    } else {
        for (path, kind, bytes) in to_read {
            match SourceFile::read(&path, kind, bytes) {
                Ok(file) => {
                    files.insert(path, Arc::new(file));
                }
                Err(problems) => {
                    files.remove(&path);
                    failed.push((rank(&path), path, problems));
                }
            }
        }
    }
    failed.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    check_format(&files, &failed)?;
    let refused_world = failed.iter().any(|(_, path, _)| FileKind::of(path) == FileKind::World);
    let mut sources = Sources {
        problems: failed.into_iter().flat_map(|(_, _, problems)| problems).collect(),
        ..Sources::default()
    };
    let reuse_data = base.filter(|base| {
        !data_touched
            && allowed_gaps
                .as_ref()
                .is_some_and(|gaps| Arc::ptr_eq(gaps, &base.data().gaps))
    });
    let data_reused = reuse_data.is_some();
    if let Some(base) = reuse_data {
        for file in files.values() {
            match &file.parsed {
                Parsed::World(world) if !refused_world => sources.world = WorldSlot::Ready(world),
                Parsed::Maps(maps) => sources.maps.extend(maps.iter()),
                Parsed::Portals(portals) => sources.portals.extend(portals.iter()),
                _ => {}
            }
        }
        sources.data = base.data().clone();
        sources.data_unchanged = true;
    } else {
        let mut data = DataSources::default();
        for file in files.values() {
            match &file.parsed {
                Parsed::World(world) if !refused_world => sources.world = WorldSlot::Ready(world),
                Parsed::Maps(maps) => sources.maps.extend(maps.iter()),
                Parsed::Portals(portals) => sources.portals.extend(portals.iter()),
                Parsed::Items(chunk) => data.items.push(Arc::clone(chunk)),
                Parsed::Cards(chunk) => data.cards.push(Arc::clone(chunk)),
                Parsed::Skills(chunk) => data.skills.push(Arc::clone(chunk)),
                Parsed::Templates(table) => data.templates = Some(Arc::clone(table)),
                Parsed::Text(lang, table, chunk) => data.texts.push(((*lang, *table), Arc::clone(chunk))),
                Parsed::Monsters(chunk) => data.monsters.push(Arc::clone(chunk)),
                Parsed::Shells(table) => data.shells = Some(Arc::clone(table)),
                Parsed::Runes(table) => data.runes = Some(Arc::clone(table)),
                Parsed::Cellons(table) => data.cellons = Some(Arc::clone(table)),
                Parsed::Tattoos(table) => data.tattoos = Some(Arc::clone(table)),
                Parsed::Classes(table) => data.classes = Some(Arc::clone(table)),
                Parsed::Spawns(spawns) => data.spawns.push(Arc::clone(spawns)),
                Parsed::MonsterDrops(chunk) => data.drops.push(Arc::clone(chunk)),
                Parsed::MapDrops(table) => data.map_drops = Some(Arc::clone(table)),
                Parsed::Progression(table) => data.progression = Some(Arc::clone(table)),
                Parsed::Formula(table) => data.formula = Some(Arc::clone(table)),
                Parsed::World(_) | Parsed::Format | Parsed::Grid(_) => {}
            }
        }
        sources.data = Data::new(data, base.map(Content::data));
    }
    sources.base_gaps = allowed_gaps;
    sources.base_spawns = base
        .filter(|base| base.data().monsters.same_chunks(&sources.data.monsters))
        .map(|base| (Arc::clone(&base.data().spawns), Arc::clone(base.maps_arc())));
    if refused_world {
        sources.world = WorldSlot::Refused;
    }
    let used = read_grids(&files, &mut sources);
    let parsed = Instant::now();
    let tables = assemble(sources)?;
    drop_unused_grids(&mut files, &used, base, &mut effective);
    let validated = Instant::now();
    let content = share(base, tables, Source::from_files(files), version);
    let diff = want_diff.then(|| {
        Diff::of(
            base.map(|base| (base.maps_arc(), base.portals_arc(), base.world_arc(), base.data())),
            (
                content.maps_arc(),
                content.portals_arc(),
                content.world_arc(),
                content.data(),
            ),
        )
    });
    let done = Instant::now();
    let timings = Timings {
        parse: parsed.duration_since(started),
        validate: validated.duration_since(parsed),
        diff: done.duration_since(validated),
    };
    Ok((content, diff, effective, timings, data_reused))
}

/// Refuses a candidate whose `content.toml` is missing or names another format, with that problem alone: the other
/// files may follow another format, so their problems would say nothing (`format.md` §1).
fn check_format(
    files: &BTreeMap<Arc<str>, Arc<SourceFile>>,
    failed: &[(u8, Arc<str>, Vec<Problem>)],
) -> Result<(), Refused> {
    if let Some((_, _, problems)) = failed.iter().find(|(_, path, _)| &**path == FORMAT_FILE) {
        return Err(Refused::new(problems.clone()));
    }
    if !files.contains_key(FORMAT_FILE) {
        let problem = Problem::new(
            Location::file(FORMAT_FILE).field("format"),
            Reason::Format { found: None },
        );
        return Err(Refused::new(vec![problem]));
    }
    Ok(())
}

/// The grid of every client map a map uses, read now if no earlier version needed it; those client maps. A missing
/// grid is left out (the assembly reports it on the map); a refused one is reported here once, on its file.
fn read_grids<'a>(files: &'a BTreeMap<Arc<str>, Arc<SourceFile>>, sources: &mut Sources<'a>) -> BTreeSet<MapId> {
    let used: BTreeSet<MapId> = sources
        .maps
        .iter()
        .map(|map| MapId::new(map.doc.client_map.unwrap_or(map.doc.id)))
        .collect();
    for &client_map in &used {
        let path = grid_path(client_map);
        let Some(grid) = files.get(path.as_str()).and_then(|file| file.grid()) else {
            continue;
        };
        let slot = match grid {
            Ok(grid) => GridSlot::Ready(Arc::clone(grid)),
            Err(error) => {
                sources
                    .problems
                    .push(Problem::new(Location::file(path), Reason::Grid(*error)));
                GridSlot::Refused
            }
        };
        sources.grids.insert(client_map, slot);
    }
    used
}

/// Takes the grid files no map of the version uses out of its files, as a folder load never reads them
/// (`format.md` §1): a version holds the grids its maps use, whether it was loaded or reached by changes, so the
/// change set between two versions carries every grid the second uses and the first does not hold (a recording's
/// replay starts from the folder; council P3A). `effective` then removes what the base held and forgets what the
/// change set wrote.
fn drop_unused_grids(
    files: &mut BTreeMap<Arc<str>, Arc<SourceFile>>,
    used: &BTreeSet<MapId>,
    base: Option<&Content>,
    effective: &mut ChangeSet,
) {
    files.retain(|path, _| {
        let FileKind::Grid(client_map) = FileKind::of(path) else {
            return true;
        };
        if used.contains(&client_map) {
            return true;
        }
        if base.is_some_and(|base| base.source().file(path).is_some()) {
            effective.remove(Arc::clone(path));
        } else {
            effective.forget(path);
        }
        false
    });
}

/// The version of the checked tables: each table equal to `base`'s is `base`'s (with its digest), the others are
/// hashed now; an index is rebuilt only when one of its inputs is a new table.
fn share(base: Option<&Content>, tables: Tables, source: Source, version: ContentVersion) -> Content {
    let Tables {
        maps,
        portals,
        world,
        data,
    } = tables;
    let (data, data_digests) = match base {
        Some(base) => data.share(base.data(), base.data_digests()),
        None => {
            let digests = data.digests();
            (data, digests)
        }
    };
    let (maps, maps_digest) = match base {
        Some(base) if base.maps_arc().same(&maps) => (Arc::clone(base.maps_arc()), base.digests().maps),
        _ => {
            let digest = digest::maps(&maps);
            (Arc::new(maps), digest)
        }
    };
    let (portals, portals_digest) = match base {
        Some(base) if base.portals_arc().same(&portals) => (Arc::clone(base.portals_arc()), base.digests().portals),
        _ => {
            let digest = digest::portals(&portals);
            (Arc::new(portals), digest)
        }
    };
    let (world, world_digest) = match base {
        Some(base) if base.world_arc().same(&world) => (Arc::clone(base.world_arc()), base.digests().world),
        _ => {
            let digest = digest::world(&world);
            (Arc::new(world), digest)
        }
    };
    // An index is stale when a table of one of its inputs is not the base's.
    let stale = |decl: IndexDecl| {
        base.is_none_or(|base| {
            decl.inputs.iter().any(|part| match part.kind() {
                ContentKind::Map => !Arc::ptr_eq(base.maps_arc(), &maps),
                ContentKind::Portal => !Arc::ptr_eq(base.portals_arc(), &portals),
                ContentKind::World => !Arc::ptr_eq(base.world_arc(), &world),
                _ => false,
            })
        })
    };
    let portals_by_map = match base {
        Some(base) if !stale(PortalsByMap::DECL) => Arc::clone(base.portals_by_map_arc()),
        _ => Arc::new(PortalsByMap::build(&portals)),
    };
    Content::new(Parts {
        version,
        source,
        maps,
        portals,
        world,
        portals_by_map,
        digests: TableDigests {
            maps: maps_digest,
            portals: portals_digest,
            world: world_digest,
        },
        data,
        data_digests,
    })
}
