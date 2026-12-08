# 0002: Build-time budgets and 6 build jobs per slot

- **Status:** accepted
- **Date:** 2026-12-03, decided by the brain under the plan (§5.1 asks for budgets; task 0.9 asks for the numbers and
  the choice between 3 and 6 jobs per slot).

## Context

Build time is a tracked metric: exceeding a budget is a bug (plan §5.1). `cargo xtask buildtime` measures four
builds of the committed `HEAD` in a temporary `git worktree` with its own target directory, then a clean build of the
same commit in a second worktree to see whether sccache hits across worktrees, and removes both; `--check` (run
nightly) fails when a measurement exceeds `xtask/budgets.json` or the second worktree gets no cache hits. Each build slot
(plan §12) gets `CARGO_BUILD_JOBS` = threads ÷ slots, which is 6 on the 12-thread agent machine; 3 would leave room
for more parallel work at the cost of slower builds.

## Measurement

Rust 1.100.1, dev profile, mold, WSL2 on the agent machine (Ryzen 5 5600X, 12 threads). Two runs of
`cargo xtask buildtime` at commit 697694b (run 1 with `--compare-jobs`), each in fresh temporary worktrees; the
workspace holds empty skeletons plus `xtask` with `serde` and `serde_json` (outside the workspace-hack).

| Measurement | Run 1 | Run 2 | Budget (worst × 1.5, rounded up) |
|---|---|---|---|
| Clean workspace build, no sccache, 3 jobs | 10.3 s | not run | none (comparison only, `--compare-jobs`) |
| Clean workspace build, no sccache, 6 jobs | 8.0 s | 7.8 s | **12 s** |
| Clean workspace build, warm sccache | 4.4 s | 3.8 s | **7 s** |
| `server` after a one-line change in `systems/canary` | 0.3 s | 0.4 s | **1 s** |
| `server` after a one-line change in `ids` | 0.2 s | 0.2 s | **1 s** |
| Clean build of the same commit in a second worktree: sccache hits, misses | 9, 3 | 9, 3 | at least one hit |

The first measurement (2026-12-03, in the live tree's `target/buildtime`) gave 7.9-8.0 s, 4.1-4.8 s, 0.4 s and
0.2-0.3 s; the warm-cache budget drops from 8 s to 7 s. One test run of the new command measured 10.2 s for the clean
6-job build, still inside its budget. The sccache counters belong to the user's sccache server, so another build of
the same user running at the same time can add hits; it cannot hide a zero-hit second worktree unless it also hits.

A build of `server` with no change takes 0.06 s, so the incremental numbers are real rebuilds. sccache is disabled
for the first two rows with `RUSTC_WRAPPER=` and `CARGO_BUILD_RUSTC_WRAPPER=` (both empty); its statistics confirm
that such a build sends it no requests.

The budgets catch a slowdown (task 0.9, R2-8): on a scratch branch (since deleted) a generic `heavy::<N>()` in
`systems/canary`, instantiated 10,000 times, made `cargo xtask buildtime --check` fail with "incremental_canary:
7.0s exceeds the budget of 1s" and "clean_sccache_warm: 8.8s exceeds the budget of 7s".

## Decision

- Budgets as in the table, in `xtask/budgets.json` (JSON, so `xtask` needs no TOML parser; D6). Whole seconds,
  measured value × 1.5 rounded up; re-tuned at the end of every phase, as the crates fill up.
- **6 jobs per slot** (`CARGO_BUILD_JOBS` = threads ÷ 2): a clean build is about 25 % faster than with 3, and two
  slots at 6 jobs together use the 12 threads without oversubscribing them. The 3-job build runs only with
  `--compare-jobs`.

## Consequences

- With empty crates the numbers are mostly fixed costs (cargo start-up, `serde_derive`, linking); the budgets say
  little yet and will tighten or loosen with real code. A budget of 1 s for the incremental builds leaves room for
  noise from the other slot.
- Rejected: 3 jobs per slot (slower, and the two slots already bound the machine's load); budgets in TOML (needs a
  dependency for one small file).

## Note, 2026-12-03: what the incremental probes measure

In Phase 2 `incremental_system` measured 4.0–4.4 s against its budget of 4 s, while the same one-line change rebuilt in
about 1 s in a working tree. The probe built `-p server -p testkit` right after the `--workspace` build: in a fresh
target that first package-set build recompiles `proto-derive` and every crate above it (`packets`, `lobby`, `runtime`,
`server`, `testkit`) with no change at all, because the proc-macro's unit differs between the two selections (its
`-C metadata` hash changes; the flags do not). `xtask buildtime` now builds each probe's package set once, unmeasured,
before the change, so the number is the inner loop's cost. The budgets stay as they are; they are re-tuned at the end of
the phase.

## Note, 2026-12-04: the Luau VM in the clean build

Task 2.11 adds `mlua` with Luau (decision D24), whose VM and compiler build from C++ (`luau0-src`) in the `scenario`
crate only. Two runs of `cargo xtask buildtime --check` at a39be81 measured the clean build without sccache at 72.1 s
and 72.5 s at 6 jobs (budget 52 s; the C++ build alone takes about 46 s at 3 jobs), so `clean_no_sccache_jobs6` is
re-tuned by this decision's rule to 109 s (72.5 × 1.5, rounded up); a third run at 86688a7, with the other build slot
busy, gave 103.9 s. The warm-cache build measured 14.1 s, 12.8 s and 14.0 s against 14 s: sccache does not cache the
C++ objects, which build in every clean build, so `clean_sccache_warm` is re-tuned to 22 s (14.1 × 1.5, rounded up).
The other budgets stay: the incremental builds 1.0–1.1 s (`systems`) and 1.9–2.2 s (`ids`, budget 2 s). The `ids` probe gave 1.8–2.7 s on
the base commit too, with the other build slot busy (load average 8): machine noise, not this change. Nothing in the
game crates' inner loop rebuilds `mlua`.

## Note, 2026-12-04: task 2.12's re-tune

The note above says the incremental budgets stayed; task 2.12 (the `telemetry` crate, the recorder, the swarm and the
budget code) then re-tuned two by this decision's rule (1f8844f), on its branch: the clean build with a warm sccache
measured 14.6 s and 13.6 s against 14 s, so `clean_sccache_warm` became 22 s (14.6 × 1.5, rounded up: the value 2.11's
note also reached), and the incremental build after a one-line change in `ids` measured 2.0 s and 2.2 s against 2 s
(the rebuild now includes the larger `shard` and `testkit`), so `incremental_ids` became 4 s (2.2 × 1.5 = 3.3, rounded
up). `clean_no_sccache_jobs6` (109 s) and `incremental_system` (4 s) stay.

## Note, 2026-12-08: the runner moved to the VPS

The self-hosted runner now runs on the agent VPS (`nosvibe-vps`, 16 cores; `docs/process/self-hosted-runner.md`); the
WSL runner is stopped. Its first nightly (`cargo xtask buildtime --check` at `dev` 09eefe38, the end of Phase 8, one
run) measured: clean build without sccache 63.1 s (budget 109 s), with a warm sccache 5.0 s (22 s), the incremental
build after a one-line change in a system 4.1 s (4 s) and in `ids` 19.8 s (4 s). The two incremental budgets had not
been measured since Phase 2 (the WSL runner's nightly stopped at `xtask check` from Phase 6 on), so the growth of
Phases 3–8 and the change of machine both sit in these numbers. Re-tuned by this decision's rule:
`incremental_system` 7 s (4.1 × 1.5, rounded up) and `incremental_ids` 30 s (19.8 × 1.5, rounded up). The `ids`
probe now rebuilds nearly the whole workspace (every crate depends on `ids`), so its 9× growth since Phase 2 is
expected in kind; *open:* whether its size is, which a later look at the probe's rebuilt crates settles.
