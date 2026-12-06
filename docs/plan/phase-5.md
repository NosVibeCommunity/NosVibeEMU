# Phase 5: combat

Detailed plan for item 5 of the roadmap ([plan](../plan.md) §14). Status: **planned**. The owner reviews the finished
phase (spec and code together) in the `dev → main` review (D13). Decisions D79–D104 are at the end; the ones marked
*brain* are proposals for that review.

## Goal

At the end of Phase 5 a character fights in the real client with Phase 4's gear, and every number can be explained:

- monsters and NPCs stand on the maps the reference data places them on; monsters wander, notice, chase, attack,
  give up and walk home along paths on the grid; they die, drop items and gold, give experience and respawn; all of it
  is content, live-reloadable, also while the monsters live;
- a character has its skill list (`ski`, with its tattoos) and quick bar, uses skills with the client's checks (range,
  target, MP, cooldown, cast time, area), hits monsters and is hit by them, dies, is offered the official revive
  choices, regenerates HP and MP standing and sitting, levels up;
- the effect engine runs: buffs from cards (apply, refresh, stack by group, expire, remove), periodic effects, procs,
  states, passive skills, all on the stat sheet with provenance and in the client's packets;
- damage comes from `rules::combat`, the staged pipeline of plan §8.3 with the owner's decisions (§8.6), its constants
  found by scripting the community calculator and kept as reloadable content; any hit can be traced (MCP
  `combat.explain`, a game master's `$trace` in chat, `damage-lab`), free when off;
- game masters test with a few commands (spawn a monster, kill, heal, set level, give experience, learn skills).

Out of scope: specialist transformation, specialist skills and points, partners and pets (Phase 7); upgrading, shops,
crafting (Phase 6); groups and the experience split, trade of drops (Phase 8); NPC dialogs, quests and quest drops
(Phase 9); PvP maps and arenas, time-spaces, raid and boss scripts (`BossScript`), instance monsters (Phase 10); acts
and faction rules (Phase 11). PvP is decided by owner question 3.

## Sources

- The code as it is (`a90d712`): `crates/shard` (`shard.rs`: the step, `tick_active_maps` with one shard tick of
  `tick_ms` = 100 and no tick handler yet; `TIMER_BUDGET` 4096; `reload.rs` with `RECONCILE_BUDGET` 256;
  `record/format.rs` format 7), `crates/world` (`world.rs`: players in a slab, `MapInstance` holds a `SmallVec` of
  players only, `Lifecycle::{Active, Warm}`; `timers.rs`: a binary heap; `cells.rs`; `rng.rs`; no monsters, no
  spatial index, no pathfinding: `lib.rs` says where they hook in), `crates/game-api` (`ctx.rs`, `event.rs` with ten
  events, `request.rs`, `registry.rs` with `r.tick`, `slot.rs` with the unused `SkillList`, `QuickList`,
  `PassiveEffects` entry slots), `crates/systems/{presence,movement,inventory,stats}`, `crates/rules/src/stats/`
  (the sheet: buckets, apart list, procs, states, specials, profiles, contributions; `sheet.md` §4.4 lists what the
  pipeline reads), `crates/effects` (`Action` 24 variants, `TriggerEvent` 24, `StateFlag`, `MonsterHook` 9,
  `Activation::Periodic`), `crates/content-kinds/src/kinds/{monster,skill,card}.rs` (`MonsterDef` with `ai` rows and
  `respawn_time`, no drops: they are `unknown.item`; `SkillDef` with target, hit, range, area, cast time, cooldown,
  MP cost, combos, cells), `crates/persistence` (characters already have `level_xp`, `job_level_xp`, `hero_xp`, `hp`,
  `mp`, `gold`; `extra` at version 2), `packets::entity::EntityKind` (player 1, NPC 2, monster 3, object 9),
  `tools/damage-lab` (an empty `main`), `xtask/budgets.json`.
- The specs this phase extends or settles: `docs/spec/combat/effects.md` (the decode table: 838 rows `assumed`, 33
  open questions), `docs/spec/stats/{sheet,api}.md` (§4.4, api question 1: HP and MP not saved; question 4: proc
  action names), `docs/spec/content/{format,import,reload}.md` (format question 7: units of intervals, cast times and
  cooldowns; question 11: the monster AI rows; import question 3: monster drops), `docs/spec/world/*` (visibility is
  the whole map instance, D19; `runtime.md` §2 lifecycle: "warm maps keep monsters and drops for a while"),
  `docs/spec/connection/sessions.md` question 7.
- The owner's research, read, never copied: the damage formula sources (the most likely original algorithm §4, the
  tests that decide §4.4, the new questions §5, the pitfalls §6, the owner's decisions at its end) and the BCard
  catalogue (stacking rules R1–R8 §2.1, specials §6.3, design risks §6.4, in-game tests §6.5).
- **Reference data** (owner, 2026-12-04: data yes, code and patterns no; never named here): the reference server's
  content holds per-map monster placements (176 maps, about 14,600 fixed spawn points: vnum, cell, direction, moves)
  and NPC placements (119 maps, about 1,200: vnum, cell, direction, dialog, effect, shop data), per-monster drop lists
  (item, chance per 100,000, amount), map drops (135 entries, chance per 10,000, map list), and in its code the
  experience tables (level, job level by class kind, hero level), the experience penalty by level difference, gold
  per kill, regeneration per class, revive costs, drop ownership (30 s) and lifetime (180 s, at most 200 per map).
  Converted once into the content repository by the importer (D69's rule), then ours.
- **Reference behaviour** (`AGENTS.md` §1.1, the reference server): packets `u_s`, `u_as`, `ncif`/`st`, `su`, `sr`,
  `ct`, `cancel`, `ski`, `qslot`, `qset`, `bf`, `bf_e`, `die`, `revive`, `revival`, `dlg`, `drop`, `get`, `in 2`,
  `in 3`, `in 9`, `out`, `mv`, `cond`, `stat`, `lev`, `levelup`, `rc`, `gold`, `eff`, `msg`; the skill-use checks
  and their order; monster AI (per-monster think times, hostility, a 15 s attention window, return home, idle
  wander within 4 cells of the spawn, speed ×1.5 when chasing, skill choice by rate); death and revive; regeneration
  (every 2 s, 1.5 s sitting; blocked 4 s after damage and 2 s after a skill); which buffs survive a logout.
- **The community damage calculator** the owner's research names (a closed server-side PvE engine behind a web form
  answering JSON with HTML inside). Scripting it is allowed (owner, 2026-12-04), slowly and cached; its answers are
  evidence with source `calculator`, ranked below `game` (plan §4).
- The client files: `monster.dat`, `Skill.dat`, `Card.dat` are imported already; nothing new is read from the client
  except the checks of D81.

Each task writes the spec part it implements, with the source of every rule: `docs/spec/monsters/{placement,
entities,ai}.md`, `docs/spec/combat/{skills,damage,hits,death,trace}.md`, `docs/spec/combat/buffs.md`,
`docs/spec/rewards/{experience,drops}.md` (all new), and additions to `docs/spec/content/{format,import,reload}.md`,
`docs/spec/world/{runtime,visibility,entry,saves}.md`, `docs/spec/stats/{sheet,api}.md`,
`docs/spec/characters/data.md`, `docs/spec/toolkit/{commands,recorder,scenarios,budgets}.md`.

### What the code already settles, and what it lacks

1. **Settled.** Timers with a total order and fault rollback; a shard tick per active instance (registered, not yet
   used); instance lifecycle with epochs; pins (D51) for running buffs; the sheet with buckets, the conditional and
   apart lists, procs by trigger, states and contributions with text; all of `monster.dat` and `Skill.dat` as
   content; the decode table; seeded `Rng` per shard; entry slots for the skill list, quick list and passives.
2. **Lacking: entities other than players.** `world` has only players; `game-api` addresses only `PlayerKey`;
   `Audience` and packets know only player `in`. D81, D82.
3. **Lacking: a spatial query and paths.** Visibility is the whole instance (D19) and stays so; AI notice, area
   skills and range checks need "who is within r of this cell" and paths need A*. D84, D86.
4. **Lacking: HP as state.** `Player.hp`/`mp` are kept but not saved (api question 1) and nothing changes them.
5. **Lacking: server-side tables** for placements, drops, experience and the formula constants. D80, D92, D99.

## Monsters and NPCs on maps

### Placement data (D80)

| Kind (`ContentKind`) | Source | Content files | IDs | Parts |
|---|---|---|---|---|
| `Spawn` (monsters and NPCs placed) | reference data, converted once (D69's rule) | `spawns/<map>.toml`: `[[monster]]`, `[[npc]]` | `SpawnId` (new, `ids`) | `Spawns` |
| `Drops` | reference data, converted once | `drops/monsters/<nn>.toml` (by monster vnum, files of 1,000), `drops/maps.toml` | the monster's vnum; map drop `id` | `Drops` |
| `Progression` | reference data and code constants, written once | `progression.toml`: experience tables, penalty, gold, regeneration, revive, ground items | — | `Progression` |
| `Formula` | evidence (task 5.5) | `formula.toml`: the pipeline's constants (D92) | — | `Formula` |

- **A spawn** is one point: `id`, `vnum`, `x`, `y`, `dir`, `moves` (default true), optional `respawn` (tenths of a
  second; default the monster's `ai.respawn_time`, which the client's `monster.dat` holds in tenths: reference data
  agrees). NPCs: `id`, `vnum`, `x`, `y`, `dir`, `moves` (default false), and `dialog`, `effect`, `effect_delay` kept
  for Phase 9 (read by nothing now). Shop data stays out (Phase 6 converts it). `id` is the reference data's
  placement number, unique per kind across all files: the diff keys on it.
- **Validation:** a vnum that is not a monster; a cell outside the grid or blocked (a refusal names the file and
  line; the import reports them and leaves them out, counted); an id twice; a map that does not exist.
- **One file per map** (176 + 119 maps merged: about 250 files, 14,600 + 1,200 rows): a one-map edit re-reads one file
  (D58's chunks; spawns join the chunked kinds).

### Entities (D81)

- `world` gains, per map instance, a table of **monsters**, a table of **NPCs** and (task 5.8) a table of **ground
  items**: slabs with generational keys (`MonsterKey`, `NpcKey`, `GroundKey`), each with the client's ID from one
  counter per instance (never reused while the instance lives; IDs start at 1; players keep their character IDs:
  the visual type tells them apart).
- `game-api` gains `Entity` = `Player(PlayerKey) | Monster(MonsterKey) | Npc(NpcKey)` (contract), used by events,
  targets and the combat context; `Ctx` gains read and write access to monsters and NPCs of an instance through
  `World`, as for players (position changes only through `World`, so the spatial index stays right).
- **`Monster`** (small; budget ≤ 128 bytes inline): vnum, spawn id, client ID, cell, spawn cell, direction, HP, MP,
  AI state (a small enum with its target and times), the time of its next think, `Option<Box<Effects>>` for running
  buffs, states and their sheet overlay (D88). It holds no definition and no sheet.
- **Monster sheets are shared** (D88): `rules::stats::MonsterSheet` is built from a `MonsterDef` (level, attack,
  defence, element, resistances, card and mode effects decoded) once per vnum in a per-shard cache keyed by content
  version; a monster with buffs gets an overlay (buff contributions only). The pipeline reads a monster through
  `base + overlay`, a player through its `StatSheet`.
- **Spatial index** (D84): per instance, buckets of 8×8 cells holding monster, NPC and player keys, updated by `World`
  on every move; `World::within(instance, cell, radius, kinds, &mut out)` fills a caller's buffer (no allocation once
  warm). Visibility does **not** use it (D19 stays: every entity of the instance is sent).

### Lifecycle

- An instance's monsters and NPCs are created when it opens (the first visitor; the instance's content version),
  each at its spawn cell with full HP, before the join's slots run, so the joiner's map join lists them. They stay
  while the instance is warm and go with it when it winds down (plan §6: a map nobody visits costs nothing).
- **Death:** `die` and `out` to the instance (task 5.6), the monster is removed and a respawn is due after its
  respawn time; respawns are kept in a per-instance list sorted by due time and checked by the map tick (no timer per
  monster, so a warm map with no tick keeps them due until it is active again: it then respawns everything due at
  once).
- **Packets:** at map join the joiner gets `in 3` for every monster and `in 2` for every NPC after the players
  (reference order; `entry.md`); a spawn or respawn broadcasts `in 3`; `out 3 <id>` on removal; `mv 3 <id> x y
  speed` per step; `cond 3` when a state changes speed or the ability to move. Codecs in `packets/src/monsters/`.

### Reload (`reload.md` §2 additions)

| Part | Readers and policies | Reconciler | Client packets |
|---|---|---|---|
| `Spawns` | `monsters`: Reconcile | per open instance: a removed spawn's monster leaves at once (`out`); an added one spawns; a changed vnum or cell replaces it (out, in); a changed `respawn` is read at the next death | `in`, `out` |
| `Monsters` | `monsters`: Reconcile (the shared sheet cache and living monsters); combat, AI, rewards: ReadAtUse | the cache drops the changed vnums; a living monster keeps its ID, cell and HP share (HP rescaled to a changed maximum) | `in` again only for a changed look (the task decides which fields) |
| `Drops`, `Progression`, `Formula` | `rewards`, `combat`: ReadAtUse | none | none |
| `Cards` | `buffs`: Pin (a running buff keeps the version it started with, D51); stats: ReadAtUse as today | none | none |
| `Skills` | `combat`: ReadAtUse at each use (a running cooldown keeps its end); `stats`: Reconcile (tattoos, now also passives) | stats as today, plus passives | `sc`, `stat`, `cond` |

The probe gets one mutation per new part (a spawn moved and one removed while its monster lives, a monster's level,
a drop's chance read by a forced kill, an experience table value read by a forced kill, a formula constant read by a
traced hit) and its world places two monsters and an NPC.

## AI and pathfinding (D85, D86)

- **Where:** `systems/monsters` (spawns, respawns, AI) on `r.tick` (the shard tick, 100 ms) for active instances.
  Each tick walks the instance's monsters in key order and thinks only for those whose `next_think` is due; each
  think sets the next one (idle about 1 s, chasing about 1 s per step batch, repositioning 200 ms: reference
  behaviour, constants in `progression.toml` `[ai]`).
- **States:** `Idle` (wander to a random walkable cell within 4 of the spawn, when `moves`), `Chasing { target }`,
  `Attacking { target }`, `Returning` (walk to the spawn cell, give up after 5 blocked steps and stand there), `Dead`.
  Hostility from the monster's `ai` rows (format question 11 settled for the rows read: `notice_range`, `hostility`,
  `respawn_time`, the basic attack's `basic_*` rows; units in the spec): aggressive monsters scan `notice_range` with
  the spatial index; every monster adds whoever hits it to its target list with a 15 s attention window refreshed
  per hit; attention runs out → `Returning`, HP is not restored on the way (reference) unless the spec finds the game
  differs. Hostility values for factions, pets and quests are parsed and treated as passive until their phases.
- **Attack choice:** at range the monster picks one of its skills by rate, else its basic attack (reference), and
  emits `Event::MonsterAttacks { monster, target, skill }`; the combat system (5.6) does the rest. In batch A no
  system answers it: monsters chase and stand next to the player.
- **Movement:** a step batch moves `⌈speed × 0.4⌉` cells along the path (×1.5 speed while chasing or returning),
  one `mv` per batch, the cell updated through `World` (reference behaviour; the spec pins the constants).
- **Pathfinding** (`world::path`): A* on the grid, 8 directions, no corner cutting through blocked cells (the task
  checks the client's own walking against it), octile heuristic, **scratch owned by the shard thread** (sized for the
  largest grid, reused; plan §6), at most 4,096 expanded nodes per search, at most 64 searches per shard tick (the
  rest wait for the next tick, counted). A chaser re-plans only when its target moved more than 2 cells from the
  path's end. A search that fails falls back to one straight step toward the target.
- **NPCs** stand (or walk like idle monsters when `moves`); they never attack (`can_attack` NPCs are Phase 11's
  guards).

## Skills (D89, D90)

### The skill list

- **Learned skills** live on `world::Player` (a small sorted list of `SkillVnum`; base skills of the class are always
  there) and are saved in `characters.extra` version 3 with the quick bar (D89). A new character gets its class's
  base skills (reference: the starting set; the task writes it as content, `world.toml` `start.skills`).
- **`ski`** (reference layout): `ski 0 <base> <base2> [partner skills: none] [tattoo vnum|level ...] <learned skills by
  cast id, passives last>`. Sent in the world entry slot `SkillList` and again after every change: a skill learned
  or forgotten (`$skill`), a tattoo given or cleared (`TattooChanged`: the play-test scenario `$tattoo` re-sends
  `ski`), a class change (later phases).
- **Quick bar:** `qslot` per bar at entry (`QuickList` slot), `qset` from the client edits it (reference forms), saved.
- **Passive skills** are a new sheet source (`rules::stats::sources::passive`, `Source::Passive { skill }`): their
  effects with cast type passive enter the sheet like a tattoo's; a learned or forgotten passive rebuilds it
  (`Event::SkillsChanged`).
- **GM:** `skill.learn` (`$skill <vnum> | all | forget <vnum>`): game masters.

### Using a skill

- **Packets:** `u_s <cast id> <visual type> <target id> [x y]` (dash skills give a cell), `u_as <cast id> x y`
  (ground area), `ncif <type> <id>` answered by `st`. Answers: `ct` (cast start, to the instance), `su` (each hit, to
  the instance), `sr <cast id>` (cooldown over, to the caster), `cancel 0 <id>` on a refusal (reference).
- **Checks, in the reference order**, each a test: the skill is learned (a basic attack always is); an item it needs
  is worn (weapon kind; ammunition is not tracked: spec question); MP ≥ cost (after the sheet's `mp_cost.pct`); the
  cooldown is over; a needed buff is on; a combo step follows its predecessor; the target exists on the instance,
  is alive and of the right side (enemy, ally, self); it is within `range + the target's size + range bonuses`
  (`attack.range`); the caster may act (states: stunned, silenced, ...). A refusal answers `cancel` and changes
  nothing.
- **Targeting:** `TargetOnly` one target; `EnemiesInArea` every enemy within `area` of the target or the caster (by
  the skill's `target` kind) through the spatial index, at most the skill's limit (the task finds it; reference:
  none); `AlliesInArea` and self buffs apply cards to allies (no groups yet: the caster only, plus whoever the
  skill names). `SpecialArea` and cell patterns (`cells`) are read from the skill. Monsters skip `cancel`.
- **Cast time and cooldown** are timers on the caster (`ctx.schedule`): a cast in progress is cancelled by the
  caster's death or a state that stops casting (reference: not by walking; the spec checks); cooldowns are kept per
  caster in a small list of (skill, ready at), `sr` sent by a timer when one ends. Units: tenths of a second for
  cast time and cooldown (format question 7: the reference server's reading; confirmed in game by the cooldown the
  client draws against `sr`), then `cooldown.pct` and the caps (R5, effects question 25).
- **One use, one pass** (catalogue §6.4.2): per-cast effects (cast type on self) run once per use, per-target effects
  once per target, in one dispatcher. Never write to skill definitions (§6.4.3).

## The damage pipeline (plan §8.3, D91–D94)

### Structure (`rules::combat`)

`rules/src/combat/{context, outcome, rolls, trace, pipeline, constants}.rs` and `stages/` (one small pure function per
stage, plan §8.5). `pipeline::hit(&HitContext, &Constants, &mut dyn Rolls, &mut dyn Trace) -> HitOutcome`.

- **`HitContext`** borrows what the hit reads: the attacker and target sides (a player's `StatSheet` or a monster's
  `MonsterSheet` and overlay; level, morale, kind, race, element, the HP shares conditions read), the skill (attack
  kind, element, its own effects decoded for this cast, the weapon it uses), the distance in cells, PvE or PvP.
  Built by the combat system from the world; rules never touch the world.
- **Stages, player → monster** (research §4.1 with the owner's decisions; each stage its own file, its rounding
  declared, its constants named): hit or miss (magic never misses) → crit roll → upgrade lead on the weapon range →
  crit midpoint after the upgrade → weapon roll → base attack `B0` → S % and race shells `⌈B0 × (1 + S)⌉` (owner:
  before defence) → `+15` → the tattoo and "all attacks +X %" kinds of 103.x (owner: before defence) → soft damage
  (8.x) → defence (with the upgrade lead on armour, buff and shell defence groups) → `N = max(0, G − V)` → crit
  multiplier → **hidden defence** (owner: right after the crit) → morale → type B (range penalty, boss and
  iron-skin reductions **on physical plus morale**: owner) → element (fairy rate, energies, the matrix,
  resistance) → sum → type A kinds, **each kind its own floored multiplier, values within a kind added** (owner, R8)
  → the `≤ 5 → 1..5` rule. Monster → player: research §4.2 (hidden defence after everything). The named intermediate
  values (`base`, `physical`, `element`, `morale`, `sum`, ...) are fields of the trace and of the outcome.
- **Where the sources still disagree** (research §4.4 and §5: +15 inside or outside the S % bracket, S % rounding, 103.x
  against soft damage, crit midpoint before or after the upgrade, the hit-chance formula, crit received additive or
  multiplicative, monster correction bands, the range penalty's value and distance), each choice is one switch in
  `formula.toml` or one line in a stage, so the lab can compare candidates (plan §8.6); the defaults are the research's
  "most likely" column until task 5.5's evidence decides, each marked `Assumed` in `damage.md`.
- **PvP:** the stages for player → player (no hidden defence, the halving, the 75 % cap) are written and tested in
  the lab, but no map allows it in Phase 5 (owner question 3).
- **Outcome:** kind (miss, normal, crit, ...), damage, the `su` hit mode, and the actions it causes (procs fired,
  cards to apply, heals, reflections), returned to the combat system. Procs are collected from the sheets by
  `TriggerEvent`, filtered by condition, rolled per source (R3), never re-triggered within the same hit (plan §8.4).
- **Rolls** (`Rolls` trait, named: `hit`, `crit`, `range`, `proc(source)`, `low_damage`): `SeededRolls` over the
  shard's `Rng` in the game; `Forced` and `Enumerate` in tests and the lab, so "this observed value is impossible" can
  be proven.
- **Constants** (`formula.toml`, kind `Formula`, ReadAtUse): the upgrade table (+1 to +13), hidden defence by level
  band, the element matrix, crit constants, the range penalty, caps (R5), the switches above, PvP factors. The
  structure is code (plan §8.3).
- **Cost:** no allocation per hit with tracing off; the trace sink when off is a unit struct whose calls compile to
  nothing measurable (the budget measures it, D102).

### The trace (D93)

- A `Trace` receives every stage's inputs and output, every modifier with its sheet contribution index (so its
  source and client text come from the sheet's contributions: plan §8.2) and its decode row's verification, and every
  roll with its value and range. `rules::combat::trace::Recorded` keeps them (allocates; only when tracing).
- **`combat.explain`** (MCP and `server control`; gm; read-only): `attacker`, `target` (a player name, or a monster's
  instance and client ID), `skill`, [`rolls`: `expected` (default: the average roll, no crit), `min`, `max`, `crit`,
  `seeded`]. It builds the context from the live world and answers JSON, versioned like `stats.get` (`"schema": 1`):
  stages, intermediates, modifiers with source, text and verification, rolls. Nothing is changed.
- **`combat.trace`** (`$trace [player] on|off`, gm): while on, each hit the player deals or takes is followed by one
  short chat line to the game master (`Ada → Kenko(333) 412 crit: base 520 S% +36 def −180 crit ×1.7 hid −114 el
  +88`), cut to the chat's width; `$trace` with a hit number shows that hit's full breakdown (the last 16 hits kept per
  traced player, in the shard, freed when tracing stops).
- **`damage-lab explain`** prints the same breakdown for a JSON context.

### Evidence and the damage lab (D92)

- **Observations:** `evidence/combat/<topic>/*.toml`: the attacker (class, level, the sheet's inputs or a fixture),
  the target (monster vnum and level, or a player), the skill, the situation (distance, buffs), what was observed
  (single hits, or samples: min, max, average, crit rate) and its source (`game`, `calculator`, `video`, `wiki`) with
  a reference. They hold numbers we chose and measured, never content rows (rule 3: a monster is named by vnum and
  its level and stats are written in the observation).
- **`damage-lab check`** replays every observation through `rules::combat` with enumerated rolls and reports passes,
  misses and impossibilities per file; candidate pipelines (switch sets) sit side by side ("v2 explains 212 of 230").
  **`damage-lab eval`** takes and returns JSON (the owner's tools run the real code). Both run in `xtask check` on the
  committed evidence (a miss of a `game` observation fails; a `calculator` miss is reported).
- **The calculator task** (5.5): `damage-lab calc` builds the calculator's form for a case, sends it with `curl`
  (a child process: no new dependency; at most one request per 5 s; never in CI), caches each answer by the request's
  hash outside the repositories (`~/.cache/nosvibe/calculator/`), and writes the numbers it reads as observations
  with source `calculator`. Sweeps: one variable at a time (base attack, S %, upgrade +0..+13, defence, monster level
  for the hidden defence bands, elements and resistances, crit), pair tests (add or multiply), boundary values for
  rounding. The research's §4.4 table is its list of questions; each answer lands as a `formula.toml` value or a
  stage line with its evidence link, and the row's mark in `damage.md` goes from `Assumed` to `Verified(calculator)`.
  The few questions the calculator cannot answer (PvP display, hit chance if it has no input for it, the monster
  correction bands) become in-game checks for the owner in `damage.md` §open questions.

### The 838 assumed decode rows (D94)

Not all of them are combat's. The rows combat reads are the damage buckets (248 rows), the stats the pipeline reads
and the procs and states the engine runs. They are checked in three ways: (1) the calculator task verifies the
buckets and stats its inputs cover (shell options, tattoo, 44.x, 103.x, 8.x, crit, element) and marks the rows
`Verified(calculator)` (a new evidence kind in `effects::Verification`, contract); (2) the trace shows every
modifier's mark, so the owner sees in game which numbers rest on `Assumed` rows; (3) `damage-lab coverage` lists the
rows the observations touch and those combat reads that no observation touches. The rest stay `Assumed` with their
open questions in `effects.md`; no row's meaning changes without evidence.

## Hits, buffs, death (D95–D98)

### Applying hits (`systems/combat`)

- **HP and MP change only here** (catalogue §6.4.5): one `damage` and one `heal` path with clamping, "cannot die",
  kill credit and heal modifiers; everything else (buff periodic effects, procs, regeneration, GM heal) asks for them
  by event. `su` carries the target's HP share after the hit; the target's `stat` goes to it when a player.
- **Events** (contract, `game-api`): `MonsterAttacks`, `Damaged { target, by, amount }`, `Died { entity, killer,
  first_damager }`, `Revived`, `SkillsChanged`, `CardApplied { target, card, caster, level }`, `BuffsChanged`,
  `ExperienceGained`, `HealRequested`. Monsters' AI reads `Damaged` (attention), rewards read `Died`, buffs read
  `CardApplied`, stats read `BuffsChanged` and `SkillsChanged`.
- **A monster's attack** on `MonsterAttacks`: the same checks a player's use passes (range, alive, cooldown), the
  pipeline monster → player, `su` and `stat`.
- **The "first damager"** (drop and experience owner) is kept on the monster (reference: the first to hit it; a pet's
  owner later).

### Buffs and the effect engine at run time (`systems/buffs`, D96)

- **Running buffs** live on the entity (`world`: `Option<Box<Effects>>` on `Player` and `Monster`): per buff its card,
  its pinned version (D51), caster, level, start and end, charges and counters (R6), a resolved-values block (level
  scaling resolved at application, plan §8.4).
- **Apply** (`CardApplied`): the card's group decides (R1): same group, higher level stays; same card and level
  refreshes the duration; same level, another card replaces; other groups stack; the debuff resistance check first
  (catalogue §6.4.8). **Expire** by a timer per buff; **remove** by an action, death (unless the card says it stays:
  reference), or a GM command. Each change emits `BuffsChanged`.
- **On the sheet:** a new source `rules::stats::sources::buff` (`Source::Buff { card, caster }`): the buff's effects
  enter the player's sheet (rebuilt on `BuffsChanged`, never per hit) or the monster's overlay. States (`StateFlag`)
  enter the entity's state set; movement and combat read it (cannot move, cannot attack, cannot cast, invisible, ...).
- **Periodic effects** (bleeding, regeneration from cards): a timer per running buff at the card's interval (format
  question 7 and effects question 27: the reference server ticks every 2 × interval seconds; the task checks the unit
  in game with one bleeding card and writes it), each tick asking combat for damage or heal.
- **Procs** of worn items, tattoos, passives and buffs fire from the pipeline's outcome (above); their actions
  (apply card, heal, modify hit, ...) are carried out by combat and buffs. Specials: only those the play test reaches
  get code in Phase 5 (each a file with evidence, plan §8.4); the others stay inert and counted, as now.
- **Packets:** `bf` (apply, refresh, with its time in tenths of a second) and `bf_e` (end) to the holder, the
  instance's `st` answers for monsters, `cond` when speed or movement states change.
- **Persistence** (D97): only cards marked `saved` survive a logout, with their remaining time; the mark is content
  (`cards/*.toml` `saved = true`, set by the importer from the reference data's list: one-hour item buffs). Everything
  else ends at logout and at death (except cards the reference keeps on death).

### Death, revive, regeneration (D98)

- **A monster** at 0 HP: `Died`, `die 3 <id> <killer>`, `out`; respawn per "Lifecycle".
- **A player** at 0 HP: `die 1`, buffs end except the kept ones, then the revive choices per owner question 1
  (recommendation, the reference behaviour: after 2 s a `dlg` offers reviving in place, free up to level 20 with full
  HP and MP, above it for 10 Seeds of Power at 50 %; otherwise, or after 30 s, the save point with 1 HP and MP, 50 %
  in NosVille; the dignity loss above level 20). `revival 0|1` answers it; `revive`, `stat`, `bf` follow. The "save
  point" is the map's return point (content, `world.toml` `respawn` per map, default the start point).
- **Regeneration:** a timer per player every 2 s (1.5 s sitting), blocked 4 s after damage taken and 2 s after a
  skill; the per-class base values and the standing level factors in `progression.toml` (reference), plus the
  sheet's recovery stats; `stat` after each change. Monsters regenerate only while `Idle` (reference: the task
  confirms). `rest` already toggles sitting (`movement`).
- **HP and MP are saved** from now on (api question 1): with the character's save, as ordinary progress.

## Drops and experience (`systems/rewards`, D99, D100)

- **Experience** on `Died` of a monster, to the first damager (no groups until Phase 8): `xp × penalty(level
  difference)` (≤ 5: 1, 6: 0.9, 7: 0.7, 8: 0.5, 9: 0.3, ≥ 10: 0.1, reference), divided by 3 when the killer is not
  the owner; job experience from `job_xp` (no penalty from monster level 70); hero experience only for hero
  levels (Phase 11 makes them reachable). Tables (level, job level for adventurers and the others, hero level) in
  `progression.toml`. **Level up:** HP and MP full, `levelup`, `msg`, `eff` to the instance, `lev`, and
  `LevelChanged` (the sheet rebuilds: Phase 4); below level 20 HP and MP refill every tenth of the bar (reference).
  `lev` also after each gain.
- **Drops** on `Died`: the monster's list from `drops/` and the map's list, each rolled with the shard's generator
  (chance units as the reference data, written per file), the level penalty (more than 10 levels above a monster
  under 70: chance × 0.1, no gold), gold `rand(6 × level, 12 × level)` with its chance (reference; no gold from
  races "fixed" and "other"). Rates are content (`progression.toml` `[rates]`, 1 by default). Owner question 2
  decides whether the client's own drop slots (`unknown.item` in `monster.dat`) or the reference lists are the
  source.
- **Ground items** (`world`, per instance): vnum, amount, rarity and upgrade rolled as `item.create` does, owner,
  created at, client ID; `drop` to the instance; lifetime 180 s, at most 200 per instance (the oldest goes:
  reference), warm instances keep them until they wind down.
- **Picking up** (`get <picker type> <picker id> <id>`, handled by `systems/inventory`): within reach (the task
  finds the distance: reference), owner-only for 30 s then anyone, into the first free slot of its pocket through
  Phase 4's moves (a full pocket refuses with the client's message), `get` to the instance, `inv` to the picker, an
  item event `created` with source `drop <monster vnum>`; gold goes to the character (`gold`). Ordinary progress
  (write-behind): drops create value from nothing; nothing is transferred.
- **GM:** `player.level` (`$level <n> [job <n>]`), `player.xp` (`$xp <amount> [job]`).

## Persistence (D97)

No migration. The columns exist: `hp`, `mp`, `level_xp`, `job_level_xp`, `gold` are now written from the world.
`characters.extra` goes to version 3: learned skills, the quick bar, the saved buffs (card, remaining time). The
snapshot of the world's save gains them; the repository's shared suite covers version 2 → 3 reads.
`sessions.md` question 7 (a final save lost when the database is down more than about 7 s) stays accepted: Phase 5
adds only ordinary progress; durable-before-success comes with trade (Phase 8).

## GM commands (D101)

Few, for game masters (owner brief), each registered by its system, target the caller or `player=<name>`:

| Command (`$` alias) | Parameters | Does | System |
|---|---|---|---|
| `monster.spawn` (`mob`) | `vnum` [`amount`] [`moves`] | spawns monsters around the caller; they do not respawn | monsters |
| `monster.kill` (`kill`) | [`radius`] | kills monsters around the caller through the damage path (rewards to the caller) | combat |
| `player.heal` (`heal`) | [`player`] | full HP and MP, through the heal path | combat |
| `player.level` (`level`) | `n` [`job` `n`] | sets levels; `LevelChanged` | rewards |
| `player.xp` (`xp`) | `amount` [`job`] | gives experience; levels up as a kill would | rewards |
| `skill.learn` (`skill`) | `vnum` \| `all` \| `forget vnum` | learns or forgets a skill (no specialist skills); re-sends `ski` | combat |
| `combat.trace` (`trace`) | [`player`] `on`\|`off`\|`<hit>` | the per-hit chat trace | combat |
| `combat.explain` | `attacker` `target` `skill` [`rolls`] | the trace as JSON (MCP) | combat |
| `buff.apply` (`buff`) | `card` [`level`] \| `clear` | applies or removes a card on the caller | buffs |

## Agent toolkit

- **Scenarios** (both modes, golden transcripts): `scenarios/monsters/` (a map's monsters and NPCs at join; idle
  wander; aggro and chase around a wall; give up and return; respawn after a kill; a spawn moved and one removed
  while its monster lives; a warm map keeps its monsters and respawns what was due), `scenarios/combat/` (`ski` at
  entry and after `$tattoo` and `$skill`; each refusal of `u_s`; a cast with a cast time; a cooldown and its `sr`; an
  area skill; a monster's hit; a player's death, each revive choice; regeneration standing and sitting; `$trace`
  lines; `combat.explain`), `scenarios/buffs/` (apply, refresh, group replace, expire, a periodic tick, a state that
  stops walking, a saved buff across a relog, the sheet's `buff` source in `stats.get`), `scenarios/rewards/`
  (experience and a level up, the penalty, a drop owned then free, pickup into a full pocket, gold, a relog keeps all).
  Rolls are seeded, so every hit's number is in the transcript. The scenario API gains `world.spawn_monster`,
  `p:use_skill`, `p:target(monster)`, `world.monsters()`, `time.advance` already exists.
- **The probe:** the new parts (above); the probe world has two monsters, an NPC and a traced hit.
- **The recorder:** format 8 (D102): the snapshot holds each instance's monsters (with AI state, buffs, cooldowns),
  NPCs, ground items, the respawn list and the client ID counter, and each player's skills, quick bar, buffs and
  cooldowns; ticks are already recorded.
- **The nightly:** the full-content import check with spawns and drops, the full-content probe, the budgets below
  with the full map set (every map of the content opened once with its monsters).

### Budgets (D102)

Gates at first measurement × 1.5, regression alarms only (D33), plus plan §11's targets:

| Budget | Ceiling | Measured by | Runs |
|---|---|---|---|
| `monster_entity_bytes` | 128 | size of `Monster` | every pull request |
| `active_map_50_monsters_bytes` | 250 KB (plan §11) | a map instance with 50 monsters, warm, heap included | every pull request (sim) |
| `hit_pipeline_instructions`, `hit_pipeline_allocations` (player → monster, full gear, trace off) | —, 0 | callgrind bench of `rules::combat::hit`, as `walk_dispatch_*` | nightly; allocations every pull request |
| `skill_dispatch_ns`, `skill_dispatch_allocations` (one `u_s` on a monster: checks, pipeline, `su`) | —, 0 | as `equip_dispatch_*` | nightly; allocations every pull request |
| `ai_tick_ns` (one instance, 200 monsters, 100 players, chasing) and `busy_map_tick_p99_ns` | 2 ms (plan §11) | simulator bench and the 100-bot swarm with monsters | nightly |
| `path_search_ns` (worst case at the node cap on the largest grid) | — | bench | nightly |
| `full_maps_rss_bytes` (every map opened once with its monsters, then idled out) | — | live, as the idle RSS | nightly |

## Tasks

Two batches (D79), one pull request each. Tasks branch from their batch branch; the brain merges them into it; each
batch gets one council and one pull request into `dev`. Every task writes its spec part and lists its contract
changes in their own commits. Effort is the owner's per-token choice (2026-12-06): medium by default, high only for
the hard core.

### Batch A: monsters on maps (`feature/monsters`)

The world gains monsters and NPCs that live, move and think; nothing fights yet. Its content change (spawns, drops,
progression) lands on the content repository's `dev` with it.

#### 5.1 Server data: spawns, drops, progression (contract: `ids`, content format 3)

- **Delivers:** the kinds `Spawn`, `Drops`, `Progression` with documents, validation, parts, diff entries, view
  accessors (`spawns(map)`, `drops(vnum)`, `map_drops(map)`, `progression()`), chunked spawn files; format 3 (new
  folders); synthetic content (two maps with spawns, a few drops, small tables); `importer reference-data <reference
  content> <content>` converting placements, drop lists, map drops and the coded tables once (D69's rule: then ours),
  with the import report (spawns on blocked cells, unknown vnums, counted and left out); `importer check` with
  spawns and drops; a comparison of the client's drop slots against the reference lists in the report (for owner
  question 2); the content repository's change. `ids`: `SpawnId`. Spec: `format.md`, `import.md`, `reload.md` §2.
- **Owns:** `crates/content` (the new kinds), `tools/importer` (the new command), `synthetic-content/`, the content
  repository's change, those specs.
- **Depends on:** nothing.
- **Branch:** `feature/monsters-data`.
- **Effort:** medium: a new kind on a platform that already has eight, and a converter.

#### 5.2 Monster and NPC entities (contract: `game-api` entities and events, `packets`)

- **Delivers:** `world`: monster, NPC and ground-item tables per instance (ground items' table only, filled by 5.8),
  client IDs, the spatial index kept by `World`, `within(...)`; `game-api`: `Entity`, the access through `Ctx`,
  `Audience` for entity packets, `Event::MonsterAttacks`; `packets/src/monsters/` (`in 2`, `in 3`, `out`, `mv`,
  `cond` for entities, `st`, `ncif`) with round trips; `systems/monsters` (new): spawning on instance open, the map
  join slot listing monsters and NPCs, death bookkeeping and respawns (a `monster.despawn` internal path for 5.6),
  the `Spawns` and `Monsters` reconcilers and checkers, the shared monster sheet cache (`rules::stats::MonsterSheet`
  from `MonsterDef`, its tests), `monster.spawn`; recorder format 8 for entities; the probe's mutations and world;
  the memory budgets. Spec: `docs/spec/monsters/{placement,entities}.md`, `world/{runtime,visibility,entry}.md`,
  `toolkit/recorder.md`.
- **Owns:** `crates/world/src/{monsters,npcs,ground,spatial}.rs`, `crates/game-api` (entities, events),
  `crates/packets/src/monsters/`, `crates/systems/monsters` (spawns), `crates/rules/src/stats/monster.rs`,
  `crates/shard/src/record/`, `crates/testkit/src/probe/`, those specs.
- **Depends on:** 5.1 (the kinds).
- **Branch:** `feature/monsters-entities`.
- **Effort:** high: new entity tables in the shard, the reload of living monsters and the recorder.

#### 5.3 AI and pathfinding

- **Delivers:** `world::path` (A* with shard-owned scratch, the node cap, tests on hand-built grids: walls, dead ends,
  diagonals, the cap); `systems/monsters`: the tick handler, the AI states of "AI and pathfinding", hostility and
  notice through the spatial index, attention from `Damaged` (the event declared here, raised by 5.6), return home,
  idle wander, step batches and `mv`, the searches-per-tick budget; NPCs that move; `scenarios/monsters/`; the
  `ai_tick_ns`, `path_search_ns` budgets and the swarm with monsters. Spec: `docs/spec/monsters/ai.md`, `format.md`
  question 11.
- **Owns:** `crates/world/src/path.rs`, `crates/systems/monsters` (AI), `scenarios/monsters/`, `xtask` bench for the
  new budgets, that spec.
- **Depends on:** 5.2.
- **Branch:** `feature/monsters-ai`.
- **Effort:** medium (brain, owner's token budget, 2026-12-06): A* and a state machine are well understood; the
  per-tick budget is measured by the benches and checked by the council.

### Batch B: combat (`feature/combat`)

Skills, the pipeline, buffs, death, rewards: the owner's in-game test of the phase.

#### 5.4 The damage pipeline (`rules::combat`) and its constants

- **Delivers:** `rules/src/combat/` as in "Structure": context, stages, outcome, rolls (`Seeded`, `Forced`,
  `Enumerate`), trace (`Off`, `Recorded`), procs collection by trigger with per-source rolls; both PvE directions and
  the PvP stages; the kind `Formula` (`formula.toml`: tables, switches, defaults from the research's most likely
  column) with validation and its part; boundary tests per stage's rounding; the worked examples of the research
  (the 656–730 upgrade example, the 57 → 114 hidden defence) as tests with their source; the hit's allocation and
  instruction benches. Lands the context and outcome types in its first commit so 5.5 and 5.6 build on them. Spec:
  `docs/spec/combat/damage.md` (every stage, its rounding, its source and mark).
- **Owns:** `crates/rules/src/combat/`, `crates/content` (the `Formula` kind), `docs/spec/combat/damage.md`.
- **Depends on:** nothing in this phase (Phase 4's sheet); branch it from `dev` and merge into `feature/combat`.
- **Branch:** `feature/combat-pipeline`.
- **Effort:** high: the core stages, where a subtle error is expensive.

#### 5.5 The damage lab and the calculator evidence (contract: `effects::Verification`)

- **Delivers:** `tools/damage-lab`: `check`, `eval`, `explain`, `coverage`, `calc` (form, curl, rate limit, cache,
  observation writer); `evidence/combat/` with the observation format and its files: the research's worked examples
  (`video`, `wiki`), the calculator sweeps and pair tests of research §4.4 (`calculator`); the answers turned into
  `formula.toml` values and stage choices (changes to 5.4's stages go through the brain as one-line switches),
  `Verification::Verified(Calculator)` on the rows they settle; `damage.md`'s marks updated; the in-game checks left
  for the owner listed; `xtask check` runs `damage-lab check`. Spec: `docs/spec/combat/damage.md` (evidence
  sections), `effects.md` (marks).
- **Owns:** `tools/damage-lab`, `evidence/combat/`, `crates/effects` (the verification kind and row marks), the
  synthetic `formula.toml` values.
- **Depends on:** 5.4's first commit.
- **Branch:** `feature/combat-lab`.
- **Effort:** medium: the slow part is waiting on the calculator; the reasoning is in the sweeps' design, which the
  research's §4.4 table already lays out.

#### 5.6 Skills, hits, death and regeneration (contract: `game-api` events, `packets`, `extra` version 3)

- **Delivers:** `systems/combat` (new): learned skills and the quick bar on `Player`, `ski`, `qslot`, `qset`, the
  base skills of new characters (content `start.skills`, `lobby`), `u_s`, `u_as`, `ncif`/`st`, every check, targeting
  with the spatial index, cast and cooldown timers, `ct`, `su`, `sr`, `cancel`; the hit context builder and the call
  to `rules::combat`; the damage and heal paths; `MonsterAttacks` answered; `Damaged`, `Died`, `Revived`,
  `SkillsChanged`, `HealRequested`; death of monsters (through 5.2's despawn) and players, the revive dialog and its
  choices, regeneration and its timers; `combat.explain`, `combat.trace`, `$trace`; the passive-skill sheet source
  (`rules::stats::sources::passive`, with 4.6's builder); `skill.learn`, `player.heal`, `monster.kill`; persistence:
  `extra` version 3 (skills, quick bar, and the buff list 5.7 fills), HP, MP saved; `scenarios/combat/`; the skill
  dispatch budgets. Spec: `docs/spec/combat/{skills,hits,death,trace}.md`, `stats/sheet.md` (passives),
  `stats/api.md` question 1, `characters/data.md`, `world/{entry,saves}.md`.
- **Owns:** `crates/systems/combat`, `crates/packets/src/combat/`, `crates/rules/src/stats/sources/passive.rs`,
  `crates/persistence` (`extra` v3), `crates/runtime/src/convert.rs`, `crates/lobby` (starting skills),
  `scenarios/combat/`, those specs.
- **Depends on:** 5.3 (batch A on `feature/combat`), 5.4.
- **Branch:** `feature/combat-skills`.
- **Effort:** high: timers and state on the shard, the HP paths every other system relies on, persistence.

#### 5.7 Buffs and the effect engine at run time

- **Delivers:** `systems/buffs` (new): running buffs on players and monsters, R1 groups, refresh, replace, stack,
  expiry timers, removal on death, periodic timers, counters (R6), resolved values, pins; the `buff` sheet source and
  the monster overlay; states into the entities' state sets and their readers (movement refuses `walk` while a
  "cannot move" state holds; combat's checks); procs' actions carried out (apply card, heal, modify hit through
  combat's events); `bf`, `bf_e`, `cond`; the `saved` card mark (importer and content) and the saved buffs in
  `extra` v3; the specials the play test reaches; `buff.apply`; `scenarios/buffs/`; the probe's pinned-buff case.
  Spec: `docs/spec/combat/buffs.md`, `effects.md` (questions 27 and those settled), `stats/sheet.md` (buffs),
  `stats/api.md` question 4 (actions' stable names).
- **Owns:** `crates/systems/buffs`, `crates/world/src/effects.rs`, `crates/rules/src/stats/sources/buff.rs`,
  `crates/rules/src/procs/`, `crates/rules/src/special/`, the `walk` state check in `crates/systems/movement`,
  `scenarios/buffs/`, those specs.
- **Depends on:** 5.6's first commit (events, `extra` v3 shape).
- **Branch:** `feature/combat-buffs`.
- **Effort:** medium (brain, owner's token budget, 2026-12-06): it reuses 5.6's timers and events and 4.6's sheet
  builder; the council checks pins, expiry and persistence.

#### 5.8 Experience, levels, drops and pickup

- **Delivers:** `systems/rewards` (new): experience and job experience on `Died`, the penalty, level up and its
  packets, `lev`; drops and gold rolled, ground items (filling 5.2's table) with `drop`, lifetime, cap, ownership;
  `get` in `systems/inventory` (reach, ownership, pocket, events, `gold`); `player.level`, `player.xp`;
  `scenarios/rewards/`. Spec: `docs/spec/rewards/{experience,drops}.md`, `items/inventory.md` (pickup).
- **Owns:** `crates/systems/rewards`, the pickup in `crates/systems/inventory`, `crates/packets/src/rewards/`,
  `scenarios/rewards/`, those specs.
- **Depends on:** 5.6's first commit (`Died`).
- **Branch:** `feature/combat-rewards`.
- **Effort:** medium: rules from tables, on events and structures that exist by then.

## Order and parallelism

At most two compiling agents at once (the two build slots).

| Step | Tasks |
|---|---|
| A | 5.1 server data ∥ 5.4 pipeline (from `dev`) |
| B | 5.2 entities ∥ 5.4 continued, then 5.5 lab and calculator (from 5.4's first commit) |
| C | 5.3 AI and pathfinding ∥ 5.5 continued |
| D | batch A: `xtask verify`, council, pull request, Greptile, merge into `dev`; the owner may walk among monsters ∥ `feature/combat` cut from `dev` after it, 5.4 and 5.5 merged in; 5.6 skills, hits, death |
| E | 5.7 buffs ∥ 5.8 rewards (both from 5.6's first commit; 5.6 finishes first) |
| F | batch B: verify, council, pull request, Greptile, merge; the owner's in-game test; the Phase 5 dossier |

5.5's calculator sweeps are slow on purpose (one request per 5 s); its agent builds little and can share a slot's
time. If batch A's review is late, 5.6 branches from `feature/monsters` and `feature/combat` merges `dev` once batch A
lands, so its pull request shows only batch B.

**What each council covers.** Batch A: the placement conversion against the reference data (counts, refused rows),
the kinds' validation and reload, entity tables and IDs (generational keys, no reuse, the client ID counter), the
spatial index kept right on every move, monsters' lifecycle with the instance's (warm keeps, cold drops, respawns
due while warm), the reconcilers on living monsters, AI against the reference behaviour, path search bounds and the
per-tick budget, determinism (key order, seeded wander), the recorder, budgets. Batch B: the pipeline against the
owner's decisions and the research (stage order, rounding, each kind its own multiplier, hidden defence placement),
the evidence and the lab, no allocation per hit, the trace's zero cost, skill checks against the reference order,
timers and their cancellation (death, logout, reload), HP changing only through the two paths, buffs (R1, pins,
expiry, persistence), procs rolled per source, the revive flow, experience and drops against the tables, pickup
ownership, `extra` v3 and saves, the commands' refusals. Each batch's scenarios: A `scenarios/monsters/`; B
`scenarios/{combat,buffs,rewards}/`, both modes.

## Done when

- `cargo xtask verify` passes on both batch branches with rungs 1–4, and CI is green on Blacksmith.
- The full content's spawns and drops import and pass `importer check`; every active map of the content opens with
  its monsters within the budgets; the probe passes for every new part, also after a rollback.
- `scenarios/monsters/`, `combat/`, `buffs/`, `rewards/` pass twice in the simulator with equal transcripts and
  once live.
- `damage-lab check` explains every `game` observation and reports the `calculator` ones; `damage.md` gives every
  stage its rounding, source and mark; the questions the calculator could not settle are listed as in-game checks.
- A hit with tracing off allocates nothing, and its instruction count is in `budgets.json`; the budgets of D102
  have numbers.
- The owner, in the real client on the live rung: sees the monsters and NPCs of the maps they visit; learns skills
  with `$skill`, sees them and their tattoos in the skill window; fights monsters with Phase 4's gear; reads
  `$trace` lines and a `combat.explain` that match the hits; is hit, dies, revives each way; regenerates sitting;
  gets experience, levels up, picks up drops and gold; gets a buff and sees it in `bf` and `$stats`; changes a
  monster, a spawn and a formula constant in the content folder and sees the world follow.

## Phase 4 open points settled or moved

| Point | Here |
|---|---|
| Phase 4 "what Phase 5 adds at run time" (activation, procs per source, states, specials, buffs pinned, caster-level scaling, the pipeline, the trace) | 5.4, 5.6, 5.7 |
| `format.md` question 7: units of intervals, cast times, cooldowns | 5.6 (cast, cooldown) and 5.7 (intervals), checked in game |
| `format.md` question 11: which AI rows are read and their units | 5.3 |
| `import.md` question 3: monster drops | owner question 2; 5.1 reports both sources |
| `stats/api.md` question 1: HP and MP not saved | saved (5.6) |
| `stats/api.md` question 4: proc actions' stable names | 5.7 |
| `stats/sheet.md` question 2: concentration in combat | 5.4 reads it as resistance to cast interruption only if a source confirms; otherwise unused, kept open |
| `stats/sheet.md` question 8: tattoo level on its proc's card | 5.7 applies the reference server's offset, marked `Assumed` |
| `effects.md` questions on combat rows (2, 5, 22–26, 27, 32) | 5.5 where the calculator answers; 5.7 for 27; the rest stay open with the trace showing their mark |
| `sessions.md` question 7: final save lost when the database is down | still accepted; durable flows come with Phase 8's trade |
| D78: ground items (`put`, `get`) | `get` and drops now; `put` (dropping one's own items) stays out: Phase 8 with trade rules |

## Changes to `docs/plan.md`

Made with this plan: §8.2 monsters share one sheet per kind with a buff overlay (D88, D96); §8.3 constants in
`formula.toml` (TOML like every other kind), the trace's three front ends (`combat.explain`, `$trace`, `damage-lab
explain`); §8.5 `systems/buffs` beside `systems/combat` (monsters and rewards are their own systems); §8.6 step 2:
scripting the calculator is allowed (owner, 2026-12-04) and done in task 5.5; §11 the busy-map tick measured in
Phase 5; §14 Phase 5's two batches, linking this plan.

## Decisions

| # | Question | Answer |
|---|---|---|
| D79 | How is Phase 5 cut? | Two batches: A monsters on maps (server data, entities, AI and pathfinding), B combat (pipeline, lab and calculator, skills and hits, buffs, rewards). A can be reviewed and walked through on its own; B is the owner's fight test. The pipeline and the lab start at once from `dev` (they need only Phase 4's sheet) and join batch B. *Brain proposal.* |
| D80 | Placement, drops and tables | New kinds `Spawn` (`spawns/<map>.toml`, one point per row with the reference data's id), `Drops`, `Progression` (`progression.toml`), converted once from the reference data (D69's rule), then ours; respawn time from the monster definition (client, tenths of a second), overridable per spawn; format 3. Rejected: area spawns with counts (the reference data has none; the official maps use fixed points). *Brain proposal.* |
| D81 | Entities | Monsters, NPCs, ground items in per-instance slabs with generational keys in `world`; client IDs from one counter per instance; `game-api` `Entity`; position only through `World`. *Brain proposal (contract: `game-api`).* |
| D82 | Monster lifecycle | Created when the instance opens, kept while warm, dropped with it; respawns in a per-instance due list checked by the map tick (no timer per monster). *Brain proposal (plan §6).* |
| D83 | Visibility of monsters | Map-wide like players (D19): every monster and NPC in `in` at join; no range rule. *Brain proposal; the reference server does the same.* |
| D84 | Spatial index | Buckets of 8×8 cells per instance for every entity kind, kept by `World`; used by AI notice, area skills, kill and pickup reach; not by visibility. *Brain proposal.* |
| D85 | AI | `systems/monsters` on the shard tick, a per-monster next-think time, the states and constants of "AI and pathfinding" (reference behaviour, constants in `progression.toml`); attack choice emitted as an event that combat answers. *Brain proposal.* |
| D86 | Pathfinding | A* in `world::path`, 8 directions, shard-owned scratch, 4,096 nodes per search, 64 searches per shard tick, re-plan after 2 cells of target movement, straight step on failure. *Brain proposal.* |
| D87 | Ticks or timers | The shard tick drives only `systems/monsters` (AI and respawns: many entities, cheap due checks); players' regeneration, casts, cooldowns, buffs and ground-item expiry use timers (few, exact deadlines). *Brain proposal.* |
| D88 | Monster sheets | One `MonsterSheet` per vnum and content version in a per-shard cache; a buff overlay per monster only when buffed. Rejected: a `StatSheet` per monster (7.5 KB each: 50 monsters would pass plan §11's 250 KB). *Brain proposal.* |
| D89 | Skills on the character | Learned skills and the quick bar on `Player`, saved in `extra` version 3; base skills always; `ski` at entry and after every skill or tattoo change; `skill.learn` for game masters until skill shops (Phase 6). *Brain proposal (owner: `ski` after `$tattoo`).* |
| D90 | Skill use | The reference server's checks in its order, `cancel` on a refusal; cast and cooldown as timers on the caster in tenths of a second (confirmed in game); one dispatcher per use, per-cast effects once. *Brain proposal.* |
| D91 | The pipeline | `rules::combat` as in "Structure": stages per file, named intermediates, declared rounding, the owner's four placements, each type-A kind its own multiplier; open placements as switches in `formula.toml` with the research's most likely value as default, `Assumed`; PvE both ways; PvP stages written, not reachable in game. *Owner (placements, 2026-12-04); brain for the rest.* |
| D92 | Finding the constants | Task 5.5 scripts the calculator from `damage-lab calc` through `curl` (no new dependency), one request per 5 s, cached outside the repositories, never in CI; the numbers become observations with source `calculator` in `evidence/combat/`; `damage-lab check` runs them in `xtask check`. *Owner (scripting allowed, slow and cached); brain for the form.* |
| D93 | The trace | A `Trace` sink through every stage, off by a unit sink (zero allocation, the instruction budget measures it); `combat.explain` (versioned JSON), `$trace` (one chat line per hit, the last 16 hits kept per traced player), `damage-lab explain`. *Owner (2026-12-04: the three front ends); brain for the form.* |
| D94 | The assumed decode rows | Combat's rows checked by the calculator where it reaches (`Verified(Calculator)`, a new evidence kind), shown with their mark in every trace, listed by `damage-lab coverage`; no meaning changes without evidence; the rest stay `Assumed` with their questions. *Brain proposal (contract: `effects`).* |
| D95 | HP and events | HP and MP change only through combat's damage and heal paths; systems ask for them by event; new events `MonsterAttacks`, `Damaged`, `Died`, `Revived`, `SkillsChanged`, `CardApplied`, `BuffsChanged`, `ExperienceGained`, `HealRequested`. *Brain proposal (catalogue §6.4.5; contract: `game-api`).* |
| D96 | Buffs | `systems/buffs`; running buffs on the entity with their pinned version (D51), R1 groups, a timer per buff and per periodic effect, states into the entity's set, a `buff` sheet source and the monster overlay; procs rolled per source (R3), one level of chaining. *Brain proposal.* |
| D97 | What is saved | HP, MP, experience and gold columns written; `extra` version 3: learned skills, quick bar, buffs marked `saved` (the reference server's one-hour item buffs) with their remaining time; no migration. *Brain proposal.* |
| D98 | Death and regeneration | The reference server's revive flow (owner question 1), the save point per map in `world.toml`; regeneration timers with the reference values in `progression.toml`. *Owner question 1, answered 2026-12-06: as recommended; revive choices a policy per map or instance kind.* |
| D99 | Experience | The reference tables and penalty in `progression.toml`; the first damager gets it (no groups until Phase 8); level-up packets as the reference; `LevelChanged` rebuilds the sheet. *Brain proposal.* |
| D100 | Drops and ground items | Per-monster lists from the client's monster file and per-map lists from the reference data (owner question 2, 2026-12-06), gold, the level penalty, rates as content; ground items per instance, owner-only for 30 s, gone after 180 s, at most 200 per instance; `get` in `systems/inventory`; drops are ordinary progress with an item event. *Brain proposal.* |
| D101 | GM commands | The table "GM commands", for game masters. *Owner (2026-12-04: few, for game masters); brain for syntax.* |
| D102 | Recorder and budgets | Format 8 (entities, ground items, respawns, skills, buffs, cooldowns in the snapshot); the budgets of "Budgets". *Brain proposal.* |
| D103 | Crates | New `systems/monsters`, `systems/combat`, `systems/buffs`, `systems/rewards` (talking through `game-api` events); `world` gains entities, the spatial index, paths and running effects; `rules` gains `combat`, `procs`, `special`. *Brain proposal (contract: crate graph).* |
| D104 | Out of Phase 5 | Specialists and their skills, partners and pets (Phase 7); groups and the experience split, `put` (Phase 8); NPC dialogs and shops, quest drops (Phase 9); PvP maps, instance monsters, boss scripts (Phase 10); guards that attack, faction hostility (Phase 11). *Brain proposal (roadmap).* |

## Questions only the owner can answer

All three answered (owner, 2026-12-06):

1. **Death:** the reference server's choices, as recommended (after 2 s a dialog: revive in place, free up to level
   20 with full HP and MP, above it for 10 Seeds of Power at half; otherwise, or after 30 s, the save point with 1 HP
   and MP, half in NosVille; a dignity loss above level 20); correct what differs from the official game. *Owner:*
   many kinds of revival come later (time-spaces, raids, events): so the revive choices are a policy chosen by the
   map or instance kind, the open-world one built now, others added later without touching the death path.
2. **Drops: both.** Per-monster drops from the client's monster file (its drop slots); map-wide drops from the
   reference server's map drop lists. The reference server's per-monster lists are only compared in the import
   report.
3. **PvP:** out of the game in Phase 5, as recommended; the formula is written and tested in the lab.
