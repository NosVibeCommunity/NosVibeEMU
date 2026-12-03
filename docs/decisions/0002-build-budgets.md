# 0002: Build-time budgets and 6 build jobs per slot

- **Status:** accepted
- **Date:** 2026-12-03, decided by the brain under the plan (§5.1 asks for budgets; task 0.9 asks for the numbers and
  the choice between 3 and 6 jobs per slot).

## Context

Build time is a tracked metric: exceeding a budget is a bug (plan §5.1). `cargo xtask buildtime` measures four
builds in `target/buildtime`; `--check` (run nightly) fails when one exceeds `xtask/budgets.json`. Each build slot
(plan §12) gets `CARGO_BUILD_JOBS` = threads ÷ slots, which is 6 on the 12-thread agent machine; 3 would leave room
for more parallel work at the cost of slower builds.

## Measurement

Rust 1.100.1, dev profile, mold, WSL2 on the agent machine (Ryzen 5 5600X, 12 threads). Two runs of
`cargo xtask buildtime`; the workspace holds empty skeletons plus `xtask` with `serde` and `serde_json`.

| Measurement | Run 1 | Run 2 | Budget (worst × 1.5, rounded up) |
|---|---|---|---|
| Clean workspace build, no sccache, 3 jobs | 10.4 s | 11.2 s | none (comparison only) |
| Clean workspace build, no sccache, 6 jobs | 7.9 s | 8.0 s | **12 s** |
| Clean workspace build, warm sccache | 4.8 s | 4.1 s | **8 s** |
| `server` after a one-line change in `systems/canary` | 0.4 s | 0.4 s | **1 s** |
| `server` after a one-line change in `ids` | 0.3 s | 0.2 s | **1 s** |

A build of `server` with no change takes 0.06 s, so the incremental numbers are real rebuilds. sccache is disabled
for the first two rows with `RUSTC_WRAPPER=` and `CARGO_BUILD_RUSTC_WRAPPER=` (both empty); its statistics confirm
that such a build sends it no requests.

## Decision

- Budgets as in the table, in `xtask/budgets.json` (JSON, so `xtask` needs no TOML parser; D6). Whole seconds,
  measured value × 1.5 rounded up; re-tuned at the end of every phase, as the crates fill up.
- **6 jobs per slot** (`CARGO_BUILD_JOBS` = threads ÷ 2): a clean build is about 25 % faster than with 3, and two
  slots at 6 jobs together use the 12 threads without oversubscribing them.

## Consequences

- With empty crates the numbers are mostly fixed costs (cargo start-up, `serde_derive`, linking); the budgets say
  little yet and will tighten or loosen with real code. A budget of 1 s for the incremental builds leaves room for
  noise from the other slot.
- Rejected: 3 jobs per slot (slower, and the two slots already bound the machine's load); budgets in TOML (needs a
  dependency for one small file).
