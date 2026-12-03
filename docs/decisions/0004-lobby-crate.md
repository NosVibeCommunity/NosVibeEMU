# 0004: The pre-world logic is its own crate, `lobby`; game codes live in `ids`

- **Status:** proposed (the owner reviews it with the Phase 1 batch: it changes the crate graph and `ids`)
- **Date:** 2026-12-03, task 1.3.

## Context

Before a character enters the world, a session signs in (password or launcher code), gets the server list, enters a
channel and picks a character (plan §3: phases of a session, I/O bound, on the tokio runtime). That logic needs the
repositories and starting values of `persistence`, the packets, and the connections. The crate graph allowed `net` only
`ids`, `proto` and `packets`, so the logic is either a module of `net` (and `net` gains `persistence`) or a crate of its
own.

Separately, `packets` and `persistence` each defined `Class`, `Gender`, `HairStyle`, `HairColor` and a character slot,
while `ids` already had `CharacterSlot`.

## Decision

1. **`net` is the transport only**: listeners, per-IP connection limits, the per-connection read side (framing,
   ciphers, codepages, client packet numbers), the bounded output queue and its writer task, timeouts, the shutdown
   signal, a per-IP rate limiter. It knows nothing of accounts or characters and keeps its edges (`ids`, `proto`,
   `packets`).
2. **`lobby`, a new library crate**, holds everything before the world: the session registry (one session per account
   across the login and every channel, with the state machine *authenticating → choosing a character → in the world
   → leaving*), the login flows, the server list, the channel handshake, the character screen, and the typed
   hand-over to the world (`WorldEntry`, delivered through the `WorldGate` trait). It may depend on `ids`, `proto`,
   `packets`, `net`, `persistence` and `content` (starting values, forbidden names and texts become content data).
   It is relaxed (I/O, clock, hash maps), like `net`.
3. **`server` composes**: configuration, migrations, logging, the stub world; `testkit` uses the same `lobby` entry
   point (`Lobby::start`) over real TCP, so the tests run the code the binary runs.
4. **Game codes in `ids`**: `Class`, `Gender`, `HairStyle`, `HairColor` (with `UnknownCode`) are small, wire- and
   storage-stable code tables. `ids` is the only crate both `packets` and `persistence` may depend on, has no
   dependencies, and is already where the game's numbers get types. `packets` sends them with `#[packet(as = u8)]`;
   `persistence` stores the same codes. `ids::CharacterSlot` is the only slot type; the four-slot limit of the schema
   is `persistence::CHARACTER_SLOTS`.
5. **The configuration file is TOML**, read with `serde` (derive) and `toml` (parse only, no writer). TOML has
   comments and sections, which an operator edits by hand; `serde` is the one proc-macro the rules already allow
   (`AGENTS.md` §6). Rejected: environment variables only (channels are a list), a hand-written format (a parser to
   maintain), JSON (no comments), YAML (a large parser for a small file).

## Consequences

- `net` compiles in parallel with `persistence` (and its `sqlx` tree); a change in a flow rebuilds `lobby` and
  `server`, not the transport.
- The flows are tested through `lobby` over TCP with both backends (`testkit`), and the transport on its own.
- Phase 2's world consumes `WorldEntry` through `WorldGate`, implemented in `server`; the world crates never see
  `lobby`, `net` or `persistence` (their rules are unchanged).
- `ids` now holds four code tables besides IDs; its "no dependencies" rule is kept.
- Rejected: a module of `net` (would make the transport depend on `persistence` and `sqlx`, and mix the protocol layer
  with account rules); one crate per flow (login, channel): they share the session registry and most of their rules.
- Rejected for the codes: a new crate (one more node for four small types); `packets` or `persistence` owning them
  (each would have to depend on the other, or `persistence` on the protocol).

## Build-time budgets

The incremental budgets were re-tuned with this task's code (`cargo xtask buildtime`, two runs at `c95e71e`; worst
× 1.5, rounded up, as decision 0002 sets): a one-line change in the canary system took 2.3 s and 2.4 s (budget 1 s →
4 s), because it now relinks the `server` binary, which went from an empty `main` to the whole lobby with tokio,
`sqlx`, argon2 and `toml`; a one-line change in `ids` took 1.1 s and 1.0 s (1 s → 2 s), because `lobby`, `testkit` and
`server` now depend on it with real code. Clean builds stay within their budgets (31.7–32.6 s of 52 s without
sccache, 9.1–9.3 s of 14 s with a warm one).
