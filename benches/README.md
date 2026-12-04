# Instruction-count benchmarks

The instruction count of one walk-shaped packet through a warm shard (plan §11, decision D26,
`docs/spec/toolkit/budgets.md` §4), under callgrind with `iai-callgrind` 0.16.2. This folder is its own Cargo workspace,
as `fuzz/` is: the main build and `cargo xtask check` never compile it or its dependency. `Cargo.lock` is committed
(seeded from the main workspace's, so the shared crates have the same versions); every command uses `--locked`.

`cargo xtask bench` runs it nightly on the self-hosted runner and checks `packet_dispatch_instructions` against
`xtask/budgets.json`. It needs valgrind and the harness's runner binary of the same version:

```sh
cargo install iai-callgrind-runner --version 0.16.2 --locked
cargo bench --locked --manifest-path benches/Cargo.toml --bench dispatch --target-dir target/benches
cargo deny --manifest-path benches/Cargo.toml --locked check licenses bans sources   # its licences (nightly)
```

`iai-callgrind` (MIT or Apache-2.0) brings proc-macros (`iai-callgrind-macros`, and `proc-macro-error2`, which a
future Rust will reject: a warning today). They are allowed here only because nothing else compiles this workspace.
