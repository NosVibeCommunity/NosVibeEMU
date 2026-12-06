# Phase 6: specialists and companions

Detailed plan for item 6 of the roadmap ([plan](../plan.md) §14). Status: **planned**. The owner reviews the finished
phase (spec and code together) in the `dev → main` review (D13). Decisions D105–D130 are at the end; the ones marked
*brain* are proposals for that review.

**The roadmap swap** (owner, 2026-12-06): specialists and companions were Phase 7 and come now; the full item systems
move to Phase 7 together with NPC dialogs and shops. Why: most real fighting happens transformed, so combat is only
representative with specialists, and the owner's in-game damage checks need them; partners wear specialist cards and
fight through the same pipeline; item systems mostly need NPC dialogs and shops, which belong together. Earlier
plans and specs that say "Phase 7" for specialists, partners or pets mean this phase; tasks update the spec lines
they settle.

## Goal

At the end of Phase 6 a character fights transformed in the real client, with a partner and a pet beside it, and
every number can still be explained:

- a character wears a specialist card, transforms (the bar, the look others see: morph, upgrade, wings) and turns
  back, with the official refusals and cooldowns; its skill list and quick bar become the card's; it spends the card's
  specialist points in the client's window; the card's stats, effects, points and upgrade bonus are on the stat sheet
  with provenance; the card gains experience and job levels; the specialist point pool drains while fighting and
  refills daily;
- a card made by `$item` at any upgrade (+0 to +15) works in combat with its upgrade's bonus; upgrading and
  perfection are Phase 7;
- a partner and a pet follow their owner across maps, fight the owner's targets and are fought by monsters through
  the damage pipeline; a partner wears its equipment and its specialist card, transforms and uses its card's skills;
  companions gain experience, level up, die and come back; all of it is saved;
- game masters test with a few commands (card level, points, wings; give, level or remove a companion).

Out of scope: specialist upgrading (+1 to +15 with rates and materials), perfection, stones and the specialist
holder (Phase 7); NPC dialogs, shops (Phase 7); Miniland, the kennel's place and pet beads used there, feeding,
renaming, the pet trainer and training dolls, capturing, slot expansions, saver and food items bought in shops
(later phases, D130); groups and their experience split (Phase 8); the Sun Wolf and other temporary summons (with the
specialists that summon them, when their special code is written); PvP (Phase 5 owner question 3 stands).

## Sources

- The code as it is (`76987f1`):
  - `crates/content-kinds/src/kinds/item.rs` (`Specialist` table `:347-372`: `partner`, `morph`, `points`, `speed`,
    `element`, `element_rate`, `partner_class`; `job_level`, `reputation_level`, item `morph` `:127`), `skill.rs`
    (`class` above 31 for specialists, `upgrade_type`, `cast_id`, `SkillKind::Partner`), `card.rs`
    (`partner_level`), `monster.rs` (`MonsterDef`; the `PETINFO` row read into `ai` rows), `format.rs` (format 3),
    `reload.rs` (17 kinds, 20 parts);
  - `crates/world/src/items/{instance,inventory}.rs` (`ItemInstance`, `Lines` boxed: shell, runes, cellons, fairy
    rate; `ItemPlace::{Pocket, Worn}`), `crates/world/src/{player,entity,population,monsters,spatial,path}.rs`
    (`Player` 536 bytes of a 640 budget; `Entity::{Player, Monster, Npc, Ground}` and the private `Local`; one client
    ID counter per instance), `crates/shard/src/sequence.rs` (`change_map`, `move_to`, `leave`, `join_instance`:
    nothing moves with a player but the player);
  - `crates/game-api` (`event.rs`: 21 events; `slot.rs`: world entry slots `Companions` and `SpecialistPoints`, map
    join slots `CharacterMode` and `MiniPet`, all unfilled but `CharacterMode`; `registry.rs`, `timer.rs`);
  - `crates/rules/src/stats/` (`sheet.rs` `Source` with `Base`, `Item`, `Tattoo`, `Passive`, `Buff`;
    `sources/item.rs:26` skips the specialist slot and kind: D76's hook; `sources/fairy.rs`; `monster.rs`),
    `crates/rules/src/combat/` (`context.rs`: `Fighter`, `FighterKind::{Player, Monster}` `:188`, `Direction`;
    `conditions.rs`: "mates, specialist bars" never hold);
  - `crates/systems/inventory/src/equip.rs` (a partner card refused `:109-116`; `wear` and `remove` with `pet ≠ 0`
    refused `:182`, `:262`), `info.rs` (`slinfo` with level 1), `commands.rs` (`MAX_SPECIALIST_UPGRADE` +15);
    `crates/systems/combat/src/{skills,cast,hit,death}.rs` (`ski`, the skill found by cast ID among learned and base
    skills `cast.rs:182`, `fighter()` per entity `hit.rs:159-200`); `crates/systems/monsters/src/ai.rs` (players are
    the only targets: `docs/spec/monsters/ai.md:69`); `crates/systems/rewards/src/experience.rs` (job experience,
    no specialist);
  - `crates/effects` (dormant `sp_points.*`, `squad.*`, `gain.pet_*` stats; `Bar` with `SpPoints`, Rage, Heat, ...;
    `TriggerEvent::{MateDeath, AllMatesDown}`; conditions `Mates`, `AfterMateKill`, `HolderPlayer`; actions
    `MatesAttack`, `AbortTransformation`, `Summon::Morph`);
  - `crates/packets` (`c_mode`, `c_info` and player `in` carry morph fields sent as 0; `slinfo`; no `sp`, `sl`,
    `sd`, `sc_n`, `sc_p`, `pski`, `ps_op`, `ptctl`, `suctl`, mate `in`);
  - `crates/persistence` (migrations 0001–0004; `items.place` checked to pockets 0, 1, 2, 3, 6, 7 and worn 100–117;
    `items.lines` jsonb with `ItemLines::VERSION` 1; `characters.extra` version 3 already holding `sp_points`,
    `sp_additional_points`, `max_pets`, `max_partners`); `crates/shard/src/record/format.rs` (format 11);
    `xtask/budgets.json`; `tools/importer` (`gamedata/item.rs:409-440` reads the specialist columns).
- The specs this phase extends or settles: `docs/spec/items/{equipment,packets,instances,inventory,commands}.md`
  (partner equipment, `slinfo` progress: packets question 9), `docs/spec/stats/{sheet,api}.md` (sources, specialist
  speed), `docs/spec/combat/{skills,damage,hits,buffs,death,effects}.md` (skills question 6: specialist skills and
  bars; damage question 6: conditions the hit cannot see; dashes and combos: skills question 2),
  `docs/spec/monsters/{entities,ai}.md` (`in 2` shared by mates; pets' hostility), `docs/spec/rewards/experience.md`
  (what is not applied yet), `docs/spec/world/{entry,visibility,runtime,movement,saves}.md` (unfilled slots, mates'
  `in`, mates' rest), `docs/spec/characters/data.md`, `docs/spec/content/{format,import,reload}.md`,
  `docs/spec/toolkit/*`.
- **Reference behaviour** (`AGENTS.md` §1.1; never named here): the specialist transform handler and its events
  (refusals and their order, the 2 s bar, the 10 s cooldown after turning back, the 2 s and 3 s windows after a skill,
  the packet order on transform), the specialist point drain (every 1 s while a skill was used in the last 15 s,
  `sp` every 5 s), the daily refill, the point spending handler and the specialist-level tables, specialist
  experience, the skill choice of a card; mates (the record, the team rule, the stats formulas with the monster's
  growth factors, partner equipment rules, `ptctl`, `suctl`, `u_pet`, `u_ps`, `psl`, `ps_op`, the windows `sc_n`,
  `sc_p`, `sc_p_stc`, `p_clear`, `pst`, `pinit`, `ctl`, mate `in`, the experience share, death and revival, map
  change and load).
- **Reference data** (owner, 2026-12-04: data yes, code and patterns no): wing buffs by design, partner card names
  and owner buffs, partner basic-attack effects, the partner skill rank roll, pet owner buffs, mate limits (level
  110, loyalty 1000), mate revival settings, the specialist point limits (10,000 and 1,000,000) and refill schedule.
  Converted once into the content repository by the importer (D69's rule), then ours.
- **Reference defects not to copy** (found while reading; the spec names each so a reviewer does not "fix" ours
  back): the transform look builder overwrites the morph with a constant before sending `c_mode` and `in`; a
  partner's turning back clears its skill list before restoring it, leaving it without skills; placing a mate next to
  its owner writes the x coordinate twice and never the y; mate loyalty loss is configured and then disabled; only the
  normal specialist point pool is ever drained.
- The client files: `Item.dat`, `Skill.dat`, `monster.dat`, `Card.dat` are imported already; this phase reads no new
  client file.

Each task writes the spec part it implements, with the source of every rule: `docs/spec/specialists/{cards,
transformation,points,skills}.md` and `docs/spec/companions/{entities,stats,combat,partner-cards}.md` (all new), and
additions to the specs listed above.

### What the code already settles, and what it lacks

1. **Settled.** Specialist cards are content (both kinds), wearable in their slot, shown by `slinfo` and `eqinfo`;
   `$item` makes them at +0 to +15; the sheet with sources and provenance; the damage pipeline with sides behind
   `Layer`; buffs with `kept_on_death`-style marks; skill casting and cooldowns; monsters and NPCs as per-instance
   entities with client IDs; `in 2` (mates share its layout); the specialist point pool and the mate limits in
   `extra` (never read); entry slots for companions and specialist points.
2. **Lacking: a card's progress.** No level, experience or spent points on an item instance. D106.
3. **Lacking: transformation.** No state, no packets, no look; the sheet skips the card; `ski` has no specialist
   skills. D107–D115.
4. **Lacking: companions.** No record, no entity, no table, no equipment place, no fighter kind; monsters target only
   players. D116–D124.

## Specialists

### The card's progress (D106)

- **On the item instance**, in `Lines` (boxed, few items have it; `crates/world/src/items/instance.rs`): `specialist:
  Option<SpecialistProgress>` with `level` (1 to 99), `xp`, `points: [u8; 4]` (spent on attack, defence, element,
  HP and MP), `wings` (the wings design, 0 for none). A partner's card has `PartnerProgress` instead: `agility` (0 to
  100) and up to three skills (slot, skill, rank 1 to 7). Phase 7 adds stones and perfection to the same struct.
- **Stored** in `items.lines` (jsonb), `ItemLines::VERSION` 2; version 1 reads as a card at level 1 with nothing
  spent. **No migration.** An item with lines does not stack (`stacks_with`): cards never stack anyway.
- A card made by `$item`, the fixtures or the starting items is at level 1 (the client's minimum); `sp.set` (GM)
  changes level, experience, points and wings. Spending points checks `Σ points ≤ free(level, upgrade)` (below).
- `slinfo` (`docs/spec/items/packets.md` §3.2) now sends the progress: level, experience and need, the card's
  skills (by the card's level, D111), the free points, the four spent values and their effective levels, the
  wings. Stones, perfection values and the wings' appearance stay `0` (Phase 7).

### Transformation (D107, D108)

- **State on the player:** `world::Player.specialist: Option<Box<Transformation>>` (8 bytes inline; budget below):
  the worn card's instance number, its morph, the time the bar started (while it runs), the skills' snapshot taken at
  transform (D111), the bar values (D115), the drain's last tick. Turning back drops the box. The cooldown's end
  (`ready_at`) lives in the player's `fight` box (a time; no box needed while it runs).
- **Flow** (reference): `sl 0` starts the bar (refusals first), the server answers `delay 2000 3 #sl^1` to the player
  and `guri 2 1 <id> 0` to the instance; the client sends `sl 1` when the bar ends; the server checks that 2 s passed
  and the state still holds, then transforms. `sl 0` while transformed turns back. `sl 10 0 0 <card> a d e h` spends
  points (D110).
- **Refusals, in the reference order** (each a test, each answered with its message and the "end dancing" `guri`;
  nothing changes): no card worn; dead or sealed (silent); sitting (stands up first, not a refusal); a debuff held;
  on a vehicle (none yet: the check exists); morphed by something else; casting; any skill on cooldown; less than 2 s
  since a skill; the cooldown after turning back not over (its seconds in the message); the reputation level below
  the card's `reputation_level`; the fairy's element against the card's (D113). Turning back is refused while casting
  or within 3 s of a skill. The job level is checked when the card is worn (Phase 4, rule 9), not here.
- **Turning back** happens on `sl 0`, when both point pools are empty (D109), when the card is taken off or replaced
  (taking off is refused while transformed, as the reference: `SPECIALIST_CHATMESSAGE_SP_BLOCKED`; a GM command or a
  reload can still remove it), and by the `AbortTransformation` action. **Death does not turn back** (reference). A
  logout turns back silently: the state is not saved (D107). Turning back starts the cooldown (owner question 3,
  settled: 10 s by the owner's choice, the official game waits 30 s; content), with `sd <s>` and its chat line, and `sd 0` when it ends.
- **On transform, in the reference order:** buffs not kept on a specialist change end (D114); the sheet rebuilds
  with the card (D110); `sp`; `c_mode` to the instance; the end-dancing `guri`; `lev` (D112); the transform effect
  (`eff`); `stat`, `sc`, `cond` (speed); `ski` and the card's quick bar (D111) with every skill cooldown reset;
  the wing buff (D114). **On turning back:** the same in reverse (buffs, sheet, `c_mode`, `guri 6`, `lev`, `ski`,
  quick bar, `stat`, `cond`), then `sd`.
- **The look** (D108): `c_mode 1 <id> <morph> <upgrade> <wings> <arena winner> <size> <wings costume morph>` with the
  card's item `morph` (the content's `morph`, not `specialist.morph`: the task checks both against the client),
  its upgrade and wings design; the same three fields in the player's `in 1` (0 when not transformed) and the
  upgrade in `c_info`. Presence builds `c_mode`, `in` and `c_info` from `Player.specialist` and the worn card
  (`crates/systems/presence/src/{character,visibility}.rs`); the specialists system emits `Event::Transformed {
  player }` / `TurnedBack { player }` (contract) and presence re-broadcasts. A card's own skin field is Phase 7
  (costumes for cards).

### Specialist points (D109)

- **The pool** is the character's: `sp_points` (normal, at most 10,000) and `sp_additional_points` (at most
  1,000,000), already in `extra`; moved onto `Player.progress` and saved as today. `sp <additional> 1000000 <normal>
  10000` at world entry (the `SpecialistPoints` slot), on every change shown, and every 5 s while draining.
- **Drain** (reference): a timer every 1 s while transformed, alive, and a skill was used in the last 15 s (no buff
  that stops it: the card list in `specialists.toml`), takes the card's `specialist.points` from the normal pool,
  then from the additional pool (owner question 4, settled: the official game; the reference drains only the normal
  one); both empty → turn back
  with `SPECIALIST_SHOUTMESSAGE_NO_POINTS`. The timer stops when the 15 s pass without a skill and starts again at the
  next skill.
- **Daily refill** (reference: every day at 00:01): the normal pool back to 10,000. Game crates have no wall clock
  (`AGENTS.md` §1.6), so the runtime sends each shard a `DayChanged { day }` inbox message at the configured local
  time (`[world] day_starts_at`, default `00:01`, at the configured `[world] utc_offset_minutes`) and passes the current day at world
  entry; the character keeps `sp_refilled_day` in `extra` and refills on entry when it is older (an offline
  character catches up once). Contract: the shard inbox message, `extra` version 4. The recorder records the message,
  so replays are deterministic.
- Potions and food that give points are Phase 7's items (their effects decode already); `sp.points` (GM) sets them.

### The card on the stat sheet (D110)

- **A new source** `rules::stats::sources::specialist` and `Source::Specialist { instance, vnum, part }`, `part` one
  of `Definition` (resistances, the card's speed), `Effect { index }` (the card's BCards), `Points { kind }` (the
  effect of a spent value), `Upgrade` (nothing but the free points it gives: shown with its value). It runs only while
  transformed; untransformed, the card still adds nothing (D76, test `a_specialist_card_adds_nothing` kept with
  "untransformed" in its name). `Gear` gains `transformed() -> Option<&SpecialistProgress>` (the worn card's).
- **Free points:** `max(0, level − 20) × 3` plus the upgrade's bonus (+1: 5 … +15: 173; table in
  `specialists.toml`). **Effective level** of each kind: the points spent turned into a level by that kind's cost
  table, plus the sheet's `sp_points.<kind>` and `sp_points.all` stats (shell options and BCards: dormant until now,
  D61), capped at 100 (the cap rises above +15: Phase 7).
- **What a level gives** (reference tables, `specialists.toml`, each `Assumed` until the owner's checks): attack adds
  tiered flat damage; defence tiered flat defence; element adds `p` up to 50, `50 + (p − 50) × 2` above; HP and MP
  `+p %` (doubled above 50); plus fixed bonuses at level thresholds (damage, hit rate, crits, dodge, defences,
  resistances, HP and MP). Each enters the sheet as a contribution with its source and an `Ours` text naming the kind
  and level. The perfection values (`SpDamage` … `SpDark`) are Phase 7: the source reads them as 0.
- **The card's element and speed:** the player's attack element while transformed is the card's (the content's
  `specialist.element`, written once by the importer from the highest resistance with the reference's forced
  elements, `docs/spec/content/import.md` §"Not imported"); the fairy keeps giving the rate. The card's `speed`
  adds to the sheet's speed (`docs/spec/stats/sheet.md:239`).
- **Rebuilt** on transform, turn back, points spent, the card's level or upgrade changed (`ItemChanged`), and by the
  reconcilers (D126); never per hit. The pipeline already reads the sheet: no stage changes, only the conditions
  the hit could not see (`damage.md` question 6) that now hold: `specialist bars` (D115).

### Skills and the quick bar (D111)

- **A card's skills:** the skills of kind player whose `upgrade_type` is the card's item `morph` (reference), with a
  specialist level the card has reached. The level each skill needs is content: the importer writes
  `specialist_level` on each specialist skill once (the reference's rule by order, 0/4/8/12/16/20, and its overrides:
  D69's rule), then ours. The first skill by cast ID is the card's basic attack.
- **While transformed** the skill list is the card's: `ski 0 <basic> <basic> <skills by cast ID>` (reference), the
  tattoos as before, the class's passives kept (the task checks the reference). `u_s` finds the cast ID among the
  card's skills (`cast.rs:182` reads the set through one function both states share). Skills of a level the card
  has not reached are not listed. A card's level up re-sends `ski`.
- **Quick bars per morph:** the client shows another bar per card; `extra` version 4 keeps the quick bar per morph
  (0 = untransformed), `qslot` sends the bar of the current morph, `qset` edits it.
- **Cooldowns:** every skill's cooldown resets on transform (reference); a running cooldown of a skill of the other
  state is forgotten. The skill dispatch budget is unchanged: the lookup stays one search in a small sorted list.
- Dashes and combos (`skills.md` question 2) come with the specialist skills that use them: the dash moves the
  caster to a checked cell (walkable, within `range + 2`), combos follow their predecessor.

### Experience and job level (D112)

- **Kills while transformed** give the card experience instead of the character's job experience: the monster's job
  experience (as `experience.rs` computes it) × the card's low-level multiplier (×10 up to level 9, ×5 up to 17), into
  the card's table (normal, fun or side job: the card's `specialist.xp_table`, the tables in `specialists.toml`).
  The character's own job experience is 0 below card level 20 and half the card's above (reference; `Assumed`,
  spec question). A card level up: the shout `SPECIALIST_SHOUTMESSAGE_LEVELUP`, the job level-up effect, `ski` and
  `slinfo` when skills open, `lev`. At 99 nothing is added.
- **`lev` while transformed** shows the card's level, experience and need in the job fields (reference).
- Quest job experience to the card waits for quests (Phase 9).

### Fairy element rules (D113)

Phase 4 deferred them: transforming with a card of an element (not neutral) needs a fairy of the same element, or
none (a fairy is not required); `ITEM_SHOUTMESSAGE_FAIRY_WRONG_ELEMENT` otherwise. While transformed, wearing a fairy
of another element is refused with the same message. Cards that accept more elements (the reference's one exception)
are content: `specialist.fairy_elements`. `equip::check` gains the rule (`crates/systems/inventory/src/equip.rs`).

### Buffs, wings and bars (D114, D115)

- **A specialist change** (transform, turn back) ends every buff not marked `kept_on_specialist_change` (a card
  flag, set by the importer from the reference's flag list, like `saved` and `kept_on_death`: D97). A debuff held
  refuses transforming.
- **Wings:** a card with a wings design gives its design's buff while transformed (`specialists.toml` `[wings]`: the
  reference data's table, design → card), permanent, ended on turning back. The +18 to +20 upgrade buffs and the
  +20 blessing are Phase 7 (beyond +15).
- **Bars** (rage, heat, fuel, tokens, …: `effects::Bar`): one bar value per transformed player (`Transformation`),
  filled and spent by the decoded `Bar` actions and read by the `by.rage` … conditions; `ftpt`-style packets per the
  reference. Cards whose mechanic needs its own code (a special, plan §8.4) get it only where the owner's play test
  reaches; the rest stay inert and counted in the coverage report, as now.

## Companions

### What a companion is (D116, D117)

- **Driven by the client** (reference behaviour, owner question 1: settled): the client moves partners and pets (`ptctl
  <map> <n> {<id> <x> <y>}`), orders their basic attacks (`suctl <cast> <unk> <mate> <type> <target>`), the pet's
  skill (`u_pet`) and the partner card's skills (`u_ps`). The server checks each order (alive, may move or attack,
  the cell walkable and within 20 cells of the companion, the target an enemy within reach, cooldowns, loyalty above
  0 for a pet) and carries it out: `mv 2` to the instance (not to the sender), the hit through the pipeline. There is
  **no server-side AI** for companions; the monster AI's pure helpers (`reach_of`, `attack_times`, distance) are
  reused for the checks. A companion left more than 20 cells behind after the owner's walk is placed next to it
  again (the task checks what the client expects).
- **The record** (`world::companions::Companion`, on the owner: `Player.companions: Option<Box<Companions>>`): slot
  (stable per character, the reference's pet slot), kind (pet or partner), monster vnum, level (1 to 110), experience,
  loyalty (0 to 1,000), HP, MP, name (optional), in team, skin. At most `max_pets` pets and `max_partners` partners
  (extra), **at most one pet and one partner in the team**, none above the owner's level.
- **On the map:** a team member stands on its owner's instance as a `world::Mate` entity (per instance, like
  monsters: `MateKey`, a client ID from the instance's counter, the spatial index): owner, slot, cell, direction,
  `Option<Box<Effects>>` for buffs, cast and cooldowns, its sheet (D119). Persistent values (level, experience,
  loyalty, HP, MP) live in the record only; the entity points to it (no copy). `Entity` and the private `Local` gain
  `Mate(MateKey)` (contract, `game-api` re-exports).
- **Moving with the owner:** on `LeftMap` the owner's mates leave (`out 2`); after the owner's map join slots, its
  team members join next to it (partner at x − 1, pet at x + 1 and y + 1, or the nearest walkable cell) with `in 2`,
  `ctl 2 <id> 3 0`, `cond 2`, then `pst` and `pinit`. A new `MapJoinSlot::Mates` after `Players` (contract); other
  players see them in the instance's listing. A channel move carries them with the owner's record.
- **Outside the team** a companion is in the kennel: a record without a place (Miniland is a later phase: owner
  question 2, settled: `$mate` only until Miniland). Joining and leaving the team uses the reference's `n_run 4 <action> 3 <mate>` actions that need no
  Miniland (join, send back); the others answer the client's "not here" message.
- **Packets** (`packets/src/companions/`): mate `in 2` (the reference layout, `docs/spec/monsters/entities.md`: owner
  kind 3 and owner, `noEffect` 1, morph = the partner card's or the skin or −1, name, kind + 1; the partner-card
  variant with its three skills), `out 2`, `mv 2`, `cond 2`, `ctl`, `rest 2`, `pst 2`, `pinit` (mate entries),
  `p_clear`, `sc_p` (pet window, 40 fields), `sc_n` (partner window), `sc_p_stc`, `say_p` → `say 2` (60 characters).
  The windows at world entry fill `WorldEntrySlot::Companions`.

### Stats (D119)

- **A sheet per companion on a map** (`Box<StatSheet>` on the `Mate` entity; none in the kennel): the existing
  builder with a new base source `rules::stats::sources::companion` (`Source::CompanionBase { vnum, level }`): the
  reference formulas from the monster definition, the companion's level and the monster's growth factors
  (`PETINFO`: melee/HP, ranged/dodge, magic/MP), one branch for pets (level-relative weapon and armour levels,
  per-race defence tables) and one for partners (the player curves `L + 9 + ⌊(L − 1) × r / 10⌋`, ranged hit doubled,
  defence halved); HP and MP from the class curves with the growth factor; crits from the monster data (partners 0).
  The tables go in `companions.toml`. Then the partner's equipment (D118) through the normal item source and a
  `Gear` over the partner's places, the partner's card (its element and BCards scaled by rank, D123), its buffs.
- `stats.get` and `$stats` take a companion (`mate=<slot>`): the same versioned JSON, the same provenance.
- **Rebuilt** on level up, equipment or card change, buffs, reconcile; never per hit. A companion's sheet is about
  5 KB: two per player on a map (budget below). A pet uses the same sheet; a shared per-kind sheet (D88) does not fit
  because level and equipment differ per companion.

### Partner equipment (D118)

- **Places:** `ItemPlace::Partner { mate: slot, part }` with parts main weapon (also the secondary: stored as the
  main, reference), armour, gloves, boots, specialist card; in the owner's `Inventory` (one sorted list, one save
  path), after the worn slots in the place order. `items.place` gains the partner codes (`200 + mate × 8 + part`:
  the task fixes the encoding) — **migration 0005** (contract), with the `mates` table (below).
- **Rules** (reference, each a test): `wear <slot> <mate>` and `wear_pc <slot> <mate>` (cards), `remove <slot>
  <mate>`; the item is a partner's (the partner weapon and armour lists from the reference data, in
  `companions.toml`; gloves and boots any); its level at most the partner's (a heroic item needs 80); its class
  fits the partner's attack kind (melee, ranged, magic); a card must be a partner card whose `partner_class` is the
  partner's attack kind; not while the partner is transformed. The refusals of `equip.rs:109-116`, `:182`, `:262`
  become these rules. `eqinfo` for partner items.
- Phase 4's rules for the player's own slots do not change.

### Partner cards (D123)

- **Transform:** `psl 0` starts a 5 s bar (`pdelay`), the client confirms; refused unless the partner is in the team,
  alive, wears a card and its cooldown is over. Transformed, the partner's skills are its card's three (`pski`), its
  look the card's morph (`c_mode 2`, `out` and `in` again, `pinit`), the owner gets the card's buff by the average
  rank (the reference data's table). `psl 0` again turns back: `psd 30`, `dpski`, `c_mode` −1, the monster's own
  skills back (not the reference's defect).
- **Learning:** `ps_op <mate> <slot> <option>`: a partner of level 30 or more, in the team, alive, wearing its card
  untransformed, with agility 100; a confirmation; the rank rolled from the table (F 10, E 15, D 30, C 20, B 10, A 5,
  S 2 out of 92: the task reads the reference data exactly) with the shard's generator; the slot's skill (the
  partner skill whose `upgrade_type` is the card's morph and whose cast ID is the slot) learned at that rank; agility
  back to 0. **Agility** grows by kills: +2 while the owner's level is below the monster's + 15, +1 below + 30,
  capped at 100.
- **Use:** `u_ps <mate> <type> <target> <slot> <x> <y>` (dashes land on the cell); the rank scales the skill's BCard
  values (×0.3, 0.5, 0.8, 1, 1.2, 1.5, 2.5 for ranks 1 to 7: content) when the effects are resolved (plan §8.4);
  `psr <slot>` when a cooldown ends.

### Pets (D124)

A pet follows, attacks (`suctl`), uses its one skill if its monster has one of kind partner (`u_pet`, `petski`,
`pet_cool2`, `petsr`), gives its owner its buffs while in the team (the reference data's pet → cards table), has a
level, experience, loyalty and HP, and is saved. Loyalty is kept and shown; nothing lowers it (the reference's loss
is disabled; spec question) and nothing raises it until food (later). A pet with loyalty 0 does not attack.

## Companions in combat (D120–D122)

- **Who hits whom:** a player's companions hit monsters; monsters hit companions; nothing else (no PvP: companions
  and players never hit each other; NPCs are never targets). `rules::combat::FighterKind` gains `Mate`; `Direction`
  gains `MateToMonster` (the player → monster stages with the mate's fields, its morale = its level: reference;
  hidden defence as for a player, `Assumed`, a lab switch) and `MonsterToMate` (the monster → player stages). The
  combat system's `fighter()` builds a mate side from its sheet and record (`hit.rs:159-200`).
- **Monsters target companions:** the AI's target list holds `Entity` (player or mate); a monster hit by a mate adds
  it; a monster that notices or is hit by a player also adds that player's team mates (reference). `docs/spec/
  monsters/ai.md` §targets changes; the AI budget is measured again.
- **Kill credit:** a mate's damage counts as its owner's for the first damager and the killer (drops, experience,
  quests later); the record keeps which mate dealt it for the share below.
- **Experience** (reference, `companions.toml`, each `Assumed`): on a kill whose owner is a player with a team, the
  owner's own experience is multiplied by the team's state (pet alone 1.045, dead 0.95; partner alone 1.0625, dead
  0.85; both alive 1.08; one dead: the reference's table), and each living team member gets a share of the
  monster's experience (partner 0.1875, 0.2025 with a pet alive; pet 0.055, 0.0675 with a partner alive) with the
  level penalty, never past its owner's level. Companion tables: the player's experience table × 0.05 (pets) and
  × 0.2 (partners). **Level up:** HP and MP full, loyalty + 100, the effect and message, `sc_p`/`sc_n`, cooldowns
  reset, the sheet rebuilt.
- **Death:** `die 2`, the mate leaves the instance; with the owner's option "auto-revive" on (extra options) and a
  saver item in the inventory (content: the instant and the delayed savers), it comes back next to the owner after
  1.5 s (instant) with full HP and MP, or 3 minutes (delayed) with half (task 6.6: the reference's values); otherwise it goes to the kennel with HP 1 and the
  "went back" message. `MateDeath` and `AllMatesDown` triggers fire (the decode table's). Players' death does not
  touch their mates.
- **Regeneration:** every 2 s (1.5 s sitting: `rest 2`) once out of combat for 4 s (reference values in
  `companions.toml`), `pst` after each change.

## Content (D125)

| Kind (`ContentKind`) | Source | Content file | Part |
|---|---|---|---|
| `Specialists` | reference code and data, written once | `specialists.toml`: transform timings and cooldown, point limits and drain, the free points by upgrade, the four cost tables and what each level gives, the experience tables (normal, fun, side job) and low-level multipliers, wings → card, cards that stop the drain | `SpecialistRules` |
| `Companions` | reference code and data, written once | `companions.toml`: the stats formulas' tables, experience shares and multipliers, level factor and cap, loyalty, revival (savers, delays), regeneration, partner gear lists, partner card rank roll and multipliers, partner card owner buffs, pet owner buffs, basic-attack effects | `CompanionRules` |

- **New fields** on existing kinds: item `specialist.xp_table` (normal, fun, side job), `specialist.fairy_elements`
  (list, default the card's element); skill `specialist_level`; card `kept_on_specialist_change`. Format 4.
- **Importer:** `importer reference-data` gains the conversion of these tables (D69's rule: once, then ours) and the
  fields above; `importer check` validates them; the report counts what it could not place.
- **Validation:** tables increasing where they must; a wings card, a saver item or a gear list item that does not
  exist; a specialist skill whose `upgrade_type` names no card; ranks 1 to 7; shares and multipliers within 0 to 2.
- Synthetic content: two player cards (one with an element, one with wings), one partner card with three partner
  skills, a pet monster with a skill, a partner monster, the two tables small.

### Reload (`reload.md` §2 additions, D126)

| Part | Readers and policies | Reconciler | Client packets |
|---|---|---|---|
| `SpecialistRules` | specialists: ReadAtUse (timings, drain); stats: Reconcile (point tables) | transformed players' sheets dirty | `stat`, `sc` |
| `ItemStats` (a card's definition) | stats: Reconcile (as today, now while transformed); specialists: Reconcile | a transformed player whose card is no longer a specialist (or inert) turns back; a changed `morph` re-sends the look | `c_mode`, `ski`, `stat` |
| `Skills` | specialists: Reconcile (the card's skill set) | a transformed player's skill list rebuilt, `ski` again | `ski` |
| `CompanionRules` | companions: ReadAtUse (shares, revival); stats: Reconcile (formula tables) | companions' sheets dirty | `pst`, `sc_n`, `sc_p` |
| `Monsters` (a companion's definition) | companions: Reconcile | a mate on a map rebuilds its sheet, `in 2` again for a changed look; a removed definition makes the record inert (D67's rule): sent to the kennel, kept, listed with an `@` name | `out 2`, `in 2` |

The probe gets one mutation per new part (a drain value read by a forced tick, a cost table value read by a
transformed sheet, a card's morph changed while transformed, a companion's definition changed while out, a share
read by a forced kill); its world has a transformed player with a partner and a pet.

## Persistence (D117, D118)

- **Migration 0005** (contract): table `mates` (character, slot, kind, vnum, level, experience, loyalty, HP, MP,
  name, in team, skin; unique per character and slot; checks for the ranges) written inside the character's
  versioned save like `items`; `items.place` widened to the partner places. Item events for partner equipment as
  for any item. The memory store and the shared repository suite gain both.
- **`characters.extra` version 4:** quick bars per morph, `sp_refilled_day`; version 3 reads as morph 0's bar and
  day 0. `sp_points` and `sp_additional_points` now written from the world.
- **`items.lines` version 2:** the card's progress (D106).
- **Not saved:** the transformation (a login starts untransformed, D107), mates' cells (they join next to the
  owner), cooldowns.
- All of it is ordinary progress (write-behind); nothing here is durable-before-success (plan §9).

## GM commands (D127)

| Command (`$` alias) | Parameters | Does | System |
|---|---|---|---|
| `sp.set` (`sp`) | `level` \| `xp` \| `points <a> <d> <e> <h>` \| `wings <design>` \| `agility <n>` | changes the worn card (player's, or `mate=<slot>`'s), `slinfo`, sheet | specialists |
| `sp.points` (`sppoints`) | `<normal> [<additional>]` | sets the pools, `sp` | specialists |
| `mate.add` (`mate`) | `<vnum> [level] [pet\|partner] [team]` | gives a companion (refused past the limits) | companions |
| `mate.remove` | `<slot>` | removes one (refused while its equipment is worn: taken off first) | companions |
| `mate.level` | `<slot> <level>` | sets its level | companions |

`$item` already makes cards at any upgrade; `skill.learn` still refuses specialist skills (they come with the card).

## Agent toolkit

- **Scenarios** (both modes, golden transcripts): `scenarios/specialists/` (wear and transform with the bar; each
  refusal; turn back and the cooldown; the look another player sees, at join and live; `ski` and the quick bar
  swapped and back; spending points and `slinfo`; the sheet's `specialist` source in `stats.get`; a hit
  transformed traced with `combat.explain`; drain to empty turns back; the daily refill on entry; card experience
  and a level up opening a skill; a fairy of the wrong element; a card at +15 made by `$item` with its points),
  `scenarios/companions/` (a partner and a pet join at entry and follow across a portal; `ptctl` moves, a refused
  far cell; `suctl` hits a monster; a monster turns on the pet; the experience share and a mate level up; death to
  the kennel and the instant saver; partner equipment worn and refused; partner card transform, `ps_op` learning
  with a seeded rank, `u_ps`; a relog keeps everything). The scenario API gains `p:transform()`,
  `p:spend_points(...)`, `p:mate(kind)`, `mate:move(x, y)`, `mate:attack(target)`, `mate:skill(slot, target)`.
- **The recorder:** format 12 (D128): the snapshot holds transformations (card, bar, drain), point pools, the
  companions' records and their entities (cell, buffs, cooldowns, sheet inputs); `DayChanged` is recorded.
- **The probe:** the mutations above.
- **The fight swarm** (`docs/spec/toolkit/swarm.md`): `--sp <vnum> --sp-upgrade <n>` wears and transforms each bot
  (`item.create`, `wear`, `sl 0`, `sl 1`), `--partner <vnum>` and `--pet <vnum>` give each bot companions (`mate.add`)
  that attack the boss with `suctl`.

### Budgets (D128)

Gates at first measurement × 1.5, regression alarms only (D33):

| Budget | Ceiling | Measured by | Runs |
|---|---|---|---|
| `player_entity_bytes` | 640 (today's) | with the `specialist` and `companions` options (16 bytes) | every pull request |
| `mate_entity_bytes` | 128 | size of `Mate` (its sheet boxed, measured apart) | every pull request |
| `mate_sheet_bytes` | as `stat_sheet_bytes` | a partner with full gear and its card | every pull request |
| `transform_allocations` (one `sl 1` with a full skill set, warm) | 0 beyond the box | counting allocator around shard steps | every pull request |
| `mate_attack_allocations`, `mate_attack_ns` (one `suctl` on a monster) | 0, — | as `skill_dispatch_*` | allocations every pull request; time nightly |
| `stat_recompute_ns` (transformed, full gear, points spent) | the existing budget | the existing bench, transformed | nightly |
| `busy_map_tick_p99_ns` with transformed bots and their companions | 2 ms (plan §11) | the swarm with `--sp --partner --pet` | nightly |

## Tasks

Two batches (D105), one pull request each. Tasks branch from their batch branch; the brain merges them into it; each
batch gets one council (all three reviewers at high) and one pull request into `dev`. Every task writes its spec part
and lists its contract changes in their own commits. Effort is the owner's per-token choice (2026-12-06): medium by
default, high only for the hard core.

### Batch A: specialists (`feature/specialists`)

A character transforms and fights transformed: the owner's damage checks with specialists. The content change
(both new kinds, for batch B too) lands on the content repository's `dev` with it.

#### 6.1 Content: specialist and companion tables (contract: content format 4)

- **Delivers:** the kinds `Specialists` and `Companions` with documents, validation, parts, diff entries, view
  accessors; the new fields (item `specialist.xp_table`, `specialist.fairy_elements`, skill `specialist_level`, card
  `kept_on_specialist_change`); format 4; synthetic content (D125); `importer reference-data` converting the
  reference's tables and lists once (D69's rule), with the report; `importer check`; the content repository's
  change. Spec: `docs/spec/content/{format,import,reload}.md`.
- **Owns:** `crates/content-kinds` (the new kinds and fields), `tools/importer`, `synthetic-content/`, the content
  repository's change, those specs.
- **Depends on:** nothing.
- **Branch:** `feature/specialists-data`.
- **Effort:** medium: two table kinds on a platform with seventeen, and a converter of the same shape as 5.1's.

#### 6.2 Transformation, the card's progress and the point pool (contract: `game-api`, shard inbox, `extra` v4)

- **Delivers:** `systems/specialists` (new): `SpecialistProgress` and `PartnerProgress` in `Lines`, `ItemLines`
  version 2; `Player.specialist`; `sl` (0, 1, 10 parsed; spending answered by 6.3's rules), `delay`, `guri`, the
  refusals, turning back and its triggers (taking off refused while transformed, `AbortTransformation`), the
  cooldown, `sd`; `Event::{Transformed, TurnedBack}`; presence's look (`c_mode`, `in 1`, `c_info`); the pool on
  `Player.progress`, `sp`, the drain timer, `DayChanged` (runtime and shard inbox) and the refill on entry;
  `slinfo` with the progress; the fairy rule in `equip::check`; buffs ended on a specialist change and the wing
  buff; `extra` v4 (with 6.3's quick bars: lands the shape in its first commit); `sp.set`, `sp.points`; recorder
  format 12 for transformations and pools; `scenarios/specialists/` for its part; the `transform_allocations`
  budget. Spec: `docs/spec/specialists/{cards,transformation,points}.md`, `items/{packets,equipment,instances}.md`,
  `world/{entry,visibility}.md`, `characters/data.md`, `toolkit/recorder.md`.
- **Owns:** `crates/systems/specialists`, `crates/world/src/items/instance.rs` (progress), `crates/world/src/player.rs`
  (the option), `crates/packets/src/specialists/`, presence's look, the fairy rule in `crates/systems/inventory`,
  `crates/persistence` (`extra` v4, `ItemLines` v2), `crates/runtime` (`DayChanged`), `crates/shard`
  (inbox message, recorder), those specs.
- **Depends on:** 6.1 (the `Specialists` kind; branch from 6.1's first commit).
- **Branch:** `feature/specialists-transform`.
- **Effort:** high: new shard state with timers, a runtime message into the deterministic core, two persistence
  versions.

#### 6.3 The card on the sheet, its skills and its experience

- **Delivers:** `rules::stats::sources::specialist` (`Source::Specialist`, `Gear::transformed`), the free points,
  cost tables, effective levels with `sp_points.*`, what each level gives, the card's element and speed, with tests
  per table boundary; spending points (`sl 10`) checked and applied; the rebuild triggers and the reconcilers of
  D126 for the sheet and skills; the card's skill set, `ski` swapped, `u_s` reading it, quick bars per morph,
  cooldowns reset, dashes and combos; the card's experience and job level in `systems/rewards`, `lev`; the bars
  (D115) and the `by.<bar>` conditions in `rules::combat::conditions`; the damage lab's fixtures gain a transformed
  attacker; `scenarios/specialists/` for its part; `stat_recompute_ns` transformed. Spec:
  `docs/spec/specialists/{points,skills}.md`, `stats/{sheet,api}.md`, `combat/{skills,damage}.md` (questions 2, 6),
  `rewards/experience.md`.
- **Owns:** `crates/rules/src/stats/sources/specialist.rs`, `crates/rules/src/combat/conditions.rs` (bars), the
  skill set in `crates/systems/combat`, the card's experience in `crates/systems/rewards`, `tools/damage-lab`
  fixtures, those specs.
- **Depends on:** 6.2's first commit (`Lines`, `Player.specialist`, the events).
- **Branch:** `feature/specialists-sheet`.
- **Effort:** medium (brain): a new sheet source of the existing pattern, tables with boundary tests, a skill-set
  switch; the council checks the tables against the reference data.

### Batch B: companions (`feature/companions`)

Partners and pets beside the transformed character: the owner's play test of the phase.

#### 6.4 Companion records, entities, persistence and packets (contract: `game-api`, migration 0005)

- **Delivers:** `world::companions` (records on `Player`), `world::Mate` per instance (keys, client IDs, the spatial
  index), `Entity::Mate`; `systems/companions` (new): joining and leaving with the owner (`LeftMap`,
  `MapJoinSlot::Mates`, placement next to the owner), the team rule and limits, `n_run 4` join and send back, the
  kennel; `ptctl` → `mv 2` with its checks; `say_p`; packets (`in 2` mate and partner-card forms, `out 2`, `cond 2`,
  `ctl`, `rest 2`, `pst`, `pinit`, `p_clear`, `sc_p`, `sc_n`, `sc_p_stc`) and the `Companions` entry slot; migration
  0005 (`mates`, partner places in `items.place`), the repository and memory store, the shared suite;
  `ItemPlace::Partner` in `world::items` (moves to and from it are 6.5's rules); the `Monsters` reconciler for
  companions; `mate.add`, `mate.remove`, `mate.level`; recorder format 12 for companions; the probe's companion
  mutations; `mate_entity_bytes`. Spec: `docs/spec/companions/entities.md`, `world/{runtime,visibility,entry,
  movement,saves}.md`, `items/instances.md` (places), `characters/data.md`, `monsters/entities.md` (`in 2` for mates).
- **Owns:** `crates/world/src/{companions,mates}.rs`, the entity enums, `crates/game-api` (entity, slot),
  `crates/systems/companions` (entities, team, movement), `crates/packets/src/companions/`, `crates/persistence`
  (migration 0005), `crates/runtime/src/convert.rs` (companions), those specs.
- **Depends on:** 6.1 (the `Companions` kind), 6.2's `ItemLines` v2 and recorder format (batch A merged into
  `dev`, or `feature/specialists` while it is reviewed).
- **Branch:** `feature/companions-entities`.
- **Effort:** high: a new entity kind across `world`, `game-api` and the recorder, a migration, the map change path.

#### 6.5 Companion stats, partner equipment and partner cards

- **Delivers:** `rules::stats::sources::companion` (`Source::CompanionBase`, the pet and partner branches, tests
  against the reference's worked values), a `Gear` over a partner's places, the sheet on `Mate` and its rebuild
  triggers, `stats.get`/`$stats` with `mate=`; partner equipment rules and `wear`/`wear_pc`/`remove` with a mate,
  `eqinfo` for partner items; partner cards: `psl` and `pdelay`, `pski`/`dpski`, `psd`, the look, the owner buff,
  `ps_op` learning with the seeded rank roll, agility, `u_ps` and `psr`, rank-scaled BCards; the pet's skill
  (`u_pet`, `petski`, `pet_cool2`, `petsr`) and the pet's owner buffs; `sp.set agility`; `mate_sheet_bytes`;
  `scenarios/companions/` for its part. Spec: `docs/spec/companions/{stats,partner-cards}.md`,
  `items/{equipment,packets}.md`, `stats/{sheet,api}.md`.
- **Owns:** `crates/rules/src/stats/sources/companion.rs`, the partner rules in `crates/systems/inventory`, partner
  cards and pet skills in `crates/systems/companions`, those specs.
- **Depends on:** 6.4's first commit (records, `Mate`, `ItemPlace::Partner`, events).
- **Branch:** `feature/companions-gear`.
- **Effort:** medium: the builder, the item source and the card flow exist; this adds a base source, rules and
  packets of known shapes.

#### 6.6 Companions in combat

- **Delivers:** `FighterKind::Mate`, `Direction::{MateToMonster, MonsterToMate}` with the switch for hidden defence;
  `suctl` (basic attack, a pet's skill by rate), and the hit path of `u_pet` and `u_ps` through `systems/combat`'s
  dispatcher (one path for every caster); monsters targeting mates (AI target list of `Entity`, attention, the
  owner's mates added); kill credit to the owner; the experience share and multipliers, mate level up, partner
  agility on kills; mate death, the savers and their delays, the kennel; regeneration; `MateDeath`/`AllMatesDown`
  triggers and the `Mates` condition; `mate_attack_*` budgets; the AI and busy-map budgets measured again with
  companions; the swarm's `--sp`, `--partner`, `--pet`; `scenarios/companions/` for its part. Spec:
  `docs/spec/companions/combat.md`, `combat/{hits,death,damage}.md`, `monsters/ai.md`, `rewards/experience.md`,
  `toolkit/{swarm,budgets}.md`.
- **Owns:** `crates/rules/src/combat/context.rs` (kinds and directions), the mate paths in `crates/systems/combat`,
  the targets in `crates/systems/monsters/src/ai.rs`, companion experience in `crates/systems/rewards`,
  `crates/testkit` (swarm), those specs.
- **Depends on:** 6.4's first commit; 6.5's sheet on `Mate` before its hits land (6.5 lands the sheet first).
- **Branch:** `feature/companions-combat`.
- **Effort:** high: the pipeline's sides and the AI's targets, which every fight passes through.

## Order and parallelism

At most two compiling agents at once (the two build slots).

| Step | Tasks |
|---|---|
| A | 6.1 content (both kinds) ∥ 6.2 transformation (from 6.1's first commit, once the kinds compile) |
| B | 6.2 continued ∥ 6.3 sheet, skills, experience (from 6.2's first commit) |
| C | batch A: `xtask verify`, council, pull request, Greptile, merge into `dev`; the owner transforms and checks damage in the real client ∥ `feature/companions` cut from `dev` after it (or from `feature/specialists` while it is reviewed); 6.4 entities |
| D | 6.5 stats and gear ∥ 6.6 combat (both from 6.4's first commit; 6.5 lands the mate sheet first) |
| E | batch B: verify, council, pull request, Greptile, merge; the owner's play test; the Phase 6 dossier |

If batch A's review is late, 6.4 branches from `feature/specialists` and `feature/companions` merges `dev` once batch
A lands, so its pull request shows only batch B.

**What each council covers.** Batch A: the tables' conversion against the reference data (counts, refused rows), the
kinds' validation and reload, the progress in `Lines` and its version read, transformation's refusals and order
against the reference, the timers (bar, cooldown, drain) and their cancellation (death, logout, reload, take-off),
`DayChanged` and determinism (recorded, replayed), the look to others at join and live, the sheet source against the
tables (boundaries, cap, provenance), the card's skills and the quick bars per morph, experience into the card, the
fairy rule, buffs on a specialist change, `extra` v4, budgets. Batch B: the record and the entity (generational keys,
client IDs, no copy of saved values), moving with the owner (portals, channel move, logout, reconnect), migration 0005
and the save, partner places and their moves, the client-driven orders and their checks (no trust in the client's
cells or targets), the companion sheets against the reference formulas, partner cards (rank roll seeded, scaling),
the new pipeline directions, monsters' targets, kill credit, the experience share, death and savers, the recorder,
budgets. Each batch's scenarios: A `scenarios/specialists/`; B `scenarios/companions/`, both modes.

## Done when

- `cargo xtask verify` passes on both batch branches with rungs 1–4, and CI is green on Blacksmith.
- The full content's new tables import and pass `importer check`; the probe passes for every new part, also after a
  rollback.
- `scenarios/specialists/` and `scenarios/companions/` pass twice in the simulator with equal transcripts and once
  live; every earlier scenario still passes (their transcripts change only where the new slots send packets).
- The budgets of D128 have numbers; a transform and a mate's attack allocate nothing once warm.
- `damage-lab check` still explains every `game` observation; a transformed attacker's hit can be explained.
- The owner, in the real client on the live rung: wears a card made by `$item` at +0 and +15, transforms with the bar
  and sees the morph and wings, as does a second client; is refused with the official messages; spends points in the
  card's window and sees the sheet change in `$stats`; fights transformed with the card's skills and quick bar,
  reads `$trace` and `combat.explain` with the card's contributions; sees the points drain and the card level up;
  turns back and waits out the cooldown; gets a partner and a pet with `$mate`, sees them follow through a portal,
  moves and orders them, sees them fight and be hit, die and come back or go to the kennel; dresses the partner and
  transforms it, learns a skill and uses it; relogs and finds everything as it was.

## Earlier open points settled or moved

| Point | Here |
|---|---|
| D76: specialist cards add nothing | while transformed they add the card (D110); untransformed still nothing |
| Phase 4 `equipment.md`: partner equipment refused, fairy-element rules deferred | D118, D113 (6.5, 6.2) |
| `items/packets.md` question 9: `slinfo` progress | 6.2 (stones and perfection stay 0 until Phase 7) |
| `items/inventory.md`: pickup by pets | stays out: pet pickup food is a later item (D130) |
| `stats/sheet.md`: a worn specialist's speed; dormant `sp_points.*` | D110 (6.3) |
| `combat/skills.md` questions 2 (dashes, combos) and 6 (specialist skills, morph quick bars) | 6.3 |
| `combat/damage.md` question 6: conditions the hit cannot see (mates, specialist bars) | 6.3 (bars), 6.6 (mates) |
| `monsters/ai.md`: players the only targets; pets' hostility passive | 6.6 (mates targeted); hostility rows for pets stay passive |
| `world/entry.md`: specialist points, mate lists and skills left out | 6.2 (`sp`), 6.4 (`sc_p`, `sc_n`, `p_clear`), 6.5 (`petski`) |
| `world/movement.md`: mates' rest entries | 6.4 (`rest 2`) |
| `rewards/experience.md`: specialists' job experience, partners and pets not applied | 6.3, 6.6 |
| Phase 5 D104: specialists, partners and pets out | this phase |

## Changes to `docs/plan.md`

Made with this plan: §14 the swap (Phase 6 specialists and companions, Phase 7 the full item systems with NPC dialogs
and shops, NPC dialog basics moved out of the quests phase); §8.2 the specialist and companion sources and that
companions have their own sheets; §6 companions as per-instance entities that follow their owner; §9 the `mates`
table.

## Decisions

| # | Question | Answer |
|---|---|---|
| D105 | How is Phase 6 cut? | Two batches: A specialists (content for both, transformation and the pool, the sheet, skills and experience), B companions (records, entities and persistence, stats, equipment and partner cards, combat). A is the owner's transformed damage check; B the play test beside it. *Owner (roadmap swap, 2026-12-06); brain for the cut.* |
| D106 | Where does a card's progress live? | On the item instance in `Lines` (level, experience, four spent values, wings; a partner card's agility and ranked skills), stored in `items.lines` version 2, no migration; Phase 7 adds stones and perfection there. Rejected: columns on `items` (most items never have them) and a table per card (one more join for a handful of values). *Brain proposal.* |
| D107 | Transformation state | `Player.specialist: Option<Box<Transformation>>`; the reference's bar flow (`sl 0`, `delay`, `sl 1`), refusals in its order, turning back on `sl 0`, empty pools, take-off (refused while transformed), the abort action and logout; death keeps it; not saved; the wait after turning back 10 s, content (owner question 3, settled by the owner's choice; the official game waits 30 s). *Brain proposal; reference behaviour.* |
| D108 | The look | `c_mode`, `in 1` and `c_info` from the worn card's item morph, upgrade and wings design while transformed; presence builds them on `Transformed`/`TurnedBack` (contract: `game-api` events). Not the reference's constant morph. *Brain proposal.* |
| D109 | The point pool | Normal (10,000) and additional (1,000,000) on the character; drain each second while a skill was used in the last 15 s, normal first then additional (owner question 4, settled: owner, the official game); daily refill through a runtime `DayChanged` shard message and a refill day kept in `extra` (contract: shard inbox, `extra` v4). *Brain proposal.* |
| D110 | The card on the sheet | A `specialist` source while transformed: definition, effects, the effect of each spent kind by the reference tables, the free points by level and upgrade, `sp_points.*` stats, cap 100; the card's element and speed; rebuilt on change, never per hit. A card made at any upgrade works with its upgrade's points. *Brain proposal.* |
| D111 | Specialist skills | The card's skills by `upgrade_type` = the card's morph and a content `specialist_level` (written once by the importer); `ski` swapped while transformed; quick bars per morph in `extra` v4; cooldowns reset on transform. *Brain proposal; reference behaviour.* |
| D112 | Card experience | Kills while transformed feed the card from the monster's job experience with the low-level multipliers and the card's table kind; the character's job experience 0 below card level 20, half above (`Assumed`); `lev` shows the card. *Brain proposal; reference behaviour.* |
| D113 | Fairy element | A card of an element needs a fairy of that element or none; wearing a fairy of another element while transformed is refused; exceptions are content. *Brain proposal; reference behaviour.* |
| D114 | Buffs and wings | A specialist change ends buffs not marked `kept_on_specialist_change` (content mark from the reference's list); a debuff refuses transforming; a wings design gives its buff while transformed. *Brain proposal.* |
| D115 | Bars | One bar per transformed player, driven by the decoded `Bar` actions and read by the `by.<bar>` conditions; cards needing special code get it only where the play test reaches, the rest inert and counted. *Brain proposal (plan §8.4).* |
| D116 | Who drives companions? | The client (`ptctl`, `suctl`, `u_pet`, `u_ps`), as in the game and the reference; the server checks every order against its own state and carries it out; no server-side AI; ~~a companion far behind is placed next to its owner~~ (dropped by the owner's play test 6, 2026-12-06: it yanked a mate slower than its running owner; the reference never moves a mate on its own). *Brain proposal; owner question 1, settled (the owner informed).* |
| D117 | The companion model | Records on the owner (`Player.companions`), saved in a `mates` table (migration 0005, contract); a team member is a `Mate` entity on the owner's instance (generational key, instance client ID, spatial index; `Entity::Mate`, contract) pointing at its record, never copying saved values; one pet and one partner in the team; others in a kennel with no place until Miniland; companions only from `$mate` until then (owner question 2, settled: the owner informed). *Brain proposal.* |
| D118 | Partner equipment | `ItemPlace::Partner { mate, part }` in the owner's inventory and `items` (migration 0005 widens `place`); the reference's rules (gear lists, level, class, card class); `wear`, `wear_pc`, `remove` with a mate. *Brain proposal.* |
| D119 | Companion sheets | A `StatSheet` per companion on a map, built by the existing builder from a `companion` base source (the reference formulas with the monster's growth factors, tables in `companions.toml`), the partner's gear and card, its buffs; `stats.get` with `mate=`. Rejected: the shared monster sheet (level and gear differ per companion). *Brain proposal.* |
| D120 | Companions in combat | `FighterKind::Mate`; mate → monster on the player → monster stages with morale = level (hidden defence a lab switch, `Assumed`); monster → mate on the monster → player stages; companions and monsters only; monsters target mates and add the owner's mates; a mate's damage credits its owner. *Brain proposal.* |
| D121 | Companion experience | The reference shares and owner multipliers by the team's state, the companion tables (× 0.05 pets, × 0.2 partners), capped at the owner's level, the level-up packets; all in `companions.toml`, `Assumed`. Solo only (groups: Phase 8). *Brain proposal; reference behaviour.* |
| D122 | Companion death | Back next to the owner by an instant (1.5 s, full HP and MP) or delayed (3 min, half HP and MP) saver item with auto-revive on (wording settled at task 6.6: the reference's instant saver revives at full); otherwise to the kennel with HP 1; regeneration as the reference; no loyalty loss (the reference's is disabled; spec question). *Brain proposal.* |
| D123 | Partner cards | Transform by `psl` with a 5 s bar and a 30 s cooldown after turning back; three skills learned by `ps_op` at agility 100 with a seeded rank roll (content table); ranks scale the skills' BCard values; the owner buff by average rank; `u_ps`. *Brain proposal; reference behaviour, without its skill-clearing defect.* |
| D124 | Pets | Follow, basic attack, their one skill, owner buffs, level, experience, loyalty (kept, shown, nothing changes it yet), death and revival, saved. Feeding, renaming, the trainer, capture, slot expansion and pickup are later. *Brain proposal (owner: minimal but correct).* |
| D125 | Content | New kinds `Specialists` (`specialists.toml`) and `Companions` (`companions.toml`), new fields on items, skills and cards, format 4, converted once from the reference's code and data by `importer reference-data` (D69's rule). *Brain proposal.* |
| D126 | Reload | The table "Reload": card and point tables reconcile transformed sheets and skill lists (a card no longer a specialist turns back); companion tables and definitions reconcile companions' sheets and looks; a removed companion definition makes its record inert and sends it to the kennel. *Brain proposal.* |
| D127 | GM commands | `sp.set`, `sp.points`, `mate.add`, `mate.remove`, `mate.level`, for game masters. *Owner (few, for game masters); brain for syntax.* |
| D128 | Recorder and budgets | Format 12 (transformations, pools, companions, `DayChanged`); the budgets of "Budgets"; the swarm with transformed bots and companions. *Brain proposal.* |
| D129 | Crates | New `systems/specialists` and `systems/companions` (talking through `game-api` events); `world` gains the card's progress, companions' records and `Mate`; `rules` gains the `specialist` and `companion` sources and the mate fighter. *Brain proposal (contract: crate graph).* |
| D130 | Out of Phase 6 | Specialist upgrading, perfection, stones, card costumes and the +16 to +20 effects (Phase 7); Miniland, the kennel's place and beads, feeding, renaming, the pet trainer, capture, slot expansions, pet pickup (later phases); groups (Phase 8); quest experience into cards (Phase 9); the Sun Wolf and temporary summons (with their cards' specials). *Brain proposal (roadmap).* |

## Questions only the owner can answer (settled)

1. **Companions follow the client, not a server AI.** *Settled: client-driven* (brain; the owner informed). In the
   reference (and, as far as the packets show, the official game) the client moves partners and pets and orders their
   attacks; the server checks every order and carries it out; no server AI (D116).
2. **How a player gets a companion before Miniland exists.** *Settled: `$mate` only until Miniland* (brain; the owner
   informed). Officially a pet or partner bead is used in one's Miniland, and companions outside the team live there.
   In Phase 6 companions come only from `$mate`; beads answer the official "only in Miniland" message; the kennel is a
   list without a place until the Miniland phase (D117).
3. **The wait after turning back.** *Settled: 10 s, by the owner's choice* (the official game waits 30 s): a content
   value (`specialists.toml` `[transform] cooldown_ms`), as the reference (D107).
4. **Which point pool drains.** *Settled: the normal points first, then the additional ones* (owner; the official
   game). The reference drains only the normal points (D109).
