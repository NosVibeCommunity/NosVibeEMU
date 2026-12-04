# Fuzz targets

Fuzzing of decoding and the ciphers (plan §10.1). This folder is its own Cargo workspace: the main build and `cargo
xtask check` never see it, and the protocol crates it builds are outside the workspace-hack, so it does not compile
the server's dependencies. Its one dependency, `libfuzzer-sys` (MIT or Apache-2.0, and NCSA for the libFuzzer runtime
it links; decision 0005), is only used here. `Cargo.lock` is committed: every command below uses `--locked`.

The nightly workflow (`.github/workflows/nightly.yml`) checks its licences and runs every target for a bounded time
with the stable commands below:

```sh
cargo deny --manifest-path fuzz/Cargo.toml --locked check licenses bans sources   # from the repository root
```

| Target | What it checks |
|---|---|
| `login_stream` | the login server's decoder on arbitrary bytes cut into arbitrary reads; every packet read as both sign-in packets |
| `channel_stream` | the channel server's decoder with an arbitrary session key (or the handshake rule) and read size; every packet read as the client lines the server reads, in the lobby and in the world |
| `packing` | unpacking arbitrary bytes; packing by either side round-trips |
| `packet_lines` | decoding arbitrary packet bodies (every client packet, and the server packets with a layout of their own); a packet that decodes re-encodes to a line that decodes to the same packet |

Every target must never panic; `packing` and `packet_lines` also assert their round trips.

## Running

With `cargo-fuzz` and a nightly toolchain (`cargo install cargo-fuzz`, `rustup toolchain install nightly`), from the
repository root:

```sh
cargo +nightly fuzz build --locked
cargo +nightly fuzz run --locked channel_stream -- -max_total_time=600 -max_len=4096
```

Without them, on stable, the same coverage instrumentation `cargo fuzz` uses (no address sanitizer), from this
folder:

```sh
RUSTFLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 \
  -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table \
  -Cllvm-args=-sanitizer-coverage-trace-compares -Cdebug-assertions -Coverflow-checks" \
  cargo build --locked --release --target x86_64-unknown-linux-gnu
./target/x86_64-unknown-linux-gnu/release/channel_stream -max_total_time=600 -max_len=4096
```

`--target` keeps the instrumentation away from build scripts, which cannot link it.
