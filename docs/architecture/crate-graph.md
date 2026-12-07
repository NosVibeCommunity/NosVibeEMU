# Crate graph: allowed internal edges

The intended dependency graph of the workspace. `xtask deps-check` enforces it from a policy table in
`xtask/src/deps_check.rs`; a test fails if that table and the tables below disagree. An edge listed here is
**allowed**, not required: a crate adds it when code needs it.

**Source:** *plan* = stated in [the plan](../plan.md) §5, §6, §8.5; *proposal* = not settled by the plan, proposed in
task 0.1 for the owner to confirm or change.

*D17* = decision D17 in [`docs/plan/phase-2.md`](../plan/phase-2.md) (the crates of the runtime).

**Deterministic game crates** (plan §5, `AGENTS.md` §1.6): `rules`, `effects`, `world`, `realm`, `game-api`,
`systems/*`, `shard`, `game`.

*D153* = decision D153 in [`docs/plan/phase-8.md`](../plan/phase-8.md) (the realm coordinator).

## Allowed normal dependencies

| Crate | May depend on (internal) | Source |
|---|---|---|
| `ids` | nothing | plan |
| `proto` | nothing (`no_std` + `alloc`) | proposal |
| `proto-derive` | nothing (proc-macro) | proposal |
| `packets` | `proto`, `proto-derive`, `ids` | plan (packets are defined with the `Packet` derive) |
| `effects` | `ids` | proposal |
| `content-kinds` | `ids`, `effects` | proposal (definitions carry decoded effects); split from `content` in Phase 5 (the crate had reached the ~15k-line guideline, `AGENTS.md` §6) |
| `content` | `ids`, `effects`, `content-kinds` | proposal (definitions carry decoded effects); `content-kinds`: the kinds it loads, checks and serves, re-exported whole so other crates name them through `content` |
| `rules` | `ids`, `effects`, `content` | proposal |
| `world` | `ids`, `proto`, `content`, `effects`, `rules` | proposal; `proto` from task 2.4 (output buffers hold packets encoded once per codepage) |
| `realm` | `ids`, `content` | D153 (the deterministic realm coordinator and its contract with the shards; `content` for the rules later realm modules read) |
| `game-api` | `ids`, `proto`, `content`, `effects`, `rules`, `world`, `packets`, `realm` | proposal; `proto`: D17; `realm`: D153 (`Ctx::realm`, the realm's answers) |
| `systems/*` | `game-api`, `rules`, `effects`, `content`, `packets`, `ids` | plan |
| `shard` | `ids`, `proto`, `packets`, `content`, `world`, `game-api`, `realm` | D17 (the deterministic shard core); `realm`: D153 (`Outbound::Realm`, `SaveWith`, `Inbound::Realm`) |
| `game` | `game-api`, `systems/*` (**every** system) | D17 (lists every system and builds the registry); Phase 8 adds `systems/chat` and `systems/friends` (task 8.3, D170), `systems/families` (task 8.5, D163), `systems/mail` (task 8.6), `systems/trade` (task 8.7, D166) and `systems/bazaar` (task 8.8, D167) |
| `net` | `ids`, `proto`, `packets` | proposal |
| `persistence` | `ids`, `content` | proposal |
| `lobby` | `ids`, `proto`, `packets`, `net`, `persistence`, `content` | decision 0004 (everything before the world: sessions, login, character screen) |
| `control` | `ids`, `content`, `world`, `game-api` | proposal |
| `telemetry` | nothing (a leaf: the counting allocator, histograms, the resident size, the heap trim) | D17 (low-level telemetry, the only crate besides `proto` allowed `unsafe`) |
| `runtime` | `ids`, `proto`, `packets`, `content`, `world`, `realm`, `game-api`, `shard`, `lobby`, `net`, `persistence`, `control`, `telemetry` | D17 (the host: shard threads, the clock, saves, the step metrics); `realm`: D153 (the `realm-0` thread and its write-behind) |
| `server` | every library crate above (the systems through `game`) | D17 |
| `testkit` | every library crate above (the systems through `game`) | D17 |
| `scenario` | `testkit`, `control`, `runtime`, `game`, `game-api`, `lobby`, `persistence`, `packets`, `proto`, `content`, `ids` | D17 (the Luau runner on `testkit`'s simulator and headless client; `mlua` stays out of every other crate) |
| `tools/damage-lab` | `rules`, `effects`, `content`, `ids` | plan (§8.5: a CLI over `rules`) + proposal for the rest |
| `tools/importer` | `content`, `effects`, `ids`, `proto` | proposal; `proto` for the code pages of the client's language archives (plan phase 4, D74) |
| `xtask` | nothing (the task runner reads the workspace through `cargo metadata`) | proposal |

`server`, `scenario`, `tools/*` and `xtask` are binaries; nothing can depend on them (`scenario` keeps a library for its
own tests).

**Every member** except `ids`, `proto`, `proto-derive`, `packets` and `xtask` may also depend on `workspace-hack`, and
does: it is the `cargo-hakari` crate that unifies the features of external dependencies (plan §5.1). `cargo hakari
manage-deps` adds the edge; the crate itself has no internal dependencies and no code. Source: plan.
`.config/hakari.toml` excludes `proto`, which is `no_std` + `alloc` and must not pull unified `std` features into a
build for a target without `std`; `ids`, `proto-derive` and `packets`, which have no external dependency to unify and
are built by the fuzz workspace without the server's dependencies (decision 0005); and `xtask`, which runs before every
build and must not compile the server's unified dependencies first (`deps-check` refuses these edges).

## Rules across the graph

| Rule | Source |
|---|---|
| A system never depends on another system. | plan |
| A system never depends on `net`, `persistence`, `tokio` or `sqlx`. | plan |
| `game` has a normal, non-optional dependency on every system; no other crate lists systems. `server` and `testkit` reach them through `game`. | D17 (replaces "only `server` lists every system", plan §5) |
| Database queries (and `sqlx`, any dependency kind) only in `persistence`; `workspace-hack` may carry `sqlx` crates that `cargo hakari` unifies. | plan (§5.1) |
| A deterministic game crate never depends on `net`, `persistence`, `control`, `server`, `testkit` or `tools/*`. | proposal (follows from the determinism rule) |
| No crate depends on `testkit` except as a dev-dependency, and `scenario`, the runner built on it. | proposal; `scenario`: D17 |
| Dev-dependencies: any crate may use `testkit` and the crates it may already depend on. | proposal |
| `unsafe_code` is `forbid` in `[workspace.lints]`, which every member inherits; only `proto` and `telemetry` relax it to `deny`, each in a table otherwise equal to `[workspace.lints]`. | plan (§5: "`unsafe` is forbidden outside `proto` and low-level telemetry") |
| No cycles (Cargo rejects them anyway). | — |

## Lint policy: strict and relaxed crates

Clippy reads the nearest `clippy.toml` upwards from a crate's directory, so the policy has two levels:

| Level | Crates | `clippy.toml` |
|---|---|---|
| **Strict** | `rules`, `effects`, `world`, `realm`, `game-api`, `systems/*`, `shard`, `game`, `ids`, `proto`, `proto-derive`, `packets` | none of their own: they inherit the root file |
| **Relaxed** | `net`, `lobby`, `persistence`, `control`, `runtime`, `server`, `telemetry`, `testkit`, `scenario`, `content`, `content-kinds`, `tools/damage-lab`, `tools/importer`, `workspace-hack`, `xtask` | their own, with no bans |

- The root file bans what breaks determinism (plan §5, `AGENTS.md` §1.6): the wall clock and `thread::sleep`, global
  randomness (`rand::random`, `rand::rng`, `rand::thread_rng`), file, network, environment and process access,
  starting threads, and `HashMap`, `HashSet` and `RandomState` (randomly seeded iteration order).
- The game crates need it because replays and the simulator must give the same result every run. `ids`, `proto` and
  `packets` are pure data and encoding, so they follow it too; `proto-derive` as well, so generated code does not
  depend on a hash order.
- The relaxed crates are where time, I/O, threads and hash maps belong (sockets, the database, files, the binary,
  tools). Every strict entry exists only for determinism, so their files keep none of them.
- A new crate is strict by default. Making it relaxed means adding a `clippy.toml` to it and to this table;
  `xtask deps-check` checks that no strict crate has one and that every relaxed crate does.

## Answered questions

1. *How does the simulator reach the systems?* Through `game`, which lists every system and builds the registry;
   `server` and `testkit` both call it (D17).
2. *Where does command registration live?* In `game-api` (`Registrar::command`); `control` provides the MCP, CLI and
   in-game front ends (D17).
