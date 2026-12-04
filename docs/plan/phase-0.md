# Phase 0: foundations

Detailed plan for item 0 of the roadmap ([plan](../plan.md) §14). Status: **approved by the owner, 2026-12-03**,
with the decisions at the end of this document.

## Goal

At the end of Phase 0, an agent can clone the repository, run one command and know whether its change follows the
rules. Concretely:

- the Cargo workspace exists with a skeleton of every planned crate, and the dependency rules are enforced by a tool;
- `xtask check`, `xtask check --affected`, `xtask deps-check` and `xtask verify` work, and builds queue behind two
  machine-wide build slots;
- licences, banned methods and formatting are checked locally and in CI;
- a lean CI gate runs on every pull request (on the self-hosted runner until Blacksmith is configured), and a nightly
  workflow runs on the same runner;
- the review council is a written, repeatable procedure with a helper that prepares its input;
- build times are measured and have budgets.

No game code is written in Phase 0. The crates are empty shells with a doc comment saying what they will hold.

## Starting point (checked 2026-12-03)

| Item | State |
|---|---|
| Rust | 1.100.1 stable with rustfmt and clippy, pinned in `rust-toolchain.toml` |
| Linker | `mold` 2.40.4; gcc 15.2, clang 21.1 |
| Dev tools | `sccache`, `cargo-nextest`, `cargo-deny`, `cargo-hakari`: installed by the brain in `/usr/local/bin`, sccache on for both users (task 0.0, done) |
| WSL | Ubuntu 26.04, systemd on, 12 threads, 24 GB (`.wslconfig`) |
| PostgreSQL | **18.6 installed with apt, port 5433** (a Windows-side service holds `localhost:5432`). Roles `administrator` and `nosvibe-runner`, both `LOGIN CREATEDB`, not superuser, peer authentication over the Unix socket |
| Build slots | `/var/lib/nosvibe/build-slots/{0,1}`: two root-owned files, readable by everyone, locked with `flock`; shared by agents and the runner |
| Self-hosted runner | **installed and online**: `nosvibe-wsl`, labels `self-hosted, Linux, X64, nosvibe-heavy`, registered on `NosVibeEMU` only, systemd service, user `nosvibe-runner` (no sudo, no access to the owner's keys), its own Rust 1.100.1 with rustfmt and clippy. A smoke test passed (toolchain, mold, clang, PostgreSQL, build slot, no sudo) |
| GitHub | `NosVibeCommunity/NosVibeEMU` and `NosVibeCommunity/NosVibeEMU-content`, private, `main` and `dev`. Apps installed on the organization: Greptile, Blacksmith (not configured yet), Devin. No branch protection (D2) |

## Tasks

All Phase 0 tasks form **one batch**: one branch, one council, one pull request into `dev` (D10; see "Order and
parallelism"). Tasks marked **contract** change a contract (plan §5): their commits are listed under
"Contract changes" in the pull request, and the Phase 0 dossier lists them for the owner's `dev → main` review (D9).

Models follow the table in the workspace `AGENTS.md`: *light* = Claude Opus 5.5 at medium effort, *serious* = Claude
Opus 5.5 at high effort.

### 0.0 Machine tooling (brain, no pull request)

- **Delivers:** `sccache`, `cargo-nextest`, `cargo-deny`, `cargo-hakari` built from source with `cargo install --locked`
  (D3) and installed in `/usr/local/bin`, so agents and the runner use the same binaries. A user-level
  `~/.cargo/config.toml` (outside the repository) for `administrator` and for `nosvibe-runner` that sets
  `build.rustc-wrapper = "sccache"`, with an `sccache` cache of about 30 GB each. sccache stays out of the repository's
  config so other machines do not need it.
- **Owns:** nothing in the repository.
- **Depends on:** nothing.
- **Verified:** `--version` of each tool for both users; `sccache --show-stats` shows hits after building the same dependency from two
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
    `/var/lib/nosvibe/build-slots/{0,1}`, opened read-only; falls back to `~/.cache/nosvibe/build-slots/` on machines
    without them), prints that it is waiting if both are taken, and sets `CARGO_BUILD_JOBS` = logical threads ÷ slots
    (6 on this machine). The slot is released when the process exits, also on a crash.
  - `xtask check`: `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, `xtask deps-check` (once
    it exists), `cargo deny check`, `cargo nextest run --workspace`. Stops at the first failure with a one-line summary
    per step and its duration.
  - `.config/nextest.toml` with a CI profile.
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

### 0.6 Pull request CI (contract: CI)

Blacksmith is not configured yet (owner, 2026-12-03), so the lean gate runs on the self-hosted runner for now. This is
safe only while the repository is private and contributions are closed; before it goes public, or as soon as Blacksmith
is configured, the gate moves to Blacksmith as plan §13.2 describes.

- **Delivers:** `.github/workflows/ci.yml`: on pull requests into `dev` and `main` and on pushes to `dev`; one job on
  `[self-hosted, nosvibe-heavy]` that runs `cargo xtask check --affected --base origin/<base>` (the runner's own
  toolchain, tools from `/usr/local/bin`, its warm target directory and sccache; it takes a build slot like any agent).
  No third-party actions except `actions/checkout`, pinned by commit SHA; `permissions: contents: read`; `concurrency`
  cancels superseded runs; a time limit per job. Written so that switching `runs-on` to Blacksmith later is a small
  change (toolchain and tool installation steps present but skipped on the self-hosted runner).
- **Owns:** `.github/workflows/ci.yml`.
- **Depends on:** 0.5b.
- **Model:** light.
- **Verified:** a green run on the task's own pull request; a second push shows the warm cache (times recorded in the
  pull request). There is no branch protection (D2): merging only on green CI and Greptile 5/5 is a rule the brain
  follows.

### 0.7 The nightly workflow and the runner's documentation (contract: CI)

The runner itself is already set up (see the starting point). Read-only access to `NosVibeEMU-content` (a deploy key)
is added when the content tests need it, in Phase 3.

- **Delivers:**
  - `.github/workflows/nightly.yml`: scheduled and manual (`workflow_dispatch`) only, on `dev`. In Phase 0 it runs the
    full `xtask check` and the build-time measurement of 0.9; later phases add the heavy suites.
  - `docs/process/self-hosted-runner.md`: how the runner is set up (user, service, paths, PATH, PostgreSQL role, build
    slots), how to update or re-register it, and the rule for going public: no workflow that runs code from pull
    requests may use this runner once forks are possible.
- **Owns:** `.github/workflows/nightly.yml`, `docs/process/self-hosted-runner.md`.
- **Depends on:** 0.6, 0.9.
- **Model:** light.
- **Verified:** a manual run succeeds on the runner.

### 0.8 The council as a procedure

- **Delivers:**
  - `docs/process/council.md`: when it runs, the three reviewers (one identical brief; each reviews all changes in
    full, D11), the exact brief template for a reviewer (read-only, reads `git diff dev...<branch>`, the spec,
    `AGENTS.md`, trusts the evidence block), the written rubric for the 1–10 score, the output format, the gate
    (average ≥ 8; the council stops when it passes or after 3 rounds, then the pull request opens), the answer format
    for the implementer, and how results are recorded (a summary in the pull request description, not files in the
    repository). After the pull request opens, Greptile reviews it; the brain merges into `dev` when Greptile's
    confidence score is 5/5 and CI is green.
  - `xtask council prepare <branch>`: prints the reviewer packet: base and head commits, the diff stat, changed lines
    with generated files (marked `linguist-generated` in `.gitattributes`) and fixtures excluded, a refusal when the
    15,000-line batch limit is exceeded, the specs the change touches, and the evidence block.
- **Owns:** `docs/process/council.md`, `xtask/src/council.rs`.
- **Depends on:** the document has no dependencies and is written **first**, so the council can review 0.1 onwards. The
  `xtask` part depends on 0.4.
- **Model:** light.
- **Verified:** the brain runs one dry council on the 0.1 pull request with the document as the brief; the helper's
  line counting is tested on fixture diffs.

### 0.9 Build-time budgets

- **Delivers:** `xtask buildtime`: measures (1) a clean build of the workspace with sccache disabled, (2) a clean
  build with a warm sccache, (3) an incremental rebuild of `server` after a one-line change in `systems/canary`, (4) the
  same after a change in `ids`. Results go to `target/buildtime.json`. Budgets live in `xtask/budgets.json` (JSON, so
  `xtask` needs no TOML parser; D6): measured value × 1.5, rounded up, re-tuned at the end of every phase. The nightly
  run fails when a budget is exceeded. Also measures whether sccache hits across two worktrees (dependencies come from the same registry paths, so they should).
- **Owns:** `xtask/src/buildtime.rs`, `xtask/budgets.json`, `docs/decisions/0002-build-budgets.md` with the first
  numbers and the choice between 3 and 6 build jobs per slot.
- **Depends on:** 0.2, 0.4 (and 0.0 for sccache).
- **Model:** light.
- **Verified:** numbers in the pull request; a deliberate slowdown (a heavy generic in `canary`) trips the budget on a
  scratch branch.

## Order and parallelism

At most 2 agents compile at once; writing documents and reviews run freely alongside. The tasks run one after
another on the batch branch `feature/foundations-base`, in two steps; only the finished batch is reviewed.

| Step | Tasks |
|---|---|
| A: base | 0.1 workspace · 0.2 build configuration · 0.3 lint policy · 0.8 council document |
| B: tooling and CI | 0.4 xtask base · 0.5a deps-check · 0.5b affected and verify · 0.9 build-time budgets · 0.8 `xtask council` · 0.6 CI · 0.7 nightly workflow |

The batch goes through the council once before its pull request opens, and merges on Greptile 5/5 and green CI. Then
the brain prepares the Phase 0 dossier and asks the owner for the `dev → main` review.

## Done when

- `cargo xtask verify` on a fresh clone of `dev` passes and prints an evidence block.
- Each rule (dependency edges, `unsafe`, banned methods, licences, formatting) has been seen to fail on a deliberate
  violation.
- CI runs on every pull request; the nightly workflow has run once on the self-hosted runner.
- Build-time numbers and budgets are recorded.
- The council has run on real pull requests following `docs/process/council.md`.

## Decisions (answered by the owner, 2026-12-03)

| # | Question | Answer |
|---|---|---|
| D1 | How is PostgreSQL installed for Phase 1? | apt in WSL. Done: PostgreSQL 18.6, port 5433. |
| D2 | `main` cannot be protected on a free plan with private repositories. | No protection and no hook: the rules in `AGENTS.md` are enough. |
| D3 | How are the dev tools installed? | `cargo install --locked`, by the brain. |
| D4 | Licence allowlist | MIT, MIT-0, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0, CC0-1.0, Unicode-3.0. MPL-2.0 excluded. |
| D5 | An empty `systems/canary` crate for the dependency rules and build budgets | Kept until real system crates exist. |
| D6 | `xtask` dependencies | `serde` + `serde_json` only. |
| D7 | Council and merging | The council runs before every pull request and stops when the average reaches 8 or after 3 rounds. The pull request merges when Greptile gives 5/5 (and CI, once it exists, is green). |
| D8 | CI runner | Blacksmith is not configured yet; the pull request gate runs on the self-hosted runner meanwhile (task 0.6). |
| D9 | Contract changes | Not approved pull request by pull request: they go in their own commits, are listed under "Contract changes" in the pull request, and the owner reviews them in the `dev → main` review (owner, 2026-12-03). Replaces "the owner approves each contract pull request" (plan §5). |
| D10 | Size of pull requests | Reviews cost money (Greptile about $1 each), so work is grouped into big batches: one pull request, one council, one Greptile review per batch; all fixes of a round pushed at once. Replaces the ~800-line cap; split only above roughly 15,000 changed lines, not counting generated files and fixtures: a batch is normally a whole system or a large part of one, since the emulator is expected to exceed 500k lines (owner, 2026-12-03; first set at 3000, raised the same day). |
| D11 | Council reviewers | Council reviewers: identical brief, full review each; no angles or rotation (owner, 2026-12-03). Replaces plan §13.3 item 2. |

## Not in Phase 0

PostgreSQL and `sqlx` (Phase 1), the `Packet` derive and ciphers (Phase 1), the simulator, headless client, scenarios
and MCP (Phase 2), memory budgets (Phase 2), `iai-callgrind` benchmarks (Phase 4).
