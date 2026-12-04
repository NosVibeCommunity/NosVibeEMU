# Phase 3: content platform and live reload

Detailed plan for item 3 of the roadmap ([plan](../plan.md) §14). Status: **planned**. The owner reviews the finished
phase (spec and code together) in the `dev → main` review (D13). Decisions D34–D55 are at the end; the ones marked
*brain* are proposals for that review.

## Goal

At the end of Phase 3, every kind that exists (maps with their grids, portals, the world settings) can change while the
server runs, in development and in production, without a restart and without a crash:

- a change set (an edited content folder, a development overlay sent over MCP, a checked-out content release, or an
  earlier version) is read, checked and compared with the running version off the game threads; a refused one
  changes nothing and says file, line, field and reason;
- a dry run (`content.plan`) says what the change touches in the live world: which definitions, which shards, maps and
  players, which readers and reconcilers, which saved characters;
- the commit switches every shard to the new version at a step boundary; what live state derived from the old one is
  repaired by the reconciler of the system that keeps it, and the clients get what changed (`tp`, `cond`, `gp`,
  `mapclear`, a map change);
- `content.rollback` brings back an earlier version through the same pipeline; every applied or refused change is in
  the change log;
- a probe generated from the systems' declarations changes one entity of every part and proves that every declared
  reader reads the new version and every reconciler ran and left the world consistent (plan §7.3);
- recordings carry the content changes they saw and replay across them; scenarios change content and reload in both
  modes; the swarm runs under repeated reloads; the costs are measured and alarmed (D33).

Every later system plugs into this: it declares what it reads with a policy per part, registers its reconcilers, and
the probe covers it without new probe code beyond one mutation per new part.

Out of scope: updating the client's own files after a reload (plan §7.3), kinds that do not exist yet (items,
monsters, texts: each brings its part, mutation and reconciler with its phase), the binary cache (D48), interned
texts (D49).

## Sources

- The code as it is (`733f32d`): `crates/content` (`version.rs`, `table.rs`, `load.rs`, `assemble.rs`, `reload.rs`,
  the digest), `crates/game-api` (`registry.rs`: `Registrar::reads`, `ENGINE_READS`; `ctx.rs`: `Ctx::content`),
  `crates/systems/*/src/lib.rs` (the declarations), `crates/shard` (`Env { content: Arc<Content> }`, the step, the
  recorder), `crates/world` (instances hold `MapId`, players hold cells, speed and the last walk), `crates/runtime`
  (`Shared::content`, `Envelope::ClockChange`, `Hub::ask_when`, admission), `crates/server/src/admin.rs`
  (`content.status`), `crates/testkit`, `crates/scenario`, `tools/importer`.
- The reference server (`AGENTS.md` §1.1) for what a client is sent when a map's portals change on a live map: a new or
  changed portal is one `gp` broadcast to the map (its portal spawn and its portal lock sequence send `gp` again with
  the new type or disabled mark); a removed portal is `mapclear` broadcast to the map, then every entity of the map
  again (each portal's `gp`, then monsters and drops), and no player is sent again (its delete-portal and map-clear
  extensions). It has no live reload as designed here.
- Measured for this plan (release build, `importer check` on `/srv/nosvibe/content`: 779 maps, 474 portals, 11.5 MB
  of grid cells): **30–40 ms** to read, parse, validate and digest the whole content; the nightly full-content start is
  103 ms (`docs/spec/toolkit/budgets.md`).

Each task writes the part of the spec it implements, with the source of every rule: `docs/spec/content/reload.md`
(new; §1 the model, §2 the diff, §3 views and policies, §4 the commit, §5 the reconcilers, §6 commands and the report,
§7 the proof, §8 sources and the change log), `docs/spec/content/format.md` (§4–5 rewritten, the format number), the
reload sections of `docs/spec/world/{maps,portals,movement,runtime}.md`, and
`docs/spec/toolkit/{commands,recorder,scenarios,budgets}.md`.

### What the code already settles, and what it gets wrong

1. **Settled.** Definitions are not `Clone`; tables are `Arc`-shared per kind; IDs are typed (`MapId`, `PortalId`);
   live state holds IDs (instances hold `MapId`, players hold `MapId` and cells); every system declares what it reads;
   every lookup returns `Option`; a version has a digest; the host reads content at each use (`ContentReader`).
2. **Wrong: the policy is per part, not per reader.** `ContentPart::policy()` fixes one policy per part and
   `Registrar::reads` copies it, so `movement` declares `MapGrid` as `Reconcile` although it keeps nothing derived; the
   reconciler belongs to the engine, which keeps the cells. Plan §7.1 says the policy is the reader's: a reader that
   keeps derived state declares `Reconcile` and registers the reconciler; one that does not declares `ReadAtUse` (D37).
3. **Missing: the view.** `Ctx::content()` hands every system the whole `Content`, so an undeclared read compiles.
   Plan §7.1 asks that it does not (D38).
4. **Missing: `client_map` belongs with the grid.** A map's grid is its client map's grid, and `at` tells the client
   which map to draw. A changed `client_map` is a changed grid and a changed drawing, so it needs the grid's
   reconciler, not `ReadAtUse` (D36).
5. **Not needed yet: the binary cache.** The whole content loads in 30–40 ms; plan §7.1's "binary cache gives a fast
   boot" has nothing to win before items, monsters and texts exist (D48).
6. **Not needed yet: interned text.** No kind holds text: map names are the client's text IDs (D49).
7. **Wrong for this runtime: "the same logical tick" across shards.** Shards have no common tick, own disjoint channels
   and share no state (D18); a player crosses shards only by reconnecting. What matters is that every shard takes the
   change at a step boundary, in the same order relative to every other global change (clock changes, other reloads),
   as `ClockChange` already does (D39).

## The content model (plan §7.1 made concrete)

### Versions, sources and tables

- **A version** (`Content`) is: its number (`ContentVersion`, monotonic per process; a rollback makes a new number,
  D43), a digest (D50), its **source**, one `Arc` table per kind, and its derived indexes. Immutable; nothing in it is
  `Clone` but `Arc`s.
- **The source** (`content::Source`) is every file the version was built from: relative path → `Arc<[u8]>`, plus the
  parsed documents of each TOML file (`Arc`, reused while the file's bytes are unchanged). A grid holds its file's
  `Arc<[u8]>` and reads its cells from offset 4, so the bytes of a grid are in memory once, shared by the source, every
  map of its client map and every version that did not change it. The source makes a change set between any two
  versions a comparison of two maps of `Arc`s (D35), which rollback and the recorder need.
- **A change set** (`content::ChangeSet`) is whole files: path → new bytes, or removed. It comes from a folder rescan
  (files whose length or modification time changed are read and compared by bytes; `full` reads every file), an
  overlay (development: files sent over MCP or by a scenario, layered over the folder until cleared), or a rollback
  (the difference between the current and the target version's sources). A change set is atomic across kinds.
- **Prepare** (`content::prepare(current: &Content, changes: ChangeSet) -> Result<Prepared, Refused>`): parse only the
  changed files, assemble every table from the parsed documents (779 maps assemble in well under a millisecond), run
  every validation of `format.md` §3 on the whole candidate, build the derived indexes, then compare each new table with
  the current one: **a table equal to the current one is dropped and the current `Arc` kept** (D35). Loading a folder
  at start is `prepare` from the empty version with every file. Pure, deterministic (paths in `BTreeMap` order), no
  thread of its own: the host runs it on a blocking thread, the simulator inline.
- **Tables** stay sorted `Box<[D]>` with binary search (`Table`). "Dense" in plan §7.1 means contiguous rows: 779 maps
  are ten comparisons away; direct indexing waits for a profile that asks for it.

### The diff

`content::Diff`, made by `prepare` from the table comparison, per **part** (`ContentPart`), each with the added,
removed and changed IDs, and per part the maps it touches (`Diff::maps(part) -> Touched`: `None`, `All`, or a sorted
list of `MapId`), which the commit uses to choose reconcile work:

| Part | Changed when | Maps touched |
|---|---|---|
| `MapGrid` | a map is added or removed; its `client_map` changes; its client map's grid bytes change (D36) | those maps |
| `MapAttributes` | a map's name, music, flags or `linked` change | those maps |
| `Portals` | a portal is added, removed or changes (cell, destination, type, disabled) | the maps the portal stands on, before and after |
| `WorldSettings` | any world setting but the base speeds | all |
| `BaseSpeed` | a base speed | all |

Definitions get `PartialEq` (not `Clone`); a map's two parts compare their own fields. The diff is the plan's content
section, `importer diff`'s output and the reconcilers' input.

### Views: only the declared parts compile

- `content::parts` holds one zero-sized marker per part (`parts::MapGrid`, ...), and two marker traits: `ReadsNow<P>`
  (the reader reads the current version: `ReadAtUse` or `Reconcile`) and `ReadsPinned<P>` (`Pin`).
- `content::declare_reads!` (`macro_rules`, no proc-macro) declares a system's reads in its crate:

  ```rust
  content::declare_reads!(pub struct Reads {
      Portals: Reconcile,      // keeps the clients' gp lists
      MapGrid: ReadAtUse,      // destinations
      WorldSettings: ReadAtUse // reach and cooldown
  });
  ```

  It defines the struct, implements `ReadsNow<parts::X>` or `ReadsPinned<parts::X>` per entry, and
  `content::Declared` with the list of `ReadDeclaration { part, policy }`.
- `View<'c, R>` is `&'c Content` plus a marker; its accessors exist only where `R` implements the part's trait:
  `grid(map)` and `client_map(map)` need `ReadsNow<parts::MapGrid>`; `map(map)` (name, music, flags, `linked`) needs
  `ReadsNow<parts::MapAttributes>`; `portals_on(map)` and `portal(id)` need `ReadsNow<parts::Portals>`; `world()`
  (without base speeds) needs `ReadsNow<parts::WorldSettings>`; `base_speed(class)` needs `ReadsNow<parts::BaseSpeed>`.
  `MapDef::grid()` and `WorldSettings::base_speed()` stop being public outside `content`: the view is the way in.
  `PinnedView<'c, R>` is the same over a pinned version, with the `ReadsPinned` bounds.
- **Registration.** `r.reads::<Reads>()` registers the declaration and its `TypeId`; a second call in one system is a
  registry error. `Ctx::content()` is removed from what systems see; `Ctx::view::<R>()` returns the view of the
  step's version after checking that `R` is the running system's registered declaration (one `TypeId` comparison: a
  view of an undeclared type panics, contained as a fault, so an extra unregistered declaration in a crate cannot
  widen its reads). `Ctx` keeps the full content for the engine's own calls (`move_player`, `broadcast` with links).
- **The engine** declares `game_api::EngineReads` the same way (`MapGrid: Reconcile, MapAttributes: Reconcile` (council
  P3A: the links), `WorldSettings: ReadAtUse, BaseSpeed: Reconcile`) and `shard` reads through it. `world` functions that take `&Content`
  (`linked_instance`, `broadcast`) are called only by the engine and count as its reads.
- **Read tracking** (for the probe, D47): a view built while a `ReadLog` is attached to the shard notes `(system,
  part, version)` on every accessor; without one it costs one predictable branch. No allocation either way.
- **What changes for the existing systems:** each of `presence`, `movement`, `portals` and the world's commands
  (`runtime/src/commands/world.rs`) replaces its `r.reads(...)` lines by one `declare_reads!` and `r.reads::<Reads>()`,
  and its 11 `ctx.content()` calls by `ctx.view::<Reads>()`. Policies after the port:

| Reader | `MapGrid` | `MapAttributes` | `Portals` | `WorldSettings` | `BaseSpeed` |
|---|---|---|---|---|---|
| engine (`shard`) | Reconcile | Reconcile (council P3A: the links) | — | ReadAtUse | Reconcile |
| `presence` | ReadAtUse | ReadAtUse | — | ReadAtUse | — |
| `movement` | ReadAtUse | — | — | ReadAtUse | — |
| `portals` | — (task 3.4: never read; the engine checks destinations) | — | Reconcile | ReadAtUse | — |
| world commands (`runtime`: `player.teleport`) | ReadAtUse | — | — | — | — |
| host and server commands (`map.inspect`, `content.*`) | read the host's current pointer at each use: ReadAtUse, as today | | | | |

### Pin

No reader pins yet; Phase 4's buffs and Phase 9's instances will. Built now, small, so they plug in (D51): a handler
calls `ctx.pin()` (a `PinKey`, an ID live state may keep), the shard's pin table holds that version's `Arc<Content>`
and the system's name, `ctx.view_pinned::<R>(key)` gives a `PinnedView` (only `ReadsPinned` parts), `ctx.unpin(key)`
lets it go. A commit never waits for pins. `content.status` lists pins per version with their system and age, so a
leak shows. A test system in `game-api`'s tests covers it, and the probe checks that a pinned reader still reads its
version after a commit.

### Derived indexes

An index is declared with its inputs (`content::index::IndexDecl { name, inputs: &[ContentPart] }`) and built by
`prepare`; when none of its inputs changed, the current version's `Arc` is kept. Phase 3 has one: portals by map
(input `Portals`), moved out of `Portals` into the index table. Later phases add theirs (drops by monster, recipes by
result) without touching `prepare`. The digest is not an index: it is per table (D50).

### Removed definitions

Every lookup returns `Option`, and every live holder of an ID treats `None` as "gone", never as a bug (plan §7.3):

- an instance of a removed map stays until it winds down; its players are moved by the grid's reconciler; a walk, a
  `preq` or a map join slot on it finds no map and does nothing (counted as refused or stale, as today);
- a character saved on a removed map enters at the safe place (the engine's placement already falls back);
- a `PortalId` is held by nothing.

`content.plan` reports the saved references to removed definitions (characters saved on a removed map, through a new
`CharacterRepository::count_on_maps`). For maps it is a warning: the fallback is the migration. Later kinds whose
saved IDs have no fallback (items) refuse a removal in production unless a data migration is named (plan §7.3); the
mechanism is a per-kind `saved_references` check in the plan, so they plug in.

## The pipeline (plan §7.2 made concrete)

```text
change set ─► prepare ───────────► plan (dry run) ──────────► commit ────────► reconcile ──────► report
              blocking thread      diff + impact per shard    inbox message    per shard,        and the
              parse, assemble,     (Hub::ask, read-only),     per shard        budgeted per      change log
              validate, diff       saved references                            step
```

1. **Change set.** One reload at a time (`runtime`'s content service holds a lock; a second one is refused as busy,
   the watcher waits for it). Sources, D45: development file watch (`[content] watch`), `content.apply` (rescan the
   folder, plus the overlay in development), `content.rollback`, and the scenario API.
2. **Prepare** off the game threads: `content::prepare` on `tokio::task::spawn_blocking`. Timed per stage: read, parse,
   assemble and validate, diff. A refusal ends the pipeline: nothing changed, the change log says why.
3. **Plan** (`content.plan`, and the first half of every `content.apply`): the diff; per shard, a read-only task
   (`Hub::ask`, `Shard::impact(&Diff)`): open instances of touched maps and their players, players on cells that
   became blocked, players on removed maps or maps whose client map changed, players whose speed changes, instances
   whose `gp` list changes, pins on older versions; the readers and reconcilers of each changed part (from the
   registry); saved references. Nothing changes. The newest plan is kept (`plan=<id>`) while the current version is
   the one it was prepared against, so `content.apply plan=<id>` commits exactly what was shown.
4. **Commit** (D39). Under the runtime's global-change lock (the one clock changes take), admit one place in every
   running shard's inbox (all or none: busy is a refusal, nothing changed), swap the host's pointer
   (`Shared::content`, which `map.inspect` and `content.status` read), then send every shard
   `Envelope::Content { content, diff, done }`. Each shard handles it as `Inbound::Commit` at its next message: it
   swaps `Env::content`, queues the reconcile work, and from then on every view reads the new version. Clock changes
   and commits reach every shard in one order. The commit cannot fail once sent: a shard that ended or is poisoned is
   skipped and reported (`gone`), as for clock changes.
5. **Reconcile** (D40). The shard queues one item per (declared reconciler, open instance of a touched map), in
   registry order then instance order, and runs at most `RECONCILE_BUDGET` (256) items per step after the inbox, each
   under `catch_unwind` with the instance as fault scope (a panic poisons that instance as any handler's does: its
   players go to the safe place; the reconcile goes on). `done` is answered once the queue is empty and the output
   flushed, like `ChangeRun::Settled`. A recording cannot start while items are queued (`record.start` refuses, as for
   system timers).
6. **Report** (`content.apply`'s answer and the change log): version and previous, digest, origin, time per stage
   (read, parse, validate, diff, plan, commit sent → all shards settled), the diff, the plan's impact, per shard the
   commit step's time, the items reconciled per (system, part), faults, `gone` or `unsettled` shards (after 10 s), and
   warnings (saved references). A refusal answers every problem as `content::Problem`s.
7. **Rollback** (`content.rollback version=<k>`): the change set from the current source to version `k`'s (`k` must be
   retained, D43), then the same pipeline; the new version has a new number and `k`'s digest, and shares `k`'s tables.
8. **The change log** (D44): one JSON line per applied or refused change in `[content] log`, and the last 64 in memory
   for `content.status`.

## Every kind and what a reload does to it

The reconcilers of this phase, their owners, and what the clients are sent. "Map" audience is the instance and its
linked instance; "instance" audience is the instance alone (`world::Audience`).

| Part | Reconciler (owner) | Per open instance of a touched map | Client packets | Source |
|---|---|---|---|---|
| `MapGrid`, map removed | engine | every player: the engine's map change to the safe place (out on the old map, map join on the safe map, save); the instance winds down empty | the map change sequence (`mapout`, `c_map`, the map join) | plan (phase 2 reload table) |
| `MapGrid`, `client_map` changed | engine | every player: a map change to the same map, on its cell if still walkable, else the nearest walkable cell (below) | the map change sequence: the client loads the new map | here: `at` is what tells the client which map to draw; the map change to its own map exists (`player.teleport <map> <x> <y>`) |
| `MapGrid`, grid changed | engine | every player whose cell is no longer walkable: the nearest walkable cell (breadth-first from its cell over the new grid, at most 32 cells away; else a random open cell of the map; else the safe place), its last walk forgotten (a walk in flight ends where the player is put); the others keep their cell and walk (their target is still walkable, the check reads the new grid at the next `walk`) | `tp` to the map (to the player alone for an invisible game master, as `player.teleport` does) | here; `tp` as a refused walk and a teleport on the map send it (`movement.md`, `commands.md`) |
| `MapAttributes`, `linked` changed | engine (council P3A: the clients draw players across a link) | once for the whole shard: the old links hold until it runs; then `out` both ways across each link gone, `in` and `cl` both ways across each link made | `out`; `in`, `cl` | here (`reload.md` §5) |
| `MapAttributes`, name, music, flags | none (`ReadAtUse`) | name and music: seen at the player's next map join; flags: read at the next save | none | owner question 1 |
| `Portals` | `portals` | a portal removed from the map or moved to another cell: `mapclear` then the instance's entity slots again (`Request::RefreshEntities`: today the portals' `gp`s; later monsters, NPCs, drops); otherwise each added or changed portal's `gp` | `mapclear`, `gp` to the instance (each map shows its own portals) | reference server (above) |
| `WorldSettings` | none (`ReadAtUse`) | start and safe place: the next use; reach and cooldown: the next `preq`; walk tolerances: the next `walk`; idle time and save interval: timers already scheduled keep their deadline, the next ones use the new value | none | here: a pending timer is the old decision, the next is the new one |
| `BaseSpeed` | engine | every player of the class: speed set to the new base speed (no other speed source exists before Phase 4's sheets, which take this reconciler over) | `cond` to the player; others see the speed in its next `mv` | plan (phase 2 table), `movement.md` §7 |

- A removed portal under a player does nothing: portals are taken by `preq`, which reads the current version. A drawn
  but removed portal (if `mapclear` did not clear it: live rung) is refused when taken.
- A player standing on a portal's cell when the portal moves stays; a `preq` uses the new cells.
- Players between two maps (no location) are skipped; their next join reads the new version.
- `RefreshEntities` is an engine sequence (task 3.2): `mapclear` to the instance, then every map join slot marked as an
  entity slot (`MapJoinSlot::is_entity`: `Portals` and `Entities`; today only `Portals` is filled) for each player of the instance. Whether `mapclear` also
  clears the players drawn on the map is an open question of `docs/spec/world/portals.md`, settled on the live rung;
  the reference server sends no player again after it.
- **Server-side checkers.** Each reconciler registers with a checker that verifies the state it keeps against a
  version (`r.reconcile(part, reconcile, check)`): engine grid — every placed player on a walkable cell of an existing
  map, no player on a removed map; engine speed — every speed is its class's base speed; portals — none (its state is
  the clients'; the probe checks that through its client model). `content.check` runs every checker on every shard.

## The proof (plan §7.3)

`testkit::probe` (D47), generated from the registry's declarations:

1. **Mutations, one per part.** `content::probe::mutation(part, &Content, &Focus) -> Result<ChangeSet, ProbeError>`
   (the focus is the map, the 3×3 square the probe players stand on, and their class: `probe::focus`), an exhaustive
   `match` on `ContentPart` (a new part without a mutation does not compile): `MapGrid` — block the focus map's cells
   under the probe players, and change one map's `client_map` to another client map with the same size; `MapAttributes`
   — the focus map's music; `Portals` — move one portal of the focus map, add one, remove one, flip one's disabled
   mark; `WorldSettings` — the portal cooldown; `BaseSpeed` — the speed of the probe players' class. Removal of a map
   with players on it is its own mutation. Mutations are built on the files of the source (TOML edited by key, grid
   bytes edited by offset), so the probe also exercises `prepare`.
2. **The probe world.** The simulator with the game's systems, two channels, players on the focus map (one standing,
   one mid-walk, one invisible game master, one on a portal's cell), players on the linked map and on another map, a
   player between maps; each probe client keeps a **client model** from what it is sent (its cell and speed, the
   portals drawn on its map, cleared by `mapclear` and by a map join).
3. **For each part:** attach a `ReadLog`, commit the mutation, run the steps until every shard settled, then drive the
   standard activity (every player walks, sits, turns, takes a portal, is teleported, moves channel; a new player
   enters; time advances past a save and an idle-out) and check that:
   - every declared `(reader, part)` was read at the new version at least once after the commit (a declared reader
     the activity never exercises fails with "reader not exercised", so the activity grows with the systems), and
     nothing read an older version except through a pin;
   - every reconciler of the part ran on every instance it was due on, and every server-side checker passes;
   - every client model agrees with the new version (cells walkable, speed, portals drawn = portals of the map);
   - no fault, no disconnect.
   Then the same after a rollback to the version before.
4. **Where it runs.** In the simulator on the synthetic content as a `testkit` test (every pull request, rung 1 of
   `xtask verify`); live as `scenarios/content/probe.luau` (rung 3: the overlay, `content.apply`, `content.check`, the
   clients' packets); on the full content nightly (the mutations pick their focus map generically: the first base map
   with a portal and a walkable 3×3 square).

## Agent toolkit

### Commands (D54)

Registered by `runtime` (it owns the content service; `content.status` moves there from `server/src/admin.rs`).

| Command (aliases) | Parameters | Role | W | Dev | Answer |
|---|---|---|---|---|---|
| `content.status` | | gm | | | version, digest, folder and its git commit, counts per kind, grid bytes, retained versions (number, digest, origin, time, pins), the staged plan, the overlay's paths (dev), the watcher's state, the last result |
| `content.plan` | [`full`] | admin | | | the dry run (pipeline step 3) of the folder (and overlay) against the current version, with its `plan` ID |
| `content.apply` (`reload`) | [`plan`] [`full`] | admin | W | | prepare, plan and commit; the report (step 6) or the refusal |
| `content.rollback` | `version` | admin | W | | the report of the commit back to that version |
| `content.check` | | gm | | | every server-side checker on every shard: violations, or none |
| `content.overlay` | [`files` (JSON: path → text, or `null` to remove; `grids/<n>.txt` is a grid drawing)] [`clear`] | admin | W | Dev | the overlay's paths; applies nothing |

The in-game `$reload` is `content.apply` for administrators. In production every command but `content.overlay` runs
(D32): a release is checked out into the folder, then applied.

### Scenario API

`content.*` in Luau, both modes (generated docs as today):

- `content.edit(files: { [string]: string | false }): Json` — overlay these files and apply; the report. Live through
  `content.overlay` and `content.apply`; in the simulator through the same `content::Versions` store and
  `Simulator::commit_content`.
- `content.plan(files?)`, `content.rollback(version)`, `content.status()`, `content.check()`, `content.reset()` (clear
  the overlay and apply: back to the folder). `setup` clears the overlay of a live server, so scripts do not leak.
- Transcripts show the reconcile packets; the report goes into the transcript without timings (deterministic).

### The recorder across a reload (D46)

Format 5: a commit is an inbox message, recorded where the shard took it as `@<ms> content version=<n> digest=<hex>
files=<k>`, followed by its change set, one `file path=<p> bytes=<hex>` or `removed path=<p>` line per file. Replay
loads the header's version from `--content <folder>` (its digest must match, as today), and applies each recorded
change set through `content::prepare`, checking the digest it gets against the recorded one, then commits it to the
replayed shard at the recorded place. A recording thus replays across any number of reloads and rollbacks with one
folder. The change sets count against the recording's 64 MiB limit (a re-import of every grid is 23 MB of hex).

### The swarm under reload, and the budgets (D53)

Nightly, `xtask bench`'s swarm run gets a second phase: 100 bots patrol while the content service applies an overlay
that alternates every 2 s between two versions (a portal's disabled mark, a map's music, a blocked cell off the ring);
no bot may be disconnected or faulted. Gates at first measurement × 1.5 (decision 0002), regression alarms only (D33):

| Budget | Measured by | Runs |
|---|---|---|
| `content_load_full_ms`: prepare of the full content from files | `xtask mem` live start with `NOSVIBE_FULL_CONTENT` | nightly |
| `content_reload_one_ms`: one portal changed, `content.apply` to all shards settled, full content | live, MCP timing | nightly |
| `content_commit_step_ns`: a shard's commit step (swap and queue) with 100 bots | step histogram of the commit message | nightly (swarm) |
| step p99 under reloads: the swarm's `step_p99_ns` while reloading | as today | nightly (swarm) |
| `content_version_unshared_bytes`: a retained version after a one-portal change, beyond what it shares | `Content::unshared_bytes`, simulator | every pull request (`xtask mem --sim`) |
| no allocation per `walk`, `mv`, packet with views | the existing gates, unchanged | every pull request |

Plan §11's "reload of one item, end to end ≤ 50 ms" is the ceiling of `content_reload_one_ms` until items exist. The
binary cache's trigger (D48) is `content_load_full_ms` above 500 ms.

## The content repository

- **Format.** TOML documents and grid bytes stay (D20 is settled). New: a root `content.toml` with `format = 1`; the
  loader refuses another number with one problem ("this server reads format 1"), not a list of field errors. A
  change of the format in the emulator bumps the number and comes with a pull request in the content repository
  (`content/<topic>`) in the same batch. Task 3.1 opens the one that adds `content.toml`.
- **`importer diff <old> <new>`** prints the diff (the plan's content section) of two folders, for a content pull
  request's description; `importer check` stays the validator of the content repository's rule 4.
- **Releases** (owner question 3): the content repository's `main` is tagged `release-YYYY-MM-DD[.n]`; the play-test
  server's content folder is a checkout of a tag, and an operator applies a new one with `content.apply` after
  `content.plan`. The change log and `content.status` name the folder's git commit (read from `.git`, no `git`
  process). The nightly reads `/srv/nosvibe/content` (`dev`, refreshed hourly), unchanged; it adds the full-content
  probe and the reload budgets.

## Tasks

Two batches (D34), one pull request each. Tasks branch from their batch branch; the brain merges them into it; the
finished batch gets one council and one pull request into `dev`. All tasks: *serious* = Claude Opus 5.5 at high
effort. Every task writes its spec part, keeps the policy tables in step, and lists its contract changes.

### Batch A: content core (`feature/content-core`)

The model, the engine's commit and reconcilers, the recorder and the probe: everything testable in the simulator.

#### 3.1 Content model (contract: `content` API)

- **Delivers:** `Source`, `ChangeSet`, `prepare` (changed files parsed, documents reused, equal tables shared), `Diff`
  per part with touched maps, definitions `PartialEq`, grids holding their file bytes, the compositional digest (D50),
  `content::parts`, `ReadsNow`/`ReadsPinned`, `declare_reads!`, `View` and `PinnedView`, `ReadLog`, the policy per
  reader (`ContentPart::policy` removed), the index declaration with portals by map, `content::probe` mutations,
  `Versions` (retained versions, overlay, staged plan, rollback change sets: the host and the simulator share it),
  `Content::heap_bytes` and `unshared_bytes`, `content.toml` and the format number, `importer diff`, the content
  repository's pull request for `content.toml`, `synthetic-content/content.toml`. Spec: `docs/spec/content/format.md`
  §4–5, `reload.md` §1–3 (model, diff, views).
- **Owns:** `crates/content`, `tools/importer`, `synthetic-content/`, those specs.
- **Branch:** `feature/content-model`.

#### 3.2 Reconcile primitives (contract: `packets`, `game-api` slots and requests, `persistence` API)

- **Delivers:** `world::nearest_walkable_cell(grid, from, max)` (breadth-first, deterministic order, bounded);
  `mapclear` in `packets` (with a round-trip test); `MapJoinSlot::is_entity` and the engine sequence
  `RefreshEntities(instance)` behind a `Request`; the map change to a player's own map keeping its cell when walkable
  (shared by `player.teleport` and the grid reconciler); `CharacterRepository::count_on_maps` in both backends and the
  shared suite. Spec: `docs/spec/world/runtime.md` §6 (the sequence), `packets.md` (`mapclear`).
- **Owns:** `crates/world/src/cells.rs`, `crates/packets`, the sequences in `crates/shard/src/sequence.rs`,
  `crates/game-api/src/{slot,request}.rs`, `crates/persistence`, those specs.
- **Depends on:** nothing (runs beside 3.1).
- **Branch:** `feature/content-primitives`.

#### 3.3 Views, commit and reconcilers (contract: `game-api`)

- **Delivers:** `game-api`: `Ctx::view`, `view_pinned`, `pin`, `unpin`, `r.reads::<R>()`, `r.reconcile(part,
  reconcile, check)`, `EngineReads`; the registry refuses a `Reconcile` declaration without a reconciler, a
  reconciler without one, two declaration types in one system; `Ctx::content` removed. `shard`: `Inbound::Commit`,
  the reconcile queue with its budget and fault scopes, the pin table, `Shard::impact(&Diff)`, `Shard::check_content`,
  the engine's reconcilers (grid, removed map, client map, base speed). Systems ported to views (`presence`,
  `movement`, `portals`, the world's commands); the `portals` reconciler. `testkit`: `Simulator::commit_content` (every
  shard, steps until settled) and simulator tests of every row of the reconcile table. Spec: `reload.md` §4–5 (commit
  and reconcilers), the reload sections of `docs/spec/world/{maps,portals,movement,runtime}.md`.
- **Owns:** `crates/game-api`, `crates/shard` (but `record/`), `crates/systems/*`,
  `crates/runtime/src/commands/world.rs`, `crates/testkit/src/sim/`, those specs.
- **Depends on:** 3.1, 3.2.
- **Branch:** `feature/content-commit`.

#### 3.4 Recorder across reloads and the probe

- **Delivers:** recording format 5 (the `content` event and its change set; the snapshot refused while reconciles are
  queued), replay applying recorded change sets, `scenario replay` unchanged in use; `testkit::probe` (the probe
  world, the client model, the standard activity, the checks of "The proof") as a test on the synthetic content and an
  ignored test the nightly runs on the full content. Spec: `docs/spec/toolkit/recorder.md`, `reload.md` §7 (the proof).
- **Owns:** `crates/shard/src/record/`, `crates/testkit/src/{replay.rs,probe/}`, those specs.
- **Depends on:** 3.3.
- **Branch:** `feature/content-probe`.

### Batch B: reload service and toolkit (`feature/content-reload`)

The host side: the service, the commands, the sources, the scenarios and the budgets.

#### 3.5 Commit across shards and the commands (contract: commands)

- **Delivers:** `runtime`'s content service: the reload lock, prepare on a blocking thread, the plan (impact asked of
  each shard, saved references from persistence), the commit (`Envelope::Content` under the global-change lock with
  clock changes, all-or-nothing admission, the host pointer), settling and the report, rollback; the commands
  `content.status`, `content.plan`, `content.apply`, `content.rollback`, `content.check` (moved or new; `server`'s
  `content.status` goes). Integration tests over the real runtime: two shards, a commit between two clock changes, a
  busy shard, a poisoned one, a refused change set changes nothing. Spec: `reload.md` §4, §6,
  `docs/spec/toolkit/commands.md` §7.
- **Owns:** `crates/runtime/src/content/` (but 3.6's files), `crates/runtime/src/{host,runtime,hub}.rs` for the
  envelope, `crates/server/src/admin.rs` (removal), those specs.
- **Depends on:** 3.3 (in `feature/content-core`).
- **Branch:** `feature/content-service`.

#### 3.6 Sources and the change log (contract: configuration)

- **Delivers:** the folder rescan (length and time, then bytes; `full`), the development watcher (a tokio task that
  stats the folder every `[content] watch_ms`, default 1000, and asks for a reload once it is quiet for 300 ms; off by
  default, on in `dev.toml`, off on the scratch server, whose scenarios change the content by command), `content.overlay` and the overlay's drawings, the change log (JSON lines in
  `[content] log`, the last 64 in memory), the folder's git commit read from `.git` (`HEAD`, refs, `packed-refs`), the
  `[content]` section (`watch`, `watch_ms`, `retain` (default 8), `log`); `[world] content` stays the folder. Spec:
  `reload.md` §8 (sources, change log), `docs/spec/world/saves.md` §1 (the configuration table).
- **Owns:** `crates/runtime/src/content/{watch,log,source}.rs`, `crates/runtime/src/config.rs`,
  `crates/server/src/config.rs`, those specs.
- **Depends on:** 3.1 only: branches from `feature/content-core` once 3.1 is merged into it.
- **Branch:** `feature/content-sources`.

#### 3.7 Toolkit: scenarios, live probe, swarm and budgets

- **Delivers:** the scenario API `content.*` in both modes (generated docs and types), `scenarios/content/`: each row
  of the reconcile table (a grid blocking a standing and a walking player, a removed map with players, a changed client
  map, portals added, changed, moved and removed, a base speed), a refused change set, a dry run that changes nothing,
  a rollback, the live probe; golden transcripts. The swarm under reload, the budgets of D53 in `xtask/budgets.json`
  and `xtask mem`/`bench`, the nightly full-content probe. Updates the ladder text if a rung changes. Spec:
  `docs/spec/toolkit/{scenarios,scenario-api,budgets}.md`.
- **Owns:** `crates/scenario`, `scenarios/content/`, `crates/testkit/src/swarm.rs`, `xtask` mem and bench,
  `.github/workflows/` nightly, those specs.
- **Depends on:** 3.4, 3.5, 3.6.
- **Branch:** `feature/content-scenarios`.

## Order and parallelism

At most two compiling agents at once (the two build slots).

| Step | Tasks |
|---|---|
| A | 3.1 content model ∥ 3.2 reconcile primitives |
| B | 3.3 views, commit, reconcilers ∥ 3.6 sources and change log (batch B branch, from `feature/content-core` after 3.1) |
| C | 3.4 recorder and probe ∥ 3.5 commit across shards and commands (from `feature/content-core` after 3.3) |
| D | batch A: `xtask verify`, council, pull request, Greptile, merge into `dev` |
| E | `feature/content-reload` merges `dev`; 3.7 toolkit |
| F | batch B: verify, council, pull request, merge; then the Phase 3 dossier |

Branches: `feature/content-reload` (batch B) is cut from `feature/content-core` once 3.1 is merged into it, for 3.6,
and merges `feature/content-core` again once 3.3 is in, for 3.5; after batch A lands it merges `dev`, so its pull
request shows only batch B. Expected sizes: batch A about 10,000 changed lines (3.1 and 3.3 the largest), batch B
about 7,000, without golden transcripts. If batch A passes 15,000 at step C, 3.4 moves to batch B.

**What each council covers.** Batch A: the model and the view's compile-time guarantee (try an undeclared read), the
diff's completeness per part, determinism of prepare and of the reconcile queue, every reconciler against the table,
fault containment during reconcile, no allocation added to hot paths, the recorder's format and replay, the probe's
coverage (could a reader escape it?). Batch B: the commit's ordering with clock changes and admission (all or none),
nothing changed by a refused or a dry run, the report's honesty (gone, unsettled), production availability (the
overlay development-only), the change log, the watcher's cost, the scenarios and budgets. Each batch's scenarios:
batch A has its simulator tests and the probe; batch B has `scenarios/content/` in both modes.

## Done when

- `cargo xtask verify` passes on both batch branches with rungs 1–4, and CI is green on Blacksmith.
- Every reader declares its parts with a view type; no system reads `Content` directly; the registry refuses a
  `Reconcile` without its reconciler.
- The probe passes for every part, and after a rollback, in the simulator on every pull request, live on rung 3, and
  on the full content nightly.
- `scenarios/content/` pass twice in the simulator with equal transcripts and once live; a refused change set and a
  dry run leave the digest and the world as they were.
- A recording made across two reloads and a rollback replays in the simulator with one content folder.
- On a dev server with `[content] watch`, an edit of a portal file is applied within 2 s.
- The budgets of D53 have numbers in `xtask/budgets.json` and the dossier.
- The owner, in the real client on the live rung, changes a portal and a cell of the map they stand on, and sees the
  `gp`, `mapclear` and `tp` do what the spec says; the open questions on the client's handling are settled there.

## Phase 2 open points settled or moved

| Point | Here |
|---|---|
| D20: the format is provisional | settled: TOML and grid bytes stay, plus the format number |
| `format.md` §5, phase-2 policy table: one policy per part | per reader (D37); the tables become "who reconciles" |
| `portals.md` §4: the `gp` list is not reconciled yet | the `portals` reconciler (3.3) |
| `movement.md` §7: base speed reconcile is Phase 3 | the engine's reconciler (3.3) |
| `recorder.md` §3: the version is always 1 | format 5, content events (3.4) |
| `commands.md`: `content.status` says `reload: none` | the content commands (3.5) |

## Changes to `docs/plan.md`

Made in this batch: §7.1 (the policy per reader, the cache and interned text deferred with their triggers), §7.2 (the
commit's barrier is per shard step, ordered with other global changes; the development watch polls), §10.2 (the
content commands' names). §14 item 3 is unchanged.

## Decisions

| # | Question | Answer |
|---|---|---|
| D34 | How is Phase 3 cut? | Two batches: A the content core (model, engine commit and reconcilers, recorder, probe: all in the simulator), B the reload service and toolkit (host commit, commands, sources, change log, scenarios, budgets). B's sources task starts on A's branch so both build slots stay busy. *Brain proposal.* |
| D35 | What is a change set, and what is shared between versions? | Whole files (path → bytes or removed); a version keeps its source as `Arc` bytes, grids read their cells from those bytes; prepare reparses changed files only, assembles every table, and keeps the current `Arc` of every table equal to the new one. Equality, not declared inputs, decides sharing for tables: it cannot be wrong, and 779 maps compare in microseconds. Rejected: per-entity patches (a second format to validate); input tracking for tables (a source of bugs for no measured gain). *Brain proposal.* |
| D36 | Parts of the map | `MapGrid` is the grid and the client map it is drawn as (a changed `client_map` changes both); `MapAttributes` is name, music, flags, `linked`. *Brain proposal (amends the part's doc in `content::reload`).* |
| D37 | Where does the policy live? | With the reader: each (reader, part) has its own policy; the reader that declares `Reconcile` registers the reconciler and its checker; the registry refuses either alone. `ContentPart::policy` goes. Replaces the per-part table of phase 2 ("Reload policies"), which becomes "who reconciles". *Brain proposal (contract: `game-api`, `content`).* |
| D38 | How do views refuse undeclared reads at compile time? | `declare_reads!` (`macro_rules`) makes a marker type per system implementing `ReadsNow<P>` or `ReadsPinned<P>`; `View<R>`'s accessors are bounded on them; `Ctx::view::<R>()` checks `R` is the system's registered declaration (one `TypeId` comparison). `Ctx::content` is engine-only. Rejected: a proc-macro (plan §5.1), a runtime check per read (no compile-time guarantee), source scanning (plan §1 lessons). *Brain proposal (contract: `game-api`).* Task 3.1: each accessor also asserts at compile time that the part is in `R::READS` with its policy, so a `ReadsNow` implemented by hand cannot widen the reads (a test compiles the refused cases); `MapDef::grid`, `MapDef::client_map`, `MapDef::shares_grid_with` and `WorldSettings::base_speed` stay public until task 3.3 ports their readers (two of them are in task 3.2's `shard/src/sequence.rs`), then go crate-private. Task 3.3: done (`shares_grid_with` removed: two maps share a grid when `view.grid` gives the same reference); hosts and tests read through a declaration of their own (`runtime::HostReads`); a view of an unregistered type is a contained fault. |
| D39 | What is "the barrier"? | An ordered inbox message per shard, sent under the lock clock changes take, admitted all or none; each shard switches at its next message; the host's pointer switches when it is sent. No stop-the-world: shards share no state, and a player crosses shards only by reconnecting, so no observer sees two versions at once in one place. Amends plan §7.2 step 4 ("the same logical tick"). *Brain proposal.* Task 3.5: a commit prepared against another than the current version is refused after admission, its places given back; a commit is refused once the world stops; a stopped shard ignores a commit and is reported `stopped`; a newer commit answers an older one's `done` that nobody waits for any more. |
| D40 | Reconcile work | A queue of (reconciler, instance) per shard, 256 items per step, each in its instance's fault scope; the commit is final once sent; `done` after the queue drains and the output is flushed. *Brain proposal.* Task 3.3: the engine's base-speed reconciler is one item for the whole shard (a player who took a portal from an instance not reconciled yet to one reconciled already would keep its old speed; the grid and the portals have no such hole, since a join reads the new version); a commit that finds the last one's work unfinished runs it first, at once (each reconciler compares two versions only); reconcilers see the version before the commit (`Ctx::previous_view`, not noted by the read log); `Shard::impact` takes the candidate version as well as the diff (a blocked cell is read on the new grid); a commit cuts a running recording until format 5 (task 3.4). Task 3.4: format 5 records the commit and its reconcile runs, so nothing is cut; the change set is derived in the shard from the two versions it holds (`ChangeSet::between`), so `Commit` carries nothing for the recorder; the snapshot carries the pins of its version and the next pin key, and refuses pins of an older one (recorder open question 4). |
| D41 | What a reload does to each existing kind | The reconcile table: grid → `tp` to the nearest walkable cell (32 cells, then random, then safe place); removed map → map change to the safe place; changed client map → map change to the same map; portals → `gp`, or `mapclear` and every entity slot when one is removed or moved (reference server); base speed → `cond`; attributes and settings read at use, pending timers keep their deadline. *Brain proposal; name and music: owner question 1.* Brain, during task 3.3: a reload's rejoin (and its fallback to the safe place) does not start the portal cooldown again. Council P3A: a changed `linked` is reconciled by the engine (the clients draw players across a link): old links hold until its item runs, then `out` across links gone and `in`/`cl` across links made, both ways. |
| D42 | Removed definitions still held | `Option` everywhere, `None` is "gone"; players are moved off removed maps; saved references are a plan warning for maps (the safe place is their migration); kinds without a fallback refuse a removal in production (their phase). *Brain proposal; owner question 2.* |
| D43 | Versions and rollback | Version numbers grow per process; the last 8 versions (`[content] retain`) and every pinned one are kept; a rollback is a new version with an old one's tables and digest. *Brain proposal.* |
| D44 | The change log | JSON lines in a file (`[content] log`) and the last 64 in memory: time, version, previous, digest, origin and caller, changed paths with their hashes, the folder's git commit, the diff's counts, stage times, the result. *Brain proposal.* Task 3.6: the file defaults to `content-changes.jsonl` beside the configuration; a line that cannot be written is kept in memory and never blocks a reload. |
| D45 | Sources of a change set | Development: the folder watched by polling its metadata (no dependency; the folder is a few hundred files) and the overlay (`content.overlay`, development only); always: `content.apply` (folder rescan) and `content.rollback`. Production applies a checked-out release by command, never by watching. *Brain proposal; owner question 3.* Task 3.6: `[content] watch` is refused in production at configuration; a file changed within 2 s of the rescan that read it is read again by the next one (a coarse file system clock can hide a second write); the watcher's first look counts as a change, so an edit made during the start is not missed; the folder rules are `content::read_folder_with`'s, shared by start, rescan and watcher; the host holds `content::Versions` from its start, where the overlay lives. |
| D46 | Recordings across reloads | Format 5: the commit is recorded where the shard took it, with its whole change set; replay applies it and checks the digest. One folder replays any number of reloads. Rejected: one folder per version (needs every folder kept), stopping recordings at a reload (loses the bugs reloads cause). *Brain proposal.* |
| D47 | The probe | One mutation per part (exhaustive `match`), read tracking in views, reconciler run counts, server-side checkers and a client model; every declared reader must be exercised; per pull request in the simulator, live on rung 3, full content nightly. *Brain proposal.* Task 3.4: `testkit::probe` adds a map removal as its own case and a pin system to the probe world; the items each reconciler is due are what the dry run (`Shard::impact`) counts before the commit; a player between maps at a commit does not exist in this runtime (a map change runs whole within one message), so the probe world has none. Its first run found `portals` declaring `MapGrid` without reading it (the engine checks destinations): the declaration went. Task 3.7: the live probe (`scenarios/content/probe.luau`) is written on the synthetic content, not generated from `content::probe` (the runner would have to compute mutations on its own copy of a server's content and send grids as drawings); it has no read log (a live server has none to attach): the readers are the simulator probe's, and the live one checks the reports, `content.check` and a client model per player. |
| D48 | The binary cache of plan §7.1 | Deferred: the full content loads in 30–40 ms. It comes when `content_load_full_ms` passes 500 ms (expected with items, monsters and texts): one file per version under the server's cache folder, named by the source digest, the assembled tables in a hand-written little-endian layout, refused and rebuilt on any mismatch (format, build, digest). Amends plan §7.1. *Brain proposal.* |
| D49 | Interned text | Deferred to the first kind that holds text (dialogs or quests, plan §14 phase 8): `TextId`, one blob per language. Map names are the client's text IDs. Amends plan §7.1. *Brain proposal.* |
| D50 | The digest | Per table (and per grid, once, at parse), the version's digest over the tables' digests: an unchanged table's digest is reused, so a reload hashes only what changed. Same FNV-1a, same build-bound debug text (recorder open question 1 stays). Recording format 5 because the values change. *Brain proposal.* |
| D51 | Pin before anyone pins | Built small now (pin table, `PinnedView`, `content.status` lists pins), tested with a test system, because Phase 4's buffs pin first. *Brain proposal.* |
| D52 | The content repository | `content.toml` with `format = 1`; a format change comes with a content pull request in the same batch; `importer diff`; releases tagged on `main`. *Brain proposal; owner question 3.* |
| D53 | Budgets of this phase | The table "The swarm under reload, and the budgets": first measurement × 1.5, regression alarms only (D33); plan §11's 50 ms reload as the ceiling of the one-portal reload. *Brain proposal.* Task 3.7: `content_load_full_ms` is `content::load` of the full content in the live test's own process (the median of three), not read from the server's start, which also migrates and binds; `content_commit_step_ns` is the longest of the shards' commit steps the reports give (`timings_us.shard_steps`, microseconds), not a histogram of their own (five reloads give five readings per shard); the step p99 under reloads is `reload_step_p99_ns`; the timed ones are gated in the optimised build only, as `step_p99_ns`. |
| D54 | Commands and their availability | `content.status`, `content.plan`, `content.apply` (`$reload`), `content.rollback`, `content.check` in every mode (D32); `content.overlay` development only. `content.status` moves from `server` to `runtime`, which owns the service. *Brain proposal.* Task 3.5: `full` is `full=yes` (as `content.overlay`'s `clear=yes`); a refusal is the command's JSON answer (`result: refused`, with every problem), a command error only for a reload already running or bad arguments; a dry run is not logged (the log holds changes); the report's times are under one key, `timings_us`, for transcripts; an apply whose dry run a shard did not answer within 10 s is refused (that shard still holds the candidate); a server without a folder (tests) applies the overlay over the files it started with; a rollback is prepared on a blocking thread from the two versions copied out of the store (`Versions::rollback`: `content` alone shares the target's tables), not under its lock (council P3B). Task 3.7: the scenario runner's simulator answers the content commands itself, over `content::Versions` and `Simulator::commit_content`, with the host's JSON builders (`runtime::content_answers`, made public for it), and notes each answer in the transcript; live, `setup` and the end of a script that changed the content clear the overlay *and apply* (an overlay cleared but not applied would leave its version running for the next script). |
| D55 | Derived indexes | Declared with their inputs, rebuilt by prepare only when an input changed, else shared; portals by map is the first. *Brain proposal.* |

## Questions only the owner can answer

All three answered by the owner on 2026-12-04, each as recommended:

1. A reload that changes a map's name or music: players already on the map see it at their next map change.
2. A production release may remove a map that characters are saved on; they appear at the safe place at their next
   login, and the dry run warns about it.
3. The play-test server follows tagged content releases on `main`, applied by hand after a dry run.
