# Phase 2: presence in the world

Detailed plan for item 2 of the roadmap ([plan](../plan.md) §14). Status: **planned**. The owner reviews the finished
phase (spec and code together) in the `dev → main` review (D13). Decisions D16–D33 are at the end; the ones marked
*brain* are proposals for that review.

## Goal

At the end of Phase 2, the real client, pinned to one build, can:

- enter the world after `game_start` and stand on its saved map and cell, rendered (name, class, level, appearance;
  no equipment, skills or inventory yet), on the channel it chose;
- see the other players on the same map and channel appear (`in`), move (`mv`) and leave (`out`), and nobody from other
  maps or channels;
- walk, with the server checking every step against the map's grid, the character's speed and the time since the last
  step, and putting the client back where it was (`tp`) when a step is refused;
- take a portal to another map, with the map change every other player on both maps sees;
- as a game master, teleport (`$teleport`) and move a player to another channel (`mz`);
- log out and come back where it left, after a restart too (position saved write-behind).

Agents get what plan §10.2 promises for this phase: a deterministic simulator running the real game code with virtual
time, the headless client in the world, Luau scenarios that run the same script in the simulator and against a live
dev server, MCP inside the server with the first commands, and a packet recorder whose recordings replay in the
simulator. The first memory and latency budgets are measured and enforced (plan §11).

Out of scope: monsters, NPCs, items, stats beyond what the client needs to draw a character (Phase 4–5), live reload
machinery (Phase 3; this phase declares a reload policy for every kind it adds), cross-shard transfers (D18).

## Sources

The reference server (`AGENTS.md` §1.1; its path is in each brief), for wire behaviour; where it and the plan
disagree on design, the plan wins. Read in it, per task: the character load and the initial map join (what is sent
after `game_start`, in which order), the map join and map leave events, the walk handler and its expected-position
check, the map grid and its cell flags, the portal request handler and the portal trigger event, the portal import
files, the channel change event and the cross-channel authentication of
its session service, the broadcast rules (map-wide by default, a range rule for a few effects), and what it saves on
logout and map change. Each task writes the part of the spec it implements, with the source of every rule:

- `docs/spec/world/`: the runtime as the client sees it (entry sequence, maps and grids, visibility, movement,
  portals, channels, saves), `packets.md` for every packet of the phase.
- `docs/spec/content/`: the file format and the kinds of this phase.
- `docs/spec/toolkit/`: simulator, scenarios (with the Luau API), MCP commands, recorder, budgets and how they are
  measured.

Findings that shape this plan (details in the tasks):

1. **Visibility is the whole map instance.** The reference server sends `in` for every player, portal and entity on
   the map at join and broadcasts `mv`, `say`, `in` and `out` to every session of the map instance (a range rule exists
   only for a few visual effects). The wire wins: the audience of this phase is the map instance (D19).
2. **The grid is the client's.** A map's grid is the bytes of its `NStcData.NOS` entry: width and height as signed
   16-bit little-endian, then one byte per cell, row after row; bit 0 = not walkable, bit 1 = blocks attacks, bit 3 = no
   monster aggro, bit 4 = no PvP, bit 5 = mate doll zone, bit 2 unknown. The reference server keeps the same bytes.
3. **Portals are server-only data**: source map and cell, destination map and cell (or random), type, disabled. The
   client has none of them (D21).
4. **The reference server links two maps** (the town and its sea twin): a walk and a `say` on one are sent to the
   other too. Hard-coded there; data here: a map's `linked` setting (owner, 2026-12-04; D19).
5. **Server-to-client packets carry no session key** (`proto::channel::encode_server_packet`): a broadcast is encoded
   and packed once per codepage present in its audience, then copied into each queue.

## Runtime design (plan §6 made concrete)

### Crates

| Crate | Kind | Holds |
|---|---|---|
| `content` | relaxed | versioned immutable snapshot (one table per kind, shared between versions), typed IDs, loading from a directory, validation; the kinds of this phase (2.1) |
| `world` | strict | map instances and their lifecycle, the player table, timers, `GameTime`, the seeded generator, per-session output buffers and audiences; data and operations, no dispatch |
| `game-api` | strict | `Ctx` (what a handler sees), events, registration (packet handlers by header, entry contributors, commands, content declarations); gains `proto` |
| `shard` *(new)* | strict | the deterministic shard core: typed inbox messages, dispatch, timers and ticks, map changes, fault containment |
| `game` *(new)* | strict | lists every system and builds the registry: `server` and `testkit` both call it (answers crate-graph open question 1) |
| `systems/presence`, `movement`, `portals` *(new)* | strict | the game systems of this phase; `systems/canary` goes (D5) |
| `runtime` *(new)* | relaxed | shard threads, inbound queues, the `WorldGate` implementation, output flush to `net::Outbox`, write-behind saves, the clock |
| `control` | relaxed | command front ends (MCP, CLI, in-game `$`), dispatch through a trait `runtime` implements |
| `telemetry` *(new)* | relaxed, `unsafe` allowed | counting allocator, per-thread-role byte counters, histograms (plan §5: "low-level telemetry") |
| `testkit` | relaxed | headless client (now in the world), the simulator, the swarm |
| `scenario` *(new)* | relaxed | the Luau runner and its binary; keeps `mlua` out of every crate that only needs the client |

Crate-graph changes (`docs/architecture/crate-graph.md`, `xtask/src/deps_check.rs`, plan §5, `AGENTS.md` §2; owner
review, D17): the five new crates with their edges; `game-api` may depend on `proto`; `shard` on `ids`, `proto`,
`packets`, `content`, `world`, `game-api`; `game` on `game-api` and every system ("only `game` lists every system;
`server` and `testkit` reach them through it"); `runtime` on `shard`, `world`, `game-api`, `content`, `lobby`, `net`,
`persistence`, `control`, `telemetry`; `testkit` additionally on `game`, `shard`, `runtime`; `server` on everything.
The command registration trait lives in `game-api`, its front ends in `control` (answers open question 2).

### Shards and messages

- **Placement (D18).** `world.shards` OS threads (default `min(channels, 2)`; tokio keeps its 2–4). Each channel is
  owned by one shard, channels assigned round-robin; every map instance of a channel lives on its shard. A map change
  is local to the shard; a channel change goes through a reconnect (`mz`), as in the game. No player ever moves
  between shards in this phase. The message set leaves room for a `Transfer` (an owned player value) when instances
  need it (Phase 9).
- **Into the world.** `lobby::WorldGate` v2 (2.2): `enter(WorldEntry)` returns a `WorldLink` through which the lobby's
  connection task forwards every in-world packet line. The link appends lines to the session's **inbound queue**, the
  mirror of `net::Outbox`: a bounded double buffer that the shard swaps out, so a warm session allocates nothing per
  packet; the shard is woken only when the queue goes from empty to non-empty; a session that fills its limit is
  disconnected (flood). The keep-alive stays in the lobby.
- **Shard inbox** (`shard::Inbound`, one `std::sync::mpsc` channel per shard): `Enter { session, account, role,
  character: CharacterRecord, channel, region }`, `Packets { session }` (drain that session's inbound queue), `Exit {
  session }`, `Command { command, reply }`, `SaveDone { character, version, result }`, `Shutdown`. `CharacterRecord`
  is the shard's own type (`runtime` converts from `persistence::Character`; game crates never see `persistence`).
- **Out of the world** (`shard::Outbound`, drained by the host after each step): bytes per session (written by
  `Ctx::send`/`broadcast` into `world`'s output buffers), `Save { character, snapshot, version }`, `Disconnect {
  session, reason }`, `ChannelMove { session, channel }`, `Reply`. `runtime` keeps `SessionId → Outbox` and pushes each
  session's bytes with one call per step.
- **Encoding once per audience.** `Ctx::broadcast(audience, &packet)` writes the text once per codepage present,
  packs it once (`encode_server_packet`), and appends the bytes to each recipient's buffer.

### The shard loop

Host (`runtime`, real clock) and simulator (`testkit`, virtual clock) drive the same core:

```text
loop:
  now = clock.now()                                  GameTime: ms since start; the simulator's is virtual
  for each inbox message (at most a budget per step): core.handle(msg, now)
  core.run_due_timers(now)                           timer wheel: saves, map wind-down, later AI and buffs
  core.tick_active_maps(now)                         fixed rate, only maps with a tick subscriber (none yet)
  [Phase 3: apply a committed content version here, at the step boundary]
  host.flush(core.outbound())                        output to Outbox, saves to persistence, disconnects to lobby
  inbox.recv_timeout(core.next_deadline() - clock.now())     no polling floor
```

- **Determinism.** Inside a step everything is a function of the message order, `now` and the shard's seeded
  generator (seeded per shard from `world.seed`, or from the scenario). Fixed-order collections only (slabs,
  `BTreeMap`). Live, the order across sessions is the arrival order; the recorder (2.12) captures it per shard, so
  it replays.
- **Faults.** Each message's dispatch runs under `catch_unwind` with its map instance as scope. A panic poisons the
  instance: its players are re-entered on a fresh instance of the configured safe map (with the map-join sequence),
  the instance is dropped, and the error is logged with the recorder's last seconds for that shard. The shard keeps
  running. The release profile keeps `panic = "unwind"`.

### Maps and entities

- **Lifecycle** `Cold → Active → Warm → Cold`: no instance exists for a cold map (its grid lives once in the content
  version, shared by every channel and instance); the first player creates the instance (Active); the last one leaving
  makes it Warm and schedules its wind-down (`world.map_idle_seconds`, default 300); a player arriving cancels it; at
  the deadline the instance is dropped. Monsters spawn on Active from Phase 4.
- **IDs.** `MapId` (the definition, `ids`), `MapInstanceId` (shard-local: index and generation), `PlayerKey`
  (shard-local slab key with generation), `SessionId` (`runtime`). The player's wire ID is its `CharacterId`.
- **Players table** (`world`): a slab of small structs: character and account IDs, session, name, appearance codes,
  class, levels, HP/MP, position (instance, x, y, direction), speed, the last accepted walk (for the expected-position
  check), flags (sitting, invisible), save state (version, dirty), rare state in `Option<Box<_>>`. The instance holds
  its players in a `SmallVec`-backed list. Every position change goes through one function, where the spatial index
  will hook in.
- **Spatial index (D19).** Deferred to Phase 4 with its first consumer (aggro, area skills, range broadcasts). This
  phase's audiences are `Map(instance)` and `Map(instance).except(player)`; portals (a few per map) are scanned.
- **Entry sequence (D27).** `game-api` defines two ordered slot lists after the reference server's order: *world
  entry* (once per login: skill list, reputation, title, inventory extensions, gold, quick list, ...) and *map join*
  (every map change: `c_info`, `c_mode`, `equip`, `lev`, `stat`, `at`, `cond`, `c_map`, `sc`, ..., `gp` per portal,
  `in` of everyone present). A system registers a contributor for a slot; the order is the enum's, not registration
  order. This phase fills the slots the client needs to draw the map and the character; slots of later systems are
  either left out or sent in their empty form, whichever the client accepts (settled on the live rung, written in
  `docs/spec/world/entry.md`).

## Map data and content

- **Kinds of this phase** (2.1): `map` (ID, grid file, flags such as base map; music and the rest as the entry
  sequence needs them), `portal` (source map and cell, destination map and cell or random, type, disabled), and
  `world` settings (start point and radius for new characters, safe map and cell, base speed per class, walk
  tolerances, portal cooldown, map idle time, save interval). Validation: grid size matches its header; portal maps
  exist and both cells are walkable; the start point and safe cell are walkable.
- **Format (D20).** Documents in TOML (`serde`, `toml`: already dependencies; comments; `deny_unknown_fields`); grids as
  the client's bytes, one file per map. Provisional: Phase 3 owns the format and may change it with the binary cache;
  the fields are what this phase settles.
- **Where it comes from.** Grids: `tools/importer maps` reads `NStcData.NOS` from the user's own client and writes the
  grids into `NosVibeEMU-content` (zlib entries: `miniz_oxide`). Portals: the reference server's portal files,
  converted once by `tools/importer portals`, then ours and edited by hand (D21, owner). Settings: hand-written with the reference server's values as defaults and sources.
- **Synthetic content** (`synthetic-content/` in this repository, no game data): four small maps drawn as text
  (`.` walkable, `#` blocked; converted to the binary form by a helper, both committed, a test keeps them equal): an
  open field with walls, a town with two portals, a corridor for walk checks, a safe map; portals linking them; the
  settings. Every test and scenario uses it; the full content runs only on the self-hosted runner (plan §13.2).
- **Reload policies** (declared now, built in Phase 3):

| Kind | Policy | Reconcile |
|---|---|---|
| `map` grid | `Reconcile` | instances switch to the new grid at the commit step; a player on a cell that became blocked is moved to the nearest walkable cell (`tp`); a removed map's players go to the safe map |
| `map` flags | `ReadAtUse` | — |
| `portal` | `Reconcile` | portal checks read the current version; players on a changed map get the new `gp` list |
| `world` settings | `ReadAtUse` | except base speed: `Reconcile` (recompute, send `cond`) |

## Persistence (plan §9)

- **Saved this phase:** the position (map, x, y) of a character on a base map, through one call,
  `CharacterRepository::save_character(snapshot, version)`, that writes the core columns and `extra` and refuses a
  version not above the stored one (both backends, the shared suite). Later phases add their columns to the snapshot.
  No migration: the columns exist.
- **When:** on map change, every `world.save_interval_seconds` (default 300; each player's timer offset by the seeded
  generator so saves spread), on exit, before a channel move, and for everyone at shutdown (a new share of the stop
  deadline before the database closes, `docs/spec/connection/sessions.md` §7).
- **How:** the shard emits `Save` with a snapshot and the next version; `runtime`'s save worker (tokio) runs at most one
  save per character at a time, a newer snapshot replacing a queued one, retries with backoff, and answers `SaveDone`
  so the shard clears the dirty flag.
- **Leaving (D22).** After `WorldExit` the session stays in the registry as *leaving* until the final save is durable
  (or a bounded wait passes, logged as an error). A login of that account in the meantime waits for it, at most the
  same bound. A channel move saves first and sends `mz` after the save answered, so the next channel loads the saved
  position.

## Agent toolkit (plan §10.2)

- **Simulator** (`testkit::sim`, 2.4): every shard of the configured channels on one thread, a virtual clock, the
  shards' generators seeded from the test, the in-memory persistence backend (saves applied when the simulator steps
  them), fake sessions that read through the real encoder and decoder. Each client's packets go into a **transcript**;
  golden transcripts (`scenarios/<system>/<name>.transcript`) make behaviour changes visible in review; `--bless`
  rewrites them. Every scenario runs twice in CI and the two transcripts must be equal (plan §15.5).
- **Headless client in the world** (2.5): the Phase 1 client continues after `game_start`: reads the world's packets
  into typed values (`packets`), walks, says, takes portals, waits for a packet with a deadline.
- **Luau scenarios** (2.11): `scenarios/<system>/*.luau`, one script, two modes: simulator (in process, virtual time)
  and live (TCP against a dev server, with `world.*` and `time.*` through MCP). `quick_login(fixture, { map, x, y })`
  creates the account and character from a fixture (TOML, `scenarios/fixtures/`) and enters the world; several
  clients per script. Type definitions (`scenarios/api.d.luau`) and the API doc are generated from the runner's
  registration table.
- **MCP** (2.10): inside the server, on `127.0.0.1` with a token from the configuration; dev mode all commands,
  production every command but the development-only ones (D32). Front ends from one registry: MCP tools, `server control <command> [json]`, and
  `$command` in game for game masters. First commands: `sessions.list`, `players.list`, `player.inspect`,
  `player.teleport`, `maps.list`, `map.inspect`, `channel.move`, `fixture.apply` (dev),
  `packets.capture`, `packets.inject`, `wait.packet`, `wait.log`, `time.freeze`, `time.advance` (dev clock),
  `record.start`, `record.stop`, `metrics`, `memory`, `content.status`. Systems register their own commands.
- **Recorder** (2.12): at the shard inbox, so a recording is a total order: content version, the snapshot of every
  player present at the start, then each message with its `GameTime`. `scenario replay <file>` runs it in the
  simulator; an in-game bug becomes a failing test.
- **Swarm** (2.12): N headless bots that log in and walk on a live server, for latency and memory.

New dependencies (licences in the D4 allowlist; each in its own commit, flagged; build time measured with `xtask
buildtime`, budgets re-tuned by decision 0002's rule if needed):

| Crate | Licence | Where | Why | Compile cost and alternatives |
|---|---|---|---|---|
| `mlua` (`luau`; no `vendored`, see D24; no `macros`, no `serialize`) | MIT (Luau: MIT) | `scenario` | the Luau VM of plan §10.2 | builds the Luau VM and compiler from C++ (`luau0-src`): the largest item of the phase, cached by sccache, isolated in `scenario`. Rejected: Lua 5.4 (no types), pure-Rust Lua VMs (not Luau, immature) |
| `serde_json` | MIT/Apache-2.0 | `control`, `runtime`, `server`, `testkit` (dev), `scenario` | MCP JSON-RPC, command answers (the runtime's and the server's commands answer JSON; the server reads fixtures; testkit's cases read answers), fixtures in live mode | small; `serde` is already in the tree |
| `httparse` | MIT/Apache-2.0 | `control` | MCP over HTTP (POST, JSON answers only), hand-written on tokio | tiny, no dependencies. Rejected: the official SDK `rmcp` (`#[tool]` proc-macros, `schemars`, an HTTP framework: against `AGENTS.md` §6); `hyper` (acceptable fallback, more than one endpoint needs) |
| `smallvec` | MIT/Apache-2.0 | `world` | small lists in entities (plan §6) | no dependencies |
| `miniz_oxide` | MIT/Zlib/Apache-2.0 | `tools/importer` | the client's zlib archives | pure Rust, small |
| `iai-callgrind` (nightly only, dev) | MIT/Apache-2.0 | a bench target in its own workspace (`benches/`, like `fuzz/`) | instruction counts (plan §11) | needs valgrind and its runner binary on the self-hosted runner; never compiled by the pull request gate |

## Budgets switched on (plan §11)

Gate values are set as decision 0002 sets build budgets: first measurement × 1.5, never above the plan's ceiling,
recorded in `xtask/budgets.json` and re-tuned at the end of every phase.

| Budget | Ceiling | Measured by | Runs |
|---|---|---|---|
| No allocation per `walk`, `mv` broadcast or inbound packet after warm-up | 0 | `telemetry`'s counting allocator around simulator steps | every pull request (`nextest`) |
| Player entity, map instance without monsters, cold map | ≤ 1 KB; ≤ 16 KB; 0 beyond the shared grid | `heap_bytes()` estimators on `world` structures, in the simulator (deterministic) | every pull request (`xtask mem --sim`) |
| Idle in-world session (queues, decoder, entity) | ≤ 32 KB | allocator delta over 100 bots, live | nightly (`xtask mem`) |
| Idle server, 1 channel; each extra idle channel | ≤ 120 MB; ≤ 5 MB (plan) | RSS from `/proc`, synthetic content per pull request, full content nightly | nightly |
| Maps idle out | back to the idle baseline after `map_idle_seconds` | bots warm 20 maps, leave, virtual time advances | every pull request (simulator) |
| Client packet, parse and dispatch | ≤ 2 µs (plan) | instruction count of the `walk` path | nightly (`xtask bench`) |
| Shard step p99, 100 bots walking twice a second on one map | ≤ 2 ms | `telemetry` histogram of step time, read through MCP `metrics` | nightly (`xtask bench`, swarm) |
| Server start to accepting connections | ≤ 2 s (plan) | live start, synthetic and full content | nightly |

`xtask mem` and `xtask bench` are new commands (2.12, listed in `AGENTS.md` §3 when they exist); the budgets that run on
every pull request join `xtask check` through `nextest`.

## Tasks

Three batches (D16), one pull request each. Tasks branch from their batch branch; the brain merges them into it; the
finished batch gets one council and one pull request into `dev`. All tasks: *serious* = Claude Opus 5.5 at high
effort. Every task writes its spec part and keeps `docs/architecture/crate-graph.md`, the policy table and `AGENTS.md`
§2 in step with the crates it adds.

### Batch A: world runtime and entering a map (`feature/world-runtime`)

#### 2.1 Content base and map data (contract: `content` API, `ids`, new dependency `miniz_oxide`)

- **Delivers:** in `content`: the versioned snapshot (one table per kind, `Arc`-shared, typed IDs, definitions not
  `Clone`), loading a directory (TOML documents, binary grids), validation with file, field and reason, the reload
  policy types and per-kind declarations (machinery in Phase 3), the kinds `map`, `portal`, `world`, and a builder for
  tests. `synthetic-content/` with the text-to-grid helper. In `tools/importer`: `maps` (grids from `NStcData.NOS`),
  and `portals` behind D21. Spec: `docs/spec/content/format.md`, `docs/spec/world/maps.md` (grid, cell flags,
  sources).
- **Owns:** `crates/content`, `tools/importer`, `synthetic-content/`, new modules in `crates/ids`, those specs.
- **Branch:** `feature/world-content`.

#### 2.2 Hand-over v2, saves, Phase 1 leftovers (contract: `lobby` and `persistence` APIs)

- **Delivers:** in `lobby`: `WorldGate` v2 (`enter` returns a `WorldLink`; packets forwarded through the per-session
  inbound queue with its limit; `leave` takes a completion the world signals after the final save), the *leaving*
  state and the bounded wait of a new login (D22), the cross-channel ticket a channel move needs (the target channel
  accepts the session's key once, as the reference server's cross-channel authentication does). In `persistence`:
  `save_character` with the version rule, in both backends and the shared suite. The stub world and `testkit`'s
  recording world on v2. The four deferred items of PR #3: the account password prompt reads the stdin terminal and
  turns echo off before printing its prompt (`server` commands); the headless client neither echoes an unknown
  argument nor a secret typed on a terminal.
- **Owns:** `crates/lobby`, `crates/persistence`, `crates/server/src/{commands,world}.rs`,
  `crates/testkit/src/{harness.rs,bin/headless.rs}`, `docs/spec/connection/sessions.md`, `docs/spec/characters/`.
- **Branch:** `feature/world-handover`.

#### 2.3 Packets of the phase (contract: `packets`)

- **Delivers:** every packet of Phase 2 in `packets` (modules `world`, `movement`, `chat`, `channel`): the world-entry
  and map-join packets of the slots this phase fills, `in`/`out` for players, `walk`, `mv`, `cond`, `tp`, `rest`,
  `dir`, `preq`, `gp`, `c_map`, `at`, `say`, `msg` (with `say`, the shout), `mz`, `it`, the `$` command line.
  Round-trip tests, captures from the reference server as vectors, fuzz targets for the client packets. Spec:
  `docs/spec/world/packets.md`, each field with its source, unknown fields as open questions.
- **Owns:** `crates/packets`, `fuzz/` targets for them, that spec.
- **Branch:** `feature/world-packets`.

#### 2.4 Engine and simulator (contract: `game-api`, crate graph, new crates `shard` and `game`, `smallvec`)

- **Delivers:** `world` (map instances and lifecycle, players table, timers, `GameTime`, the seeded generator, output
  buffers and audiences, `heap_bytes()` estimators), `game-api` (`Ctx`, events, registration of packet handlers by
  header, entry slots, commands, content declarations), `shard` (messages, dispatch, the step, timers, ticks, map
  change, fault containment), `game` (empty registry plus the systems that exist), `testkit::sim` (shards on one
  thread, virtual clock, fake sessions through the real codec, in-memory saves, transcripts, run-twice check). Removes
  `systems/canary`; `xtask/budgets.json` and `xtask buildtime` measure a real system crate instead. Spec:
  `docs/spec/world/runtime.md` (this section of the plan, as built).
- **Owns:** `crates/world`, `crates/game-api`, `crates/shard`, `crates/game`, `crates/testkit/src/sim/`, the crate graph
  files, `xtask` budget keys.
- **Depends on:** 2.1.
- **Branch:** `feature/world-engine`.

#### 2.5 Runtime and composition (contract: new crate `runtime`, configuration)

- **Delivers:** `runtime` (shard threads, inboxes and inbound queues, `WorldGate` v2, flush to `Outbox`, the save
  worker, disconnects, the clock with a manual mode for dev, the shutdown order: stop accepting, end connections, save
  everyone, stop shards, close the database). `server`: composition through `game`, the `[world]` section (content
  path, shards, seed, clock mode; the safe map and the idle and save intervals stay in content, `docs/spec/world/saves.md` §1). `testkit`: the headless client in the world, a
  harness with the real runtime, integration tests over TCP with PostgreSQL and the memory backend; the live test of
  the binary reaches a map.
- **Owns:** `crates/runtime`, `crates/server`, `crates/testkit/src/{client.rs,harness.rs}`, `docs/spec/world/saves.md`,
  `docs/spec/connection/sessions.md` §7–8.
- **Depends on:** 2.2, 2.3, 2.4.
- **Branch:** `feature/world-host`.

#### 2.6 Presence: entering and leaving maps (`systems/presence`)

- **Delivers:** the contributors for the world-entry and map-join slots; `in` of the joiner to everyone present and of
  everyone present to the joiner, `out` on leave; the saved position on a blocked or missing cell replaced by a random
  walkable cell of the map (reference server), a new character placed at the start point with a random offset on a
  walkable cell (settles Phase 1 selection open question 3); invisible game masters left out of audiences. Simulator
  tests: one, two and three clients, map idle-out, the fallback cells, determinism. Spec: `docs/spec/world/entry.md`,
  `visibility.md`.
- **Owns:** `crates/systems/presence`, those specs.
- **Depends on:** 2.3, 2.4.
- **Branch:** `feature/world-presence-system`.

### Batch B: movement, portals, channels (`feature/world-movement`)

#### 2.7 Movement (`systems/movement`)

- **Delivers:** `walk` checked as the reference server does (target cell walkable; announced speed equal to the
  character's, else `cond`; distance from the position expected along the last accepted walk at `now` within the
  speed-based tolerance, in integer arithmetic, boundaries pinned by tests; refusals answer `cond` and `tp`), `mv` to
  the map except the walker, the position marked dirty; `rest` and `dir` if the sources show them as simple broadcasts.
  Spec: `docs/spec/world/movement.md`.
- **Owns:** `crates/systems/movement`, that spec.
- **Branch:** `feature/world-walk`.

#### 2.8 Portals, map and channel changes (`systems/portals`, `runtime`)

- **Delivers:** `preq` (a portal within one cell of the player, the cooldown since the last map change, alive),
  destinations fixed or random walkable, the map change through `Ctx` (out on the old map, map-join slots on the new,
  save), `player.teleport` and `channel.move` (save, ticket, `mz` and `it`, disconnect) as commands. What the client's
  own channel menu sends is checked on the live rung and written down. Spec: `docs/spec/world/portals.md`,
  `channels.md`.
- **Owns:** `crates/systems/portals`, the channel-move part of `crates/runtime`, those specs.
- **Depends on:** 2.7 (shares the position rules).
- **Branch:** `feature/world-portals`.

#### 2.9 Chat: moved out of Phase 2

The owner took chat out of this phase (D31); it returns with the social systems of plan §14 phase 7.

#### 2.13 The phase's scenario suite

- **Delivers:** after batch C is in `dev` and merged into `feature/world-movement`: the simulator tests of 2.6–2.8
  as Luau scenarios under `scenarios/world/` with golden transcripts, all green in both modes;
  the evidence block with both scenario rungs.
- **Owns:** `scenarios/world/`.
- **Depends on:** 2.6–2.8, and batch C merged into `dev`.
- **Branch:** `feature/world-scenarios`.

### Batch C: agent toolkit (`feature/world-toolkit`)

#### 2.10 Commands and MCP (`control`; new dependencies `serde_json`, `httparse`)

- **Delivers:** the command front ends over `game-api`'s registry: MCP (initialize, tools list and call, JSON answers
  over HTTP on `127.0.0.1`, token; in production without the development-only commands, D32), `server control`, the in-game `$` line with role checks; the
  dispatch trait `runtime` implements (to a shard, or realm-wide); the commands listed above, each in the crate that
  owns its state. Spec: `docs/spec/toolkit/commands.md`.
- **Owns:** `crates/control`, command registrations in `runtime` and `server`, that spec.
- **Branch:** `feature/world-mcp`.

#### 2.11 Luau scenarios (new crate `scenario`; new dependency `mlua`)

- **Delivers:** the runner and its binary (`scenario run <files> [--live <addr>] [--bless]`, `scenario replay`), the
  API of plan §10.2.4 for this phase, fixtures in TOML, generated type definitions and docs, `xtask verify` running
  rung 2 (every scenario twice in the simulator) and rung 3 (live against a scratch dev server, as Phase 1's live test
  starts one), scenarios for batch A. Updates the ladder text in `AGENTS.md` §4.
- **Owns:** `crates/scenario`, `scenarios/` (runner files, fixtures, batch A scenarios), `xtask` verify rungs,
  `docs/spec/toolkit/scenarios.md`.
- **Depends on:** 2.10 for live mode.
- **Branch:** `feature/world-scenarios-runner`.

#### 2.12 Recorder, swarm and budgets (new crate `telemetry`; `iai-callgrind` nightly)

- **Delivers:** `telemetry` (counting allocator, byte counters per thread role, step histograms), the step metrics in
  `runtime`, the recorder and `scenario replay`, the swarm in `testkit`, `xtask mem` and `xtask bench`, the budgets of
  the table above in `xtask/budgets.json`, the nightly jobs on the self-hosted runner. Spec:
  `docs/spec/toolkit/budgets.md`, `recorder.md`.
- **Owns:** `crates/telemetry`, the recorder in `crates/shard`/`crates/runtime`, `crates/testkit/src/swarm.rs`,
  `xtask` mem and bench, `.github/workflows/` nightly.
- **Depends on:** 2.10.
- **Branch:** `feature/world-budgets`.

## Order and parallelism

At most two compiling agents at once (the two build slots).

| Step | Tasks |
|---|---|
| A | 2.1 content ∥ 2.2 hand-over and saves |
| B | 2.4 engine and simulator ∥ 2.3 packets |
| C | 2.5 runtime ∥ 2.6 presence |
| D | batch A: `xtask verify`, council, pull request, Greptile, merge into `dev` |
| E | 2.7 movement (batch B) ∥ 2.10 MCP (batch C) |
| F | 2.8 portals and channels ∥ 2.11 scenarios |
| G | 2.12 recorder, swarm, budgets |
| H | batch C: verify, council, pull request, merge |
| I | 2.13 scenario suite on batch B; batch B: verify, council, pull request, merge; then the Phase 2 dossier |

If batch A passes ~15,000 changed lines (excluding fixtures and generated files) at step C, it splits at its seam:
A1 = 2.1–2.4 (content, engine and simulator, tested in the simulator), A2 = 2.5–2.6 (runtime and entering).

## Done when

- `cargo xtask verify` passes on each batch branch with rungs 1–4, and CI is green on Blacksmith.
- Every scenario under `scenarios/` passes twice in the simulator with equal transcripts, and once live against a dev
  server (PostgreSQL).
- The headless client enters the world, sees a second client appear, walk and leave, takes a portal, is refused
  an impossible walk (`tp`), is moved to another channel, and finds itself at the saved place after a server restart.
- A recording made on a live server replays in the simulator with the same transcript.
- The budgets of this phase pass; their numbers are in `xtask/budgets.json` and the dossier.
- The spec in `docs/spec/world/`, `docs/spec/content/` and `docs/spec/toolkit/` lists every packet,
  rule and open question with its source.
- The owner walks, takes portals and changes channel with the real client (the live rung, in the `dev → main`
  review), and confirms the entry sequence draws the character and the map.

## Phase 1 open questions settled or moved

| Question | Here |
|---|---|
| Crate graph 1: how the simulator reaches the systems | `game` (D17) |
| Crate graph 2: where command registration lives | trait in `game-api`, front ends in `control` (D17) |
| Selection 4: starting position offset | 2.6, with map data |
| Sessions: *leaving* is only a removal | a real state until the final save (D22) |
| Dossier: the client while the stub world sends nothing | gone with 2.5–2.6 |
| Data 1, selection 5–6: starting values, items and skills, texts as content | Phase 3 (content platform) and the item and skill phases |
| PR #3 deferred tooling items (4) | 2.2 |

## Decisions

| # | Question | Answer |
|---|---|---|
| D16 | How is Phase 2 cut? | Three batches, each a pull request that makes sense alone: A world runtime and entering a map, B movement, portals and channels (chat left the phase: D31), C the agent toolkit. A first; then B and C side by side (one compiling agent each); C merges first, so B lands with its scenarios in Luau (2.13). *Brain proposal, for the owner's `dev → main` review.* |
| D17 | Crates of the runtime | New `shard` (strict engine), `runtime` (relaxed host), `game` (lists every system; `server` and `testkit` use it, so the simulator runs the real systems), `telemetry` (allocator, `unsafe` allowed), `scenario` (keeps `mlua` out of `testkit`); `game-api` gains `proto`; command registration in `game-api`, front ends in `control`; `systems/canary` removed. Reason: game crates stay deterministic and free of threads, the simulator and the host drive one core, a change to a system rebuilds only it, `game` and the binaries. Replaces "only `server` lists every system" (plan §5). *Brain proposal (contract: crate graph).* |
| D18 | Which maps does a shard own? | Every map instance of the channels assigned to it, channels round-robin over `world.shards` (default `min(channels, 2)`). Map changes stay in one thread; a channel change is a reconnect (`mz`), as in the game. Cross-shard transfer waits for instances (Phase 9). Reason: at 200 players a shard per one or two channels is far inside the 2 ms step budget, and nothing in this phase needs a transfer. *Brain proposal.* |
| D19 | Visibility and the spatial index | The audience is the map instance, as on the wire (reference server); invisible game masters are filtered. The spatial index comes in Phase 4 with its first consumer; every position change goes through one function so it slots in. Linked maps (the town and its sea twin hear each other) are the game's behaviour (*owner, 2026-12-04*): a map setting (`linked`, both ways), not code; the world's one audience function adds the linked map's base instance on the same channel, so every map broadcast (`in`, `out`, `mv`, `tp`, `rest`, `dir`, later chat) crosses, and invisible game masters stay hidden. *Brain proposal; linked maps: owner.* |
| D20 | Content file format before Phase 3 | TOML documents and the client's grid bytes; fixtures in TOML too (replaces "fixtures in YAML", plan §10.2: `toml` is already in the tree and every file people edit is TOML; the serde YAML crates are unmaintained or young forks). Phase 3 may change the format; the fields are settled here. *Brain proposal.* |
| D21 | Where portals come from | **Owner, 2026-12-04:** the owner provided the reference server's portal files and asked for our own data rather than its YAML. They are converted once with `tools/importer portals` into `NosVibeEMU-content/portals/`, which is the source from then on and is edited by hand; the YAML is not read again (the content repository's rule 5 has this exception). A missing coordinate in those files is 0 (they leave out zeros). Portals the content check refuses (18 of 492: maps the client does not have, unwalkable cells) are removed, the other IDs kept. |
| D22 | A re-login or channel move before the last save is durable | The session stays *leaving* until the world's final save answers; a login of the account waits for it (bounded); a channel move saves before `mz`. Reason: the next channel or login loads the character from the database. *Brain proposal.* |
| D23 | MCP implementation | Hand-written MCP over HTTP on `127.0.0.1` (JSON-RPC, JSON answers, a token), on `serde_json` and `httparse`; command names dotted, MCP tool names with `_` where a client refuses dots. Rejected: `rmcp` (proc-macros, `schemars`, framework). *Brain proposal (contract: dependencies).* |
| D24 | Luau runtime | `mlua` with `luau`, no macros, only in `scenario`. Not `vendored`: for Luau it changes nothing (the `luau` feature always builds Luau's VM and compiler from the C++ sources `luau0-src` carries) and would only add the sources of Lua 5.x and LuaJIT (`lua-src`, `luajit-src`); task 2.11 found this and builds without it. Its C++ build is measured in 2.11 and the budgets re-tuned by decision 0002's rule. *Brain proposal (contract: dependency).* |
| D25 | Where the recorder records | At the shard inbox, with `GameTime`: per shard a total order, so a recording replays exactly in the simulator. *Brain proposal.* |
| D26 | Budgets of this phase | The table "Budgets switched on": allocation-free hot paths and the simulator's size estimators on every pull request; RSS, step latency, start time and instruction counts nightly on the self-hosted runner; numbers at first measurement × 1.5 under the plan's ceilings. *Brain proposal.* |
| D27 | The entry sequence | Two ordered slot lists in `game-api` (world entry, map join) in the reference server's order; systems register per slot; slots without a system are left out or sent empty, settled on the live rung. *Brain proposal.* |
| D28 | What is saved, when | Position on base maps; on map change, periodically (spread), on exit, before a channel move, at shutdown; one save in flight per character, newest snapshot wins, version rule of plan §9. *Brain proposal.* |
| D29 | Stats in `stat`, `lev`, `sc` before Phase 4 | Stored HP and MP as both current and maximum, other values the reference server's for a level-1 character of the class without items; listed as an open question in `entry.md` until stat sheets exist. *Brain proposal.* |
| D30 | Where packets enter the world | The lobby's connection task keeps reading; lines go into a per-session bounded double buffer (the mirror of `net::Outbox`), the shard is woken on empty → non-empty; a full buffer disconnects. Reason: no allocation per packet, a flood bound per session, one wake per burst. *Brain proposal.* |
| D31 | Chat in Phase 2 | **Owner, 2026-12-04:** out of this phase; it returns with the social systems (plan §14, phase 7). The reference server's chat is custom, and ours must behave as the official servers do, so its chat code and rules are not a source for this system: the spec comes from the official game's behaviour. The `say` and `msg` packets of task 2.3 stay. |
| D32 | MCP in production | **Owner, 2026-12-04:** allowed ("the server won't be in production for the next years"). In production MCP and `server control` run every command but the development-only ones (`fixture.apply`, `packets.inject`, `time.*`), which are not registered there; MCP stays off unless configured, loopback only, with a token (`docs/spec/toolkit/commands.md` §4). |
| D33 | What the performance budgets are for | **Owner, 2026-12-04:** "the budgets are just the idea to keep the source performant. we should not fight for any 2us." The runtime budgets are regression alarms, not targets: the gates stay as set (first measurement × 1.5, decision 0002) and fail on a regression past them, but they are not tightened and no effort goes into winning microseconds below them. The instruction count stays an alarm beside the time (`docs/spec/toolkit/budgets.md`, open question 2 settled). |

Open for the owner: whether the client's own channel menu needs server support (checked on the live rung,
2.8). Decided: linked maps (D19), MCP in production (D32).
