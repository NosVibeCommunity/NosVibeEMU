# NosVibeEMU: plan

A game server emulator for the NosTale client, written in Rust from scratch, developed mainly by LLM agents under one
owner. This is the agreed rough plan: the direction and the rules. The detailed plan that the root agent follows is
written from it, phase by phase.

Status: draft for the owner, 2026-12-03.

---

## 1. Goals and principles

1. **The game is the specification.** Behaviour comes from the real game and the real client: packets, numbers on
   screen, the owner's evidence. No existing emulator is a source of truth or a source of code.
2. **Systems, not acts.** Each phase delivers a complete game system (for example *every* equipment upgrade kind at
   once). Acts and world assembly come last.
3. **Everything a designer tunes is data, and data is live.** Live reload is part of the architecture from the first
   line of code, in development and in production.
4. **Simple ownership.** One process. Every piece of state has exactly one owner. No locks in game code.
5. **Built for agents.** Every system can be inspected, driven and verified by an agent without a human.
6. **Built to be proud of.** Measured performance and memory, budgets enforced in CI, fast builds, clean code.

Scale target: about 200 players at peak, 1–5 channels. Performance and memory still matter as much as at a larger
scale.

Lessons from earlier emulators, stated once here and never as structures to copy: splitting one game into many
network services added cost without benefit; static data was copied into every entity; every map and monster was
built at startup; game state was shared between threads behind concurrent collections; sessions polled on timers;
packets were parsed by reflection; live reload was added late, so code had to be policed by tests that scan the
source; damage bonuses were assigned to formula groups by scattered hand-written lookups.

---

## 2. Repositories, licence, visibility

| Repository | Contents |
|---|---|
| `nosvibeemu` | All code, docs, specs, evidence that contains no game data, the importer that reads a user's own client files, and a small hand-written synthetic content set so tests run without real game data |
| `nosvibeemu-content` | Game data converted to our format (from the client's `.dat` and language files), server-only data (drops, spawns, shops, ...), server settings, translations |

- **Both repositories are private for now.** The emulator becomes public when the owner decides it has reached a state
  worth sharing. The content repository can stay private.
- **Public core, not the whole server.** The owner writes about 70 % of the emulator and publishes the core: the best
  base to build on, but not a server ready to ship. Systems that stay private live in a separate private repository
  as ordinary system crates that plug into the public core through `game-api` (the same registration every public
  system uses). The owner's own server binary composes public and private crates.
- **Licence: AGPL-3.0**, in the repository from the first commit. Anyone who runs a modified version as a server must
  offer its full source to the players, and anyone who sells it must hand over the source with the same rights. Because
  the owner holds all copyright (contributions are closed), separate commercial licences remain possible later.
- **The owner is not bound by the AGPL** for their own code: they may run a server with private systems without
  releasing them, and may sell the code under other terms. This holds only while the owner owns everything in the
  repository, so: no outside contributions, and dependencies only under permissive licences
  (MIT, Apache-2.0, BSD, ISC, Zlib and similar). `deny.toml` allowlists exactly those and rejects GPL, LGPL and AGPL
  dependencies.
- **Contributions are closed**, also after going public (`CONTRIBUTING.md` says so).
- **Clean start:** other emulators are not a source, with one exception the owner decided: the owner's reference
  server, read for behaviour, whose code may be taken only when reworked to this codebase's design (decision D12 in
  [phase 1](plan/phase-1.md)). No names of other emulators anywhere in the repository.
- **Before going public:** check that no game data, assets or secrets are in the history, and make the CI safe for a
  public repository (§13.2).

---

## 3. Process topology

**One process.** "Login server", "bazaar server", "friend server" are deployment choices of older designs, not parts
of the game.

| Mode | Processes |
|---|---|
| Production | 1 NosVibeEMU server + PostgreSQL |
| Development, agents, CI | 1 server in dev mode + PostgreSQL |

Inside the process, code is organised by **who owns the state**:

- **Connections:** listeners (the login port and one port per channel, because the client's server list expects
  separate addresses), framing, ciphers, the session state machine (*authenticating → choosing a character → in the
  world → leaving*). Logging in is a phase of a session, not a server.
- **World:** channels, and maps inside them. A character is always owned by exactly one map.
- **Realm-wide systems:** state that spans channels by nature (who is online, friends, whisper routing, families,
  bazaar, mail). Each has one owner at realm scope and is reached by messages like everything else.
- **Content:** live, versioned game data (§7).
- **Persistence:** the database boundary (§9).
- **Control:** admin commands, MCP, metrics (§10).

**Restarts.** Content never needs a restart. Code changes do; the server starts in under ~2 s (lazy maps), and
production updates use a countdown, like any MMO maintenance.

**Far future (one of the last steps): a connection-keeping proxy.** A small process holds the clients' TCP
connections; when the server crashes or restarts it comes back from a snapshot and the clients are reattached with a
short lag. Two rules from day one keep this possible: the connection layer talks to the world only through typed
messages, and all in-memory world state is serializable.

---

## 4. Knowledge pipeline: spec alongside the code

Owner decision, 2026-12-03 (D12, D13 in [phase 1](plan/phase-1.md)); replaces "spec first, reviewed before
implementation".

- **Sources:** the owner's reference server (a working server for the same client) for packets, flows and rules; the
  game itself; evidence in `evidence/` (packet captures, analysis of the client binary, screenshots, videos, community
  calculators, the owner's measurements), with source and confidence: `game` outranks `calculator`, `video`, `wiki`.
- **Implementation tasks** read the sources directly and write a short spec in `docs/spec/<system>/` with the code:
  packets, rules, edge cases, open questions, each rule with its source.
- **The owner reviews spec and code together** in the system's `dev → main` review; implementation does not wait for
  spec approval. The owner's game knowledge enters there and through the open questions.
- Raw game data never goes in the code repository.

---

## 5. Workspace and crates

```
nosvibeemu/
  Cargo.toml  rust-toolchain.toml  .cargo/config.toml  deny.toml  clippy.toml
  LICENSE (AGPL-3.0)  README.md  CONTRIBUTING.md
  AGENTS.md                 the short rules every agent reads first
  docs/
    architecture/  decisions/ (ADRs)  spec/<system>/
  evidence/                 observations backing specs and formulas
  scenarios/<system>/       scenario scripts (§10.2), the regression suite
  xtask/                    check, affected, verify, gen, bench, mem, deps-check, council helpers
  crates/
    ids/          typed IDs; no dependencies
    proto/        framing, ciphers, codepages, packet traits; no_std + alloc
    proto-derive/ #[derive(Packet)]
    packets/      every packet, one module per domain
    content/      loading, validation, versioned store, live reload; re-exports content-kinds
    content-kinds/ the kinds and their schema, tables, grids, problems, reload parts
    effects/      the effect model and the decoders from raw data (§8)
    rules/        pure formulas, stat sheets, the damage pipeline; no I/O, no clock
    world/        maps, shards, timers, spatial index, pathfinding, entity tables, reconcile framework
    realm/        deterministic realm-wide coordinator (directory, routing, friends, families, mail, bazaar)
    game-api/     what systems see: context, events, registration
    systems/      one crate per system (movement, combat, inventory, npcs, shops, upgrades, chat, groups, friends, families, mail, trade, bazaar, ...)
    net/          listeners, connections, output queues, rate limits
    lobby/        sessions, login, channel handshake, character screen (decision 0004)
    persistence/  sqlx, migrations, write-behind
    control/      admin command registry, MCP, metrics
    server/       composition and the binary
    testkit/      deterministic simulator, headless client, scenario runner, replay
  tools/
    damage-lab/   explain, check against evidence, compare candidate formulas (§8.6)
    importer/     reads a user's client files into the content format
```

Dependency rules, enforced by `xtask deps-check`:

- `systems/*` may depend on `game-api`, `rules`, `effects`, `content`, `packets`, `ids`. Never on another system, `net`,
  `persistence`, `tokio`, `sqlx`, the wall clock or global randomness (`clippy.toml` `disallowed-methods`).
- Systems talk through events and a few traits in `game-api`.
- Only `game` lists every system; `server` and `testkit` reach them through it (D17 in `docs/plan/phase-2.md`).
  Handlers, commands and reconcilers register from inside their own crate, so parallel agents rarely edit the same
  file.
- `unsafe` is forbidden outside `proto` and low-level telemetry.
- **Contract changes are flagged:** new external dependencies, and changes to `ids`, `proto`, `game-api`, migrations
  and CI configuration, go in their own commits and are listed under "Contract changes" in the pull request
  description. The owner reviews them in the system's `dev → main` review (owner decision, 2026-12-03).

### 5.1 Compile-time rules, from day one

- The agent's inner loop is `cargo check` on the touched crate; `xtask check --affected` builds and tests only changed
  crates and their dependents.
- Many small crates with thin leaves; a size budget per crate (for example ~15k lines) before it must be split. A
  change to one system recompiles that crate and `server`.
- Generics stop at crate boundaries: concrete types or `dyn` at registration points, so monomorphization does not
  cascade.
- Few proc-macros: one in-house (`Packet`), plus `serde`. No `async-trait`, no macro-heavy frameworks.
- Minimal dependencies with `default-features = false`, allowlisted in `deny.toml`; `cargo-hakari` stops feature
  unification from rebuilding everything.
- Profiles: `debug = "line-tables-only"` in dev, dependencies at `opt-level = 1`, `mold` as linker, split debuginfo.
- Tests: one integration-test binary per crate (`tests/main.rs` with modules), run with `cargo nextest`; `sqlx`
  offline mode; queries only in `persistence`.
- `sccache` shared across agent worktrees, a separate target directory per worktree.
- Build time is a tracked metric with budgets (clean build; incremental rebuild after a one-line change in a system
  crate). Exceeding a budget is a bug.

---

## 6. Runtime

- **Tokio, small** (2–4 threads): sockets, database, control. No game logic.
- **Shards:** a few OS threads, each owning a set of maps and realm-wide systems. Only the owner touches its state.
- **Shard loop:** handle inbox messages on arrival (packets, transfers, commands; no polling floor), run due timers
  (a timer wheel for AI, effects, respawns, casts), tick active maps at a fixed rate, apply content changes at tick
  boundaries, flush output, sleep until the next event.
- **Map lifecycle:** `Cold → Warm → Active → Warm → Cold`. A map nobody visits costs nothing; monsters spawn on the first
  visitor; empty maps wind down. Map grids are shared by every instance and channel. Pathfinding scratch memory belongs
  to the shard thread.
- **Entities:** typed tables per kind (players, monsters, NPCs, companions, ground items), small structs, rare state in
  `Option<Box<_>>`, small lists in `SmallVec`. Entities store IDs of definitions, never copies. A companion's record
  (level, experience, loyalty, HP) belongs to its owner; while in the team it stands on the owner's map instance as an
  entity that follows the owner between maps and is moved by the client's orders ([phase 6](plan/phase-6.md) D116,
  D117).
- **Output:** a broadcast is encoded and encrypted once and shared; per-session queues are bounded; slow readers are
  disconnected.
- **Faults:** a panic is contained to its map; its players are moved to safety; the shard keeps running.
- **Determinism:** game crates take time and randomness from their context, so the simulator can reproduce anything.

---

## 7. Content and live reload

### 7.1 The model

- **Content is a versioned, immutable snapshot**: one table per kind plus derived indexes. Unchanged tables are shared
  between versions. Typed IDs, dense tables, interned text, one text blob per language. A binary cache gives a fast
  boot. *Phase 3 ([phase 3](plan/phase-3.md) D48, D49): the cache comes when the full content's load passes 500 ms
  (30–40 ms in Phase 3); interned text comes with the first kind that holds text. Phase 4 ([phase 4](plan/phase-4.md)
  D58, D59): texts arrive with items, one blob per file and language; large kinds keep parsed definitions per file, so
  a one-item reload parses one file.*
- **Live state holds IDs, never definitions.** Code reads definitions through a view borrowed for one step; the
  compiler rejects keeping one. Definition types are not `Clone`.
- **Every system declares what content it reads, and its reload policy for each part it reads** (the policy is the
  reader's, not the kind's; the reader that declares `Reconcile` registers the reconciler: phase 3 D37):
  - `ReadAtUse`: keeps nothing derived (shops, drops, dialogs, settings);
  - `Reconcile(fn)`: keeps derived state and repairs it on change (stat sheets of equipped items, spawned monsters);
  - `Pin`: a running activity keeps the version it started with (a raid in progress, an applied buff).

  The view a system receives exposes **only the parts it declared**, so an undeclared dependency does not compile.
- **Derived data declares its inputs** (drops by monster, recipes by result, skills by class). A change rebuilds only
  the indexes whose inputs changed.

### 7.2 The pipeline

1. **Change set** (dev: the content folder, watched by polling, and an overlay sent over MCP; production: a tagged
   content release checked out and applied by command; any time: MCP), atomic across kinds.
2. **Prepare** off the game threads: parse, build the candidate version, validate everything (schema, references,
   rules, every derived index), diff per kind.
3. **Plan:** what the change touches in the live world ("37 online players carry item 4021; 3 active maps spawn
   monster 333; 1 raid pinned to the old version"). Available as a dry run.
4. **Commit at a barrier:** every shard switches to the new version at a step boundary (a pointer swap), every shard
   taking reloads and clock changes in the same order. Shards share no state, so this needs no stop-the-world pause
   (phase 3 D39).
5. **Reconcile:** declared reconcilers run and clients get what changed; large work is spread over ticks with a budget.
6. **Report:** version, timing per stage, counts, or a refusal with file, field and reason. Nothing changes if any
   step before the commit fails.

Old versions are kept: **rollback is the same pipeline** pointed at an earlier version. Every applied change is logged.

### 7.3 Scope

- Every data kind is reloadable: items, monsters, NPCs, skills, effects, maps, placements, portals, drops, shops,
  recipes, quests, dialogs, instance definitions, texts, all tuning values, damage formula constants.
- Behaviour that designers tune (effects, AI parameters, instance scripts) is data interpreted by Rust. A new *kind*
  of behaviour is code and needs a restart.
- Removed definitions that are still held become inert placeholders, never a crash; production releases may not remove
  IDs that saved data references without a data migration.
- **What comes from where** ([phase 7](plan/phase-7.md) D131, D150): what an NPC's dialog offers is the client's own
  data (`npctalk.dat`), imported at every import like items; shops, recipes and upgrade rates are server-side data,
  converted once from the reference data and then ours (D69).
- **Not in scope for now:** updating the client's own files (names, icons, descriptions) after a reload. The server
  comes first.
- **Proof:** a probe generated from the declarations changes one entity of every kind and checks that every declared
  reader sees it and every reconciler ran.

### 7.4 Scripting

No scripting language in the game server. Instance content (time-spaces, raids, dungeons) is typed data (triggers,
conditions, actions) interpreted by Rust; the vocabulary grows when needed. Escape hatch, only for a documented need:
sandboxed Luau or WASM.

---

## 8. Combat, effects and the damage formula

### 8.1 One language for everything that changes combat

BCards from items, buffs, skills, monsters and specialists, shell options, runes, tattoos, jewellery options, passives
and set bonuses all decode into one typed `Effect`. Combat code never sees raw `(type, subtype, first, second)` numbers.
Decoding happens at content load (and reload); an unknown raw effect is a validation finding in a coverage report.
Effects are decoded by type and subtype, **never by their text** (two effects with identical English text can belong
to different formula groups).

```rust
pub struct Effect { what: EffectKind, when: Activation, condition: Condition, stacking: Stacking, status: Verification }

pub enum Activation { Passive, OnApply, Periodic { every: Ticks }, Trigger(TriggerEvent) }

pub enum EffectKind {
    Stat   { stat: StatId, op: StatOp, value: Value },          // +attack, +crit chance, +resistance
    Damage { bucket: Bucket, op: StatOp, value: Value },        // modifiers applied inside the damage pipeline
    Proc   { chance: Value, action: Action },                   // "X% chance to ..."
    State(StateFlag),                                           // cannot move, immune to ...
    Special(SpecialId),                                         // the few mechanics that need their own code
}
```

- `Condition` (target kind, element, PvE/PvP, attack kind, HP thresholds, has buff, combinations) and `Action` (apply
  buff, modify this hit, heal, deal damage, reflect, remove buffs, ...) are closed enums. Hundreds of BCards become
  rows in a decode table, not code.
- `Verification` (`Verified(evidence)`, `Assumed`, `Unknown`) makes the confidence of every rule visible.
- The same raw BCard can decode differently depending on where it appears (on a skill vs a worn item); the decoder
  knows the context.

### 8.2 Stat sheets

- Each **source** (equipment, upgrades and rarity, shells, runes, tattoos, jewellery, specialist and its points, buffs,
  passives, companions, titles, family, ...) is one file that adds its effects to a builder. A new upgrade system is a
  new source file; combat code does not change.
- **Stacking** is declared per effect kind (`Sum`, `Max`, `UniquePerSource`, `HighestLevelWins`).
- The sheet is a fixed array indexed by `StatId`, conditional damage modifiers in a small list, procs indexed by
  trigger event, states as a bit set. It is rebuilt only when a source changes, never per hit.
- **Provenance** (owner, 2026-12-04): the sheet keeps every contribution with its source (the item instance and its
  slot, the part of it: definition, rarity, upgrade, shell line, rune, cellon; a tattoo; later buffs, skills,
  specialists), its value and the client's own BCard or option text for it in the player's language. Conditional
  bonuses ("when the target is an animal") are kept and shown apart from always-on ones and never enter a total.
- **A stable query API** for the owner's stats widget: `stats.get` over MCP (versioned JSON, stable stat names,
  `stats.schema` describing them) and the game master's `$stats <player> [stat]` (totals and their sources). It
  replaces `stats.explain`.
- Phase 4 builds sheets from class, level and equipment ([phase 4](plan/phase-4.md) D62–D64); Phase 5 adds buffs,
  passive skills and procs at run time ([phase 5](plan/phase-5.md) D88, D96: monsters share one sheet per kind, with a
  buff overlay); Phase 6 specialists and companions ([phase 6](plan/phase-6.md) D110, D119): while transformed, the
  worn card is a source (its definition and effects, the effect of each kind of spent specialist points, the free
  points its level and upgrade give, the `sp_points.*` stats), and each companion on a map has its own sheet from a
  companion base source (its monster definition, level and growth factors), a partner's equipment and card, and its
  buffs. Effects of systems never built (fishing, cooking, pet trainer) are stats on the sheet too, marked dormant.
  Phase 7 ([phase 7](plan/phase-7.md) D139, D148): a card's perfection values, its upgrade buffs above +15 and the
  +20 blessing, and a shell line's upgrade weight (`value + weight × bonus`) are parts of their existing sources.

### 8.3 The damage pipeline

- `rules/combat/pipeline.rs` is the formula, top to bottom: an ordered list of stages, each a small pure function in
  its own file (`stages/`).
- It keeps **named intermediate values** (`base`, `physical`, `element`, `morale`, `sum`), because later stages read
  earlier ones (fairy damage uses damage before defence; crit uses physical before morale).
- **Buckets and multiplier groups:** every damage modifier names its bucket. Within a group values are summed; groups
  multiply each other. Group membership lives in the decode table, so moving a bonus to another group is one line,
  checked against evidence.
- **Each stage declares its rounding** (floor nearly everywhere; some values round up). Boundary tests pin it.
- **Constants are reloadable content** (`formula.toml`, TOML like every kind: upgrade table, hidden defence by
  level, element matrix, crit constants, caps). The structure is code.
- **Named rolls** (`hit`, `crit`, `proc`, `range`) behind a trait: seeded in the game, forced or fully enumerated in
  tests, so "this observed value is impossible under the current formula" can be proven.
- **Trace** (Phase 5, owner, 2026-12-04): any hit can produce a full breakdown (every stage, every modifier with its
  source and client text, taken from the sheet's contributions, every roll). Free when off. Live:
  `combat.explain(attacker, target, skill)` over MCP, a game master's `$trace` (one chat line per hit) and
  `damage-lab explain`; it is tested in game with Phase 4's gear and against the damage lab ([phase 5](plan/phase-5.md)
  D93).
- No allocation per hit with tracing off; benchmarked by instruction count.
- The pipeline returns an outcome (kind, damage, actions); the combat system applies it. Rules never touch the world.

### 8.4 Procs, periodic effects, specials

- Procs are collected by event from the sheet, filtered by condition, rolled, and returned as actions. Chains are
  bounded (a proc cannot re-trigger itself within one hit).
- Periodic effects (bleeding, regeneration) are timers owned by the running buff.
- Specials: one file each, with evidence and tests; the list stays short. A repeating pattern becomes a new `Action` or
  `Condition`.
- Level-scaled values are resolved when an effect becomes active; running buffs keep their values (`Pin`). Worn items
  and passives use `Reconcile`: their sheets are marked dirty on a content change.

### 8.5 Folders

```
crates/effects/src/   model.rs  stat_id.rs  decode/{bcard/<family>.rs, shell.rs, rune.rs, tattoo.rs, jewellery.rs}
crates/rules/src/     stats/{sheet, builder, stacking, explain, sources/*}
                      combat/{context, outcome, rolls, trace, pipeline, stages/*, constants}
                      procs/  special/
crates/systems/combat glue: gather the context, call the rules, apply the outcome, send packets, own the timers
crates/systems/buffs  running buffs, periodic effects, states (Phase 5: monsters, rewards are their own systems)
tools/damage-lab/     CLI over `rules`
evidence/combat/      observations
docs/spec/combat/     damage.md (the formula with links to evidence), effects.md (the effect catalogue)
```

### 8.6 Finding the formula

The real formula is not published. It is found by measurement:

1. **Structure** from the owner's knowledge and community explanations (for example a detailed video walkthrough of
   the damage order) → a first stage order in `docs/spec/combat/damage.md`, every rule marked `Assumed`.
2. **Constants, tables and rounding** from a community damage calculator that is known to be accurate. It answers
   form requests with JSON, so one-variable sweeps, pair tests (add or multiply?) and boundary values can recover
   tables and placements. Scripting it is allowed (owner, 2026-12-04); keep it slow and cached. Its answers are
   evidence with source `calculator`. Phase 5's task 5.5 does it from `damage-lab calc` ([phase 5](plan/phase-5.md)
   D92).
3. **Truth checks in the game** where sources disagree, plus a few end-to-end checks per stage. Source `game`
   outranks everything.

Tooling:

- An **observation** file holds the attacker, target, skill, situation and what was observed (single hits or samples:
  min, max, average, crit rate).
- `damage-lab check` replays all observations and reports passes and misses.
- In the lab, candidate pipelines sit side by side: "v2 explains 212 of 230 observations, v1 explains 180".
- `damage-lab eval` takes and returns JSON, so the owner's external tools run the real implementation.

Open questions already known, each with a test that tells the options apart:

| Question | Option A | Option B | Test | Owner, 2026-12-04 |
|---|---|---|---|---|
| Where does the shell's S% damage apply? | on the base attack, before defence and the +15, rounded up (also raises fairy damage) | on the total after defence | the same weapon with and without S%, against a 0-defence and a high-defence monster | A: before defence |
| Where does a monster's hidden defence apply? | right after the crit multiplier, before morale, element and later multipliers | at the very end | the same character with and without a big attack % buff, against a low and a high level monster | A |
| How do different kinds of "all attack powers +X%" combine? | each kind is its own multiplier | all summed in one group | two bonuses of different kinds (for example a pet buff and the family bonus) | A: kinds multiply, values of one kind add |
| Where do the shell's "damage against plants/animals/..." options apply? | added into S% | a separate multiplier on the total | S% together with a "vs animals" option, against an animal at 0 defence | A: race shells before defence |
| Where does the tattoo attack % apply? | on the base attack, at the "bon" position | on the total | the same hit with and without the tattoo, at two defence levels | A: before defence |
| Do the range penalty and boss reduction also cut morale? | yes (physical + morale) | no (physical only) | a ranged skill at 1 and 4 cells against a much lower level target | A |

Constants, rounding and the remaining open points are found by scripting the damage calculator in Phase 5. Phase 4's
sheet already keeps what the pipeline reads: damage modifiers by bucket and kind, conditional bonuses, each weapon's
own numbers.

---

## 9. Persistence

- PostgreSQL + `sqlx`, migrations run by the server binary, a schema designed for this model. Every player starts
  fresh; there is no import of old data.
- Character: core columns, child tables where queried (items with unique IDs for audits; companions in `mates`, their
  equipment as items: [phase 6](plan/phase-6.md) D117, D118), versioned `jsonb` for the rest (a specialist card's
  progress in the item's `lines`).
- Write-behind for ordinary progress (periodic, on logout, on map change), shops and crafting included. **Economic
  events are durable before the client sees success:** trade (one transaction for both sides), bazaar, mail,
  warehouse, and every upgrade attempt. How ([phase 7](plan/phase-7.md) D141): the change is applied in the world,
  the client's answer is held, a save of the whole character (items, gold, events: one transaction under the save
  version) is sent at once, and the answer is released only when a version at or above it is *stored* (not merely
  superseded). A failed save delays the answer and blocks further economic actions until stored; a lost session
  leaves the database at the state before the attempt, which the client never saw. Being one versioned snapshot, a
  later periodic save carries the same state and a late one is refused as stale.
- An append-only event log for economy and audit: item creation, change, destruction and transfers (`item_events`,
  with `sent`/`received` preserving item IDs in Phase 8, [phase 8](plan/phase-8.md) D155), every gold change with its
  balance (`gold_events`, [phase 7](plan/phase-7.md) D140), trades (atomic two-character save in one transaction,
  D156), and character-plus-realm escrow writes for bazaar, mail parcels and the family warehouse (D156);
  `audit.check` verifies a character (D142) and `audit.realm` verifies cross-character transfers and escrows (D155).
- Repository traits with a Postgres and an in-memory backend for the simulator and fast tests.

---

## 10. Protocol and agent toolkit

### 10.1 Protocol

- `#[derive(Packet)]` generates encode and decode for every packet: one crate shared by the server, the headless
  client and the replay tools. Compile-time rules: no field gaps, optional fields last, rest-of-line strings last.
- A **conformance check** compares the packet registry with what the pinned client binary actually parses (a tool we
  write). This also covers the blind spot of headless testing: the headless client shares our packet definitions, so
  a wrong field order would otherwise pass on both sides.
- Zero-copy reader, writer into pooled buffers, codepages as hand-written tables (D15 in [phase 1](plan/phase-1.md)); fuzzing of decode and ciphers;
  encode/decode round-trip property tests.
- One pinned client build to start.
- Login with password and with the launcher's pipe login (NoS0577) from the first phase.

### 10.2 Testing tools for agents

1. **One admin command registry, three front ends:** MCP tools, a CLI and in-game GM commands, generated from typed
   command structs. Every system ships its own commands.
2. **MCP inside the server** (off unless configured, loopback only, with a token; in production every command but
   the development-only ones, D32 in [phase 2](plan/phase-2.md) and `docs/spec/toolkit/commands.md` §4): inspect
   maps, entities, players, sessions; spawn, give, teleport, apply character fixtures; capture and inject packets;
   `wait.packet` / `wait.event` / `wait.log` so agents assert instead of sleeping; `content.plan / apply / status /
   rollback / check`; `stats.get`; `combat.explain`; `audit.check`; forced upgrade outcomes (`upgrade.force`, dev
   only: [phase 7](plan/phase-7.md) D143); logs, metrics, memory per subsystem; freeze and advance time in dev.
3. **Deterministic simulator:** the real game code on one thread with a virtual clock, seeded randomness, in-memory
   persistence and fake connections. Golden packet transcripts make behaviour changes visible in review.
4. **Headless client and scenario scripts**, the main way agents test:
   - **Luau** scripts (typed Lua), used only by the test kit, with generated type definitions and docs for the API.
   - **One script, two modes:** simulator mode (in-process, virtual time: a 10-minute buff expires in milliseconds,
     deterministic; CI runs every scenario this way) and live mode (real TCP against a running dev server).
   - **Shortcuts:** `quick_login(fixture)` puts a ready character straight into the world; character fixtures in YAML
     (class, level, equipment, specialists, inventory, position). Login and character selection get their own
     scenarios.
   - Several clients in one script (trade, groups, bazaar); a swarm mode for load and memory tests.
   - `scenarios/<system>/*.luau` is the regression suite.

   ```lua
   local p = quick_login("swordsman_lv90_sp4", { map = 1, x = 50, y = 50 })
   local m = world.spawn_monster(333, { x = 52, y = 50 })
   p:use_skill(0, m)
   local hit = p:expect("su", { target = m, within_ms = 1500 })
   assert(hit.damage > 0)
   time.advance(60000)
   ```
5. **Real client:** the owner tests each finished system in the full client before `dev → main`. Real-client
   tooling for agents is designed later.
6. **Packet recorder and replay:** an in-game bug becomes a failing simulator test.

**Verification ladder** (in `AGENTS.md`): `xtask check` → scenarios in simulator mode → the same scenarios live against
a dev server → `xtask verify` writes an evidence block for the pull request.

---

## 11. Performance and memory targets

Enforced in CI; not yet measured.

| Item | Target |
|---|---|
| Idle server, all content, 1 channel | ≤ 120 MB RSS |
| Each extra idle channel | ≤ 5 MB |
| Active map with 50 monsters | ≤ 250 KB |
| Busy map tick p99 (100 players, 200 monsters) | ≤ 2 ms (Phase 5 measures it: [phase 5](plan/phase-5.md) D102) |
| Typical client packet, parse and dispatch | ≤ 2 µs |
| Server start to accepting connections | ≤ 2 s |
| Reload of one item, end to end | ≤ 50 ms |

Tactics: lazy maps, shared grids, thread-owned scratch, IDs instead of copies, no polling, broadcasts encoded once,
`mimalloc` or `jemalloc` with per-subsystem byte counters, a memory gate that warms maps with bots and lets them idle
out, instruction-count benchmarks (`iai-callgrind`) for the hot paths.

---

## 12. Development environment

- **Machine:** the owner's PC as a dedicated agent machine (Ryzen 5 5600X, 6 cores / 12 threads, 32 GB). Everything runs
  inside **WSL2 (Ubuntu)**: repositories in the WSL file system (never `/mnt/c`), agent CLIs, Rust, PostgreSQL, the
  server. The game client can run on the Windows side against the server over localhost for the owner's tests.
- `.wslconfig`: about 24 GB memory, all 12 processors, swap, no idle shutdown.
- **Per task:** its own git worktree, its own server instance with its own ports and its own database (cloned from a
  template).
- **Build slots:** 2 machine-wide slots taken by `xtask` before compiling; `CARGO_BUILD_JOBS` per worktree = cores ÷
  slots. Reading, planning and reviews run in parallel freely; builds queue.
- Disk: NVMe with 150–200 GB free; old target directories are cleaned automatically.
- If hardware changes later: more cores and 64 GB first; x86 with fast cores over ARM.

---

## 13. Workflow, review and CI

### 13.1 Branches

- `feature/*` → `dev`: after `xtask verify`, the review council (§13.3) and Greptile. Little human review.
- `dev` → `main`: when a whole system is complete, after the owner's deep review and full-client test. The review comes
  with a generated **system dossier**: spec, packets, scenarios and transcripts, commands, open questions, evidence
  coverage, benchmark and memory numbers.

### 13.2 CI within budget

- Most verification runs on the agent machine before a push; `xtask verify` records the results in the pull request.
- **Blacksmith** runs a lean required gate per pull request: fmt, clippy, deny, tests of affected crates, with a warm
  cache. (3000 free minutes; Rust builds use them fast.)
- **Heavy suites** (full scenario corpus, bot soak with gold and item conservation checks, memory budget, fuzzing,
  benchmarks, full-content import) run nightly on `dev` and before `dev → main`, on a **self-hosted runner on the agent
  machine** (no minutes used). Full-content tests run only there, with read-only access to the content repository.
- **When the repository goes public:** the self-hosted runner must never run code from forks. Workflows run only for
  branches of the repository itself, and fork pull requests need approval.

### 13.3 The review council

Before a pull request is opened:

1. The implementation agent has passed `xtask verify` and attaches its evidence block. Council members **do not build,
   test or run anything**; they read the diff, the spec and the repository, and trust the evidence.
2. **Three reviewers** (Claude Opus 5.5, GPT 6.2 Sol, Gemini 4 Neon) get the **same brief**, and each reviews
   **everything** on the branch: correctness against the spec; architecture and contract rules (`AGENTS.md`);
   performance, memory and live-reload compliance. No angles, no rotation (owner decision, 2026-12-03).
3. **Structured output:** findings with severity (blocker / major / minor), file and line, a concrete failure scenario
   and a suggested fix, plus a score from 1 to 10 against a written rubric ("would merge into `dev` as is").
4. **One round, no gate** (owner, 2026-12-04: "One council round, then fix, and then PR. Greptile and Devin should
   find the issues that were left"): the score is recorded, not gated on.
5. **Fixes:** the implementer fixes or answers each finding with evidence and checks every fix against each caller
   and concurrent path; then the pull request opens.
6. **Batches, not small diffs:** one pull request per batch of related work, so each council and each bot review
   covers a lot (owner decision, 2026-12-03: reviews cost money). A batch is a whole system or a whole phase part,
   **whatever its size: no line limit** (owner, 2026-12-04: "I don't want to be limited by this LoC"); split only for a
   real reason (independent parts, a review tool that cannot take the diff).
7. **Greptile and Devin** then review the pull request; their findings go through the same fix-or-answer step, all
   fixes pushed once. The root agent merges into `dev` when Greptile's confidence score is 5/5 and CI is green.

---

## 14. Roadmap by systems

Every phase ends with a system the owner reviews as a whole.

0. **Foundations:** repository, licence, `AGENTS.md`, `xtask`, CI, council workflow, compile-time budgets, crate
   skeletons and contracts.
1. **Connection and identity:** framing, ciphers, login (password and pipe login), character list, create, delete,
   select; persistence base.
2. **Presence in the world:** channels, maps, movement, visibility; simulator, headless client, scenario
   scripts, MCP. First memory and latency budgets switched on.
3. **Content platform and live reload** for every kind that exists so far. Every later system plugs into it.
4. **Game data, character stats and usable equipment** (owner, 2026-12-04; [phase 4](plan/phase-4.md)): items,
   buff cards, skills, monsters and NPCs (data only), specialist cards (data only), the data of shells, runes,
   tattoos and cellons, imported from the user's client files and live-reloadable; every BCard decoded into the effect
   model, including those of systems never built; stat sheets with provenance, a query API, client texts, conditional
   bonuses apart and `$stats`; inventory, equipment slots, equip and unequip, the client's windows, persistence; GM
   commands (`$item`, `$shell`, `$runes`, `$tattoo`, `$cellon`) instead of the upgrade systems.
5. **Combat:** monsters placed on maps with AI and pathfinding, skill use, the effect engine at run time, buffs, the
   damage pipeline from evidence (with the damage lab and the owner's formula decisions, §8.6), the hit trace, death
   and respawn, drops and experience; tested in game with Phase 4's gear and against the damage lab. Built without
   specialist transformation. Two batches ([phase 5](plan/phase-5.md) D79): monsters on maps (placements converted
   from the reference data, entities, AI and pathfinding), then combat (the pipeline and the calculator evidence,
   skills and the skill list with tattoos, buffs, death and revive, experience, drops and pickup).
6. **Specialists and companions** (owner, 2026-12-06: swapped with the item systems, because most real fighting
   happens transformed and the owner's damage checks need specialists; [phase 6](plan/phase-6.md)): wearing a card
   and transforming, the look, specialist skills and quick bars, specialist points and their effect, the card on the
   stat sheet, card experience and job levels, the fairy-element rules; partners and pets following their owner,
   ordered by the client, fighting through the damage pipeline, partner equipment and partner cards, their sheets,
   experience share, death and revival, persistence. Specialist upgrading and perfection are Phase 7. Two batches
   (D105): specialists, then companions.
7. **The full item systems with NPC dialogs and shops** (owner, 2026-12-06; [phase 7](plan/phase-7.md)): talking to
   NPCs (`npc_req`, `n_run`), each request checked against the NPC's own dialog in the client's data and its reach,
   the windows they open; item use (`u_i`); NPC item and skill shops (buy, sell, tax, reputation prices, limits) and
   crafting; every upgrade the sources implement: equipment upgrade (normal and heroic, to +10), rarity with amulets
   and scrolls, the glove and boot sum, partner conversion, perfume, cellons, shell identification, applying,
   removing and the shell upgrade, rune carving, tattoos, specialist upgrade to +20 with its buffs and blessing,
   perfection, wings; the gold log, durable answers for every upgrade attempt and the audit command. Out: fairy
   upgrade, enchantment and creation (the owner's, later), the pet trainer, partner card fusion, costume fusion,
   boxes, food, the bank and warehouse, quest dialogs (Phase 9). Two batches (D152): NPCs, shops and the economy
   core; then upgrades.
8. **Social and economy** ([phase 8](plan/phase-8.md)): deterministic realm coordinator (`crates/realm`) for
   cross-channel state and broadcasts (including Phase 7's +10/+21 shouts); character social options (`gop`/`stat`);
   chat as the official servers behave (`say`, linked maps, cross-channel whisper, group/family/friend chat, speakers,
   hero chat, GM shout, persisted mute); groups (parties of 3, `pinit`/`pst`/`pidx`, `ByOrder`/`Everyone` loot share,
   official group EXP share); friends and blacklist with cross-channel online status; families (founding at Mimi
   Mentor, `%` commands, ranks/rights, notice, quote, `ghis` history, FXP and levels 1–20, Salim's official upgrade
   shop on the stat sheet and companions, faction, atomic family warehouse); mail (text notes `pst`/`post` and
   system-only atomic parcels `pcl`/`parcel`); trade (atomic two-character transaction); NosBazaar (medals, official
   limits and fees, in-memory search index, atomic escrow); transfer lineage (`sent`/`received`) and `audit.realm`.
   Out: player personal shops (`m_shop`), family missions/achievements beyond the empty `fmi` seam, bank gold in trade,
   marriage flow beyond the Spouse seam. Three batches (D170): realm core, durability, chat, groups and friends;
   families and mail; trade and bazaar.
9. **Quests:** quests and the quest dialogs, on the NPC dialog basics of Phase 7.
10. **Instances and activities:** time-spaces, raids, minigames, personal areas, arenas, scheduled events.
11. **World assembly:** the acts, faction systems, world events.
12. **Production hardening** (far future): the connection-keeping proxy with snapshot restore; going public.

---

## 15. Risks

1. **Scope.** A complete server is large. Vertical slices, a parity checklist per system, specs reviewed before work.
2. **Protocol fidelity.** Undocumented client behaviour. Conformance against the client binary, transcripts, the
   owner's full-client test per system.
3. **Formula truth.** Community sources disagree. Evidence ranking, the damage lab, targeted in-game tests.
4. **Agents bypassing the architecture.** Dependency checks, banned methods, borrow-based content access, contract
   review by the owner, the council's architecture and contract checks.
5. **Determinism leaks.** Fixed-order collections in game crates, banned wall clock, every scenario run twice.
6. **Build times.** Budgets tracked from the first week; crate splits before they hurt.
7. **One machine.** Builds queue on 6 cores; parallelism is planned around build slots.

## 16. Still open

- Real-client tooling for agents ("later").
- How many agents run in parallel on the machine.
- *Settled (owner, 2026-12-04):* scripted tests against the damage calculator are allowed.
