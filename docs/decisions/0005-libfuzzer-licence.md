# 0005: `libfuzzer-sys` may carry libFuzzer's NCSA licence; the fuzz workspace's licences are checked

- **Status:** proposed (the owner reviews it with the Phase 1 batch: it changes `deny.toml`)
- **Date:** 2026-12-04, Phase 1 council fixes.

## Context

The fuzz targets (`fuzz/`, its own Cargo workspace) depend on `libfuzzer-sys`, licensed `(MIT OR Apache-2.0) AND
NCSA`: the crate bundles and links LLVM's libFuzzer, whose licence is the University of Illinois/NCSA Open Source
Licence. `cargo deny` never looked at the fuzz workspace, so this went unchecked. NCSA is a permissive licence of the
BSD family (OSI approved, no copyleft), within `AGENTS.md` §1.7's "MIT, Apache-2.0, BSD, ISC, Zlib and similar".

## Decision

1. `deny.toml` gets one per-crate exception: `libfuzzer-sys` may use `NCSA`. The general allowlist does not change, so
   no other crate brings NCSA in unnoticed.
2. The nightly workflow checks the fuzz workspace with the same `deny.toml` (`cargo deny --manifest-path
   fuzz/Cargo.toml --locked check licenses bans sources`), next to its bounded fuzz runs.
3. `ids`, `proto-derive` and `packets` leave the workspace-hack (`.config/hakari.toml`), like `proto`: they have no
   external dependency, so the unification gives them nothing, and the fuzz workspace, which builds them, then does not
   compile tokio and the rest of the server's unified set.

## Consequences

- The fuzz binaries ship nowhere; libFuzzer's runtime is linked only into them, never into the server.
- The main workspace's `cargo deny check` sees an exception for a crate it does not use; cargo-deny reports it as a
  warning, not an error.
- Rejected: a second `deny.toml` for the fuzz workspace (two allowlists drift apart); adding NCSA to the general
  allowlist (wider than needed).
