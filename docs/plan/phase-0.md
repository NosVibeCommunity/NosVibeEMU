# Phase 0: foundations

Detailed plan for item 0 of the roadmap ([plan](../plan.md) §14). Status: **draft for the owner's approval**,
2026-12-03. No Phase 0 work starts before approval.

## Goal

At the end of Phase 0, an agent can clone the repository, run one command and know whether its change follows the
rules. Concretely:

- the Cargo workspace exists with a skeleton of every planned crate, and the dependency rules are enforced by a tool;
- `xtask check`, `xtask check --affected`, `xtask deps-check` and `xtask verify` work, and builds queue behind two
  machine-wide build slots;
- licences, banned methods and formatting are checked locally and in CI;
- a lean Blacksmith CI gate runs on every pull request; a self-hosted runner on this machine is ready for the nightly
  heavy suites;
- the review council is a written, repeatable procedure with a helper that prepares its input;
- build times are measured and have budgets.

No game code is written in Phase 0. The crates are empty shells with a doc comment saying what they will hold.

## Starting point (checked 2026-12-03)

| Item | State |
|---|---|
| Rust | 1.100.1 stable with rustfmt and clippy, pinned in `rust-toolchain.toml` |
| Linker | `mold` 2.40.4; gcc 15.2, clang 21.1 |
| Dev tools | `sccache`, `cargo-nextest`, `cargo-deny`, `cargo-hakari`: **not installed** |
| WSL | Ubuntu 26.04, systemd on, 12 threads, 23 GB visible to WSL |
| PostgreSQL | not installed; Docker Desktop exists on Windows but its WSL integration is off |
| GitHub | `Velosand/NosVibeEMU` and `Velosand/NosVibeEMU-content`, private, `main` and `dev`. **Branch protection is refused** on a free plan for private repositories (decision D2). |

## Tasks

Each task is one branch `feature/foundations-<topic>` and one pull request into `dev`, through the council (task 0.8
defines it), unless marked otherwise. Tasks marked **contract** change a contract (plan §5): the owner approves that pull
request before it merges.

Models follow the table in the workspace `AGENTS.md`: *light* = Claude Opus 5.5 at medium effort, *serious* = Claude
Opus 5.5 at high effort.

### 0.0 Machine tooling (brain, no pull request)

- **Delivers:** `sccache`, `cargo-nextest`, `cargo-deny`, `cargo-hakari` in `~/.cargo/bin` (no sudo), installed the way
  the owner chooses (D3). A user-level `~/.cargo/config.toml` (outside the repository) that sets
  `build.rustc-wrapper = "sccache"`, and an `sccache` cache size of about 30 GB on the WSL disk.
  sccache stays out of the repository's config so CI and other machines do not need it.
- **Owns:** nothing in the repository.
- **Depends on:** D3.
- **Verified:** `--version` of each tool; `sccache --show-stats` shows hits after building the same dependency from two
  worktrees (task 0.9 measures this properly).

### 0.1 Workspace and crate skeletons (contract)

- **Delivers:** the root `Cargo.toml` (workspace, resolver 3, edition 2024, `publish = false`,
  `license = "AGPL-3.0-only"` for all members, `[workspace.lints]` with `unsafe_code = "forbid"` and the clippy lint
  levels; `proto` alone overrides to `deny` with a comment); one skeleton per crate in plan §5 (`ids`, `proto`,
  `proto-derive`, `packets`, `content`, `effects`, `rules`, `world`, `game-api`, `net`, `persistence`, `control`,
  `server`, `testkit`, `tools/damage-lab`, `tools/importer`), plus one empty system crate `systems/canary` (D5) so that the
  dependency rules and the incremental build budget have a real system crate to work on. Each skeleton has a
  `Cargo.toml`, a `src/lib.rs` (or `main.rs` for `server` and the tools) with a module doc comment taken from the plan,
  and only the internal edges the plan allows. `rustfmt.toml`. No external dependencies.
- **Owns:** `Cargo.toml`, `Cargo.lock`, `rustfmt.toml`, `crates/**`, `tools/**`.
- **Depends on:** nothing.
- **Model:** serious (it creates the `ids`, `proto` and `game-api` contracts).
- **Verified:** `cargo check --workspace`, `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`;
  `cargo tree` shows only allowed edges; a deliberate `unsafe` block outside `proto` fails to compile.

### 0.2 Build configuration: linker, profiles, feature unification

- **Delivers:** `.cargo/config.toml` (linker `clang` with `-fuse-ld=mold` for `x86_64-unknown-linux-gnu`, the `xtask`
  alias); profiles in the root `Cargo.toml`: dev with `debug = "line-tables-only"` and `split-debuginfo = "unpacked"`,
  dependencies at `opt-level = 1`, release with thin LTO, and a `profiling` profile for later benchmarks;
  `cargo-hakari` set up with its `workspace-hack` crate. A short note in `docs/decisions/` comparing `mold` with the
  `lld` that rustc now uses by default on Linux (link time of `server` in both), so the choice is measured, not assumed.
- **Owns:** `.cargo/config.toml`, the `[profile.*]` sections of `Cargo.toml`, `.config/hakari.toml`,
  `crates/workspace-hack/`, `docs/decisions/0001-linker.md`.
- **Depends on:** 0.1, 0.0.
- **Model:** light.
- **Verified:** clean and incremental builds succeed; `readelf -p .comment` on the `server` binary shows mold;
  `cargo hakari verify` passes.

### 0.3 Lint policy: `deny.toml` and `clippy.toml`

- **Delivers:**
  - `deny.toml`: a licence allowlist of exactly the permissive licences in D4; GPL, LGPL, AGPL (and every licence not
    on the list) rejected; our own unpublished crates ignored via `[licenses.private]`, since they are AGPL; crates only
    from crates.io; advisories checked; duplicate versions warned.
  - `clippy.toml` with `disallowed-methods` and `disallowed-types` for the deterministic game crates: the wall clock
    (`Instant::now`, `SystemTime::now`), global randomness (`rand::thread_rng`, `rand::random`, `rand::rng`),
    I/O (`std::fs`, `std::net`, `std::env::var`, `std::process`), threads (`std::thread::spawn`) and
    `std::collections::HashMap`/`HashSet` with the default random hasher (non-deterministic iteration).
    Clippy reads the nearest `clippy.toml` upwards from each crate, so the root file is the strict one and the crates
    that are allowed I/O (`net`, `persistence`, `control`, `server`, `testkit`, `content`, `tools/*`, `xtask`) carry a
    relaxed `clippy.toml` of their own; `deps-check` (0.5a) verifies that no game crate has one.
- **Owns:** `deny.toml`, `clippy.toml`, the per-crate relaxed `clippy.toml` files.
- **Depends on:** 0.1, D4.
- **Model:** light.
- **Verified:** `cargo deny check` passes; a scratch branch that adds a GPL crate fails it; a call to `Instant::now()` in
  `rules` fails clippy and the same call in `net` passes (both shown in the evidence block, not committed).

### 0.4 `xtask` base, build slots, `check` (contract: new dependencies)

- **Delivers:** the `xtask` crate: hand-written argument parsing (no `clap`, to keep it fast to build); `serde` and
  `serde_json` as its only dependencies (to read `cargo metadata`), approved by the owner (D6). One module per command.
  - **Build slots:** before any cargo invocation, `xtask` takes one of 2 machine-wide slots (`std::fs::File::lock` on
    `~/.cache/nosvibe/slots/{0,1}`), prints that it is waiting if both are taken, and sets `CARGO_BUILD_JOBS` = logical
    threads ÷ slots (6 on this machine). The slot is released when the process exits, also on a crash.
  - `xtask check`: `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, `xtask deps-check` (once
    it exists), `cargo deny check`, `cargo nextest run --workspace`. Stops at the first failure with a one-line summary
    per step and its duration.
  - `.config/nextest.toml` with a CI profile.
  - A `pre-push` hook installed by `xtask setup` that refuses pushes to `main` (the local stand-in for branch
    protection, D2).
- **Owns:** `xtask/**`, `.config/nextest.toml`.
- **Depends on:** 0.1, 0.3.
- **Model:** light.
- **Verified:** tests for argument parsing and slot handling (two processes, the third waits); `xtask check` passes on
  `dev`; a formatting error makes it fail at the right step.

### 0.5a `xtask deps-check`

- **Delivers:** reads `cargo metadata` and enforces the rules of plan §5 from one policy table in the code: allowed
  internal edges per crate; `systems/*` never on another system, `net`, `persistence`, `tokio`, `sqlx`; no external
  crate in a game crate unless the policy lists it; only `proto` and the telemetry crate may relax `unsafe_code`; no game
  crate carries a relaxed `clippy.toml`; every member has `publish = false` and the AGPL licence field. Errors name the
  crate, the forbidden edge and the rule.
- **Owns:** `xtask/src/deps_check.rs` and its tests.
- **Depends on:** 0.4.
- **Model:** serious (it is the main guard against agents bypassing the architecture, plan §15 risk 4).
- **Verified:** one test per rule with a fixture `cargo metadata` JSON that breaks it; passes on the real workspace.

### 0.5b `xtask check --affected` and `xtask verify`

- **Delivers:**
  - `--affected [--base <ref>]` (default: merge base with `origin/dev`): changed files → owning crates → reverse
    dependents (from `cargo metadata`) → `-p` lists for clippy and nextest. A change outside any crate (root
    `Cargo.toml`, `.cargo/`, `clippy.toml`, `deny.toml`, `rust-toolchain.toml`) means the whole workspace.
  - `verify`: runs every rung of the ladder that exists (in Phase 0, only `check`; scenarios arrive in Phase 2), says
    which rungs do not exist yet, and prints the evidence block from `AGENTS.md` §4 (also written to
    `target/evidence.md`).
  - Fills in the commands table in `AGENTS.md` §3.
- **Owns:** `xtask/src/affected.rs`, `xtask/src/verify.rs`, `AGENTS.md` §3.
- **Depends on:** 0.4. Can run in parallel with 0.5a (separate modules; only the one-line command registration
  overlaps).
- **Model:** light.
- **Verified:** tests on fixture metadata (leaf change → leaf + `server`; `ids` change → nearly everything; root file
  → all); `verify` output on `dev` pasted in the pull request.

### 0.6 CI on Blacksmith (contract: CI)

- **Delivers:** `.github/workflows/ci.yml`: on pull requests into `dev` and `main` and on pushes to `dev`; one job on a
  Blacksmith runner: toolchain from `rust-toolchain.toml`, a warm Rust cache, `cargo-nextest` and `cargo-deny`
  installed as prebuilt binaries, then `cargo xtask check --affected --base origin/<base>`. Actions pinned by commit
  SHA, `permissions: contents: read`, `concurrency` cancels superseded runs, a time limit per job. The task checks how
  Blacksmith counts minutes per runner size and picks the size with the lowest minutes per pull request.
- **Owns:** `.github/workflows/ci.yml`.
- **Depends on:** 0.5b. Owner steps first: install the Blacksmith GitHub app on `NosVibeEMU` (and Greptile, for the
  normal flow).
- **Model:** light.
- **Verified:** a green run on the task's own pull request; a second push shows the cache working (time and minutes
  recorded in the pull request). Without branch protection (D2) the check cannot be made *required*; merging only on
  green is then a rule the brain follows.

### 0.7 Self-hosted runner and the nightly workflow (owner steps + contract: CI)

- **Owner steps** (need sudo and the GitHub web interface), written as a checklist in `docs/process/self-hosted-runner.md`
  by the task:
  1. Create a Linux user `nosvibe-runner` without sudo; install the GitHub Actions runner in its home.
  2. Register it on `NosVibeEMU` only, with the labels `self-hosted`, `linux`, `nosvibe-heavy`; install it as a
     systemd service.
  3. Give it read-only access to `NosVibeEMU-content` (a deploy key on that repository).
  4. On Windows, `.wslconfig`: about 24 GB memory, 12 processors, swap, `vmIdleTimeout=-1` (plan §12). WSL now sees
     23 GB in total.
- **Delivers:** `.github/workflows/nightly.yml`: scheduled and manual (`workflow_dispatch`) only, runs only on `dev`,
  never on `pull_request`, so code from forks can never reach this machine. In Phase 0 it runs the full `xtask check`
  and the build-time measurement of 0.9; later phases add the heavy suites. The runner takes a build slot like everyone
  else.
- **Owns:** `.github/workflows/nightly.yml`, `docs/process/self-hosted-runner.md`.
- **Depends on:** 0.6, 0.9.
- **Model:** light.
- **Verified:** a manual run succeeds on the runner; the workflow file has no `pull_request` trigger.

### 0.8 The council as a procedure

- **Delivers:**
  - `docs/process/council.md`: when it runs, the three angles and their rotation table across rounds, the exact brief
    template for a reviewer (read-only, reads `git diff dev...<branch>`, the spec, `AGENTS.md`, trusts the evidence
    block), the written rubric for the 1–10 score, the output format, the gate (average ≥ 8, none below 6, no open
    blocker), the answer format for the implementer, at most 3 rounds, and how results are recorded (a summary in the
    pull request description, not files in the repository).
  - `xtask council prepare <branch>`: prints the reviewer packet: base and head commits, the diff stat, changed lines
    with generated files (marked `linguist-generated` in `.gitattributes`) and fixtures excluded, a refusal when the
    800-line cap is exceeded, the specs the change touches, and the evidence block.
- **Owns:** `docs/process/council.md`, `xtask/src/council.rs`.
- **Depends on:** the document has no dependencies and is written **first**, so the council can review 0.1 onwards. The
  `xtask` part depends on 0.4.
- **Model:** light.
- **Verified:** the brain runs one dry council on the 0.1 pull request with the document as the brief; the helper's
  line counting is tested on fixture diffs.

### 0.9 Build-time budgets

- **Delivers:** `xtask buildtime`: measures (1) a clean build of the workspace with an empty sccache, (2) a clean build
  with a warm sccache, (3) an incremental rebuild of `server` after a one-line change in `systems/canary`, (4) the same
  after a change in `ids`. Results go to `target/buildtime.json`. Budgets live in `xtask/budgets.toml`: measured value
  × 1.5, rounded up, re-tuned at the end of every phase. The nightly run fails when a budget is exceeded. Also measures
  whether sccache hits across two worktrees (dependencies come from the same registry paths, so they should).
- **Owns:** `xtask/src/buildtime.rs`, `xtask/budgets.toml`, `docs/decisions/0002-build-budgets.md` with the first
  numbers and the choice between 3 and 6 build jobs per slot.
- **Depends on:** 0.2, 0.4 (and 0.0 for sccache).
- **Model:** light.
- **Verified:** numbers in the pull request; a deliberate slowdown (a heavy generic in `canary`) trips the budget on a
  scratch branch.

## Order and parallelism

At most 2 agents compile at once; writing documents and reviews run freely alongside.

| Wave | Compiling (≤ 2) | Not compiling |
|---|---|---|
| 1 | 0.1 workspace | 0.0 tooling (brain); 0.8 council document |
| 2 | 0.2 build configuration · 0.3 lint policy | owner: D2–D6 |
| 3 | 0.4 xtask base | owner: Blacksmith and Greptile apps |
| 4 | 0.5a deps-check · 0.5b affected and verify | |
| 5 | 0.6 CI · 0.9 build-time budgets | owner: runner steps of 0.7 |
| 6 | 0.7 nightly workflow · 0.8 `xtask council` | |

Every pull request goes through the council before it opens. Contract pull requests (0.1, 0.4 for its dependencies,
0.6, 0.7) wait for the owner's approval before merging. When all tasks are merged into `dev`, the brain prepares the
Phase 0 dossier and asks the owner for the `dev → main` review.

## Done when

- `cargo xtask verify` on a fresh clone of `dev` passes and prints an evidence block.
- Each rule (dependency edges, `unsafe`, banned methods, licences, formatting) has been seen to fail on a deliberate
  violation.
- CI runs on every pull request in budget; the nightly workflow has run once on the self-hosted runner.
- Build-time numbers and budgets are recorded.
- The council has run on real pull requests following `docs/process/council.md`.

## Decisions for the owner

| # | Question | Options | Recommendation |
|---|---|---|---|
| D1 | How is PostgreSQL installed for Phase 1? | (a) apt in WSL (one sudo install, a systemd service) · (b) Docker (Docker Desktop's WSL integration must be switched on; the container runs only while Docker Desktop runs) | **(a) apt.** Fewer moving parts, fast template databases for the per-task databases of plan §12, no dependency on the Windows side. Not needed before Phase 1. |
| D2 | `main` cannot be protected on a free plan with private repositories. | (a) GitHub Pro for the account (rules and required checks work) · (b) a local `pre-push` hook plus the brain's rule never to push to `main` · (c) both | **(b) now**, (a) if you want CI checks to be enforced by GitHub instead of by discipline. |
| D3 | How are the dev tools installed? | (a) `cargo install --locked` (built from source, ~15 min once) · (b) prebuilt binaries through `cargo-binstall` | **(a)**: no third-party binaries on the machine. |
| D4 | Exact licence allowlist | MIT, MIT-0, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0, CC0-1.0, Unicode-3.0 (needed by nearly every Rust project through `unicode-ident`). MPL-2.0 excluded (file-level copyleft). | Approve this list. |
| D5 | An empty `systems/canary` crate as the test subject for dependency rules and build budgets until a real system crate exists | keep it · use the first real system later and measure only from then | **Keep it**; delete it when real systems exist. |
| D6 | `xtask` dependencies | `serde` + `serde_json` only (to read `cargo metadata`) | Approve. |
| D7 | Council cost on small configuration pull requests (three high-effort reviewers each, about 10 pull requests in Phase 0) | full council always · full council, but small configuration changes bundled (as 0.3 already does) | **Full council, bundled**, as `AGENTS.md` requires; say if you prefer fewer reviewers for pure configuration. |

## Not in Phase 0

PostgreSQL and `sqlx` (Phase 1), the `Packet` derive and ciphers (Phase 1), the simulator, headless client, scenarios
and MCP (Phase 2), memory budgets (Phase 2), `iai-callgrind` benchmarks (Phase 4).
