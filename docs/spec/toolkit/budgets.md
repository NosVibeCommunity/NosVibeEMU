# Budgets: memory, allocations, latency

The performance and memory budgets of plan §11 for Phase 2, how each is measured, and where it runs. Task 2.12. Code:
`crates/telemetry` (allocator, histograms, resident size), `crates/runtime/src/metrics.rs` and `commands/metrics.rs`
(step times, `metrics`, `memory`), `crates/testkit/src/budgets.rs` (the step harness), `crates/testkit/src/swarm.rs`
(the bots), `crates/testkit/tests/cases/budgets.rs` and `crates/server/tests/cases/budgets.rs` (the measurements),
`xtask/src/measure.rs` (`xtask mem`, `xtask bench`), `xtask/budgets.json` (the numbers).

Sources: **plan** (`docs/plan/phase-2.md`, "Budgets switched on", D26; plan §11), **0002** (decision 0002's rule:
first measurement × 1.5, never above the plan's ceiling), **here** (a choice made in this task).

## 1. The numbers

`xtask/budgets.json` has two sections: `build` (decision 0002's build times, read by `xtask buildtime`) and `runtime`
(these). Names carry their unit. First measurement 2026-12-04 on the agent machine (Ryzen 5 5600X, WSL2), release
build for the live and timed ones, the synthetic content.

| Budget (`runtime` key) | Ceiling (plan) | First measurement | Budget | Measured by | Runs |
|---|---|---|---|---|---|
| `inbound_packet_allocations` (per packet) | 0 | 0 | 0 | counting allocator around shard steps (§3) | every pull request |
| `mv_broadcast_allocations` (per broadcast to 9) | 0 | 0 | 0 | the same, `mv` from the bench system (§3) | every pull request |
| allocations per `walk` | 0 | **not measured: needs batch B** | — | the same harness, `walk` with movement | every pull request, once batch B joins |
| `player_entity_bytes` | 1024 | 176 | 264 | `World::player_bytes` | every pull request |
| `map_instance_bytes` (100 players, no monsters) | 16384 | 1128 | 1692 | `World::instance_bytes` | every pull request |
| `cold_map_bytes` | 0 beyond the grid | 0 | 0 | `World::heap_bytes` of a shard nobody visited | every pull request |
| `idle_out_residue_bytes` | back to baseline | 0 | 0 | §5 | every pull request |
| `idle_session_bytes` | 32768 | 28224 | 32768 (ceiling) | allocator delta over 100 bots, live (§6) | nightly (`xtask mem`) |
| `idle_server_rss_bytes` (1 channel) | 125829120 | 9609216 | 14413824 | `VmRSS`, live | nightly (`xtask mem`) |
| `extra_channel_rss_bytes` | 5242880 | 63488 | 95232 | `VmRSS` with 3 channels minus 1, halved | nightly (`xtask mem`) |
| `start_ms` | 2000 | 51 | 77 | spawn to the login port accepting | nightly (`xtask mem`) |
| `packet_dispatch_ns` | 2000 | 325 | 488 | wall time of one walk-shaped packet through the shard (§4) | nightly (`xtask bench`) |
| `step_p99_ns` (100 bots, 2 actions/s each) | 2000000 | 57343 | 86015 | `metrics` after the swarm (§7) | nightly (`xtask bench`) |

*Here:* the idle session sits at 86 % of its ceiling: the ceiling is its budget (0002 never goes above it). Its bulk
is the connection's buffers (lobby, `net` queues, the decoder), not the world's entity (176 B); worth a look before
Phase 4 adds per-session state. The extra channel's RSS is a few pages and noisy at this size (a second run measured
0): it says the cost is far under 5 MB, not its exact value.

## 2. What runs where

- **Every pull request**: the tests in `crates/testkit/tests/cases/budgets.rs` (not ignored). They are part of
  `xtask check`'s `nextest`, and each checks its number against `xtask/budgets.json` (`testkit::budgets::check`).
  `xtask mem --sim` runs them alone and prints the numbers beside their budgets. *Plan.*
- **Nightly** (`.github/workflows/budgets.yml`, the self-hosted runner, after the nightly check): `xtask mem` (the
  simulator's again, then `crates/server/tests/cases/budgets.rs::memory`, release) and `xtask bench`
  (`bench_packet_dispatch` and `server … budgets::step`, release). These need PostgreSQL (`persistence::scratch`) and
  start the `server` binary on free loopback ports. *Plan.*
- Each measuring test writes its numbers, one file each, to the folder `NOSVIBE_MEASUREMENTS` names; `xtask` sets it
  to `target/budgets/<run>/`, prints every number (with "reported only" for those without a budget: step count,
  swarm actions, enter p99…), and fails when a budgeted number is over or missing. *Here.*
- `NOSVIBE_FULL_CONTENT`, when set, points the live tests at a content checkout (plan §13.2: full content only on the
  self-hosted runner). Not set yet; the full-content numbers are an open question (§8).

## 3. Allocations on the hot paths

- `telemetry::CountingAllocator` wraps the system allocator: per thread, in `const` thread-locals (no atomics, no
  contention), allocations and bytes, a reallocation counted as one allocation and one free; per role (`shard`,
  `network`, `other`), in relaxed atomics on their own cache lines. A test binary installs it with
  `#[global_allocator]`; `testkit`'s does, and the `server` binary does (two thread-local updates and two atomic
  additions per allocation, on paths that allocate rarely by design). The shard threads name themselves `shard`, the
  network runtime's workers `network`. *Plan §11: "per-subsystem byte counters".*
- `testkit::budgets::StepBench` drives one shard with the game's systems as the host does: `handle(Packets)`, due
  timers, ticks, flush, take of the messages; no transcript, no codec, so only the shard's work is counted. It warms up
  past one save interval (every player's first periodic save fires once: the timers' free list grows once) and 100
  steps, then counts 1000 steps on the calling thread. *Here: found that the first timer to fire grows the timers'
  free list (16 bytes, once): a warm-up, not a per-packet cost.*
- `inbound_packet_allocations`: `walk` lines, which no system handles on this branch: the inbound queue swap, the
  header lookup, the counters.
- `mv_broadcast_allocations`: the bench system (`testkit::budgets::bench_system`) answers `bench_mv <x> <y> <check>
  <speed>` like movement answers `walk`: the player moves and `mv` (the real `packets::movement::Moved`) goes to the
  nine others of the map, written once and appended per session. It measures the engine's parse, dispatch and
  broadcast path; movement's own `walk` (its checks) is measured on the same harness when batch B joins.

## 4. Time of one packet

`bench_packet_dispatch` (ignored; `xtask bench`, release): 10 000 warm steps, then 200 000 steps of one `bench_mv`
each, mean wall time per step: queue, parse, dispatch, move, `mv` to nine, flush. The plan asks for an instruction
count of the `walk` path (`iai-callgrind`); it needs valgrind, which this machine does not have, so the dependency is
not added and the budget is a time under the same ceiling. *Here; open question 2.*

## 5. Maps idle out

The simulator with 5 channels on one shard: 20 characters, one per map of the synthetic content per channel, enter
(20 instances warm), leave, and the virtual clock passes the idle time plus a second: every instance is dropped. The
cycle runs twice; the world's `heap_bytes()` after the second equals the first (tables keep their capacity for the
next visitors: a one-time cost, not per map). *Plan: "bots warm 20 maps, leave, virtual time advances".*

## 6. Memory, live

- `idle_server_rss_bytes`: `memory`'s `resident_bytes` one second after start, 1 channel, no player.
- `extra_channel_rss_bytes`: the same with 3 channels (2 shard threads), minus the first, halved; floored at 0.
- `idle_session_bytes`: one warm-up bot enters first (the map instance, tables), then the allocator's `live_bytes`
  (every role) before and two seconds after 100 more bots are in the world idle; the difference over 100. It counts
  everything a session holds: the lobby's session, the connection's queues and decoder, the world's entity.
- `start_ms`: from spawning `server run` to its login port accepting a connection (content loaded, database
  migrated, shards started).

## 7. Step time and the swarm

- **Step**: everything a shard thread does between two waits on its inbox: the messages (at most the budget), due
  timers and ticks, the flush, what the step asked of the host. The wait is not part of it. Each step's wall time goes
  into a `telemetry::Histogram` (log-linear buckets, 8 per power of two: a percentile is at most 12.5 % above the
  true value; recording allocates nothing).
- `metrics` answers per shard thread since its start or `metrics.reset`; `memory` the allocator, resident size,
  grids and world estimators (`commands.md` §7).
- **Swarm** (`testkit::swarm`): bots sign in with existing accounts, enter a channel, create a character when the
  account has none, enter the world and read everything; between `Swarm::enter` and `Swarm::leave`, `Swarm::act`
  makes each do what its `Behaviour` says once per period, spread over the period by bot number. `Idle` and `Walker`
  (two cells, back and forth) exist.
- `step_p99_ns`: 100 bots (fixtures on the town), `metrics.reset` after they entered, then `Walker` every 500 ms for
  10 s. **On this branch the walks are packets no system handles** (movement is batch B): the number measures 100
  sessions' inbound traffic and presence, not checked walks and `mv` to 99 others. It is re-measured, and its budget
  re-set by 0002's rule, once batch B joins. *Plan; brief: "do not fake numbers".*

## 8. Open questions

1. The full-content numbers (idle RSS with every map, start time): the runner's content checkout is not configured
   yet (`NOSVIBE_FULL_CONTENT`).
2. Instruction counts of the `walk` path (`iai-callgrind`) need valgrind on the self-hosted runner; until then the
   time of one packet stands in.
3. The walking budgets (allocations per `walk`, step p99 with 100 walking bots) are measured once batch B is merged.
4. Timed numbers depend on the machine's load (another build in the other slot): the nightly runs alone at night; a
   noisy night may need a re-run before a budget is called broken.
