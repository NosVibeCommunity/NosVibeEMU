# NosVibeEMU: rules for contributors and their agents

A game server emulator for the NosTale client, written in Rust from scratch: one process, every piece of state owned
by one thread, all tunable game data live-reloadable.

## 1. Hard rules

1. **Behaviour comes from the game.** Packets, protocol flows, ciphers, game rules and edge cases are checked against
   the official game and against a working server for the same client ("the reference server" in specs and code).
   Behaviour is studied there; code is written here, to this repository's architecture (ownership per shard, typed
   IDs, data-driven content, no allocations on hot paths, tests, docs). No other emulator's code is copied, and no
   emulator is named anywhere in this repository.
2. **Short spec alongside the code.** Each system has a short spec in `docs/spec/<system>/`: packets, rules, edge
   cases and open questions, each rule with its source (the reference server, the game, or evidence in `evidence/`).
   Write it with the code. Do not guess what no source settles: write it down as an open question.
3. **No game data, assets or secrets here.** Game data lives in a separate content repository. Tests use the small
   hand-written synthetic content set (`synthetic-content/`).
4. **Contracts are flagged.** New external dependencies and changes to `ids`, `proto`, `game-api`, migrations and CI
   go in their own commits and are listed under "Contract changes" in the pull request description.
5. **No `unsafe`** outside `proto` and low-level telemetry.
6. **Game crates are deterministic** (`rules`, `effects`, `world`, `game-api`, `shard`, `game`, `systems/*`): no wall
   clock, no global randomness, no I/O. Time and randomness come from the context. Use fixed-order collections.
7. **Only permissive dependencies** (MIT, Apache-2.0, BSD, ISC, Zlib and similar), `default-features = false`.
   `deny.toml` rejects GPL, LGPL and AGPL.

## 2. Layout

| Crate | Purpose |
|---|---|
| `ids` | typed IDs; no dependencies |
| `proto` | framing, ciphers, codepages, packet traits; `no_std` + `alloc` |
| `proto-derive` | `#[derive(Packet)]` |
| `packets` | every packet, one module per domain |
| `content` | loading, validation, versioned store, live reload; re-exports `content-kinds`, so other crates name every kind through `content` |
| `content-kinds` | the kinds and their schema, tables, grids, problems, reload parts |
| `effects` | the `Effect` model and decoders from raw data |
| `rules` | pure formulas, stat sheets, the damage pipeline |
| `world` | maps, shards, timers, spatial index, pathfinding, entity tables, reconcile framework |
| `game-api` | what systems see: context, events, registration |
| `shard` | the deterministic shard core: inbox messages, dispatch, timers and ticks, map changes, fault containment |
| `systems/*` | one crate per game system |
| `game` | lists every system and builds the registry; `server` and `testkit` reach the systems through it |
| `net` | listeners, connections, framing and ciphers on the wire, output queues, rate limits |
| `lobby` | everything before the world: sessions, login, channel handshake, character screen |
| `persistence` | `sqlx`, migrations, write-behind; the only place with queries |
| `control` | admin command front ends, MCP, metrics |
| `telemetry` | the counting allocator, byte counters per thread role, step histograms; `unsafe` allowed |
| `runtime` | the host: shard threads, inbound queues, the clock, output flush, write-behind saves |
| `server` | composition and the binary |
| `testkit` | simulator, headless client, replay of recordings, the swarm, the budget measurements |
| `scenario` | the Luau scenario runner and its binary (`mlua` lives only here) |
| `tools/damage-lab`, `tools/importer` | formula lab; reads a user's own client files into the content format |

Dependency rules (`xtask deps-check` enforces them; `docs/architecture/crate-graph.md`):

- `systems/*` may depend on `game-api`, `rules`, `effects`, `content`, `packets`, `ids`. Never on another system, `net`,
  `persistence`, `tokio` or `sqlx`. Systems talk through events and the traits in `game-api`.
- Handlers, commands and reconcilers register from inside their own crate.
- Live state holds IDs, never copies of definitions. Every system declares the content kinds it reads and a reload
  policy for each (`ReadAtUse`, `Reconcile`, `Pin`).

## 3. Commands

Do not invent commands that are not listed here. Every `xtask` command that builds first takes one of two machine-wide
build slots (lock files in `/var/lib/nosvibe/build-slots` when present, else under `~/.cache/nosvibe/build-slots`; it
says so when it has to wait) and sets `CARGO_BUILD_JOBS` for its cargo processes.

| Command | What it does |
|---|---|
| `cargo xtask check` | fmt, clippy (`-D warnings`), deps-check, deny, hakari, nextest on the whole workspace, `damage-lab check` on the recorded evidence |
| `cargo xtask check --affected [--base <ref>]` | the same, with clippy and tests only for the crates changed since the merge base with `<ref>` (default `origin/dev`) and their dependents |
| `cargo xtask deps-check` | the crate graph and lint policy of `docs/architecture/crate-graph.md` |
| `cargo xtask verify` | the full ladder; prints the evidence block and writes it to `target/evidence.md` |
| `cargo xtask buildtime [--check] [--compare-jobs]` | build times of the committed `HEAD`, measured in two temporary worktrees, into `target/buildtime.json`, plus sccache hits across the two; `--check` enforces `xtask/budgets.json` and the hits; `--compare-jobs` adds a clean build at 3 jobs |
| `cargo run -p scenario -- run [<scripts or folders>] [--bless]` | the Luau scenarios (default `scenarios/`) twice each in the simulator, the transcripts equal and equal to the golden files; `--bless` rewrites the golden files (review the diff) (`docs/spec/toolkit/scenarios.md`) |
| `cargo run -p scenario -- run [<scripts or folders>] --live <login addr> --mcp <addr>` | the same scenarios once against a running dev server (development mode, token in `NOSVIBE_CONTROL_TOKEN`); `--scratch <server binary>` starts a scratch dev server for them instead |
| `cargo run -p scenario -- replay <recording> [--content <folder>]` | replays a shard's recording (`record.start` / `record.stop`) in the simulator: 0 when it does what the recording says, 1 with the first differing event, 2 when it cannot run (`docs/spec/toolkit/recorder.md`) |
| `cargo run -p scenario -- api [--check]` | writes `scenarios/api.d.luau` and `docs/spec/toolkit/scenario-api.md` from the scenario API's registration table; `--check` only checks they are current |
| `cargo xtask mem [--sim]` | the memory and allocation budgets (`docs/spec/toolkit/budgets.md`): with `--sim` the simulator's, which also run in `xtask check`; without, those and the live ones against an optimised `server` binary with 100 bots (needs PostgreSQL) |
| `cargo xtask bench` | the latency budgets, optimised: one packet through the shard (its time, and its instruction count under callgrind from the `benches/` workspace: needs valgrind and `iai-callgrind-runner` 0.16.2), the shard step p99 with 100 bots, alone and while the content is reloaded every 2 s (needs PostgreSQL); it ends with the gates it did not measure and why |
| `cargo run -p server -- control [<command> [<json>]] --config <file>` | runs a command on a running server through its MCP endpoint (`[control]` in the file, token in `NOSVIBE_CONTROL_TOKEN`) and prints the JSON answer; without a command, lists them (`docs/spec/toolkit/commands.md`) |

Inner loop: `cargo check -p <crate>` on the crate you touch.

## 4. Verification ladder and evidence block

1. `xtask check` → 2. scenarios in simulator mode: every scenario of `scenarios/` twice, the transcripts equal and equal
to the golden files (`xtask check` runs them too, as a test of `scenario`) → 3. the same scenarios live against a dev
server (`--scratch target/debug/server` starts one on a scratch database) → 4. `xtask verify` runs rungs 1–3 and writes
the evidence block; it fails when a rung fails or could not run. A system's change comes with its scenarios
(`scenarios/<system>/`) and their golden transcripts. Paste the block into the pull request:

```
### Evidence
- Commit: <sha>   Branch: feature/<system>-<topic>
- xtask check: pass|fail (<duration>)
- Scenarios, simulator: <passed>/<total> (<list or "none yet">)
- Scenarios, live: <passed>/<total> | not run: <reason>
- Spec: docs/spec/<system>/<file>.md (open questions: <n>)
- Build time: incremental <s> after a one-line change (budget <s>)
- Not verified: <anything not covered, or "nothing">
```

## 5. Tests

- **Test:** real logic (formulas, state machines, parsers, ciphers), every rule backed by evidence (with a link to it),
  boundary and rounding cases, every bug found (a failing test first), each system's scenarios.
- **Do not test:** glue, plain getters, generated code, re-statements of the implementation.
- One integration-test binary per crate (`tests/main.rs` with modules), run with `cargo nextest`. Tests are
  deterministic: seeded randomness, virtual time.

## 6. Compile-time rules

- Many small crates with thin leaves; split a crate before it reaches ~15k lines.
- Generics stop at crate boundaries: concrete types or `dyn` at registration points.
- Few proc-macros: the in-house `Packet` derive and `serde`. No `async-trait`, no macro-heavy frameworks.
- Minimal dependencies with `default-features = false`; `cargo-hakari` controls feature unification.
- Build time is tracked against budgets (`xtask/budgets.json`); exceeding a budget is a bug.

## 7. Branches and pull requests

- Branch `feature/<system>-<topic>` from `dev` and open the pull request into `dev`. Never commit to `main`.
- Keep a pull request to one coherent piece of work (a system, or one part of one), with contract changes in their own
  commits (§1.4).
- Every pull request carries the evidence block (§4).
