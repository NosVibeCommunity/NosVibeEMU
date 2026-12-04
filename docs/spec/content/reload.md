# Content: live reload

How a running server changes its content: versions, change sets, the diff, views and policies, the commit, the
reconcilers, the commands, the proof. Code: `crates/content` (§1–3), `crates/game-api` and `crates/shard` (§4–5),
`crates/runtime` (§4, §6, §8), `crates/testkit` (§7). The design is [phase 3](../../plan/phase-3.md) (decisions
D34–D55); the file format is [`format.md`](format.md).

Sources: **plan** (`docs/plan.md` §7, `docs/plan/phase-3.md`), **reference server** (file and method in prose),
**ours** (a choice of this repository, with its reason).

## 1. The model

### Versions

- A **version** (`content::Content`) is its number (`ContentVersion`), its digest, its source, one `Arc` table per
  kind (maps, portals, the world settings) and its derived indexes. Immutable; definitions are not `Clone` (plan §7.1).
- **Numbers** grow by one per committed change, in one process: 1 is the content the server starts with. A rollback is
  a change: it gets a new number (D43). `prepare` numbers the version it makes `current + 1`; a prepared version that
  is never committed leaves no trace, so the next one takes the same number.
- **The digest** (D50) is FNV-1a over the digests of the tables: the maps table's (each map's fields and the digest of
  its grid), the portals table's (each portal's debug text, in ID order) and the world settings' (their debug text).
  A grid's digest is FNV-1a of its file's bytes, computed once when the file is read; a table's digest is computed
  once when the table is made, and a version that shares a table shares its digest. The digest names the definitions,
  not the files: the same maps written in other files, or a change and its undoing, give the same digest. It is
  deterministic within a build (debug text). *Ours: a reload hashes only what changed.*

### The source and change sets

- **The source** (`content::Source`) is every content file the version was built from: path → bytes (`Arc<[u8]>`),
  with what the bytes were read as (the parsed documents, or the grid). Paths are relative to the content root, `/`
  between folders, in byte order. Files that are not content (a README, `drawings/`, names starting with `.`) are not
  in it. A version made from another shares every file whose bytes did not change: the same allocation, the same
  parsed documents, the same grid. *Ours (D35): a change set between any two versions is a comparison of two maps of
  `Arc`s.*
- **A grid holds its file's bytes** and reads its cells from offset 4, so a client map's cells are in memory once,
  shared by the source, every map drawn on it and every version that did not change it. A grid file is read the first
  time a map uses it (a grid no map uses is never read, `format.md` §1), then kept read.
- **A change set** (`content::ChangeSet`) is whole files: path → new bytes, or removed. It is atomic across kinds. It
  comes from a folder (`read_folder` gives every file; `ChangeSet::relative_to` keeps what differs from a version and
  removes what the folder no longer has), from files sent to the server (the development overlay, §8), or from a
  rollback (`ChangeSet::between` two sources; the target's bytes are shared, not copied). `ChangeSet::layer` lays one
  over another (the overlay over the folder).

### Prepare

`content::prepare(current, changes) -> Result<Prepared, Refused>`:

1. Each changed path is classified (`format.md` §1). A path that is not content is ignored; a path that is not a
   relative path inside the folder (empty, absolute, `.` or `..`, a backslash, an empty part) is refused (`BadPath`);
   a file of the wrong kind in `maps/`, `portals/` or `grids/` is refused (`UnexpectedFile`). A write of the bytes the
   version already has changes nothing; a removal of a file it does not have changes nothing.
2. Only the changed files are read. The format comes first: when `content.toml` is missing or names another format, that
   one problem is the refusal (`format.md` §1).
3. Every table is assembled from the documents of every file (unchanged files' documents are reused), the grids of
   the client maps the maps use are read if they were not yet, and the whole candidate is validated (`format.md` §3).
   Problems come in this order: the files' own (world, maps, portals, grids, each in path order), then the grids', then
   the maps', portals' and world settings' checks.
4. Each table equal to the current one (every definition equal) is dropped and the current one kept, with its digest
   (D35: equality, not declared inputs, decides; 779 maps compare in microseconds). Each derived index whose inputs all
   kept their table is kept (D55).
5. The diff (§2) compares the tables; shared tables are not compared.

The result (`Prepared`) is the new version, the diff, the version it was prepared against, the change set of the files
whose bytes changed (what a recording keeps), and the time of each stage (parse, validate, diff: the only part that is
not deterministic; reports show it, transcripts do not). Prepare is pure and deterministic otherwise and has no thread
of its own: the host runs it on a blocking thread, the simulator inline. `current` never changes.

Loading a folder (`load`) is `read_folder` then prepare from nothing with every file. `read_folder` refuses, before
anything is checked, a folder with an entry it cannot read as a file (an I/O error, a subfolder of `maps/`, `portals/`
or `grids/`, a name that is not UTF-8): every such entry is listed. *Ours: a folder that cannot be read whole is not a
candidate.* `ContentBuilder` (tests) writes its documents as files (`maps/builder.toml`, `portals/builder.toml`, one
entry each, in the order given) and prepares them as a folder: its problems name those files and lines, and the
versions it builds have a source that change sets apply to.

### Derived indexes

An index is declared with the parts it is computed from (`content::index::IndexDecl { name, inputs }`) and rebuilt by
prepare only when the table of one of its inputs is new (D55). Phase 3 has one: **portals by map**
(`PortalsByMap`, input `Portals`): the portals standing on each map, in ID order, as positions in the portal table
(`Content::portals_on(map)`, an iterator that allocates nothing). The portal table itself is in ID order.

### Versions, retained

`content::Versions` (D43) keeps the current version and the last ones, up to `retain` versions with the current one
(`[content] retain`, default 8). A version beyond that is released: it stays reachable (`Versions::get`, listed as not
retained) while something still holds it (a pin), and is forgotten when nothing does. It also keeps:

- **the overlay** (development): files layered over the folder until cleared (`add_overlay`, `clear_overlay`); a
  removal hides a folder file. `changes_from(folder)` is what an apply changes: the folder's files with the overlay on
  top, against the current version. Clearing the overlay brings the folder's files back at the next apply.
- **the staged dry run**: `stage(prepared)` gives a `PlanId`; `take_staged(plan)` gives it back for the commit while
  the version it was prepared against is current (else `Stale`; an unknown or replaced plan is `Unknown`).
- **rollbacks**: `prepare_rollback(k)` is the change set from the current source to version `k`'s, prepared, then
  every table equal to `k`'s replaced by `k`'s own: the new version has a new number, `k`'s digest and `k`'s tables.
  `k` must be retained or pinned (`NotRetained`).
- `commit(prepared, origin, at_ms)` makes a prepared version current when it was prepared against the current one
  (else `Stale`, and nothing changes), retains the previous one and drops the staged plan. The caller gives the time;
  `Versions` reads no clock and no file, so the host and the simulator share it.

`Content::heap_bytes` estimates what a version holds (file bytes, parsed documents, tables, indexes, the map of its
files; each shared allocation once; allocator overhead not counted), and `Content::unshared_bytes(other)` what of it
`other` does not share: the measure of `content_version_unshared_bytes` (D53).

## 2. The diff

`content::Diff`, made by prepare (or `Diff::between` two versions), per part, with the IDs added, removed and changed
(each list in ID order) and the maps each part touches (`Diff::maps(part)`: `None`, `All`, or the maps in ID order),
which choose the reconcile work:

| Part | Changed when | Maps touched | Source |
|---|---|---|---|
| `MapGrid` | a map is added or removed; its client map changes; its client map's grid cells change | those maps (every map drawn on a changed grid) | plan (D36) |
| `MapAttributes` | a map both versions define changes its name, music, flags or `linked` | those maps | plan |
| `Portals` | a portal is added, removed, or changes any field (cell, destination, type, disabled) | the maps it stands on, before and after | plan |
| `WorldSettings` | any world setting but the base speeds | all | plan |
| `BaseSpeed` | a class's base speed (the diff lists the classes) | all | plan |

- *Ours:* an added or removed map is a `MapGrid` change only: it has no attributes before or after to compare, and the
  grid's reconciler is the one with work (players on a removed map).
- A map's parts compare their own fields; a grid compares by its cells (two files with the same bytes are equal).
- Its text (`importer diff`, the dry run's content section) is one line per changed part, at most 20 IDs per list and
  the count of the rest, `no change` when nothing changed:

  ```text
  map grid: added 12; removed none; changed 1, 5
  map attributes: changed 3
  portals: added 475; removed 9; changed none; on maps 1, 2
  world settings: changed
  base speed: Adventurer, Mage
  ```

## 3. Views and policies

### Parts and policies

The parts are the five rows of §2 (`content::reload::ContentPart`). **The policy is the reader's** (D37): each reader
(a system, the engine) declares every part it reads with its own policy:

- `ReadAtUse`: it keeps nothing derived; every use reads the current version;
- `Reconcile`: it keeps state derived from the part and registers the reconciler that repairs it (§5);
- `Pin`: a running activity keeps the version it started with (§4).

Policies after the port (plan, policy table; `crates/game/tests/main.rs` checks the registry against it):

| Reader | `MapGrid` | `MapAttributes` | `Portals` | `WorldSettings` | `BaseSpeed` |
|---|---|---|---|---|---|
| engine (`shard`) | Reconcile | ReadAtUse | — | ReadAtUse | Reconcile |
| `presence` | ReadAtUse | ReadAtUse | — | ReadAtUse | — |
| `movement` | ReadAtUse | — | — | ReadAtUse | — |
| `portals` | ReadAtUse | — | Reconcile | ReadAtUse | — |
| world commands (`player.teleport`) | ReadAtUse | — | — | — | — |
| host and server commands | read the host's current version at each use | | | | |

The engine reconciles the grid (it keeps the players' cells) and the base speeds (it keeps their speeds); `portals`
reconciles its part because the clients keep the `gp` lists it sent. Who reconciles what, and what the clients are
sent, is §5.

### Declarations and views

- `content::parts` has one zero-sized marker per part (`parts::MapGrid`, …) and two traits: `ReadsNow<P>` (the reader
  reads `P` at the current version: `ReadAtUse` or `Reconcile`) and `ReadsPinned<P>` (`Pin`).
- `content::declare_reads!` (`macro_rules`, no proc-macro) declares a reader's parts in its crate:

  ```rust
  content::declare_reads!(pub struct Reads {
      Portals: Reconcile,      // keeps the clients' gp lists
      MapGrid: ReadAtUse,      // destinations
      WorldSettings: ReadAtUse // reach and cooldown
  });
  ```

  It defines the marker type, implements `ReadsNow` or `ReadsPinned` per entry, and `content::Declared` with the list
  (`READS: &[ReadDeclaration]`). A part declared twice, an unknown part or an unknown policy does not compile.
- `content::View<'c, R>` is a version seen by reader `R`; its accessors exist only where `R` declares the part:

  | Accessor | Part |
  |---|---|
  | `grid(map)`, `client_map(map)` | `MapGrid` |
  | `map(map)` (name, music, flags, `linked`) | `MapAttributes` |
  | `portals_on(map)`, `portal(id)` | `Portals` |
  | `world()` (all but the base speeds) | `WorldSettings` |
  | `base_speed(class)` | `BaseSpeed` |

  Each accessor also checks at compile time that the part is in `R::READS` with a matching policy, so a `ReadsNow`
  implemented by hand (outside the macro) cannot widen the reads either: what the reader registers is what it can
  read. `PinnedView<'c, R>` is the same over a pinned version, with the `ReadsPinned` bounds. Both are `Copy`, borrow
  the version for one step and allocate nothing. `crates/content/tests/views.rs` compiles an undeclared read, reads
  at the wrong policy, a part declared twice, an unknown policy and a hand-written declaration, and checks that each
  is refused (D38).
- **Read tracking** (D47): a view made with a `content::ReadLog` (`View::noted(content, log, reader)`) notes the
  reader, the part, whether it was pinned and the version on every accessor; without one it costs one branch. The log
  has a slot per declared (reader, part), made up front, so noting allocates nothing; a read for which it has no slot
  is counted apart (`stray`). It is owned by one thread (its counters are `Cell`s).

### What task 3.3 completes

Registration of a declaration type (`r.reads::<R>()`), `Ctx::view::<R>()` and the removal of `Ctx::content` are
`game-api`'s (task 3.3). Until the readers are ported to views, the direct accessors a view stands for stay public on
the version: `MapDef::grid`, `MapDef::client_map`, `MapDef::shares_grid_with` and `WorldSettings::base_speed` (the
engine's sequences, task 3.2's files, and the systems read them). Task 3.3 makes them crate-private once every reader
goes through a view; then `view.map(id)` exposes the attributes alone, and holding a `&Content` (the engine, the
host) is the only other way in. Meanwhile systems declare with `Registrar::reads(part, policy)`.

## 4. The commit

*Task 3.3 (shards) and task 3.5 (the host).*

## 5. The reconcilers

*Task 3.3.*

## 6. Commands and the report

*Task 3.5.*

## 7. The proof

The probe's mutations (`content::probe`, D47) change one part each, on the files of a version's source (TOML
documents edited by key, grid bytes by offset), so applying them also runs prepare; each is accepted and changes
exactly its part (`crates/content/tests/probe.rs`, on the synthetic content and, ignored, on the full content in
`NOSVIBE_FULL_CONTENT`).

- **The focus** (`probe::focus`): the first base map, in ID order, with a portal and a walkable 3×3 square that no
  portal stands on or leads to and no world place uses, on any map drawn on the same grid; and the probe players'
  class.
- `mutation(part, content, focus)`, an exhaustive `match` (a new part does not compile without its mutation):
  - `MapGrid`: the square blocked on the focus map's grid, and another map drawn on another grid of the same size
    (`probe::client_map_swap`: the first map, in ID order, not on the focus grid, and the first such grid on which
    every cell its portals, the destinations into it and the world places use is walkable), when there is one;
  - `MapAttributes`: the focus map's music;
  - `Portals`: on the focus map, one portal added (the next ID, on the first free walkable cell outside the square,
    to a random cell of the focus map), the first moved to the next free cell, one disabled or enabled and one
    removed (the second and third; with two portals the first is also the flipped one, with one nothing is removed);
  - `WorldSettings`: the portal cooldown;
  - `BaseSpeed`: the focus class's base speed.
- `remove_map(content, map)`: the map's document, the portals on it and into it, and the links to it; refused for the
  map of the start or the safe place.

The probe world, the client model, the activity and the checks are task 3.4's.

## 8. Sources and the change log

Code: `crates/runtime/src/content/` (`source.rs`, `watch.rs`, `log.rs`), configuration in `crates/server/src/config.rs`
(`[content]`, [`../world/saves.md`](../world/saves.md) §1). Everything here reads or writes files, so it runs off the
game threads, on a blocking thread of the network runtime.

The host keeps `content::Versions` (§1) from its start: the current version is what the shards run and what the host's
commands read (`Shared::content`), and the overlay lives there. *Task 3.5* runs the rescan and the commit in its
content service, starts the watcher with its apply, and writes the change log's lines.

### The folder rescan

`content.apply` and the watcher read the content folder (`[world] content`) again; the result is every file the folder
holds, which `Versions::changes_from` lays the overlay over and compares with the current version (§1).

| Rule | Source |
|---|---|
| The folder is listed as at start (`content::read_folder_with`: the same entries count, the same are refused, §1) | ours: one set of folder rules |
| A file whose length and modification time are those it had when the rescan last read it is not read again: its bytes are the ones read then. Any other file is read; read bytes equal to the ones it had keep the earlier allocation | plan (D45: "length and time, then bytes") |
| `full` reads every file | plan |
| A file modified less than **2 s** before the scan that read it is read again by the next scan, whatever its length and time | ours: a coarse file system clock (2 s on FAT, 1 s on some network file systems) lets a second write in the same tick keep both; a version control index treats such files the same way ("racily clean") |
| The rescan's bytes are the version's: once a version is made from them (or at start, from the files the server loaded: `FolderScan::share`), a file that did not change is one allocation in both, and comparing it is a pointer comparison | ours (D35: bytes once in memory) |
| A folder that cannot be read whole is refused, as at start; the files read are kept for the next rescan | §1 |

A change that keeps a file's length and modification time (a tool that restores the time) is seen only by `full`.

### The overlay (development)

`content.overlay [clear=yes] [files=<JSON>]` (administrator, development only: D54) lays files over the folder until
they are cleared. It applies nothing: `content.apply` applies the folder with the overlay on top.

| Rule | Source |
|---|---|
| `files` is a JSON object: a path of the content folder → the file's text, or `null` to remove the file (a removal hides the folder's file; one the folder does not have changes nothing) | plan |
| Paths: `content.toml`, `world.toml`, `maps/<name>.toml`, `portals/<name>.toml` (`name` not empty, not starting with `.`, no `/`); a grid is sent as a **drawing**, `grids/<n>.txt` (`.` walkable, `#` blocked, one line per row: [`format.md`](format.md), "Grid drawings"), which becomes `grids/<n>.bin`; `n` a client map number without leading zeros. Anything else is refused | plan; ours for the paths: the overlay holds content files only (a `README` would be ignored by prepare, silently) |
| A file laid over replaces the overlay's earlier change of its path | plan (`ChangeSet::layer`) |
| `clear=yes` empties the overlay first (then the folder's files count again) | plan |
| A refused path refuses the call: the answer lists every refused path with why (`<path>: <reason>`), and nothing changes, the clear asked with it included | ours: a call is all or nothing |
| The answer: the overlay's paths in order, each with its length in bytes or `removed` | plan ("the overlay's paths") |
| The overlay is in memory: a restart forgets it. The scenario runner clears it in `setup` (task 3.7) | ours |

In production the command does not exist: content changes by a checked-out release and `content.apply` (D45).

### The watcher (development)

With `[content] watch = true` (refused at configuration unless `server.mode = "development"`: D45), a task on the
network runtime looks at the folder every `[content] watch_ms` (default 1000 ms) and asks for a reload once it is quiet.

| Rule | Source |
|---|---|
| A **look** lists the folder as the rescan does and reads each content file's length and modification time, no bytes: a hash of every path, length and time (or of the refusal, when the folder cannot be listed). Files that are not content (a `README`, `drawings/`, hidden names such as an editor's swap file) are not looked at | plan (D45: polling, no dependency) |
| A look that differs from the one of the last reload starts a wait: the watcher looks again every 300 ms until it sees the same look 300 ms after it first saw it (another look starts the wait again), then asks for a reload (`content.apply`, origin `watch`, caller `watcher`) and waits for it to end | plan ("once it is quiet for 300 ms"); ours for the rule: an editor saving several files or a checkout is one reload |
| A change undone before the quiet time reloads nothing | ours |
| A refused reload is not asked again until the folder changes again | ours: no loop of refusals |
| The first look after the start counts as a change: the first reload brings in whatever changed between the start's load and the watcher (usually nothing: a reload that changes no file commits nothing) | ours |
| One reload at a time: the watcher waits for the service's lock (§6), it is never refused as busy | plan |
| An edit is applied within `watch_ms` + 300 ms + the reload itself: about 1.3 s at the default | plan ("within 2 s") |
| The watcher stops with the runtime; a reload it asked for runs to its end in the service | ours |
| `content.status` shows its state: looks, reloads asked, whether a change waits for quiet, whether a reload runs | plan |

Its cost: one directory listing per content folder and one `stat` per content file per look, on a blocking thread.
Measured on the full content (786 files, release build, 2026-12-04): a look takes 2.1 ms; a rescan of the unchanged
folder 3.6 ms, reading no file; the first rescan, which reads every file, 59 ms.

### The folder's git commit

`content.status` and every line of the change log name the commit the folder is checked out at, read from the
repository's files, no `git` process (plan, "The content repository": a play-test server runs a checkout of a release
tag).

| Rule | Source |
|---|---|
| The repository is the folder's `.git`, or the nearest parent folder's: a folder, or a file `gitdir: <path>` (a worktree, a submodule); a worktree's `commondir` names the folder of the shared references | git's repository layout |
| `HEAD` holds a hash (a detached head: a checked-out tag), or `ref: <name>`: the name is followed through loose references (the worktree's, then the shared ones) and `packed-refs` (`<hash> <name>` lines; comments and peeled `^` lines skipped), up to 5 symbolic steps | git's repository layout |
| A name must be `refs/…` without empty, `.` or `..` parts, and a hash 40 or 64 hex digits (SHA-1, SHA-256): anything else is no commit | ours: `HEAD` cannot make the server read outside the repository |
| No commit when there is no repository, the branch has no commit yet, or the references are in the reftable format | ours |
| The commit says which commit is checked out, not whether the folder has changes not committed (that needs the index) | ours |

### The change log (D44)

Every applied or refused change is one JSON line appended to `[content] log` (default `content-changes.jsonl` in the
configuration file's folder; its folder is made when needed), and the last **64** are kept in memory for
`content.status`.

| Field | Value |
|---|---|
| `at_ms` | when, in milliseconds since the Unix epoch (the wall clock: the log is for people) |
| `origin` | `start`, `apply`, `watch`, `rollback` (with `rollback_to`: the version brought back) or `scenario` |
| `caller` | who asked: `operator`, a player's name, `watcher`, `scenario` |
| `previous` | the version current before |
| `result` | `applied` (with `version` and `digest`, 16 hex digits) or `refused` (with `reason`, one line, and `problems`: every `{file, line, field, reason}` of the content, empty when the refusal was not the content's) |
| `commit` | `{commit, ref}` of the folder (above), or `null` |
| `files` | every file written (`{path, fnv1a}`: the FNV-1a hash of its new bytes, 16 hex digits) or removed (`{path, removed: true}`), in path order |
| `diff` | per part, `map_grid`, `map_attributes`, `portals`: `{added, removed, changed}` counts; `world_settings`: whether it changed; `base_speed`: the classes changed; `null` when the change did not get as far as the diff |
| `stages_us` | microseconds per stage: `read`, `parse`, `validate`, `diff`, `plan`, `commit` (sent to every shard settled); `null` for a stage not run |

- A reload that finds no file to change is not a change: no line.
- A line that cannot be written (the folder cannot be made, the disk is full) is logged at `error` and still kept in
  memory; the file is opened again at the next change. *Ours: a log failure never blocks a reload.*

## 9. Open questions

1. **A changed name or music on a live map** (owner question 1 of the plan): at the player's next map change
   (recommended), or at once?
