# 0001: Link with mold

- **Status:** accepted
- **Date:** 2026-12-03, decided by the brain under the plan (§5.1 names `mold`; task 0.2 asks for a measurement).

## Context

Linking is paid on every incremental build of `server`, and the plan picks `mold` as linker. Since Rust 1.90, rustc
links `x86_64-unknown-linux-gnu` with its bundled `rust-lld` by default (through `cc` as the driver), so the question
is whether `mold` is still worth a non-default setup.

## Measurement

The `server` binary in the dev profile (`debug = "line-tables-only"`, `split-debuginfo = "unpacked"`), Rust 1.100.1,
WSL2 on the development machine. `crates/server/src/main.rs` was touched before each build to force a relink; the
linker was wrapped by a script timing only the linker invocation. 11 builds each, the first dropped as warm-up.

| Linker | Setup | `.comment` | Link time, median of 10 (min to max) |
|---|---|---|---|
| `mold` 2.40.4 | `linker = "clang"`, `-fuse-ld=mold` | `mold 2.40.4` | **126 ms** (120 to 136 ms) |
| rustc default | `cc` (gcc 15.2) driving `rust-lld` | `Linker: LLD 23.1.5` | **171 ms** (165 to 186 ms) |

The crates are still empty, so both numbers are mostly driver start-up and the standard library; they say little
about the real gap. Task 0.9 measures again once there is real code and records build budgets.

## Decision

Keep `mold`, as the plan says: `.cargo/config.toml` sets `linker = "clang"` and `-C link-arg=-fuse-ld=mold` for
`x86_64-unknown-linux-gnu`.

## Consequences

- Every machine that builds the workspace needs `clang` and `mold` (the development machine and the self-hosted runner
  have both). A machine without them fails to link; removing the two lines from `.cargo/config.toml` falls back to the
  default linker.
- Rejected for now: the rustc default (`rust-lld`), slower here and not the plan's choice. If task 0.9 finds no
  meaningful gap on real code, a new decision can drop the custom setup.
