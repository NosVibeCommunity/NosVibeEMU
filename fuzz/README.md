# Fuzz targets

Fuzzing of decoding and the ciphers (plan §10.1). This folder is its own Cargo workspace: the main build, `cargo
xtask check` and the workspace's dependency policy never see it. Its one dependency, `libfuzzer-sys` (MIT or
Apache-2.0), is only used here.

| Target | What it checks |
|---|---|
| `login_stream` | the login server's decoder on arbitrary bytes cut into arbitrary reads; every packet read as both sign-in packets |
| `channel_stream` | the channel server's decoder with an arbitrary session key (or the handshake rule) and read size; every packet read as the client lines the server reads |
| `packing` | unpacking arbitrary bytes; packing by either side round-trips |
| `packet_lines` | decoding arbitrary packet bodies; a packet that decodes re-encodes to a line that decodes to the same packet |

Every target must never panic; `packing` and `packet_lines` also assert their round trips.

## Running

With `cargo-fuzz` and a nightly toolchain (`cargo install cargo-fuzz`, `rustup toolchain install nightly`), from the
repository root:

```sh
cargo +nightly fuzz build
cargo +nightly fuzz run channel_stream -- -max_total_time=600 -max_len=4096
```

Without them, on stable, the same coverage instrumentation `cargo fuzz` uses (no address sanitizer), from this
folder:

```sh
RUSTFLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 \
  -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table \
  -Cllvm-args=-sanitizer-coverage-trace-compares -Cdebug-assertions -Coverflow-checks" \
  cargo build --release --target x86_64-unknown-linux-gnu
./target/x86_64-unknown-linux-gnu/release/channel_stream -max_total_time=600 -max_len=4096
```

`--target` keeps the instrumentation away from build scripts, which cannot link it.
