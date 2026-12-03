# Crate graph: allowed internal edges

The intended dependency graph of the workspace. `xtask deps-check` (Phase 0, task 0.5a) enforces it; until then it is
the reference for reviews. An edge listed here is **allowed**, not required: a crate adds it when code needs it.

**Source:** *plan* = stated in [the plan](../plan.md) §5, §6, §8.5; *proposal* = not settled by the plan, proposed in
task 0.1 for the owner to confirm or change.

**Deterministic game crates** (plan §5, `AGENTS.md` §1.6): `rules`, `effects`, `world`, `game-api`, `systems/*`.

## Allowed normal dependencies

| Crate | May depend on (internal) | Source |
|---|---|---|
| `ids` | nothing | plan |
| `proto` | nothing (`no_std` + `alloc`) | proposal |
| `proto-derive` | nothing (proc-macro) | proposal |
| `packets` | `proto`, `proto-derive`, `ids` | plan (packets are defined with the `Packet` derive) |
| `effects` | `ids` | proposal |
| `content` | `ids`, `effects` | proposal (definitions carry decoded effects) |
| `rules` | `ids`, `effects`, `content` | proposal |
| `world` | `ids`, `content`, `effects`, `rules` | proposal |
| `game-api` | `ids`, `content`, `effects`, `rules`, `world`, `packets` | proposal |
| `systems/*` | `game-api`, `rules`, `effects`, `content`, `packets`, `ids` | plan |
| `net` | `ids`, `proto`, `packets` | proposal |
| `persistence` | `ids`, `content` | proposal |
| `control` | `ids`, `content`, `world`, `game-api` | proposal |
| `server` | every library crate above and **every** system | plan |
| `testkit` | every library crate above except `systems/*` | proposal (see open question 1) |
| `tools/damage-lab` | `rules`, `effects`, `content`, `ids` | plan (§8.5: a CLI over `rules`) + proposal for the rest |
| `tools/importer` | `content`, `effects`, `ids` | proposal |

`server` and `tools/*` are binaries; nothing can depend on them.

**Every member** may also depend on `workspace-hack`, and does: it is the `cargo-hakari` crate that unifies the features
of external dependencies (plan §5.1). `cargo hakari manage-deps` adds the edge; the crate itself has no internal
dependencies and no code. Source: plan.

## Rules across the graph

| Rule | Source |
|---|---|
| A system never depends on another system. | plan |
| A system never depends on `net`, `persistence`, `tokio` or `sqlx`. | plan |
| Only `server` depends on every system; no other crate lists systems. | plan |
| Database queries (and `sqlx`) only in `persistence`. | plan (§5.1) |
| A deterministic game crate never depends on `net`, `persistence`, `control`, `server`, `testkit` or `tools/*`. | proposal (follows from the determinism rule) |
| No crate depends on `testkit` except as a dev-dependency. | proposal |
| Dev-dependencies: any crate may use `testkit` and the crates it may already depend on. | proposal |
| `unsafe_code` is `forbid` everywhere; only `proto` relaxes it to `deny`. | plan (§5; the telemetry crate joins when it exists) |
| No cycles (Cargo rejects them anyway). | — |

## Open questions for the owner

1. The simulator in `testkit` runs the real game code, so it needs the systems, but only `server` may list them. A
   likely answer: `server` gains a library target that registers every system, and `testkit` depends on it.
2. `control`'s command registry: systems register their commands from inside their own crate, so the registration
   trait probably lives in `game-api`, with `control` providing the MCP, CLI and in-game front ends.
