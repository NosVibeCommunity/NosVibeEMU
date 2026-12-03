# Phase 1: connection and identity

Detailed plan for item 1 of the roadmap ([plan](../plan.md) §14). Status: **in progress**. The owner reviews the
finished phase (spec and code together) in the `dev → main` review (D13).

## Goal

At the end of Phase 1, the real client, pinned to one build, can:

- log in with a password and with the launcher's pipe login (`NoS0577`), and see the server and channel list;
- connect to a channel, see its character list, create, delete and select characters, and reach the point where the
  world would start (`game_start`); entering the world is Phase 2;
- get the same answers and error codes as from the reference server for every refusal (wrong password, banned
  account, already connected, outdated client, invalid name, full slot, ...).

Everything runs in one process (plan §3) with PostgreSQL, and is tested without the real client by a minimal headless
client in `testkit`.

## Sources

The reference server (`AGENTS.md` §1.1; its path is in each brief) for packets, ciphers, flows, validation rules and
error codes. Each task writes the part of the spec it implements, with the source of every rule:

- `docs/spec/connection/`: framing, ciphers, codepages, the login flow, the channel handshake, sessions.
- `docs/spec/characters/`: list, create, delete, select, starting values, name rules.

## Tasks

One batch (D10): the tasks run on their own branches from the batch branch `feature/connection-identity`, the brain
merges them into it, and the finished batch gets one council and one pull request into `dev`. *Serious* = Claude Opus
5.5 at high effort.

### 1.1 Protocol (contract: `proto`, `ids`, new dependencies)

- **Delivers:** in `proto`: framing and packet splitting, the login cipher and the channel cipher (with and without
  the session key), codepages, the packet traits, a zero-copy reader and a writer into reusable buffers. In
  `proto-derive`: `#[derive(Packet)]` with the compile-time rules of plan §10.1. In `packets`: every packet of this
  phase (login, server list, channel handshake, character list, create, delete, select, the refusals), one module per
  domain. Tests: known vectors for each cipher taken from the reference server, round-trip property tests, fuzz
  targets for decode and the ciphers (nightly).
- **Owns:** `crates/proto`, `crates/proto-derive`, `crates/packets`, new modules in `crates/ids`,
  `docs/spec/connection/` (framing, ciphers, codepages, packet list).
- **Branch:** `feature/connection-proto`. **Model:** serious.

### 1.2 Persistence base and CI (contract: migrations, CI, new dependencies)

- **Delivers:** in `persistence`: `sqlx` on PostgreSQL, migrations run by the server binary, the account and
  character schema of this phase (plan §9: core columns, child tables only where queried, versioned `jsonb` for the
  rest), repository traits with a Postgres and an in-memory backend, tests of both backends against the same suite,
  each Postgres test in its own temporary database. Starting values of a new character are content data with official
  values as defaults (listed as an open point). In CI: the pull request gate moves to Blacksmith (D14) with a
  PostgreSQL service and a warm cache; the nightly workflow stays on the self-hosted runner. In `xtask deps-check`: the
  root `clippy.toml` must keep its essential bans (clock, file and network I/O, `HashMap`/`HashSet`), comments
  ignored, with a fixture (finding deferred from PR #2).
- **Owns:** `crates/persistence`, new modules in `crates/ids`, `.github/workflows/`, `xtask/src/deps_check.rs` and its
  fixtures, `docs/process/self-hosted-runner.md`, the character data part of `docs/spec/characters/`.
- **Branch:** `feature/connection-persistence`. **Model:** serious.

### 1.3 Sessions, login and character selection (contract: new dependencies)

- **Delivers:** in `net`: the login listener and one listener per channel, sessions with the state machine of plan §3
  (*authenticating → choosing a character → in the world → leaving*), bounded output queues, rate limits, timeouts,
  one session per account. The login flow (password and `NoS0577`), the server and channel list, the channel
  handshake, the character list, create, delete, select, and the hand-over point to the world as a typed message.
  Server configuration (ports, channels, the pinned client version) and composition in `server`. A minimal headless
  client in `testkit` that runs the whole flow over TCP, and integration tests for every success and refusal path. A
  decision file records where the pre-world logic lives (a `net` module or its own crate) and the crate-graph change
  it needs.
- **Owns:** `crates/net`, `crates/server`, `crates/testkit`, any new crate the decision creates,
  `docs/architecture/crate-graph.md` with the policy table in `xtask/src/deps_check.rs`, the flow parts of
  `docs/spec/connection/` and `docs/spec/characters/`.
- **Depends on:** 1.1 and 1.2 merged into the batch branch.
- **Branch:** `feature/connection-sessions`. **Model:** serious.

## Order and parallelism

| Step | Tasks |
|---|---|
| A | 1.1 protocol · 1.2 persistence and CI (in parallel: the two build slots) |
| B | 1.3 sessions, login and character selection |
| C | `xtask verify`, council, pull request, Greptile, merge; then the Phase 1 dossier for the owner |

## Done when

- `cargo xtask verify` passes on the batch branch, and CI is green on Blacksmith.
- The headless client logs in (both ways), lists, creates, deletes and selects characters, and gets each refusal, in
  tests over real TCP with Postgres and with the in-memory backend.
- Cipher vectors from the reference server pass both ways.
- The spec in `docs/spec/connection/` and `docs/spec/characters/` lists every packet, rule and open question.
- The owner logs in with the real client (the live rung, in the `dev → main` review).

## Decisions

| # | Question | Answer |
|---|---|---|
| D12 | May the owner's reference server be used? | Yes (owner, 2026-12-03): everyone reads it for behaviour, and its code may be taken only when reworked to this codebase's architecture and quality bar. It is never named in either repository; no other emulator is a source. Replaces "no other emulator is a source" and "no copied code" (plan §2, `AGENTS.md` §1.1). |
| D13 | When does the owner review specs? | With the code, in the system's `dev → main` review (owner, 2026-12-03). The implementation agent writes a short spec alongside the code. Replaces "the owner reviews a system's spec before implementation starts" (plan §4). |
| D14 | CI runner | The owner connected Blacksmith (2026-12-03): the pull request gate runs there from this batch on. The nightly heavy suites stay on the self-hosted runner. Replaces D8. |
| D15 | Codepages: `encoding_rs` (plan §10.1) or own tables? | Own tables in `proto` (brain, 2026-12-03; for the owner's `dev → main` review): four single-byte Windows code pages must match the reference server byte for byte, including undefined positions and the replacement character; `proto` stays free of external crates; the tables compile in no time. Reasons in `docs/spec/connection/protocol.md` §4. |
