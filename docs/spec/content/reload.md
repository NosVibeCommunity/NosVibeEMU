# Content: live reload

How a running server changes its content: versions, change sets, the diff, views and policies, the commit, the
reconcilers, the commands, the proof. Code: `crates/content` (§1–3), `crates/game-api` and `crates/shard` (§4–5),
`crates/runtime` (§4, §6, §8), `crates/testkit` (§7). The design is [phase 3](../../plan/phase-3.md) (decisions
D34–D55); the file format is [`format.md`](format.md).

Sources: **plan** (`docs/plan.md` §7, `docs/plan/phase-3.md`), **reference server** (file and method in prose),
**ours** (a choice of this repository, with its reason), **brain** (a decision taken while the phase was built).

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
  shared by the source, every map drawn on it and every version that did not change it. A folder's grid file is read
  only when a map of the candidate draws on it (a grid no map uses is listed, never read, `format.md` §1); a change
  set that draws a map on a grid the version does not hold carries the grid's file. A version holds the grid files its
  maps draw on and no other: prepare leaves out a grid file no map uses any more (its removal is in the change set
  of the files that changed), as a folder's load never reads one, so a version's files are the same whether it was
  loaded or reached by changes, and the change set between two versions (a rollback's, a recording's) carries every
  grid the second uses that the first does not hold (*ours, council P3A*: a recording started after a client map
  changed replays its rollback from the folder it started on).
- **A change set** (`content::ChangeSet`) is whole files: path → new bytes, or removed. It is atomic across kinds. It
  comes from a folder (`read_folder` gives every file but the grids no map of the folder uses; `read_folder_under`
  takes the overlay's maps into account too; `ChangeSet::relative_to` keeps what differs from a version and removes
  what the folder no longer has), from files sent to the server (the development overlay, §8), or from a
  rollback (`ChangeSet::between` two sources; the target's bytes are shared, not copied). `ChangeSet::layer` lays one
  over another (the overlay over the folder).

### Prepare

`content::prepare(current, changes) -> Result<Prepared, Refused>`:

1. Each changed path, written or removed, is classified (`format.md` §1). A path that is not content is ignored; a
   path that is not a relative path inside the folder (empty, absolute, `.` or `..`, a backslash, an empty part) is
   refused (`BadPath`); a file of the wrong kind in `maps/`, `portals/` or `grids/` is refused (`UnexpectedFile`). A write of the bytes the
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
  the version it was prepared against is current (else `Stale`; an unknown or replaced plan is `Unknown`). A prepared
  version knows its base by number, digest and identity (the version itself, not one of the same number in another
  store or made again with other content: *ours, council P3A*).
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
| engine (`shard`) | Reconcile | Reconcile | — | ReadAtUse | Reconcile |
| `presence` | ReadAtUse | ReadAtUse | — | ReadAtUse | — |
| `movement` | ReadAtUse | — | — | ReadAtUse | — |
| `portals` | — (task 3.4) | — | Reconcile | ReadAtUse | — |
| world commands (`player.teleport`) | ReadAtUse | — | — | — | — |
| host and server commands | read the host's current version at each use | | | | |

The engine reconciles the grid (it keeps the players' cells), the links (the clients draw players across them,
*council P3A*) and the base speeds (it keeps their speeds); `portals`
reconciles its part because the clients keep the `gp` lists it sent. *Task 3.4:* `portals` declared `MapGrid` for its
destinations, but never read it: the engine checks a destination cell and picks a random one (`move_player`,
`Request::ChangeMap`). The probe found it ("reader not exercised", §7) and the declaration went. Who reconciles what, and what the clients are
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
  | `map(map)` (`MapAttributesRef`: name, music, flags, `linked`) | `MapAttributes` |
  | `portals_on(map)`, `portal(id)` | `Portals` |
  | `world()` (`WorldSettingsRef`: all but the base speeds) | `WorldSettings` |
  | `base_speed(class)` | `BaseSpeed` |

  Each accessor also checks at compile time that the part is in `R::READS` with a matching policy, so a `ReadsNow`
  implemented by hand (outside the macro) cannot widen the reads either: what the reader registers is what it can
  read. What an accessor gives carries its part alone, in what it compares as well as what it shows: two
  `MapAttributesRef`s are equal when the attributes are, whatever the grid, two `WorldSettingsRef`s when the settings
  but the base speeds are; `MapDef` and `WorldSettings` compare whole only inside `content` (prepare, the diff), so a
  reader comparing two versions' values sees no change of a part it did not declare (*council P3A*).
  `PinnedView<'c, R>` is the same over a pinned version, with the `ReadsPinned` bounds. Both are `Copy`, borrow
  the version for one step and allocate nothing. `crates/content/tests/views.rs` compiles an undeclared read, reads
  at the wrong policy, a part declared twice, an unknown policy and a hand-written declaration, and checks that each
  is refused (D38).
- **Read tracking** (D47): a view made with a `content::ReadLog` (`View::noted(content, log, reader)`) notes the
  reader, the part, whether it was pinned and the version on every accessor; without one it costs one branch. The log
  has a slot per declared (reader, part), made up front, so noting allocates nothing; a read for which it has no slot
  is counted apart (`stray`). It is owned by one thread (its counters are `Cell`s).

### Registration and the way in

- A system declares its reads once, in its crate: `content::declare_reads!(pub struct Reads { ... })` and
  `r.reads::<Reads>()` in its `register`. A second declaration in one system is refused (`TwoDeclarations`). The
  registry keeps each declaration's `TypeId` (`Registry::reader`) and the flat list of (reader, part, policy)
  (`Registry::reads`), the engine's first.
- **`Ctx::view::<R>()`** is the system's only way into the version of the step: it checks that `R` is the running
  system's registered declaration (one `TypeId` comparison) and gives a `View<'s, R>`, which borrows the version, not
  the context (a handler loops over a map's portals and sends through the context). A view of another type panics,
  contained as a fault of the system's code like any other: a second declaration a crate makes but does not register
  cannot widen its reads. `Ctx::content` is gone; the context keeps the version for the engine's calls on a system's
  behalf (`move_player`'s walkable check, through the engine's own view; `broadcast`'s linked map). A system resolves
  a link through its own view: `Ctx::linked_instance::<R>(instance)` needs `R` to declare `MapAttributes` and notes
  the read (*council P3A*).
- **The engine** declares `game_api::EngineReads` (`MapGrid: Reconcile, MapAttributes: Reconcile, WorldSettings:
  ReadAtUse, BaseSpeed: Reconcile`) and reads through it everywhere in `shard` (entry, placement, map changes, saves,
  timers, faults). `world` functions that take the version (`linked_instance`, `broadcast`) are called only by the
  engine and count as its reads.
- **Hosts and tests** read through a declaration of their own: `runtime::HostReads` (every part, `ReadAtUse`) for the
  host's and the server's commands (`map.inspect`, fixtures, the server's characters), which read the host's current
  version at each use. Outside `content`, `MapDef::grid`, `MapDef::client_map` and `WorldSettings::base_speed` are
  private: `view.grid(map)`, `view.client_map(map)` and `view.base_speed(class)` are the way, and `view.map(id)` shows
  the attributes alone (name, music, flags, `linked`). (`MapDef::shares_grid_with` is gone: two maps share a grid
  when `view.grid` gives the same reference.) *Plan (D38).*
- **Read tracking.** A shard with a `ReadLog` attached (`Shard::attach_read_log`, made from `Registry::reads`) notes
  every read of every view it builds, the engine's under `engine`; without one, a view costs one branch.
- The view of the version before a commit (`Ctx::previous_view::<R>()`) exists only in a reconciler's own context
  while it runs (§5): not in what it asks, nor in the recovery from its fault; its reads are not noted: they repair
  live state, they do not use the old version.

## 4. The commit

*Tasks 3.3 (a shard's part, below) and 3.5 (the host: admission, ordering with clock changes, the report).*

### In a shard

- The host sends each shard `Inbound::Commit(Commit { content, diff })`: the new version and what changed from the one
  the shard runs on. The shard takes it as any message, in its inbox's order (so in one order with clock changes,
  D39): it **switches at once** (`Env::content`: every view built from then on, the engine's included, reads the new
  version) and **queues the reconcile work** (§5). It cannot fail; a stopped shard ignores it.
- **The reconcile queue** (D40): one item per (reconciler, open instance of a map the part's change touches,
  `Diff::maps`), the engine's reconcilers first, then the systems' in registry order; instances in key order. The
  engine's base-speed reconciler is one item for the whole shard (§5). Open instances are active and warm ones alike.
- **Each step**, after the inbox and before the timers, the shard runs at most `RECONCILE_BUDGET` (256) runs of its
  items (`Shard::run_reconciles`): each in its instance's fault scope (`during: "reconcile"`: a panic drops the
  instance and moves its players to the safe place, as any handler's; the queue goes on), each followed by what it
  asked (map changes, entity refreshes, their events), settled on its own. An item is one run, but the engine's grid
  reconciler's: it works through the players that stood on the instance when it first ran, at most 64 a run and up to
  the first one whose map it changes, so each run's map change fits the settle budget and an instance of any size is
  repaired whole, over as many runs and steps as it needs (*ours, council P3A*). An item whose instance is gone when
  its turn comes (a fault dropped it, it wound down) is counted as stale and skipped; one whose instance a fault drops
  during its work is done. While items wait, `next_deadline` is now: the host does not sleep. A shard that stops
  drops the items left (counted as stale) and the version before the commit: `reconciles_pending` is 0.
- **A commit before the last one's work is done** runs that work first, at once and without the budget, then switches:
  each commit is reconciled against the version just before it. *Ours: a reconciler compares two versions; mixing
  three would need each reconciler to know about the third.*
- `Shard::reconciles_pending` (the host answers the commit's `done` once it is 0 and the output is flushed) and
  `Shard::reconcile_report`: the version and the previous one, when it was taken, per (system, part) the items queued
  and run, each item run with its instance (`ran`), stale items, and the faults while the items ran: the reconcilers' and those of what they asked (a map
  join's, an entity refresh's).
- **The dry run's part** (`Shard::impact(candidate, diff)`, read-only): the open instances of touched maps (their
  keys) with their players and the parts touching each (`Portals` among them means a new `gp` list), the players on maps the version
  removes, on maps drawn as another client map, on cells it blocks, the players whose speed changes, and the pins of
  older versions. It takes the candidate version as well as the diff (*ours: whether a cell becomes blocked is read on
  the new grid; the plan's `impact(&Diff)` could not say*).
- **The checkers** (`Shard::check_content`, `content.check`): every reconciler's checker on the shard, the engine's
  first; each violation names its system, part and what is wrong.
- **A recording** (format 5, D46) goes on across a commit: the shard records it where it took it, with the files
  that changed, and the reconcile work where the host ran it; a replay prepares each change set again and commits it
  at the same place. `record.start` refuses while reconcile work is queued, and while a pin holds an older version
  ([`../toolkit/recorder.md`](../toolkit/recorder.md) §1–4). *Task 3.4.*

### Pins

*Plan (D51).* A handler pins the step's version (`ctx.pin()`, a `PinKey` its live state keeps), reads it through
`ctx.view_pinned::<R>(key)` (a `PinnedView`: only the parts `R` declares `Pin`) and lets it go (`ctx.unpin(key)`).
Only the system that made a pin reads it or lets it go. A pin made or let go by a handler that panics is undone, as its
timers are. A commit never waits for pins: the pinned version lives as long as its pin. `Shard::pins` lists each pin
(system, version, since: `content.status` shows them, so a leak shows); the dry run lists the pins of older versions.

## 5. The reconcilers

*Plan, "Every kind and what a reload does to it" (D41); task 3.3.*

- **Registration** (D37): a system that declares a part `Reconcile` registers its reconciler with
  `r.reconcile(part, reconcile, check)`: `reconcile(ctx, diff, instance)` runs once per open instance of a touched map
  and reads the new version (`ctx.view`) and the one before (`ctx.previous_view`); `check(ctx, violations)` verifies
  the state it keeps against the current version, or is `None` when that state is the clients' (the probe checks it
  through its client model). The registry refuses a `Reconcile` declaration without a reconciler
  (`MissingReconciler`) and a reconciler of a part the system does not declare `Reconcile`, or a second one
  (`UnexpectedReconciler`). The engine's reconcilers are the shard's; a compile-time check in `shard` ties them to the
  parts `EngineReads` declares `Reconcile`.

| Part | Reconciler | Per open instance of a touched map | Clients get | Source |
|---|---|---|---|---|
| `MapGrid`, map removed | engine | every player: `RejoinMap`, which, the map being gone, is the map change to the safe place (out on the old map, the join of the safe map's own instance, a save); the instance winds down empty | `mapout` (no `c_map`: the version has no name for the map left), the safe map's join | plan |
| `MapGrid`, client map changed | engine | every player: `RejoinMap`, the map change to the same map on the same instance, on its cell when still walkable, else the nearest walkable cell (32 steps), else a random position of the map; a map with no walkable cell sends it to the safe place | the map change: the client loads the new client map from `at` | plan (D36, D41) |
| `MapGrid`, cells changed | engine | every player whose cell is not walkable any more: the nearest walkable cell (`world::landing_cell`: at most 32 steps, then a random position of the map; a map with no walkable cell left: `RejoinMap` to the safe place), its walk in flight forgotten; the others keep their cell and walk | `tp` to the map (the linked map hears it), to the player alone for an invisible game master | plan; `tp` as a refused walk and a teleport on the map send it |
| `MapAttributes`, a link changed (added, removed, moved; a linked map added or removed) | engine, once for the whole shard | from the commit until this item runs, every broadcast and every join reads the links of the version before (`World::hold_links`: what the clients draw); then the links are let go, and on each channel, for each pair of open base instances a link joined and no longer joins, each side's players get the `out` of the other's; for each pair a link now joins, `Event::Linked`: presence draws each side to the other | `out` both ways; `in` (effect shown, field `0`) and `cl <character> 1 <gm>` both ways; never of an invisible game master | ours, council P3A (D41: the clients draw players across a link, state derived from `linked`); the `in` and `cl` as a join across a link sends them (reference server, `visibility.md` §1) |
| `MapAttributes`, name, music, flags | none (read at use) | name and music: seen at the player's next map join; flags: at the next save | none | owner question 1 (2026-12-04) |
| `Portals` | `portals` | a portal that stood on the map is gone (removed, or moved to another map or cell): `RefreshEntities` (`mapclear` to the instance, then each player's entity slots: the portals' `gp`s); otherwise each portal added there or changed gets its `gp`; nothing for an instance without players | `mapclear` and `gp`s, or `gp`s, to the instance alone | reference server (its portal spawn and lock send `gp`, its portal removal its map clear) |
| `WorldSettings` | none (`ReadAtUse`) | the start and safe places at their next use; reach and cooldown at the next `preq`; walk tolerances at the next `walk`; idle time and save interval: timers already scheduled keep their deadline, the next ones use the new value | none | plan |
| `BaseSpeed` | engine | once for the whole shard: every player of a class whose base speed changed gets it (no other speed source before Phase 4's sheets, which take this reconciler over) | `cond` to the player, if its speed changed and it stands on a map; the others see the speed in its next `mv` | plan, `movement.md` §7 |

- **The rejoin keeps the portal cooldown** (brain, 2026-12-04): a reload is not the player's action, so neither the
  rejoin nor its fallback to the safe place starts the cooldown again; a teleport and a portal do.
- **A rejoin whose instance is gone** after its leave (a `LeftMap` subscriber's fault dropped it) joins the map's base
  instance on the same cell, else the safe place, with the cooldown kept; a map change whose join places nobody
  disconnects the player (`Fault`): a connected player never stands on no map (*ours, council P3A*).
- **The links are held until reconciled** (*ours, council P3A*; `visibility.md` §3): between a commit that changes a
  link and its link item, a player who leaves its map (an exit, a portal, a rejoin, a fault's evacuation) is told
  gone across the link the clients still draw, and a player who joins is drawn across it only: the link item then
  repairs every pair at once, in one run, so no client draws a player across a link it is not told about, nor keeps
  one across a link it no longer has.
- **The base speed is reconciled for the whole shard at once**, not per instance (*ours, amends D40*): a player that
  took a portal from an instance whose item had not run yet to one whose item had run would keep its old speed. The
  grid and the portals have no such hole: a join reads the new version (cells, `gp`s), and an item that runs on an
  instance a player joined since only repeats what the join sent.
- Players between two maps are skipped by the per-instance reconcilers; their next join reads the new version. The
  speed reconciler sets their speed and sends no `cond` (their join does).
- **Checkers.** Engine grid: every placed player stands on a map the version defines, on a walkable cell. Engine
  speed: every player's speed is its class's base speed. Engine links and portals: none (the clients' state; the
  probe's client model checks the players and portals each client draws).
- **Tests.** `crates/testkit/tests/cases/reload.rs`, the game's systems on the synthetic content, one test per row:
  cells blocked under a standing player, a walker's target, an invisible game master and the linked twin's player
  (the nearest cells, `tp` to the map and to the game master alone, the others kept); the corridor removed with two
  players on it (the safe room, the cooldown unchanged, the save, the town's portal into it gone: `mapclear` and its
  `gp`, the instance winding down); the twin drawn as client map 6 (the same cell, or the nearest on the new grid;
  `at` with map 6; the town hears them leave and come back); portals added, disabled, moved and removed on the field;
  the swordsmen's base speed (`cond`, the mage untouched, one item); a map's music and the portal cooldown (nothing
  sent; the new music at the next join, the new cooldown at the next `preq`); every probe mutation and its undoing
  run twice with equal transcripts. `crates/shard/tests/commit.rs`: the queue's order, the budget over two steps
  and the shard kept awake, a commit before the last one's work is done, a reconciler that panics, the dry run, the
  checkers before and after the reconcile, a pin across a commit, recordings across commits (format 5), and (council
  P3A) a rejoin whose instance a `LeftMap` fault dropped, a removed map under more players than one settle runs, a
  fault of an entity refresh a reconciler asked, the recovery from a reconciler's fault without the previous version,
  a shard that stops with work queued, (council P3A r2) an exit between a commit that removes the twin or its link and
  the link reconcile (heard across the old link), a link removed and added (`out` both ways, `Linked` once per pair,
  an invisible game master never shown); `crates/testkit/tests/cases/reload.rs` also removes the linked twin under its
  players (the town hears them leave), removes the town's link and adds it back (the `out`s, then the `in`s and
  `cl`s, both ways), and blocks a large map whole under a step's worth of players (one step, timed: a game crate's
  tests read no clock).
  `crates/game-api/tests`:
  the registry's refusals, a view of an unregistered declaration, read tracking, pins and their undoing.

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
    every cell its portals, the destinations into it and the world places use is walkable), when there is one; when
    the version holds no such grid (a grid no map uses is not read), that first map drawn on a copy of its own grid
    under the first client map number with no grid file and no map (the copy shares the bytes);
  - `MapAttributes`: the focus map's music, and its link (`probe::link_partner`): taken out on both sides when the
    focus map has one, else made with the first base map, in ID order, with no link that is not the focus map nor
    the map of the start or the safe place (the change and its rollback remove and add a link, or add and remove
    it);
  - `Portals`: on the focus map, one portal added (the next ID, on the first free walkable cell outside the square,
    to a random cell of the focus map), the first moved to the next free cell, one disabled or enabled and one
    removed (the second and third; with two portals the first is also the flipped one, with one nothing is removed);
  - `WorldSettings`: the portal cooldown;
  - `BaseSpeed`: the focus class's base speed.
- `remove_map(content, map)`: the map's document, the portals on it and into it, and the links to it; refused for the
  map of the start or the safe place.

### The probe (`testkit::probe`, task 3.4)

*Plan (D47, "The proof").* `testkit::probe::run(content, seed)` runs every **case** in a new probe world: one
mutation per part (`probe::cases()`: `ContentPart::ALL` in order, so a new part is a new case), then **a map
removed** with players on it (`remove_map` of the probe's other base map). Each case commits its change, then the
rollback to the version before (the files back: a new version with the first one's digest), and checks both.

- **The probe world** (`ProbeWorld`): the simulator with the server's systems and the world's commands (as
  `server` registers them) and a pin system (`probe-pin`: it pins at `probe_pin`, reads every part of its pinned
  version at `probe_read <key>` and lets go at `probe_unpin <key>`; its client keeps the key), on two channels of one
  shard each. On channel 1: a player standing on the focus square, one walking across it (its target on the square,
  the walk in flight at the commit), an invisible game master on it, one on the cell of the focus map's first portal
  (the one the `Portals` mutation moves), one on the link partner (on the square when it shares the grid), one on
  another base map (the first, in ID order, that is not the focus map, its link, nor the map of the start or the safe
  place: the map-removal case removes it). On channel 2: one on the square and one, a mage, on the other map; the
  others are of the focus class (swordsman). A player **between maps** at a commit does not exist in this runtime:
  every map change runs whole within one message, so between two messages every player stands on a map; the
  reconcilers skip one without a location all the same (§5). *Ours.*
- **The client model** (`ClientModel`), per probe client, from what it was sent: its cell (`at`, its own `tp`, the
  target of each walk it sends: a refused walk is answered with `tp`), its speed (its own `cond`), the client map it
  draws (`at`), the `gp` lines drawn on its map by portal ID, cleared by `mapclear` and by a map join (`at`), and
  the players drawn (`in 1` until `out 1`, cleared by a map join; `mapclear` keeps them: open question 2).
- **A stage** (the change, then the rollback): a read log is attached to every shard (a slot per declaration of the
  registry) and the first client pins the version; the change set is prepared (`content::prepare`) and committed to
  every shard (`Simulator::commit_content`, until every shard settled); then:
  1. **the reconcilers**: per shard, the report is the new version's, settled, without faults or stale items, and
     every reconciler of every changed part (the engine's, then the systems' from the registry) ran every item it
     queued, once on each open instance of a touched map the dry run found before the commit (`Shard::impact`, by
     instance key: an item run twice on one instance and never on another counts the same, council P3A) and on no
     other, or once for the whole shard (the engine's base speed);
  2. **the world**: no fault, no client disconnected (but by a channel move), every server-side checker passes
     (`content.check`), and every client model agrees with the server and the version: its cell is the server's and
     walkable, it draws its map's client map, its speed is its class's base speed (on the server too), the portals it
     drew are its map's (each as the `gp` the version gives), the players it draws are those the server shows it:
     every other player of its instance and of the instance linked to it, but invisible game masters (*council
     P3A*);
  3. **the pin**: read after the commit, it reads the version it was taken on, then is let go;
  4. **the standard activity**: every client walks to a walkable cell next to it, turns, sits down and stands up; is
     teleported (`player.teleport`) onto an open portal of the focus map and takes it (`preq`) once the cooldown is
     over; moves to the other channel (`channel.move`, entering there); then a character never saved enters (at the
     start), and time advances past the save interval and the idle time;
  5. **the readers**: every declared (reader, part) of a changed part read the new version at least once ("reader not
     exercised" otherwise: the activity grows with the systems), no reader read another version after the commit but
     through a pin, the pinned reader read every part at its pin's version, and no read went to a slot no declaration
     names; then the world (2) again.
- Every problem names its case and stage; `run` lists them all. `run_with` adds systems to the probe world, for the
  probe's own tests.

Where it runs: `crates/testkit/tests/cases/probe.rs` on the synthetic content (every pull request: rung 1), twice
with one seed and equal reports, and against two systems it must catch (a declaration never read; a portal
reconciler that clears the clients' map without drawing it again); on the full content in `NOSVIBE_FULL_CONTENT`
(ignored; the nightly runs it). Live on rung 3 it is task 3.7's (`scenarios/content/probe.luau`).

*Found by the probe (task 3.4):* `portals` declared `MapGrid: ReadAtUse` for its destinations and never read it (the
engine checks a destination cell and picks a random one); the declaration went (§3).

## 8. Sources and the change log

*Task 3.6.*

## 9. Open questions

1. *Settled* (owner, 2026-12-04): **a changed name or music on a live map** is seen at the player's next map change.
2. **What the client does with a reload's packets** (the live rung, with the owner): whether `mapclear` also clears
   the players drawn on the map ([`../world/packets.md`](../world/packets.md) open question 17); whether a `gp` for a
   portal already drawn redraws it in place (a changed type or disabled mark); whether the map change to one's own
   map (`RejoinMap`) draws the new client map without a flicker the player would notice.
