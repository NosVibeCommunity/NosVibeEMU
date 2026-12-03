# 0003: Runtime-checked queries, hand-written repository futures, argon2id over the client's digest

- **Status:** proposed (the owner reviews it with the Phase 1 batch: it touches the new dependencies and migrations)
- **Date:** 2026-12-03, task 1.2.

## Context

Task 1.2 adds `persistence` on PostgreSQL with `sqlx`. Three choices shape every query and caller that follows:

1. `sqlx` checks queries either at compile time (`query!`, a proc macro that asks a database, or committed offline
   data in `.sqlx/`, for the types of every query) or at run time (`query` with `bind`, rows read by column name).
2. The repositories need two backends (PostgreSQL, in memory) behind one boundary that `net` and `testkit` call, and
   plan §5.1 stops generics at crate boundaries and rules out `async-trait`.
3. The stored credential must work with what the client sends: the login packet carries the SHA-512 of the password
   as hex, the channel handshake and the character deletion carry the password itself (reference server: login and
   channel entry handlers, character deletion handler; `docs/spec/characters/data.md`).

## Measurement

Clean build of an empty library depending on `sqlx` 0.9.1 (`postgres`, `runtime-tokio`, `migrate`), Rust 1.100.1,
6 jobs, no sccache, mold, on the agent machine; one run each while another agent built in parallel, so ±1 s:

| Features | Crates | Clean build |
|---|---|---|
| without `macros` (chosen) | 136 | 16.2 s |
| with `macros` | 157 | 17.6 s |

The clean-build gap is small because the proc macro shares the dependency builds with the library in the dev
profile. The larger costs of `query!` are not in that number: each macro call reads its offline data (or connects to
a database) on every rebuild of `persistence`, and every schema change needs `cargo sqlx prepare` (one more tool to
install at a pinned version, here and in CI) plus a CI check that the committed data is current.

## Decision

1. **Runtime queries.** `persistence` uses `sqlx::query(...)` with `bind` and reads rows by column name, converting
   every signed SQL integer into its Rust type with a range check (a bad value is `RepoError::Corrupt`, naming the
   column). Column lists live in one `macro_rules!` per table so `concat!` builds each query as a `&'static str`.
   **Every query runs in the shared repository suite against a real PostgreSQL 18** (a scratch database per test,
   locally on the agent machine and in CI on Blacksmith), which catches what `query!` would: wrong columns, wrong
   types, wrong SQL. Migrations are embedded with `include_str!` and run by `sqlx`'s `Migrator` (feature `migrate`,
   no `migrate!` macro), checksums and advisory lock included.
2. **Boxed futures, `dyn` at the boundary.** `AccountRepository` and `CharacterRepository` return
   `Pin<Box<dyn Future + Send>>` (`RepoFuture`), so callers hold `Arc<dyn ...>` (`Repositories`) and nothing outside
   the crate is generic over a backend. One allocation per call is noise next to a database round trip, and these
   calls are not per-packet (login, the character screen, saves). Native `async fn` in traits was rejected: it is
   not `dyn`-compatible, so callers would be generic over the backend.
3. **argon2id over the 64-byte SHA-512 digest.** Every form the client sends reduces to the digest
   (`ClientPasswordDigest`); the stored credential is an argon2id PHC string of it (OWASP parameters: 19 MiB, 2
   passes, 1 lane), carrying its own salt and parameters. Hashing runs on tokio's blocking pool, at most 2 at a time
   (a semaphore whose permit moves into the blocking task), so a burst of logins queues instead of stalling the
   runtime. An unknown login name costs the same work (`verify_unknown`), so timing does not reveal which names exist.

## Consequences

- A query mistake shows when the tests run, not when `persistence` compiles. `cargo xtask check` runs the PostgreSQL
  tests with no setup here (default URL: the socket on port 5433) and CI runs them against a service container, so a
  broken query cannot reach `dev` unnoticed.
- No `.sqlx/` offline data to keep current, no database or `sqlx-cli` at build time.
- The reference server stores the bare SHA-512 hex, which an attacker with the table can replay as a login
  (the login packet sends exactly that) or crack quickly; argon2id makes a stolen table expensive to use. There is no
  import of old accounts (plan §9), so nothing has to read the old format.
- Rejected: `query!` with offline data (workflow cost above, for checks the suite already makes); the `async-trait`
  crate (`AGENTS.md` §6); an enum over the two backends (closes the set of backends inside this crate, and callers
  would still match on it).
- Build time: the dependencies of `persistence` (mostly `sqlx` with `url`, `tokio`, `argon2`) raise the clean
  workspace build from 8 s to 32.4 s and 34.0 s (two runs of `cargo xtask buildtime`, 6 jobs, no sccache) and the
  warm-sccache build from 4 s to 8.8 s and 8.9 s; the incremental builds stay at 0.5 s (`systems/canary`) and 0.6 s
  (`ids`). The budgets in `xtask/budgets.json` move to 52 s and 14 s (worst × 1.5, rounded up, decision 0002).
- Default features we cannot turn off: `sqlx-core` depends on `tracing` with its default features, which include
  the `tracing-attributes` proc-macro, so that macro is compiled whenever `persistence` is, and `cargo hakari`
  unifies `tracing` with those features in `workspace-hack`. Our own manifests keep `default-features = false`
  (`AGENTS.md` §1.7); the exception is upstream's and is accepted here (council round 3 of the Phase 1 batch).
