# The world runtime: engine and simulator

The deterministic core every map, player and system runs in, as built in task 2.4. Code: `crates/world` (tables,
instances, timers, time, randomness, output), `crates/game-api` (what systems see), `crates/shard` (the shard core),
`crates/game` (the registry of every system), `crates/testkit/src/sim` (the simulator). The host with real threads and
the real clock is `runtime` (task 2.5); the entry sequence as the client sees it is `entry.md` (task 2.6).

Sources are named per rule: **plan** (`docs/plan/phase-2.md`, decision number), **reference server** (the working
server the owner provides; handler named in prose), **here** (a choice made in this task, with its reason).

## 1. Crates

| Crate | Holds | Source |
|---|---|---|
| `world` | players table, map instances and their lifecycle, `Timers`, `GameTime`, `Rng`, output buffers and audiences, `heap_bytes` estimators | plan D17 |
| `game-api` | `Ctx`, events, requests, timers of systems, entry slots, packet handlers by header, commands, content declarations | plan D17 |
| `shard` | inbox messages, dispatch, the step, engine timers, ticks, map changes, saves, fault containment | plan D17 |
| `game` | `SYSTEMS` (every system: `presence`, `movement`, `portals` so far) and `registry()` | plan D17 |
| `testkit::sim` | shards on one thread, virtual clock, fake sessions through the real codec, `SimStore`, transcripts, `run_twice` | plan 2.4 |

All five but `testkit` are strict (`docs/architecture/crate-graph.md`): no clock, no threads, no I/O, no hash order.
`world` gains one external dependency, `smallvec` (players of an instance inline up to 8), and may depend on `proto`
(output buffers hold packets already framed for the wire). `systems/canary` is gone (plan D5); `xtask buildtime`
measures `incremental_system`: a one-line change in the first system crate, or in `game` while there is none.

## 2. Tables and lifecycle (`world`)

- **Players** live in a slab with generational keys (`PlayerKey`): a key of a removed player never finds the player
  that reuses its slot. Lookups by `SessionId` and `CharacterId` are `BTreeMap`s. A character already in the world is
  refused (`WorldError::Duplicate`); the shard answers `Refused { Duplicate }`. *Here: a stale key must fail loudly,
  not reach another player.*
- **Location** is private to `Player` and changes only through `World` (`attach`, `move_player`, `detach`). Every
  change sets the save's dirty flag, so no system can move a player without it being saved. *Here.*
- **Map instances.** One base instance per `(channel, map)`, created on first join. Lifecycle:
  `Cold` (no instance) → `Active` (players on it) → `Warm` (empty, kept) → `Cold`. When the last player leaves, the
  instance turns warm with a new epoch and the shard schedules a wind-down timer `map_idle_seconds` later (content,
  world settings); the timer drops the instance only if it is still warm in the same epoch. A player who comes back
  in between makes it active again and the old timer does nothing. Fault recovery opens a **staging instance** of the safe map that is not
  its base instance (§6, "Faults"); it winds down like any other once its players leave. *Plan, "Maps": warm maps keep monsters and drops
  for a while; the reference server keeps base maps for ever, which is what a long idle time gives.*
- **Monsters, NPCs and ground items** (task 5.2, [`../monsters/entities.md`](../monsters/entities.md)) live per map
  instance, each kind in a slab whose keys carry the instance (`MonsterKey`, `NpcKey`, `GroundKey`), numbered for the
  client from one counter per instance (never reused while it lives), with the instance's **spatial index** (players
  too) and its **respawns due**; the instance owns them, so a dropped instance takes them along. An instance's
  monsters and NPCs come to life when it opens (`InstanceOpened`, before its first join), stay while it is warm and
  go when it winds down. Their cells change only through `World` (`move_monster`, `move_npc`), as the players'.
- **Mates** (task 6.4, [`../companions/entities.md`](../companions/entities.md)): a player's team members stand on its
  instance as a fourth slab (`MateKey`), numbered from the same counter and in the same spatial index; each names its
  record on its owner (`Player::companions`), which holds every saved value. They join after their owner's map join
  slots (`MapJoinSlot::Mates`, after `players`), leave with it (`LeftMap`), and `World::remove_player` takes any
  left.
  *Plan (phase 5, D81, D82, D84).*
- **Game master overrides** (D175, `docs/plan/commands.md`; `world::gm`): a speed, a size, a camera zoom and god
  mode that a game master's command puts on a player, in a side table of the world keyed by `PlayerKey`
  (`World::gm_overrides`), set and cleared per kind (`set_gm_override`, which refuses a key not in the world, and
  `clear_gm_override`); the entry goes with its last override. Never saved; kept across map changes on the shard;
  `World::remove_player` drops them, so a logout or a channel move (the player leaves this shard's world) ends them.
  The table only holds values: the systems that own each meaning read them (tasks C.2, C.3). The player row carries
  nothing (`player_entity_bytes`); `gm_override_bytes` reports one entry (`../toolkit/budgets.md`). *Plan D175;
  here (task C.0): a channel move ends them like a logout, see §8.*
- **Timers** are a binary heap ordered by `(deadline, sequence)`: equal deadlines run in scheduling order. Cancelling
  is lazy; the heap is rebuilt when stale entries outnumber live ones by more than 64. *Here: determinism needs a
  total order.*
- **Time** is `GameTime`, milliseconds since the shard started, given by the host (real clock) or the simulator
  (virtual clock). Game crates never read a clock.
- **Randomness** is `Rng` (xoshiro256**, seeded through SplitMix64; `below` is Lemire's unbiased method). Each shard
  gets `Rng::for_shard(seed, index)`. Test vectors in `crates/world/tests/rng.rs` were computed independently.
- **Random walkable cell**: 64 random draws, then one of the walkable cells drawn by number; `None` at once when the
  map has no walkable cell. A grid counts its walkable cells, and its open ones (below), per row when it is made, so
  the draw by number reads one row (`Grid::nth_walkable`, `Grid::nth_open`). *Here: the count bounds the search: a
  reload that blocks a whole large map under many players costs a few reads per player (council P3A).*
- **Random position** (`random_open_cell`): the same search for a cell whose 3×3 neighbourhood is walkable (a cell
  outside the grid counts as blocked, `Grid::is_open`); a random walkable cell when no cell has that room. *Reference server: a map's
  random position draws among the cells it can "walk around" (the cell and its eight neighbours walkable); on a map
  with none its draw fails, the fallback is ours.* Placement and a map change without a cell use it.

## 3. Output

- A packet goes to an `Audience`: one player, a map instance, a map instance except one player, or the whole shard.
- A broadcast is encoded **once per codepage** used by the audience (once for all when it is ASCII), framed with
  `proto::channel::encode_server_packet`, then copied into each session's buffer in the audience's order (a map's
  players in arrival order), whatever their codepages. *Plan, "Output": no per-recipient encoding; here for the order:
  the flush order follows who got output first, so it must not depend on the clients' languages.*
- Each session buffer holds at most `OUTPUT_LIMIT` (256 KiB). A packet that does not fit is dropped and the flush
  reports `overflowed`; the shard then disconnects the session with `OutputOverflow`. After a quiet step a buffer
  shrinks back to `OUTPUT_KEEP` (4 KiB), at most `OUTPUT_SHRINKS_PER_FLUSH` (8) buffers per flush, the rest in the
  next flushes. *Here: a client that does not read must not grow the shard's memory.*
- `flush` hands each session's bytes to the host in the order the sessions first got output this step.

## 4. What systems see (`game-api`)

- **Registration.** `RegistryBuilder::add(name, register)` per system; `register` gets a `Registrar` and declares:
  the content it reads (one declaration type made by `content::declare_reads!`, `r.reads::<Reads>()`, with its own
  policy per part) and the reconciler of each part it declares `Reconcile` (`r.reconcile`), packet handlers by
  header, world entry and map join slot contributors, event subscribers, ticks, commands, and at most one placement
  rule. Handlers are plain `fn` pointers (no generics across crates, `AGENTS.md` §6). `build` refuses every conflict
  at once (`RegistryErrors`): two systems with one name, a header taken twice or not a header, a slot filled twice, a
  command name taken twice or malformed, two placement rules, two declarations in one system, a `Reconcile` part
  without its reconciler or a reconciler without its `Reconcile` part. The engine (`"engine"`) declares what it reads
  itself (`EngineReads`); its reconcilers are the shard's ([`../content/reload.md`](../content/reload.md) §3, §5).
- **`Ctx`** gives the time, the content through the parts the system declared (`view::<Reads>()`; a view of another
  type is a fault; pins: `pin`, `view_pinned`, `unpin`), the world to read, a player's row to change (`player_mut`: direction, flags,
  last walk, last rest, ...), a move to another cell of the player's map (`move_player`: walkable cells only; it
  marks the player for saving), the shard's `Rng`, `send`/`broadcast` of packets or text, `emit` of events, `request` of engine
  actions, and `schedule`/`cancel` of system timers (each timer carries the system that scheduled it). **Systems
  ask, the engine does:** no handler gets the world mutably, so putting players in or out of the world or a map,
  opening, evicting or winding down map instances, and the flush stay the engine's. *Plan D17; here: a system that
  could attach or remove players directly would bypass the sequences of §6 (saves, events, fault scopes).* Through
  `player_mut` a handler changes the systems' state of the row only (its public fields: name, looks, levels, points,
  speed, direction, flags, last walk). The engine's part is private and read through getters: the identity
  (character, account, session, role, channel, codepage), which the world indexes and the host routes by, the save
  state, which the save and exit sequences keep, and the time it last entered a map; the engine changes them through
  `World` (`save_state_mut`, `entered_map`), which no handler reaches. *Ours: a handler that changed the session
  would break the session index and the exit; settles open question 10.*
- **Events**: `EnteredWorld`, `JoinedMap`, `LeftMap { from }`, `LeavingWorld`, `Linked`; the item events systems emit
  (`Equipped { slot }`, `TakenOff { slot }`, `ItemChanged { instance }`, `TattooChanged`, `LevelChanged`:
  `docs/spec/items/equipment.md` §5). Subscribers run in registration order; a player's event runs in the fault scope
  of the instance it stands on.
- **Requests**: `ChangeMap { map, cell }`, `RejoinMap`, `RefreshEntities { instance }`, `Save`, `Disconnect
  { reason }`, `MoveChannel { channel }`. Systems ask; the engine does, so map changes and saves follow one sequence.
- **Packet handlers** get the line after the header; `decode::<P>` reads it with the real codec. `Err(Malformed)` and
  `Err(NotNow)` are counted and otherwise ignored. *Reference server: its packet handlers drop packets they cannot
  parse or that do not apply now, without an answer.* An unknown header is counted and ignored the same way.
- **Commands** have a name, aliases for the `$` line, a summary, parameters, an `Access { role, changes_state }`, a
  `Reach` (every shard, or the one that holds the target) and a handler that returns the answer as JSON text or a
  `CommandError`; the handler reads keyed arguments (`Args`). A player below the role gets `Forbidden`; the operator
  (console, MCP) passes every check. The front ends and the rules are in
  [`../toolkit/commands.md`](../toolkit/commands.md). A handler whose requests decide its answer (a map change, which
  a fault while joining turns into a move to the safe place) leaves a function with `Ctx::answer_when_settled`: the
  engine runs the handler's requests and the events they raise, then that function, which gets the handler's answer
  and reads the world as the requests left it; its answer is the command's. *Here (council J7): systems ask, the
  engine does, so only the engine knows when the request ran.*

## 5. Entry slots (plan D27)

Two fixed lists of slots, sent in the reference server's order whatever order systems registered in. A slot no
system fills sends nothing.

- **World entry** (once per login, before the first map join): skill list, time-space records, reputation, passive
  effects, titles, view range, inventory extensions, static bonuses, miniland, faction, chat notice, companions,
  inventory, gold, rankings, specialist points, family, quick list. *Reference server: character load event handler
  (the packets it sends before the initial map join).*
- **Map join** (to the joiner, on every map change): character info, character mode, equipment, level, stats, `at`,
  family id, condition, title, equipment look, map name, stat sheet, time-space progress, fairy, mini-pet, constant
  effects, zoom, party, act 6, map objects, portals, players, mates, monsters, ground items, NPCs. *Reference server: join
  map event handler (what it sends the joiner: the players present before the map's entity packets, which go
  portals, monsters, drops, NPCs; the portals stay before the players here, Phase 2's order).*

Which slots are filled in Phase 2, and why the others are left out rather than sent empty, is in
[`entry.md`](entry.md) §2–3.

**Entity slots** (`MapJoinSlot::is_entity`): `portals`, `mates`, `monsters`, `ground items` and `npcs` draw things of the map,
not the joiner or the other players; they are the slots the entity refresh (§6) sends again after a `mapclear`.
*Reference server: a map's entity packets (portals, monsters, drops, NPCs), which its map clear sends again.*

## 6. The shard (`shard`)

### Messages

Inbound: `Enter { session, account, role, character, save_floor, channel, region }`, `Packets { session }` (lines are taken from
the host's per-session queue, `PacketQueues`), `Exit { session }`, `Command { id, name, args, caller }`,
`SaveDone { character, version, result }`, `Shutdown`, `Commit { content, diff }` (a new content version:
[`../content/reload.md`](../content/reload.md) §4). Outbound: `Save { character, snapshot, version }`,
`Refused`, `Disconnect`, `Left { final_save }`, `ChannelMove { after_save }`, `Reply`, `Fault`, `Stopped`.
*Plan, "Shards and messages".*

### The step

The host calls, in order: `handle` for each message (with the time), `run_reconciles` (at most 256 items of a
commit's reconcile work: [`../content/reload.md`](../content/reload.md) §4), `run_due_timers` (engine and system timers in
deadline order, the engine's first on a tie), `tick_active_maps` every `tick_ms` (default 100; only active instances,
which the world keeps in a list in key order, each checked again before every handler since an earlier tick may have
emptied or dropped it; only when some system has a tick handler; a shard that fell behind skips missed ticks instead
of running a burst), `flush_output`, `drain_outbound`. `next_deadline` tells it when to wake (now, while reconcile work waits). One message's handlers, then everything they queued (events first, then requests, in order) runs before the next message. *Plan,
"Shards and messages".*

Budgets: at most 4096 events and requests settle per message and 4096 timers fire per step; the rest is dropped (a
settle overrun) or left for the next step (timers), and a settle overrun is reported as a fault. *Here: a loop between
systems must not stall the shard.*

### Sequences

- **Enter.** A channel the shard does not own → `Refused { WrongShard }`; a character already in → `Refused
  { Duplicate }`. Otherwise: the player is added with the base speed of its class (content), placed, sent the world
  entry slots, joins its map, `EnteredWorld` is raised (also when the join failed but fault recovery put it on the
  safe place: it stands on a map either way), and its first periodic save is scheduled. Its save versions are
  numbered above the stored version and above `save_floor` (the versions an older session of the character still
  had in flight, saves.md §5).
- **Placement.** A placement system may choose the cell (`Arrival { map, cell, never_saved }`). Without one, or when
  its choice is not a walkable cell: the stored cell if walkable; else a random position of the stored map; else
  the safe place (content, world settings). *Reference server: character load event handler (a blocked stored cell
  becomes a random walkable cell of the map).* `never_saved` is the stored version being 0, never the floor: a new
  character whose first save is still in flight at a takeover starts around the start point again. A player that
  stands where it was saved once its map join is done (judged after the join: a join handler may move it) is not dirty, but only a saved character (a new one is saved by its first periodic save even
  on its creation cell) whose row was read with no newer version in flight (`save_floor` not above the stored
  version: otherwise the database may hold a later place than the row).
- **Join.** Open the base instance (a new one raises `InstanceOpened` first, so its monsters and NPCs stand there
  before anyone joins; a fault there drops it, and the player joins a bare instance of the map opened again: the map
  without its monsters rather than no map), attach, reset the map-change time and the last walk, run the map join
  slots, raise `JoinedMap`. Fault recovery's staging instance raises `InstanceOpened` too.
- **Leave.** Detach; a warm instance gets its wind-down timer; raise `LeftMap { from }`.
- **Change map** (request). A missing map, a blocked cell or a player who stands nowhere is counted as stale and
  ignored. No cell means a random position. Leave, join, then save.
- **Rejoin map** (request `RejoinMap`; Phase 3, for a reload's grid reconciler). The map change to the player's own
  map, on the instance it stands on (a player on a staging instance stays apart from the others): leave, join that
  instance again (the whole map join, so the client draws the map anew), then save. It lands on its cell when that is
  still walkable, else on the nearest walkable cell at most 32 steps away (`world::nearest_walkable_cell`: rings of
  growing distance over every cell, walls included; in a ring the closest in straight line, then the lower row, then
  the lower column), else on a random position of the map (`random_open_cell`; `world::landing_cell` is the three,
  and answers at once for a grid with no walkable cell, so the grid reconciler's landing and the rejoin's cost one
  search per player between them); a map that is gone, or has no walkable cell, sends it to the safe place instead (a map change there, to the safe
  map's own instance). A player that stands nowhere is counted as stale. Neither the rejoin nor its fallback to the
  safe place starts the portal cooldown again (the time of the last map change stays): a reload is not the player's
  action (*brain, 2026-12-04*; a teleport and a portal start it). The leave of the instance's last player
  schedules its wind-down and the join cancels it, so the instance stays active. *Here (`docs/plan/phase-3.md`, D41):
  `at` tells the client which map to draw, so a changed grid or client map is drawn only through a map change; the
  map change to one's own map exists (`player.teleport <map> <x> <y>`: reference server, a teleport with a map and a
  cell changes map even to the same map). `player.teleport`'s forms stay the reference server's (a `<map>` without
  a cell draws a random position); the rejoin and its map change share the engine's leave, join and save.*
- **Refresh entities** (request `RefreshEntities { instance }`; Phase 3, for the portals' reconciler). `mapclear` to
  the instance alone, then, player by player in the instance's order, every entity slot (§5), each in the instance's
  fault scope. Nobody moves, nothing is saved. A fault ends it (the instance is dropped and its players join the safe
  map with the whole join sequence, as any fault); an instance that is gone is counted as stale. *Reference server:
  its map clear extension (map clear to the instance, then every entity of the map again; no player is sent again),
  which its portal removal calls ([`packets.md`](packets.md), `mapclear`).*
- **Exit.** Cancel the player's periodic save timer, save while still on the map, leave, raise `LeavingWorld`,
  remove, send `Left { final_save }`: the version of that save, or, when there was nothing new to save, the newest
  save still unanswered (a map change's or a periodic save in flight holds the last change, so the leave waits for
  it; D22, saves.md §5). *Reference
  server: character save on disconnect handler (leave groups and activities, then save).*
- **Move channel** (request). Save, then `ChannelMove { after_save }` (that save, or the newest one unanswered); the
  host moves the session once that save is written ([`channels.md`](channels.md) §1).

### Content reload

A commit switches the shard to the new version at once and queues the reconcilers' work, run within a budget per step
in each instance's fault scope; the dry run's impact, the checkers and the pin table are the shard's too
([`../content/reload.md`](../content/reload.md) §4–5).

### Saves (plan D28)

- A save is sent when the items, tattoos or item events changed, or the player stands on a **base** map and is
  dirty (moved), or stands on a cell the current grid blocks (a commit blocked it before its grid reconcile moved the player): a save never writes a blocked cell. It
  takes the place the reconcile would land the player on, in its order, without a draw: the nearest walkable cell at
  most 32 steps away, else the grid's first open cell, row after row (`world::first_open_cell`: the rows' counts give
  it; its first walkable cell when none is open), else the safe place (map and cell); even for a player who has not
  moved since its last save. The snapshot is the map and cell. *Here (council P3B r2, W4): a save draws nothing
  from the shard's generator, so the reconcile's random position is the first one.* The version goes up by one per save, and the store refuses a version that is not newer. *Here: a
  save from an instance map would put the character back into a map that is gone; a stored blocked cell would make
  the next entry draw a random place (PR #9 review).* Off a base map (or on no map) only the position is not saved:
  the snapshot holds the place of the last snapshot sent (the stored one at entry), and the dirty flag stays set
  for the next save on a base map (council P4B, Y5).
- The dirty flag clears when a save on a base map is sent; `SaveDone` with an error sets it again and marks the items changed, so the next save retries.
  The shard tracks the highest version sent and the highest answered (durable, replaced or failed alike), so a
  failed save never leaves a leave waiting. `SaveDone` Ok carries the version the state is stored under: above the
  one sent when the host's worker had to write it over an older session's later save (saves.md §5); the next save
  is numbered above it.
- Periodic saves: every `save_interval_seconds` (content); the first at a random point within the first interval so
  that players who entered together do not save together. *Reference server: its character manager saves every 60 s
  by default; the spread is a choice here.*
- A map change and the exit save at once.

### Faults

- Every call of system code runs under `catch_unwind` with the map instance it concerns as its scope. What the call
  does through `Ctx` is staged until it returns: events and requests it queued, timers it scheduled or cancelled,
  output it wrote. On a panic all of that is dropped (changes it made to a player's row stay), a `Fault` report goes
  out (system, what it was doing, message, map and channel, players moved), the instance is dropped, and its players
  join a fresh instance of the safe place opened for them alone (not the safe map's base instance: the players
  already there never share a failure of the recovery). A fault in a system timer is reported under the system that
  scheduled it.
- A fault while players are being moved to safety (the fresh instance failed) disconnects the evacuees on it with
  `Fault`, and the evacuees not moved yet are disconnected instead of being sent into it, so recovery always ends and
  touches no one else. *Here.*
- A fault with no map instance (world entry slot, placement, a command, a timer without one) is reported; the call's
  effect is lost and nothing else changes. A failed world entry slot is skipped.
- `Shutdown` disconnects every player (`Shutdown`) and exits it (with its final save), then sends `Stopped`; later
  messages are ignored except `SaveDone`. A stopped shard runs no timer and no tick and has no deadline, so nothing
  wakes it (the wind-down timers of the maps its players left stay unfired).
*Plan, "Faults": one bad map must not take the shard down.*

## 7. The simulator (`testkit::sim`)

- Every shard of the configuration runs on the test's thread; channels are assigned to shards round-robin, as the
  host does. Time is virtual: `advance(ms)` runs every timer and tick due on the way, in deadline order.
- Each client is a `FakeSession`: lines go through the real client encoder (packet numbers, session cipher) and the
  server's channel decoder; output goes through the client's decoder in the client's codepage (from its region).
  Text a codepage cannot hold arrives as `?`, as on a real client. A line the server's decoder refuses ends the
  connection, as on the wire: the lines of the batch accepted before it reach the world, then the client closes and
  its exit follows, and `send` returns the codec error.
- Saves go to `SimStore`, an in-memory store with the version rule; `SaveDone` comes back the next step. A test can
  carry the store into a new simulator to check a restart.
- `Transcript` records every line in and out with the virtual time and session; `render` gives
  `[    s.mmm] #n > text`. `run_twice(make, scenario)` runs a scenario on two fresh simulators and returns the first
  line where the transcripts differ.
- `Simulator::with_game` runs the registry of `game`, so the simulator runs the real systems (plan D17).

## 8. Open questions

1. **Tracing in strict crates.** Faults and stale requests are counted in `ShardStats` and reported as messages; no
   `tracing` call happens inside the shard. Should the host log them, or should strict crates get `tracing`?
2. *Settled* (task 2.10, [`../toolkit/commands.md`](../toolkit/commands.md)): **command answers** are one JSON value as
   text; the handler type is unchanged.
3. **Saves in the simulator** use `SimStore`, not `persistence`. After task 2.2 the simulator could save through the
   memory backend of `persistence`, at the cost of an edge from `testkit` that it already has.
4. *Settled* ([`saves.md`](saves.md) §6: such a panic poisons its shard). **No catch-all around a whole message.** Each system call is contained; a panic inside the engine itself (not in
   system code) would still unwind out of `handle`. The host (2.5) should decide whether to contain that too.
5. **Packets from a player who stands nowhere** (between leave and join) reach handlers; handlers answer `NotNow`.
   Should the engine drop them instead?
6. **Instance maps** (time-spaces, raids) are not modelled: only base instances exist. Saves already keep the last
   base-map place off them (Y5). *Settled for linked maps* (owner, 2026-12-04): a map setting (`linked`), read by the world's audience
   function; only base instances are linked ([`visibility.md`](visibility.md) §1).
7. *Settled:* **Slots that need an empty form** (the client may expect a packet even when there is nothing in it):
   none in Phase 2; slots without a system are left out ([`entry.md`](entry.md) §3), to be confirmed on the live rung
   (`entry.md` open question 1).
8. *Settled:* **`crates/systems/*` workspace glob.** Cargo refuses a glob that matches nothing, so the members list
   had no systems glob until the first system crate (`presence`, task 2.6) added it back.
9. **The `runtime` row** of the crate graph was added here, ahead of the crate (task 2.5), with the edges of D17
   except `telemetry`, which joins when that crate exists.
10. *Settled:* **Identity fields through `player_mut`.** The engine's fields of `Player` are private with getters
    (§4), so a handler cannot change them.
11. **Game master overrides across a channel move** (D175): the plan keeps them across map changes and ends them
    when the character leaves the world; a channel move takes the player out of one shard's world into another's,
    so today it ends them. Whether a game master expects a `$speed` to survive `$changechannel` (the reference server
    keeps its custom speed on the player until `$speed` alone, its channel change being a reconnect) is open; carrying
    them would need the move's hand-over to take them along.
