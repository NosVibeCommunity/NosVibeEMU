# Phase 4: game data, character stats and usable equipment

Detailed plan for item 4 of the roadmap ([plan](../plan.md) §14). Status: **planned**. The owner reviews the finished
phase (spec and code together) in the `dev → main` review (D13). Decisions D56–D78 are at the end; the ones marked
*brain* are proposals for that review.

## Goal

At the end of Phase 4 a character wears real gear and its numbers are right, so Phase 5 can test damage in game:

- every item, buff card, skill, monster and NPC of the client, the data of specialist cards, and the data of shells,
  runes, tattoos and cellons are content: imported from the user's own client files, checked at load, versioned and
  live-reloadable on the Phase 3 platform, each part with its readers, policies and reconcilers;
- every BCard of the client (132 types, 657 sub-types, 1,314 server ids) decodes into the `Effect` model, by id and
  container, never by text; effects of systems we will not build (fishing, cooking, pet trainer) are stats too;
- a character has a stat sheet: class and level base stats plus everything its equipment adds (definitions, rarity,
  upgrade, shell lines, runes, tattoos, cellons), every contribution kept with its source, conditional bonuses apart
  from always-on ones, the client's own text for each contribution; a stable query API (MCP `stats.get`), and a game
  master's `$stats <player> [stat]`;
- a character has an inventory and equipment slots; it equips and unequips; the client's inventory, equipment,
  item-information and character windows show the right numbers; inventory and equipment are saved;
- game masters create items with their values set (`$item`), and set shells, runes, tattoos and cellons by command,
  instead of the upgrade systems (Phase 6).

Out of scope: monsters on maps, AI, skill use, buffs at run time, the damage pipeline (Phase 5); real upgrading,
shops, crafting, the full rune, tattoo and cellon systems (Phase 6); specialist transformation and points, partners,
pets (Phase 7); dropping items on the ground and picking them up (Phase 5, with drops); timed items expiring (Phase 6);
trade, warehouse, bazaar, mail (Phase 8).

## Sources

- The code as it is (`d8ea117`): `crates/content` (`version.rs`, `source.rs`, `prepare.rs`, `assemble.rs`, `diff.rs`,
  `parts.rs`, `view.rs`, `probe.rs`, `digest.rs`, `index.rs`, `versions.rs`), `crates/effects` (empty), `crates/rules`
  (`position.rs` only), `crates/game-api` (`registry.rs`, `ctx.rs`, `reconcile.rs`: `EngineReads`), `crates/world`
  (`player.rs`: `Player` holds levels, HP, MP, speed), `crates/shard` (`reload.rs`, `record/`, format 5),
  `crates/systems/presence` (`character.rs`: `sc` with the level-1 values of D29, `eq` and `equip` with nothing worn),
  `crates/persistence` (`0002_characters.sql`, `CharacterSnapshot`, `save_character`), `crates/control`, `crates/lobby`
  (`clist`), `crates/packets` (`world/character.rs`: `lev`, `stat`, `sc`; `world/appearance.rs`: `eq`, `equip`),
  `tools/importer` (`archive.rs`: the client's binary archives; `maps.rs`; `portals.rs`, D21), `xtask/budgets.json`.
- The client files (the owner's `NostaleData`): `NSgtdData.NOS` (a text archive: `Item.dat`, `Card.dat`, `Skill.dat`,
  `monster.dat`, `BCard.dat` in the client's DAT text encoding), `NSlangData_<lang>.NOS` (texts per language: cz, de,
  es, fr, it, pl, tr, uk), `NScliData_<lang>.NOS` (the client's constant strings: shell and cellon option texts).
  Counted for this plan: 7,820 items (ids 1–13,889), 2,787 buff cards (0–4,462), 1,965 skills (1–2,018), 2,724
  monsters and NPCs (0–3,464), 132 BCard types. Format notes: the client data notes the owner provides (text archives,
  DAT rows, row grammars per record).
- The owner's BCard catalogue (research outside the repositories, 2026-12-04): every type and sub-type, its kind
  (150 stat, 126 damage bucket, 194 proc, 60 state, 112 special, 15 none), stat or bucket, phase, value encoding
  (×4, scaling in the remainder), stacking rules R1–R8, context rules, texts and gaps. It is the decode table's
  source; it is read, never copied into a repository.
- The owner's damage research and decisions (2026-12-04): shell damage % and race shells and the tattoo bonus before
  defence; different kinds of "all attacks +X %" multiply; hidden defence right after the crit; range penalty and boss
  reduction also cut morale. Phase 5's, but the sheet must carry what the pipeline reads (damage kinds, conditional
  bonuses, the weapon's own numbers).
- The reference server (`AGENTS.md` §1.1): its client file readers; item instances (rarity and its rolled bonuses,
  upgrade, shell and rune options, cellons, binding); its inventory and equipment handlers (`wear`, `remove`, `mvi`,
  `mve`, `b_i`, `eqinfo`) and packets (`inv`, `ivn`, `exts`, `equip`, `eq`, `e_info`, `sc`, `stat`, `pairy`); its equip
  rules; its character base-stat and HP/MP formulas (battle entity algorithms); its GM item, shell and rune commands;
  its server-side configuration of shell options, carved runes, tattoos and cellons (owner question 1).
- **Data comes from the reference servers; code does not** (owner, 2026-12-04: "use them for almost everything in
  terms of pure data: those are 99% correct… not for the code and patterns"). The reference server's content (its
  YAML definitions and configurations, the owner's copy outside the repositories) and the second reference server's
  configurations are primary sources for game data and server values: the importer may convert them into the content
  repository (never into this one, never named). Their code is never a model: every piece is written for this
  codebase (`AGENTS.md` §1.1). Where the client already holds the data (items, cards, skills, monsters, texts), the
  client files stay the source, so the content matches what the client shows; the reference data checks it. Known
  exceptions where the official game differs from the reference data win: equipment upgrade goes to **+13**
  officially (the reference stops at +10): +11, +12 and +13 add 220 %, 245 % and 300 % (+11 corrected from the patch notes' 225 % by the official item window, owner
  2026-12-06; Act 10 patch notes, the
  owner's damage research).
- Measured for this plan: the 7,820 items written as named-field TOML (1.6 MB) parse in 47–78 ms with the
  workspace's `toml` 1.x (release, one thread); the full Phase 4 content is about 5 MB of TOML plus texts.

Each task writes the part of the spec it implements, with the source of every rule: `docs/spec/content/format.md`
(the new kinds, format 2), `docs/spec/content/reload.md` (the new parts and reconcilers), `docs/spec/content/import.md`
(new: the client files and how each row maps), `docs/spec/combat/effects.md` (new: the effect model and the generated
decode table), `docs/spec/stats/{sheet,api}.md` (new),
`docs/spec/items/{instances,inventory,equipment,packets,commands}.md` (new), `docs/spec/characters/data.md` (items,
tattoos), `docs/spec/world/entry.md` (the slots filled), and
`docs/spec/toolkit/{commands,recorder,scenarios,budgets}.md`.

### What the code already settles, and what it lacks

1. **Settled.** The content platform: whole-file change sets, `prepare`, equality-shared tables, the diff per part,
   views of declared parts only, reconcilers per (reader, part) in the instance's fault scope, the probe that fails
   an unexercised reader, pins (for Phase 5's buffs). `ItemVnum` and `MonsterVnum` exist in `ids`. `crate-graph.md`
   already lets `content` depend on `effects` ("definitions carry decoded effects") and `world` on `rules`.
2. **Lacking: text.** No kind holds text (D49 deferred interned text to the first one). Items, skills, cards and
   monsters bring names, descriptions and the BCard templates the stats API must render: D59.
3. **Lacking: large tables.** `Source` keeps each TOML file's parsed document beside its bytes; for 5 MB of TOML the
   serde documents would double the memory and a one-item reload would rebuild the whole item table. D58.
4. **Wrong for Phase 4: stats are constants.** `presence` sends `sc` as the level-1 values of the class whatever the
   level (D29, `entry.md` §5 question 4), `stat` repeats stored HP and MP as maxima, speed is the class's base speed
   reconciled by the engine (phase 3 table: "Phase 4's sheets take this reconciler over").
5. **Lacking: the world's save carries no child rows.** `CharacterSnapshot` is the core columns and `extra`; items need
   rows with unique IDs (plan §9) and an ID that exists before the first save (D66).

## Game data (plan §7 for the new kinds)

### Kinds, files and parts

| Kind (`ContentKind`) | Client source | Content files | IDs (`ids`) | Parts (`ContentPart`) |
|---|---|---|---|---|
| `Item` | `Item.dat` + `_code_<lang>_Item.txt` | `items/<nn>.toml`, `[[item]]` | `ItemVnum` (exists) | `ItemStats`, `ItemAttributes` |
| `Card` (buff cards) | `Card.dat` + `_code_<lang>_Card.txt` | `cards/<nn>.toml`, `[[card]]` | `CardId` (new) | `Cards` |
| `Skill` | `Skill.dat` + `_code_<lang>_Skill.txt` | `skills/<nn>.toml`, `[[skill]]` | `SkillVnum` (new) | `Skills` |
| `Monster` (monsters and NPCs) | `monster.dat` + `_code_<lang>_monster.txt` | `monsters/<nn>.toml`, `[[monster]]` | `MonsterVnum` (exists) | `Monsters` |
| `ShellOption` | the client's option texts (`NScliData`); values: owner question 1 | `upgrades/shells.toml` | `ShellOptionId` (new) | `Shells` |
| `Rune` (carved rune effects) | BCards; levels and draws: owner question 1 | `upgrades/runes.toml` | `RuneId` (new) | `Runes` |
| `CellonOption` | the client's option texts; ranges: owner question 1 | `upgrades/cellons.toml` | `CellonOptionId` (new) | `Cellons` |
| `Tattoo` (designs) | tattoo items and skills; the design table: owner question 1 | `upgrades/tattoos.toml` | the design's `ItemVnum` | `Tattoos` |
| `ClassStats` | not in the client: the base-stat formula's constants (D63) | `classes.toml` | `Class` (exists) | `BaseStats` |
| `Text` | `_code_<lang>_*.txt`, `BCard.dat` templates, `NScliData` constant strings | `texts/<lang>/<table>.txt` | `TextKey` (new) | `Texts` |

- **Specialist cards** are items (item kind specialist): their `Item.dat` fields (specialist type, element, morph,
  job requirements) are imported into the item's `specialist` table. Points, transformation and specialist skills at
  run time are Phase 7 (D76).
- **Monsters and NPCs** are one kind, as in the client (`monster.dat` holds both; mates are monsters too, `ids`). Every
  row is imported: level, race and sub-race, element and rate, resistances, attack and defence values and upgrades,
  HP and MP, experience, the skills and their chances, `basic_effects` (odd slots on attack, even when attacked),
  `card_effects`, `mode_effects`, AI settings. Phase 5 places them and reads the rest (D75).
- **Skills** are imported whole (costs, targets, ranges, cooldowns, cast times, BCards with their cast type, combos,
  area cells), because tattoos are skills and Phase 5 uses all of them.
- **BCard types** (`BCard.dat`) are not a kind: their meaning is the decode table (code, D60). Their text templates
  (positive and negative per sub-type, value format) are texts.

Every kind is optional in a content folder (synthetic content holds a few of each); a folder with items but no cards
is refused only where an item names a card.

### The format (D57)

- **TOML in files of 1,000 IDs**, named by the thousands (`items/00.toml` holds 0–999, `items/13.toml` 13,000–13,999),
  so a one-item change re-reads one file of about 120 KB. Unknown fields are refused, as for maps (D20).
- **Named fields only.** The importer turns each client row into named fields by the row's meaning for that kind
  (`Item.dat`'s `DATA` means damage and hit rate for a weapon, defences for armour, element for a fairy); a field whose
  value is the client's default is left out. A position whose meaning no source settles is kept as `unknown.<row> =
  [..]`, so the importer drops nothing and the spec lists every such position as an open question.
- **BCards as the client stores them, decoded for reading**: `effects = [{ bcard = "3.1", first = 20, second = 0,
  scale = "level", cast = 1 }]`. `bcard` is `type.sub-type` (1-based); the sign of `first` is the client's (a negative
  value selects the server id `x2`, the sub-type's negative text: catalogue §0); `first` and `second` are the stored
  values divided by 4, `scale` is the remainder (`flat`, `level`, `level_div`); `cast` is the slot's cast type
  (`Item.dat`, `Skill.dat`). Cards write `effects` and `side_effects` with `interval`; monsters write
  `basic_effects`, `card_effects`, `mode_effects` with their slot numbers.
- **Texts are not in the TOML.** A definition names its texts by `TextKey`: `name = 3` is `zts3e` of the kind's table.
  Text files are `texts/<lang>/<table>.txt`, one `<number>\t<text>` line per key, UTF-8 (the importer converts each
  language from its code page with `proto`'s tables, D15), the client's markers (`[n]`, `%s`) kept as they are (D59).
- `content.toml` goes to `format = 2` (new folders, D73); the content repository's change lands on its `dev` with
  batch A (its rule 6).

Example (an item, shortened):

```toml
[[item]]
id = 1
name = 3                       # texts/<lang>/item.txt, zts3e
description = 4
price = 70
pocket = "equipment"
kind = "weapon"
slot = "main_weapon"
classes = ["adventurer"]
level = 1
damage = [20, 28]
hit_rate = 20
crit = { chance = 4, damage = 70 }
effects = [{ bcard = "25.1", first = 4, second = 1, cast = 1 }]
```

### Validation and cross-references (`format.md` §3)

Every rule refuses the candidate with file, line, field and reason (`content::Problem`), as today. Beyond types and
ranges:

| Rule | Refused when |
|---|---|
| IDs | an ID appears twice in a kind; a row is in the wrong thousands file |
| BCards | a `bcard` is outside the client's table (type 1–132, sub-type 1–5, or 1 for type 132); a `scale` the client does not have |
| References in effects | a value the decode table types as a card, skill, monster or item names one that does not exist (value formats 3, 4, 6, 7 of the catalogue: `25.1` names a card, `46.x` a monster, `70.5` a skill, ...) |
| Items | a wearable item without a slot, or a slot its kind cannot have; a weapon whose least damage is above its most; a stack size of 0; a specialist without its `specialist` table |
| Monsters | a skill or card that does not exist; a slot number outside its list |
| Skills | an upgrade of a skill that does not exist; a combo naming a missing skill |
| Upgrades | a shell option, rune, cellon option or tattoo design naming a missing item, skill, card or text; a range whose minimum is above its maximum; a draw table that cannot draw (all weights 0) |
| Class stats | a class without its constants |
| Texts | a definition's text missing in `uk` (a missing key in another language falls back to `uk`, counted in `content.status`); a template whose `%s` count differs from `uk`'s is a warning, filled as far as it goes (catalogue §5: 14 keys) |

A raw BCard whose meaning is unknown (catalogue §6.1) is not refused: it decodes to an inert effect marked
`Verification::Unknown` and is counted in the coverage report (plan §8.1). `content.status` and `importer check` print
the report: per server id, its uses and its verification.

### Large tables: parsed rows per file (D58)

- For the large kinds (items, cards, skills, monsters, texts), what `Source` keeps per file is not the serde document
  but the file's **definitions**, parsed, checked alone and with their effects decoded: one `Arc<[D]>` chunk per file.
  Assembly runs the whole-candidate checks (references, uniqueness) over the chunks and builds a table that is the
  chunks plus a sorted ID index (`Table` gains a chunked form; lookups stay a binary search).
- An unchanged file keeps its chunk; a table whose chunks are all shared is shared (D35's equality stays the rule for
  what the diff reports, and is computed per changed chunk). A one-item reload reads, parses and decodes one file,
  checks references over the whole table, and keeps every other chunk.
- A text file's chunk is its blob (`Box<str>`) and a sorted `(number, offset, length)` index: one allocation per
  file, `&str` lookups, no `String` per text.
- The digest is per chunk, combined per table (D50 extended).

### Parts, the diff and the reconcile table

`Diff` gains one `Changes<Id>` per new part; `Diff::maps` answers `Touched::All` for every new part (any map may hold
a wearer), and the reconcilers check their players against the changed IDs (a binary search over a sorted slice per
player and worn slot; no allocation).

| Part | Holds | Readers and policies | Reconciler, per open instance | Client packets |
|---|---|---|---|---|
| `ItemStats` | everything the sheet and the equip rules read: kind, slot, classes, sex, levels, damage, defences, element, effects, specialist data | `stats`: Reconcile; `inventory`: ReadAtUse (rules at each request); item commands: ReadAtUse | `stats`: every player wearing a changed or removed item gets its sheet recomputed | `sc`, `stat`, `cond` when a value the client shows changed |
| `ItemAttributes` | names, descriptions, price, icon, flags (sellable, tradable, ...) | `inventory`: ReadAtUse (`e_info` is built on request); commands: ReadAtUse | none | none (the client draws names and icons from its own files) |
| `Cards` | buff cards | item and monster validation; `stats`: ReadAtUse (an item proc names a card by ID) | none in Phase 4 (Phase 5's buffs: Pin) | none |
| `Skills` | skills | `stats`: Reconcile (tattoos are skills) | `stats`: every player with a changed tattoo skill | `sc`, `stat`, `cond` |
| `Monsters` | monsters and NPCs | `monster.inspect`: ReadAtUse | none in Phase 4 (Phase 5's spawns: Reconcile) | none |
| `Shells`, `Runes`, `Cellons`, `Tattoos` | option kinds, effects by level, ranges and draw tables, designs | `stats`: Reconcile (what a line adds); item commands: ReadAtUse (what `random` draws) | `stats`: every player wearing an item with a changed option, rune or cellon, or a changed tattoo | `sc`, `stat`, `cond` |
| `BaseStats` | `classes.toml` | `stats`: Reconcile | `stats`: every player of a changed class | `sc`, `stat` |
| `BaseSpeed` | world settings (exists) | `stats`: Reconcile (takes it over from the engine, D70); engine: ReadAtUse | `stats`: every player of a changed class | `cond` |
| `Texts` | every language's texts | `stats` API and `$stats`, commands: ReadAtUse | none | none |

- **A changed definition while worn:** the item keeps its instance (vnum, rarity, upgrade, lines); the reconciler
  recomputes the sheet from the new version, compares the client-visible values with what the player was last sent
  and sends only what changed. Recompute cost is bounded (D62), so a reload touching every online player stays inside
  the reconcile budget of 256 items per step (D40).
- **A removed item definition** (plan §7.3, D67): its instances stay where they are, are saved with their vnum, and
  are **inert**: they add nothing to the sheet, cannot be equipped or used, can be taken off, moved and destroyed;
  `e_info` for one answers nothing. The client still draws them (it has its own item files). The dry run counts the
  saved instances per removed vnum (`ItemRepository::count_by_vnum`); in production a removal with saved instances
  is refused unless the change set names a data migration (`content.apply migrate=<id>`, Phase 6 brings the first);
  in development it is a warning.
- **A removed card, skill or monster** is refused by validation while a definition names it. A removed tattoo design,
  shell option, rune or cellon option still referenced by a saved line makes that line inert, the same way as an item.
- **The probe** gets one mutation per new part (exhaustive match): a worn item's attack and an item removed while
  worn; a card named by a worn item's proc; a tattoo skill's effect; a monster's level (read by `monster.inspect`);
  a shell option's value, a rune's value at a level, a cellon option's range, a tattoo design's skill; a class constant;
  a BCard template text. The probe world wears full gear (both weapons, armour, jewellery with cellons, shells and
  runes, two tattoos), and the client model keeps `sc`, `stat`, `cond`, `equip` and the inventory lines.

## Effects (plan §8.1 made concrete)

### The model (`crates/effects`)

```rust
pub struct Effect {
    pub what: EffectKind,          // Stat | Damage | Proc | State | Special
    pub when: Activation,          // Passive | OnApply | Periodic { every } | Trigger(TriggerEvent)
    pub condition: Condition,      // closed enum: target race, element, PvE/PvP, attack kind, HP thresholds, ...
    pub stacking: Stacking,        // Sum | Max | UniquePerSource | HighestLevelWins | Override
    pub status: Verification,      // Verified(evidence) | Assumed | Unknown
    pub origin: BCardRef,          // server id (type, sub-type, sign), first, second, scale: the text and the trace
}
pub enum Value { Flat(i32), PerLevel(i32), LevelDiv(i32) }   // resolved with the holder's or the caster's level
```

- `StatId` (`effects/src/stat_id.rs`): every stat of the catalogue's stat list (§2.2–2.7), one variant each, with a
  stable name (`attack.flat.melee`), a group and a `dormant` mark for stats no planned system reads yet (fishing,
  cooking, pet trainer, SP points, raid and miniland gains: D61). `Bucket`: every damage stage and type-A kind of the
  catalogue §3 (`dmg.base.s_pct`, `dmg.defence.pct`, K1 common, K5 vs monster type, ...).
- `Action` (procs and specials): apply or remove a card, modify this hit, heal, deal damage, reflect, move, summon,
  resource, pool, counter, stored damage, plus `Special(SpecialId)` for the short list of mechanics with their own
  code (catalogue §6.3, about 25) and `MonsterHook` and `BossScript` markers for Phase 5's AI and Phase 10's raids.
- `Container` (the decoder's context): worn item (with the slot's cast type), consumable, buff card (effect or side
  effect, interval), skill (cast type), skill upgrade, monster attack slot, monster defence slot, monster card or mode
  slot, rune, shell line, cellon line, tattoo. The same raw BCard decodes differently per container (catalogue §4.2):
  a 3.x on a skill is flat attack for that cast only; 25.1 on a worn item is an on-hit proc; on a consumable, on use.

### The decode table (D60)

- **Code, not data**: `effects/src/decode/bcard/<family>.rs`, one `const` row per server id (`type.n1`, `type.n2`):
  kind, stat or bucket, activation per container, condition, value fields and their types (card, skill, monster, race,
  threshold), stacking, verification with its evidence. Moving a bonus to another bucket or kind is one line (plan
  §8.3). The table is total by construction: a test enumerates all 1,314 server ids and checks each has exactly one
  row and every row's typed fields fit the value format.
- **By id and container, never by text or sign arithmetic.** `x2` is its own row (44.2 x1 attack %, x2 defence %;
  107.5 x1 dodge %, x2 hit rate %; catalogue §4.1).
- **Shells and cellons are not BCards**: `decode/shell.rs` maps each shell option kind of the content
  (`ShellOptionId` → option code) to effects (S-% before defence, race %, flat attack, crit, element, resistances,
  bleeding procs, ...); `decode/cellon.rs` the same for cellon options; runes and tattoos are BCards (rune rows carry
  their power ids 104.4–117.x, catalogue §1).
- **Tests against the catalogue.** The catalogue stays outside the repositories; the task checks its table against it
  and puts the comparison in the evidence block (rows that disagree, each with a reason). In the repository:
  `docs/spec/combat/effects.md` is generated from the table (id, kind, stat or bucket, container rules, verification;
  no client text) and a test fails when it is stale (`cargo run -p effects --example catalogue -- --check`); a test
  checks the counts per kind against the numbers written in the spec; every effect slot of the synthetic content
  decodes; nightly, every effect slot of the full content decodes and the coverage report is in the run's output.
- **What Phase 5 adds at run time:** activation (on apply, periodic timers, triggers per event), proc rolls per
  source (R3), states, specials and actions, buffs with their pinned version (D51) and caster-level scaling, the
  damage pipeline reading the sheet's buckets and conditional list, the hit trace.

## Character stats (plan §8.2 made concrete)

### Base stats (D63)

- Not in the client. `classes.toml` holds, per class, the constants of the base-stat formula (attack, hit rate,
  defence and dodge by kind, HP and MP by level, critical values, base speed stays in `world.toml`), and the
  formula is `rules::stats::base(class, level, hero_level, &ClassStats)`. Values: the reference server's (owner,
  2026-12-04: its data is right; the code is written anew); where the two references disagree, the brain asks the
  owner.
- The level-1 values `entry.md` pins today must come out of the formula unchanged (a test), so the D29 table becomes
  the formula's first evidence.

### The sheet (D62)

`rules::stats::StatSheet`, one per player, boxed on `world::Player` (rare to change, read every hit in Phase 5):

| Part | Form | Read by |
|---|---|---|
| totals | `[i32; StatId::COUNT]`, always-on values folded by their stacking rule | windows, Phase 5 |
| damage kinds | `[i32; Bucket::COUNT]`, always-on damage modifiers summed per bucket and kind | Phase 5 pipeline |
| conditional | a list of (stat or bucket, `Condition`, value, contribution index): "+20 % against animals" | the pipeline filters by the hit's context; `stats.get` lists them apart |
| procs | by `TriggerEvent`, each with its chance, action and source | Phase 5 (shown now) |
| states | a bit set of `StateFlag` | Phase 5 (shown now) |
| attack profiles | main and secondary weapon: damage min and max (definition + rarity bonus), hit rate, crit chance and damage, upgrade level, element | `sc`, Phase 5 (the skill picks the weapon) |
| defence profile | melee, ranged, magic defence, dodge, armour upgrade, resistances | `sc`, Phase 5 |
| contributions | every contribution: source, target (stat or bucket), resolved value, condition, `TextRef` | provenance (`stats.get`, `$stats`), Phase 5's trace |

- **Sources** (`rules/src/stats/sources/*`, one file each, plan §8.2): `base` (class and level), `item` (a worn
  instance: its definition's numbers and effects, its rarity bonus, its upgrade level), `shell` (each line), `rune`
  (each line at its level), `cellon` (each line), `tattoo` (each of the two), `fairy` (element and rate). Phase 5 adds
  buffs and passive skills, Phase 7 specialists and companions, later titles and family: each a new file and a new
  `Source` variant (`#[non_exhaustive]`); combat code does not change.
- **A contribution's source** names what the owner's widget shows: `Source::Item { slot, instance, vnum, part }`
  where `part` is `Definition { effect }`, `Rarity`, `Upgrade`, `Shell { line }`, `Rune { line }`, `Cellon { line }`;
  `Source::Tattoo { slot, skill, level }`; `Source::Base { class, level }`.
- **Stacking** per the decode row (R1–R8): sums (R2), per-source entries never summed for chance-and-value sub-types
  (R3, kept as separate conditional or proc entries), ids never added (R4), caps (R5) applied when the total is read.
- **Recompute** when a source changes: the player enters the world, equips or takes off, a command changes a worn
  instance or a tattoo, the level changes, a reconciler says so. The builder clears and refills the sheet's own
  buffers in a fixed order (base, then slots in slot order, then tattoos), so it allocates only when a list first
  grows past its capacity; a full sheet (both weapons, armour, five jewels with cellons, shells, runes, costumes,
  fairy, two tattoos: about 250 contributions) is a few microseconds. Never per hit, never per packet but the ones
  that change a source.
- **Values the client sees** come from the sheet through one function, `rules::stats::window(&sheet) -> Window` (the
  `sc` fields, HP and MP maxima, speed), so the character window shows the same intermediates the pipeline will use
  (damage research §6.2). `presence` stops building `sc` itself.

### Provenance and the query API (D64)

- `stats.get` (MCP and `server control`; gm; read-only): `player` (name or character ID), [`stat`], [`lang`]
  (default the player's client language), [`raw`]. The answer, versioned (`"schema": 1`):

  ```json
  {"schema": 1, "player": "Ada", "content": 12, "class": "swordsman", "level": 80,
   "window": {"main": {"min": 412, "max": 498, "hit": 220, "crit_chance": 4, "crit_damage": 70, "upgrade": 7}},
   "stats": [{"stat": "attack.flat.melee", "group": "offence", "total": 135, "dormant": false,
              "sources": [{"source": {"kind": "base", "class": "swordsman", "level": 80}, "value": 120},
                          {"source": {"kind": "item", "slot": "main_weapon", "vnum": 4129, "instance": 9312,
                                      "part": {"kind": "shell", "line": 2}},
                           "value": 15, "text": "Enhanced Damage: 15", "id": "shell.enhanced_damage"}]}],
   "conditional": [{"target": "dmg.k5.monster_type", "condition": {"race": "animal"}, "value": 20,
                    "source": {"...": 0}, "text": "...", "id": "24.11"}],
   "procs": [], "states": [], "unknown": [{"id": "61.11", "source": {"...": 0}}]}
  ```

- **Stability.** Stat and bucket names, source kinds and the JSON shape are a contract of the API: `stats.schema`
  answers every name with its group, unit, description and whether it is dormant; a test compares them with
  `docs/spec/stats/api.md`'s generated table, so a rename is a visible change; the schema number goes up on any
  breaking change. The owner's widget builds itself from `stats.schema`.
- **Texts.** Each contribution's text is the client's own: the BCard sub-type's positive or negative template (by the
  stored sign) of the asked language, its `%s` filled with the contribution's values in order, `%%` turned into `%`
  (catalogue §5); shell and cellon lines use their option's constant string. A level-scaled value is written resolved,
  with "(N × level)" after it. Templates that are editor notes or empty (catalogue §5) get our fallback text, marked.
  Rendering allocates and runs only for the API and `$stats`, never on the game path.
- **Conditional apart.** Always-on contributions are under `stats`; contributions with a condition are under
  `conditional` with the condition in words and as data; totals never include them.
- **`$stats <player> [stat]`** (gm, the `$` line of `stats.get`): without a stat, the window values and the non-zero
  totals by group, one line each; with a stat, its total and one line per source with the client text, then its
  conditional lines. Long answers are cut at the chat's 20 lines with "... (`stats.get` has all)".

## Items, inventory and equipment

### Instances (D65)

`world::items::ItemInstance`, owned by the player's inventory (live state holds IDs, never definitions):

| Field | Meaning | Source |
|---|---|---|
| `id: ItemInstanceId` | unique for audits, never reused | plan §9 |
| `vnum: ItemVnum`, `amount: u16` | the definition; the stack (1 for wearables) | reference server |
| `rarity: i8`, `upgrade: u8` | −2..8; 0..the definition's maximum, at most 13 for equipment (official, Act 10; the reference stops at 10) | reference server; official patch notes |
| `bonus` | the rarity's rolled additions, fixed at creation: weapon damage and hit, armour defences and dodge | reference server: rarity points |
| `bound: Option<CharacterId>` | bound to a character (binding dialogs) | reference server |
| `lines: Option<Box<Lines>>` | shell lines (option, value) with the shell's grade and level; carved rune level and rune lines (rune, level); cellon lines (option, value); fairy element rate | reference server |
| `expires_at: Option<GameTime>` | stored and shown; expiry is Phase 6 | reference server |

Small codes shared by `packets`, `persistence` and `content` go in `ids` (contract): `Pocket` (equipment 0, main 1,
etc 2, specialist 6, costume 7), `EquipSlot` (the 18 slots: main weapon 0 … mini pet 17), `Rarity`, `ItemKind`.
`ItemInstanceId`, `CardId`, `SkillVnum`, `ShellOptionId`, `RuneId`, `CellonOptionId`, `TextKey` are new IDs.

**Instance IDs** come from a database sequence in blocks (D66): the host reserves a block of 1,024 IDs per shard at
start and another when a shard has used half of its block (`Outbound::ItemIds`, `Inbound::ItemIds`), so a shard
creates an item at once with an ID the database will accept. The simulator's in-memory backend counts from 1.

### Inventory and equipment

- **Pockets** of 48 slots each (the base size; extensions are Phase 6's backpacks, `exts` says 48), the 18 worn slots,
  and the player's two tattoos. `world::items::Inventory` is boxed on `Player`: fixed slot arrays, no allocation to
  move, stack, split or equip.
- **Equip rules** (`wear <slot> <pet> [bind]`, ported from the reference server's equip handler, each a test): the
  item is wearable (weapon, armour, fashion, jewellery, specialist); the level (the hero level for heroic items) and
  the job level reach the item's; the sex fits; the class fits (not checked for jewellery, gloves and boots); an item
  bound to another character is refused; an inert item is refused; an item that binds on wear (costumes, timed
  jewellery, heroic rare weapons and armour, fairies of 70 or 80 %) asks first (`qna` with `wear <slot> 0 1`). A worn
  item in the slot is swapped into the freed pocket slot. Partner equipment (`pet` ≠ 0) is Phase 7: refused.
  Specialist cards can be worn; they add nothing until Phase 7's transformation. Fairy-element rules against a worn
  specialist are Phase 7.
- **Take off** (`remove <slot> <pet>`): to the first free slot of the item's pocket; a full pocket refuses.
- **Moves**: `mvi` (within a pocket: move, swap, split, merge stacks up to the stack size), `mve` (between the
  equipment pocket and the specialist and costume pockets), `b_i` (destroy, after the client's confirmation; an
  item event). `eqinfo` answers `e_info` for an own item (pocket or worn). `sortopen`, `repos` and ground items
  (`put`, `get`) are left for later; `eqinfo` for others' items with Phase 8's trade.
- **Events** (`game-api`, contract): `Equipped { player, slot }`, `TakenOff { player, slot }`, `ItemChanged { player,
  instance }`, `TattooChanged { player }`, `LevelChanged { player }`. The inventory system emits them; the stats
  system recomputes on them. Systems still never depend on each other.

### Client packets

| Packet | Direction | When | Owner |
|---|---|---|---|
| `inv <pocket> <slot>.<vnum>.<rarity>.<upgrade>[.<rune>] ...` | server | world entry, one per pocket; one item after a change | `inventory` |
| `ivn` | server | one slot changed or emptied | `inventory` |
| `exts` | server | world entry: pocket sizes | `inventory` |
| `equip` | server | map join and after every equipment change: worn items with rarity, upgrade, runes | `inventory` |
| `eq` | server | to the map after a worn-appearance change; in `in` for others (presence reads `Player.items`) | `inventory`, `presence` |
| `e_info` | server | answer to `eqinfo`: the forms of weapons, armour, jewellery, fairies, specialists, costumes, with the instance's values, shell, rune and cellon lines | `inventory` |
| `pairy` | server | to the map when the fairy changes | `inventory` |
| `sc`, `stat`, `cond` | server | after a recompute that changed what they show; at entry and map join (as today) | `stats` (from `presence`) |
| `wear`, `remove`, `mvi`, `mve`, `b_i`, `eqinfo` | client | | `inventory` |
| `clist` | server (lobby) | the character list shows worn weapon, armour, hat, costumes and their marks | `lobby` |

Each packet gets its codec with round-trip tests in `packets` (contract), its reference-server order, and its spec in
`docs/spec/items/packets.md`. Packets not settled on the live rung are open questions there.

### Persistence (D67, contract: migrations)

Migration `0004_items.sql`:

- `items`: `id bigint PRIMARY KEY` (from the sequence `item_ids`), `character_id` (references `characters`), `place`
  (pocket code, or 100 + `EquipSlot` when worn), `slot`, `vnum`, `amount`, `rarity`, `upgrade`, `bound_to`,
  `expires_at`, `lines jsonb` with `lines_version`, `created_at`; unique (`character_id`, `place`, `slot`); an index on
  `vnum` (the dry run's count of saved instances per removed vnum).
- `item_events` (append-only, plan §9): `id`, `at`, `item_id`, `character_id`, `kind` (`created`, `destroyed`,
  `changed`), `source` (`command <name> by <character>`, `client b_i`, `start`), `vnum`, `amount`, `detail jsonb`.
- `characters.extra` goes to version 2: the two tattoos (skill, level).
- **Saves** (`saves.md`, the Phase 2 rules): `CharacterSnapshot` gains `items: Option<ItemsSnapshot>` (every row,
  present when the inventory changed since the last snapshot) and `events` (the item events since then).
  `save_character` writes the core columns, replaces the character's item rows (delete the ones not in the snapshot,
  upsert the rest) and appends the events, in one transaction under the same version check: a stale save writes none
  of them. Ordinary progress: write-behind (periodic, map change, exit). GM creation is ordinary progress too (D65):
  it creates value from nothing, nothing is transferred, and its event is in the same save.
- **Loading**: the character's rows come with its selection (the lobby already reads the character then) and enter
  the world with it; `list_characters` also reads the worn rows of each character for `clist`.
- **Repository additions** (both backends and the shared suite): `reserve_item_ids(n)`, items in
  `character_in_slot` and `list_characters` (worn only), `save_character` with items and events, `count_by_vnum`,
  `replace_characters` (fixtures) with items.
- **Fixtures** (`fixture.apply`, `quick_login`): characters may list items (`vnum`, `amount`, `rarity`, `upgrade`,
  `worn`, `slot`, lines) and tattoos, so scenarios start geared.

### What is ported, what is ours

Ported (reworked) from the reference server: the equip rules and their messages, the binding cases, the rarity
bonus rolls, the packet forms and orders, the base-stat formula, the e_info forms, the meaning of every client data
position its readers know. Ours: the instance and inventory model (typed, fixed slots, no locks), ID blocks, the save
of item rows inside the character's versioned save, the event log, the sheet and its provenance, the decode table
(from the catalogue, which records where the reference server is wrong: §6.2–6.4), the API.

## GM commands (D68)

Registered by the inventory system (items, tattoos) and the stats system (`$stats`). Creating and changing items, and
`$stats`, are for **game masters** and above (owner, 2026-12-04). `<slot>` is a worn
slot's name (`main`, `secondary`, `armor`, `hat`, `gloves`, `boots`, `necklace`, `ring`, `bracelet`, `mask`, `fairy`,
`amulet`, `sp`, `costume`, `costume_hat`, `weapon_skin`, `wings`, `mini_pet`) or a number, the equipment pocket's
slot. Every command's target is the caller or `player=<name>`.

| Command (`$` alias) | Parameters | Does | Refused when |
|---|---|---|---|
| `item.create` (`item`) | `vnum` [`amount`] [`rarity`] [`upgrade`] [`player`] | creates the item in the first free slot of its pocket (stacks onto an equal stack first); rarity bonus rolled with the shard's generator; answers the instance ID, pocket and slot; item event `created` | unknown or inert vnum; amount 0 or above the stack size (wearables: 1); rarity outside −2..8 or not allowed for the kind; upgrade above the item's maximum; the pocket full |
| `item.shell` (`shell`) | `slot` (`random` [`grade`] [`level`] \| `clear` \| `<option>=<value>`...) | sets the shell lines of a weapon or armour: `random` draws the number of lines and the options of the grade (C, B, A, S, PvP; default by the item's rarity) from `upgrades/shells.toml`'s draw table, values within the option's range at the level (default the item's); explicit lines take the content's option names | not a weapon or armour; an option not allowed on that item kind or grade; a value outside the option's range; more lines than the shell can have |
| `item.runes` (`runes`) | `slot` (`random` \| `<level>` \| `clear`) | sets the carved rune level and draws the rune lines that carving gives at each level from `upgrades/runes.toml`; `random` draws the level too | not a weapon or armour; a level above the table's |
| `item.cellon` (`cellon`) | `slot` `<option>` `<value>` \| `slot` `clear` | adds a cellon line to a jewel (ring, necklace, bracelet) | not a jewel; more lines than the jewel's cellon slots; a value above the option's range at the highest cellon level |
| `player.tattoo` (`tattoo`) | `<skill>` `<level>` \| `clear` [`<skill>`] | gives a tattoo skill at level 0–9 (a tattoo of the same design replaces; a third refuses) | not a tattoo skill; level above 9 |
| `stats.get` (`stats`) | `player` [`stat`] [`lang`] | the API answer (MCP) or the chat lines (`$stats`) | unknown player or stat |
| `monster.inspect` | `vnum` | a monster's or NPC's data, decoded effects included | unknown vnum |

- Draws use the shard's generator (`ctx.rng`), so scenarios are deterministic; the answer lists what was drawn.
- A command that changes a worn item emits `ItemChanged`; the client gets the item's `inv` or `equip` line again and
  the stats system's packets. Every change is an item event (`changed`, with the command and the caller).
- No upgrading NPCs, success rates, materials, shops or crafting (Phase 6).

## Agent toolkit

- **Scenarios** (both modes, golden transcripts): `scenarios/items/` (create every kind into its pocket; stack and
  split; equip each slot kind; swap; every refusal of the equip rules; the bind dialog; take off into a full pocket;
  `b_i`; `e_info` of a weapon with shell, runes and rarity; relog and see everything again; a removed definition
  while worn and in the pocket; a changed definition while worn), `scenarios/stats/` (a naked character of each class
  at levels 1, 50, 99; a full set; each source kind changing `sc`; conditional bonuses listed apart; `$stats` with
  and without a stat; a reload of a worn item, a shell option, a tattoo skill and a class constant; speed from an
  item). The scenario API gains `p:items()`, `p:stats(stat?)`, `world.create_item(...)`, and fixtures with gear.
- **Simulator and live rungs:** as Phase 3; the live probe (`scenarios/content/probe.luau`) adds the new parts on
  the synthetic content.
- **The probe:** the new mutations and the geared probe world (above); readers not exercised fail as today.
- **The recorder:** format 6 (D72): a snapshot holds each player's inventory, worn items, tattoos and the shard's item
  ID block; ID blocks are inbox messages and are recorded; replay recomputes sheets (they are derived) and checks
  the packets as today.
- **The nightly:** the full-content import check (`importer check` on `/srv/nosvibe/content`, with the coverage
  report), the full-content probe, the full-content budgets below.

### Budgets (D71)

Gates at first measurement × 1.5, regression alarms only (D33):

| Budget | Ceiling | Measured by | Runs |
|---|---|---|---|
| `content_load_full_ms` | 500 (D48: the binary cache's trigger) | as today, now with every kind | nightly |
| `full_content_idle_server_rss_bytes` | 120 MB (plan §11) | as today | nightly |
| `content_text_bytes` (every language) | — | `Content::heap_bytes` of the texts, full content | nightly |
| `item_reload_one_ms` (one worn item changed, full content, 100 bots wearing it, every shard settled) | 50 (plan §11) | live, MCP timing | nightly |
| `stat_recompute_ns`, `stat_recompute_allocations` (full gear, warm) | —, 0 | simulator bench of the builder | nightly; allocations every pull request |
| `equip_dispatch_ns`, `equip_dispatch_instructions`, `equip_allocations` (one `wear` with a swap: rules, move, recompute, packets) | — (plan §11's 2 µs is for a typical packet), 0 | as `walk_dispatch_*` | nightly; allocations every pull request |
| `player_entity_bytes` | 1024 | as today (grows by the boxes) | every pull request |
| `content_version_unshared_bytes` after one item change | — | as today, now one chunk | every pull request |

If `content_load_full_ms` passes 500 ms, the binary cache of D48 is built in batch A (task 4.3), not deferred.

## Tasks

Two batches (D56), one pull request each. Tasks branch from their batch branch; the brain merges them into it; each
batch gets one council and one pull request into `dev`. All tasks: *serious* = Claude Opus 5.5 at high effort. Every
task writes its spec part and lists its contract changes in their own commits.

### Batch A: game data and effects (`feature/data-core`)

Everything that turns the client's files into checked, live content with decoded effects. Its content change lands
on the content repository's `dev` with it.

#### 4.1 The effect model and the decode table (contract: `ids`)

- **Delivers:** `effects`: `Effect`, `EffectKind`, `Activation`, `Condition`, `Action`, `Stacking`, `Verification`,
  `Value`, `BCardRef`, `Container`, `StatId` (with names, groups, dormant marks), `Bucket`, `StateFlag`,
  `TriggerEvent`, `SpecialId`; `decode(raw, container) -> Result<Decoded, DecodeError>` with the 1,314-row table by
  family; `decode/shell.rs`, `decode/cellon.rs`; the coverage report type; the totality, value-format and
  count tests; the generated `docs/spec/combat/effects.md` and its `--check`; the catalogue comparison in the evidence.
  `ids`: `CardId`, `SkillVnum`, `TextKey`. Lands the model types in its first commit so 4.2 can build on them.
- **Owns:** `crates/effects`, `crates/ids` (new IDs), `docs/spec/combat/effects.md`.
- **Depends on:** nothing.
- **Branch:** `feature/data-effects`.

#### 4.2 Content kinds (contract: `content` API, `ids`)

- **Delivers:** the kinds of "Kinds, files and parts" with their documents, parsing per file into definition chunks
  with decoded effects (D58), chunked tables and per-chunk digests, every validation of the table above, the coverage
  report in `content.status`, the parts and their diff entries, the view accessors (`item`, `card`, `skill`,
  `monster`, `shell_option`, `rune`, `cellon_option`, `tattoo`, `class_stats`, `text(lang, key)`, `template(id, sign,
  lang)`), the derived indexes (tattoo designs by skill, shell options by grade and item kind, runes by level), the
  removal check (`saved_references` for items, production refusal), probe mutations for every new part, format 2,
  synthetic content of every kind (hand-written, a few rows each, invented texts in two languages), `importer check`
  and `importer diff` for the new kinds. `ids`: `ShellOptionId`, `RuneId`, `CellonOptionId`, `Pocket`, `EquipSlot`,
  `Rarity`, `ItemKind`. Spec: `format.md` (the new kinds), `reload.md` (§2 the new parts).
- **Owns:** `crates/content`, `synthetic-content/`, `crates/ids` (the codes), those specs.
- **Depends on:** 4.1's model types (first commit).
- **Branch:** `feature/data-kinds`.

#### 4.3 The importer and the content repository (contract: dependency edge `tools/importer → proto`)

- **Delivers:** the client's text archives and the DAT text decoding; `importer game-data <NostaleData> <content>`
  (items, cards, skills, monsters, BCard templates, texts of the eight languages from `NSlangData` and `NScliData`
  in UTF-8), every row mapped as `docs/spec/content/import.md` says, unknown positions kept; the upgrade files
  (`upgrades/*.toml`) and `classes.toml` per owner question 1 and D63; tests on small archives the tests build
  themselves (no game data in the repository); the import into `NosVibeEMU-content` on its `dev` (`format = 2`, the
  new folders, its README); `importer check` clean on it; the full-content load, memory and text budgets measured and
  set in `xtask/budgets.json`; the binary cache of D48 if the load passes 500 ms. Spec: `import.md`,
  `docs/spec/toolkit/budgets.md`.
- **Owns:** `tools/importer`, `docs/architecture/crate-graph.md` (the edge), `xtask` mem for the new budgets, the
  content repository's change, those specs.
- **Depends on:** 4.2 (the format).
- **Branch:** `feature/data-import`.

### Batch B: characters (`feature/characters`)

Inventory, equipment, persistence, GM commands and stats: the owner's in-game test of the phase.

#### 4.4 Item instances and persistence (contract: migrations, `persistence` API)

- **Delivers:** `world::items` (instances, pockets, worn slots, tattoos, the moves as pure functions with tests);
  `Player` gains its inventory box; migration `0004_items.sql`; the repository additions of "Persistence" in both
  backends and the shared suite; `extra` version 2; `runtime`: ID blocks per shard, snapshot conversion with items and
  events, loading with the character; `lobby`: `clist` with worn items, the starting items of a new character
  (D77); fixtures with items and tattoos; recorder format 6. Spec: `docs/spec/items/instances.md`,
  `docs/spec/characters/data.md`, `docs/spec/world/saves.md`, `docs/spec/toolkit/recorder.md`.
- **Owns:** `crates/world/src/items/`, `crates/persistence`, `crates/runtime/src/{saves,convert}.rs` and the ID
  blocks, `crates/lobby` (`clist`), `crates/shard/src/record/`, those specs.
- **Depends on:** 4.2 (`ids` codes) only.
- **Branch:** `feature/items-instances`.

#### 4.5 Inventory and equipment (contract: `packets`, `game-api` slots)

- **Delivers:** `systems/inventory`: the packets of "Client packets" with codecs and round-trip tests, the world entry
  and map join slots, the equip rules, take off, moves, `b_i`, `eqinfo` with every `e_info` form, `eq` and `pairy`
  broadcasts, presence's `eq` and `in` from worn items, the `ItemAttributes` and `ItemStats` declarations (the
  inventory reads at use), inert items, the events; `scenarios/items/` with their transcripts. Spec:
  `docs/spec/items/{inventory,equipment,packets}.md`, `docs/spec/world/entry.md` (the slots).
- **Owns:** `crates/systems/inventory`, `crates/packets/src/items/`, `crates/systems/presence` (worn items in `eq`,
  `in`), `scenarios/items/`, those specs.
- **Depends on:** 4.4.
- **Branch:** `feature/items-equipment`.

#### 4.6 The stat sheet (`rules::stats`)

- **Delivers:** the sheet, the builder, stacking, every source file of this phase, contributions and `TextRef`,
  `base()` and `window()`, text rendering of a contribution (`rules::stats::explain`), unit tests per source and per
  stacking rule with evidence links, the level-1 table of `entry.md` reproduced, the allocation and time benches.
  Built on `content` views and `effects`; sources read instances through a small trait `world::items` implements, so
  it does not wait for 4.4. Spec: `docs/spec/stats/sheet.md`.
- **Owns:** `crates/rules/src/stats/`, that spec.
- **Depends on:** 4.1, 4.2 (batch A merged into `dev`, or branched from `feature/data-core`).
- **Branch:** `feature/stats-sheet`.

#### 4.7 Stats system, GM commands and the API (contract: commands, `game-api`)

- **Delivers:** `systems/stats`: the sheet on `Player`, recompute on the events, the reconcilers and checkers of the
  reload table (`BaseSpeed` taken over from the engine, D70), `sc`, `stat` and `cond` from `window()` (`presence`
  stops sending its constants), `stats.get`, `stats.schema`, `$stats`; the item commands of "GM commands" (registered
  by `systems/inventory`) with their draws and events; `monster.inspect`; `scenarios/stats/` and the command
  scenarios; the probe's new mutations and geared world; the live probe; the budgets of D71 in `xtask` and
  `budgets.json`. Spec: `docs/spec/stats/api.md`, `docs/spec/items/commands.md`, `docs/spec/content/reload.md` (§5 the
  reconcilers), `docs/spec/toolkit/{commands,scenarios,scenario-api,budgets}.md`.
- **Owns:** `crates/systems/stats`, the commands in `crates/systems/inventory/src/commands.rs`, `crates/game-api`
  (events), `crates/shard` (the engine's speed reconciler removed), `crates/testkit/src/probe/`, `crates/scenario`,
  `scenarios/stats/`, `xtask` mem and bench, those specs.
- **Depends on:** 4.5, 4.6.
- **Branch:** `feature/stats-system`.

## Order and parallelism

At most two compiling agents at once (the two build slots).

| Step | Tasks |
|---|---|
| A | 4.1 effect model and decode table ∥ 4.2 content kinds (from 4.1's first commit) |
| B | 4.3 importer and content repository ∥ 4.4 item instances and persistence (`feature/characters`, cut from `feature/data-core` after 4.2) |
| C | batch A: `xtask verify`, council, pull request, Greptile, merge into `dev` ∥ 4.6 stat sheet (after 4.1 and 4.2) |
| D | 4.5 inventory and equipment ∥ 4.6 continued |
| E | 4.7 stats system, commands and API |
| F | batch B: verify, council, pull request, Greptile, merge; the owner's in-game test; the Phase 4 dossier |

`feature/characters` merges `dev` once batch A lands, so its pull request shows only batch B. Batch B is the
largest batch so far (about 20,000 changed lines without transcripts); the owner's batch rule has no line limit, so it
stays one batch. If the review tool cannot take its diff, it splits at its natural seam: B1 items (4.4, 4.5, the item
commands) and B2 stats (4.6, 4.7), B1 first.

**What each council covers.** Batch A: the decode table against the catalogue (every id, the container rules, x2
rows, the verification marks), that nothing decodes by text or sign arithmetic, the import's faithfulness (no
position dropped, unknowns kept and listed), validation completeness and cross-references, chunked tables (sharing,
digest, diff, determinism), the reload table's parts, the content repository's change against its rules, budgets.
Batch B: the instance model and the save (version guard, rows and events in one transaction, a stale save writing
nothing), ID blocks, equip rules against the reference server, the packets, inert items, the sheet's sources and
stacking against the catalogue, no allocation on equip and recompute, the reconcilers against the table, the API's
stability and the texts, the commands' refusals and draws, the probe's coverage. Each batch's scenarios: batch A has
its content tests, the probe mutations and the nightly full-content check; batch B has `scenarios/items/` and
`scenarios/stats/` in both modes.

## Done when

- `cargo xtask verify` passes on both batch branches with rungs 1–4, and CI is green on Blacksmith.
- `importer game-data` imports the owner's client into `NosVibeEMU-content`, `importer check` passes on it, and every
  effect slot of it decodes; the coverage report lists the unknown ids, each in the spec.
- The probe passes for every part, and after a rollback, in the simulator on every pull request, live on rung 3, and
  on the full content nightly.
- `scenarios/items/` and `scenarios/stats/` pass twice in the simulator with equal transcripts and once live.
- A character relogs and has every item, line and tattoo it had; a stale save changes nothing.
- The budgets of D71 have numbers in `xtask/budgets.json` and the dossier; the full content loads under 500 ms or
  through the binary cache.
- `stats.get` answers every stat of a fully geared character with its sources and client texts in two languages,
  conditional bonuses apart; `$stats` answers in game.
- The owner, in the real client on the live rung, creates gear with `$item`, `$shell`, `$runes`, `$cellon` and
  `$tattoo`, wears it, and sees the inventory, equipment, item information and character windows show what
  `stats.get` says; changes a worn item's numbers in the content folder and sees the window follow; the character
  window of a naked character matches the official one at the levels the owner checks (owner question 3).

## Phase 2 and 3 open points settled or moved

| Point | Here |
|---|---|
| D29, `entry.md` §5 question 4: `sc`, `stat` before stat sheets | the stats system sends them from the sheet (4.7) |
| D49: interned text with the first kind that holds text | now (D59) |
| D48: the binary cache when the full load passes 500 ms | measured in 4.3; built there if needed |
| Phase 3 reload table: base speed reconciled by the engine until Phase 4's sheets | the stats system (D70) |
| D42: kinds without a fallback refuse a removal in production | items (D67) |
| `data.md`: starting items not stored in Phase 1 | stored as item rows at creation (4.4; the starting set is content, `world.toml`'s `start.items`) |
| `entry.md` §3: world entry slots left out | `inv`, `exts` and the map join's `equip` are filled (4.5) |

## Changes to `docs/plan.md`

Made with this plan: §14 rewritten to the owner's roadmap of 2026-12-04 (Phase 4 game data, stats and usable
equipment; 5 combat; 6 the full item systems; 7 specialists and companions; the later phases one down); §8.2 the
sheet's provenance, conditional bonuses, the query API and `$stats`, built in Phase 4 from equipment; §8.3 the trace
in Phase 5 reads the sheet's contributions; §8.6 the owner's four damage decisions marked in the open-questions table;
§7.1 interned text arrives in Phase 4.

## Decisions

| # | Question | Answer |
|---|---|---|
| D56 | How is Phase 4 cut? | Two batches: A game data and effects (effect model and decode table, content kinds, importer and the content repository), B characters (instances and persistence, inventory and equipment, the sheet, the stats system, GM commands, the API). Items and stats stay one batch: the owner's test of the phase needs both, and stats without equipment have nothing to show. Fallback split B1 items / B2 stats only if the review tool cannot take the diff. *Owner (batch size, 2026-12-04); brain proposal for the cut.* |
| D57 | Format of the new kinds | TOML files of 1,000 IDs, named fields, defaults left out, unknown positions kept as `unknown.<row>`, BCards as `{ bcard = "t.n", first, second, scale, cast }` with the client's sign. Measured: the 7,820 items as named TOML (1.6 MB) parse in 47–78 ms; the whole content is estimated at 200–300 ms, under D48's 500 ms. Rejected: the client's DAT files kept verbatim (not reviewable, another format's keys, content rule 2); a binary or generated form (not reviewable; the binary cache of D48 already covers load time). *Brain proposal.* |
| D58 | Large tables | `Source` keeps each file's parsed and decoded definitions (a chunk) instead of its serde document; a table is chunks plus a sorted index; unchanged chunks are shared, so a one-item reload parses one file. Equality still decides the diff (D35), now per chunk. Rejected: whole-table `Arc`s for these kinds (a one-item change copies 7,820 items per retained version, and the serde documents would double the memory). *Brain proposal (amends D35).* |
| D59 | Texts | `TextKey` = (table, the client's `zts<n>e` number): the numbers are per file in the client (`zts3e` is an item name in one file and a card text in another). One blob and index per file and language; files `texts/<lang>/<table>.txt` (`<n>\t<text>`, UTF-8 converted by the importer); all eight languages loaded; missing keys fall back to `uk`. Rejected: TOML for texts (slower, no gain), one global key space (wrong for the client's keys). *Brain proposal (settles D49).* |
| D60 | The decode table | Code in `effects`, one row per server id (1,314), keyed by (type, sub-type, sign) and decoded per container; group and bucket membership one line per row; total by construction; an unknown meaning is an inert effect marked `Unknown` in the coverage report, an id outside the client's table refuses the content; the spec's catalogue is generated from the table and checked. The owner's catalogue is the source and is compared in the task's evidence, never copied. *Brain proposal.* |
| D61 | Effects of systems we will not build | Decoded as stats with a `dormant` mark (fishing, cooking, pet trainer, SP points, raid and miniland gains): summed on the sheet, shown by the API and `$stats`, read by nothing until a system exists. *Owner (2026-12-04: "they are still stats on the character"); brain for the mark.* |
| D62 | The sheet | Fixed arrays by `StatId` and `Bucket`, a conditional list, procs by trigger, a state bit set, attack profiles for both weapons and a defence profile, and the contributions list (source, target, value, condition, text ref); boxed on `world::Player`, type in `rules`; rebuilt in a fixed order when a source changes, into its own buffers (no allocation after the first growth), never per hit. Client values come from `rules::stats::window`. *Brain proposal.* |
| D63 | Base stats | The formula in `rules`, its constants in `classes.toml` (reloadable); the reference server's values (owner, 2026-12-04: its data is right), the level-1 table of `entry.md` reproduced; a difference the owner finds in the official character window wins. *Owner.* |
| D64 | Provenance and the API | `stats.get` (versioned JSON: window, stats with sources and client texts, conditional apart, procs, states, unknowns) and `stats.schema` (names, groups, units, dormant marks), names checked against the spec by a test; `$stats` as its chat front end; texts rendered per language only for these. *Owner (2026-12-04: provenance, client texts, conditional apart, `$stats`); brain for the form.* |
| D65 | Item instances and GM creation | Instances as in "Instances"; codes in `ids`; GM creation and every command change is ordinary progress (write-behind), with its item event in the same save; durable-before-success flows come with trade (Phase 8) and upgrades that destroy (Phase 6). *Brain proposal.* |
| D66 | Instance IDs | A database sequence handed out in blocks of 1,024 per shard, refilled at half by message; recorded; the simulator counts from 1. Rejected: IDs given by the database at the first save (an item would have no ID for its event or a command's answer), random UUIDs (a dependency, and not deterministic). *Brain proposal (contract: migrations).* |
| D67 | Persistence of items, and removed definitions | `items` and `item_events` tables, rows replaced and events appended inside the character's versioned save; `extra` version 2 for tattoos; worn rows read for `clist`. A removed item definition leaves inert instances, saved and visible; production refuses a removal with saved instances unless a migration is named; cards, skills and monsters cannot be removed while referenced. *Brain proposal (contract: migrations).* |
| D68 | GM commands | The table of "GM commands": `$item`, `$shell`, `$runes`, `$cellon`, `$tattoo` and `$stats` for game masters (owner, 2026-12-04); draws from the content's upgrade tables with the shard's generator; every change an item event. *Owner (2026-12-04: the commands and the role); brain for syntax.* |
| D69 | Where the upgrade data comes from | Shell option ranges and draw tables, carved rune effects by level, cellon option ranges and tattoo designs are server-side data not in the client. Converted once from the reference servers' data and configuration files the owner provides, then ours and edited by hand, as portals (D21); the same holds for any server-side data (owner: reference data is 99 % right; official exceptions such as +13 upgrades win). *Owner, 2026-12-04.* |
| D70 | Speed | The sheet decides speed (base speed plus speed effects); the stats system takes over the `BaseSpeed` reconciler from the engine, which keeps reading the base speed at use for nothing else. *Brain proposal (plan phase 3's table said so).* |
| D71 | Budgets of this phase | The table "Budgets": full-content load (500 ms ceiling, the cache's trigger), memory with texts, one-item reload end to end (50 ms, plan §11), recompute and equip time and allocations, entity size, unshared bytes. First measurement × 1.5, regression alarms only (D33). *Brain proposal.* |
| D72 | Recordings with items | Format 6: inventories, worn items, tattoos and the ID block in the snapshot; ID blocks recorded as inbox messages; sheets recomputed on replay. *Brain proposal.* |
| D73 | Content format 2 | New folders `items/`, `cards/`, `skills/`, `monsters/`, `upgrades/`, `texts/` and `classes.toml`; `format = 2`; the content repository's change lands on its `dev` with batch A. A re-import rewrites the imported folders; hand edits there show in the git diff of the next import. *Brain proposal.* |
| D74 | Crates | New `systems/inventory` and `systems/stats` (they talk through `game-api` events); `world::items` holds the live inventory, `rules::stats` the sheet, `effects` the model and table; `tools/importer` gains `proto` for code pages. *Brain proposal (contract: crate graph).* |
| D75 | Monsters and NPCs | One kind, every row imported, data only; placing, AI and drops are Phase 5. *Owner (roadmap); brain for one kind.* |
| D76 | Specialist cards | Item data only (the item's `specialist` table); wearable in their slot, adding nothing until Phase 7's transformation. *Owner (roadmap); brain for wearing.* |
| D77 | Starting items | New characters get the reference server's starting set (adventurer: weapon 1, armour 12, secondary 8 worn; 10 × 2024 and 2081 in etc), as content (`world.toml` `start.items`, per class), stored as item rows at creation. *Brain proposal (`data.md` said they arrive with the inventory).* |
| D78 | Out of Phase 4 | Ground items (`put`, `get`), timed-item expiry, inventory extensions, sorting (`sortopen`, `repos`), partner equipment, others' `e_info`. Each with its phase. *Brain proposal.* |

## Questions only the owner can answer

Answered (owner, 2026-12-04): (1) convert the reference servers' data for shells, runes, cellons and tattoos, and use
reference data for game data in general (D69, Sources); (2) the item commands are for game masters (D68); (3) base
stats use the reference server's values (D63). None open.
