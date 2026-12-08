# Stats: the stat sheet

What a character's stats are made of and how they are summed: the class and level base, every worn item (its
definition's numbers and effects, rarity, upgrade, shell, rune and cellon lines, a fairy's element) and the tattoos;
each contribution kept with its source and text, conditional bonuses apart from always-on ones, procs, states and
specials listed for Phase 5; the character window's values; the texts. Task 4.6 of `docs/plan/phase-4.md` ("Character
stats": D62 to D64, D61, D76). The stats system (task 4.7) puts the sheet on `Player`, rebuilds it on events and sends
`sc`, `stat` and `cond`; the query API is `docs/spec/stats/api.md` (4.7).

Code: `crates/rules/src/stats/` (the sheet, the builder, the sources, the window, the texts), `crates/world/src/items/
gear.rs` (the inventory as the sheet's gear). Tests: `crates/rules/tests/stats/`, `crates/testkit/tests/cases/sheet.rs`.

**Sources.** *ref* = the reference server (`AGENTS.md` §1.1), named by the part of it in prose; *game* = the official
game; *catalogue* = the owner's BCard catalogue (outside the repositories), by section; *research* = the owner's damage
research (outside the repositories) and its decisions of 2026-12-04; *plan* = `docs/plan/phase-4.md` with its decision;
*ours* = a choice made here, with its reason.

## 1. The sheet and its API

`rules::stats::StatSheet`, one per player (the stats system boxes it on `world::Player`).

| Part | Form | Read by |
|---|---|---|
| totals | `[i32; StatId::COUNT]`: always-on stat values folded by their stacking rule (§3.3); `total(stat)` applies the stated caps (§3.4), `raw_total` does not | the window, Phase 5, the API |
| buckets | `[i32; Bucket::COUNT]`: always-on damage modifiers summed per bucket (each bucket is one kind of its stage, `Bucket::stage`) | Phase 5's pipeline |
| profile numbers | `[i32; ProfileField::COUNT]`: what is not a stat: each weapon's own damage, hit rate, critical values and upgrade, the armour's upgrade, the HP, MP and speed bases | the window, the API |
| conditional | `Vec<Entry>`: stat and bucket effects with a `Condition` (target race, PvP, area, attack kind, ...): never in a total | the pipeline filters them by the hit; the API lists them apart |
| apart | `Vec<Entry>`: always-on stat and bucket effects that do not add: per-source chances and thresholds (R3, R4), factors (`Op::Multiply`), setters, caps | Phase 5 |
| procs | `Vec<ProcEntry>`: effects that act on an event (`Activation::Trigger`) or roll a chance, with the chance and amount resolved | Phase 5 (listed now) |
| states | `StateSet` (128-bit set of `StateFlag`) of the always-on states | Phase 5 |
| specials | `Vec<SpecialEntry>`: mechanics with their own code | Phase 5 |
| unknown | the contributions whose effect no source explains (catalogue §6.1) | the API |
| contributions | `Vec<Contribution>`: every value with its source, target, resolved value, condition and text reference, in build order | provenance (API, `$stats`), Phase 5's trace |
| attack profiles | `main()`, `secondary()`: damage kind, hit kind, `sc` code, least and most damage, hit rate, critical chance and damage, upgrade, the weapon's own numbers | the window, Phase 5 |
| defence profile | melee, ranged, magic defence, melee and ranged dodge, armour upgrade, the armour's own numbers, four resistances | the window, Phase 5 |
| vitals | maximum HP, maximum MP, speed | the window |
| fairy | the worn fairy's element and rate (`element.fairy`'s total) | Phase 5 |

*Plan D62.*

**A contribution** (`Contribution`): `source`, `target`, `value` (resolved with the holder's level; a proc's
amount, or its chance when it has none), `condition`, `text` (`TextRef`).

- `Source::Base { class, level }`; `Source::Item { slot, instance, vnum, part }` with `part` one of `Definition` (the
  definition's own numbers), `Effect { index }` (a BCard slot), `Rarity`, `Upgrade`, `Shell { line }`, `Rune { line
  }`, `Cellon { line }`, `FairyRate`; `Source::Tattoo { index, skill, level, effect }`. `#[non_exhaustive]`: Phase 5
  adds buffs and passive skills, Phase 7 specialists and companions, each a variant and a file in `sources/`. *Plan
  D64 for the shape; ours: `Definition` and `Effect { index }` instead of the plan's `Definition { effect }`, so an
  item's own numbers have a part too.*
- `Target::Stat(StatId)`, `Bucket(Bucket)`, `Profile(ProfileField)`, `Proc`, `State(StateFlag)`, `Special(SpecialId)`,
  `Unknown`. Each has a stable name (`Target::name`): the stat's, bucket's or field's (`main.weapon.min`, `hp.base`,
  ...).
- `TextRef::BCard { raw, level }` (the slot as stored and the level its values resolve with), `Line { key, value }` (a
  shell or cellon option's text and the line's value), `Ours` (no client text).

**The API for the stats system** (task 4.7):

```rust
let mut sheet = Box::new(StatSheet::new());               // on Player; grows once
sheet.rebuild(Holder { class, level }, &player.items, &view);  // Inventory: Gear; View<Reads>: StatsContent
let w = rules::stats::window(&sheet);                     // sc, stat maxima, cond speed
if w.sc_differs(&last) { /* send sc */ }                  // also maxima_differ, speed_differs
let line = rules::stats::explain(&sheet.contributions()[i], &view, lang);  // API and $stats only
```

- `Gear` is a lookup trait over worn items and tattoos (`worn(slot)`, `shell_line` (option, value and shell upgrade
  weight), `rune_line`, `cellon_line`,
  `tattoo`), implemented by `world::items::Inventory` (`rules` cannot depend on `world`). *Plan, 4.6 "Delivers".*
- `StatsContent` is implemented by `content::View<R>` for a reader declaring `ItemStats`, `Shells`, `Runes`, `Cellons`,
  `Skills`, `Tattoos`, `BaseStats` and `BaseSpeed` (the reload table's stats reader), and by `Content` (tests, tools).
- `StatsTexts` is implemented by `View<R>` reading `Texts`, `Cards` and `Skills`, and by `Content`.
- `sources_of(target)` lists one target's contributions; `fairy()`, `holder()`, `heap_bytes()`.

## 2. The base (D63)

`rules::stats::base(level, &ClassStats) -> BaseStats`; the constants per class in `classes.toml`
(`docs/spec/content/format.md`), base speed in `world.toml`.

| Value | Formula, with `g(r) = level + 9 + ⌊(level − 1) × r / 10⌋` and `r` the class's growth in tenths | Source |
|---|---|---|
| attack of a kind | `g(growth.kind) + attack.kind` | ref: battle entity algorithms, base statistic |
| melee hit rate | `g(growth.ranged) + hit_rate.melee` (grows with the **ranged** rate) | ref: same |
| ranged hit rate | `2 × g(growth.ranged) + hit_rate.ranged` | ref: same |
| defence of a kind | `⌊g(growth.kind) / 2⌋ + defence.kind` | ref: same |
| melee and ranged dodge | `g(growth.ranged) + dodge.kind` (both grow with the ranged rate) | ref: same |
| maximum HP | `⌊x² / 2 + 15.5 x + 205⌋`, `x = level + ⌊(level − 1) × hp / 10⌋` | ref: basic HP of the human race, the class's HP modifier |
| maximum MP | `⌊9.25 x + 50.75⌋ + (k + 1) × 2 × (m + 1 + 2k)`, `x = level + ⌊(level − 1) × mp / 10⌋`, `k = ⌊(x − 6) / 4⌋`, `m` = `x − 2` mod 4 (for a negative number `|(x − 4) rem 4|`) | ref: basic MP of the human race, the class's MP modifier |
| speed | the class's base speed (`world.toml`) | ref: base speed by class |

- The constants (`synthetic-content/classes.toml`, the reference server's values, owner 2026-12-04): growth
  adventurer 0/0/0, swordsman 8/2/0, archer 3/6/1, mage 0/2/8, martial artist 5/3/2 (melee/ranged/magic); added
  values swordsman hit +15 melee; archer attack +50 ranged, hit +15/+15, dodge +10/+10; mage defence +20 ranged, dodge
  +10 melee; martial artist attack +20 ranged, defence +10 ranged, dodge +20 melee, +10 ranged; HP modifiers 0, 8, 3,
  0, 5; MP modifiers 0, 0, 1, 8, 2.
- The reference server divides by `10 / modifier` in decimal arithmetic; for every modifier the content uses that is
  the exact quotient used here. *Ours.*
- Values (tests, `crates/rules/tests/stats/base.rs`): level 1, every class: 221 HP, 60 MP; a swordsman of level 80:
  attack 152/104/89, hit 119/208, defence 76/52/44, dodge 104/104, 12,646 HP, 2,272 MP; a mage of level 99: 9,256 MP.
- **The level-1 table of `docs/spec/world/entry.md` §2 comes out of the formula unchanged** with the full content's
  class constants (testkit's `the_level_1_table_of_world_entry_comes_out_of_the_full_content`, when
  `NOSVIBE_FULL_CONTENT` names a checkout): D29's table is the formula's first evidence. The synthetic constants are
  invented; `rules`' tests evaluate the formula by hand on them.
- The base is recorded as contributions of `Source::Base`: attack, hit rate, defence and dodge as the stats
  `attack.flat.<kind>`, `hit.flat.<kind>`, `defence.flat.<kind>`, `dodge.flat.<kind>` (plan D64's example lists the
  base under `attack.flat.melee`); HP, MP and speed as the profile numbers `hp.base`, `mp.base`, `speed.base` (the
  percent of max HP applies to the base only, §4.3).
- **The class's two attacks** (`class_kinds`), *ref: player entity, damage, hit rate and critical values by class; the
  `sc` generator for the codes*:

| Class | Main damage, hit rate, code | Secondary damage, hit rate, code |
|---|---|---|
| adventurer | melee, melee, 0 | ranged, ranged, 1 |
| swordsman | melee, melee, 0 | ranged, ranged, 1 |
| archer | ranged, ranged, 1 | melee, melee, 0 |
| mage | magic, concentration (no base), 2 | ranged, ranged, 1 |
| martial artist | melee, melee, 0 | ranged, ranged, 0 (the generator sets none) |

## 3. Sources and stacking

### 3.1 The build

`StatSheet::rebuild(holder, &gear, &content)` clears the sheet's own buffers and refills them in a fixed order: the
base, then the worn slots by slot code (`EquipSlot::ALL`: main weapon 0 … mini pet 17), then the tattoos 0 and 1, the
learned passive skills (task 5.6) and the running buffs (task 5.7), then a transformed player's card (task 6.3, §3.6:
last, as it reads the others' `sp_points.*` totals); then it computes the profiles (§4). Within an item: the definition's numbers, the rarity bonus, the upgrade, the
resistances, the effect slots in order, the shell lines, the rune lines, the cellon lines, the fairy. A rebuild is a
pure function of its inputs (test `a_rebuild_is_deterministic_and_reuses_its_buffers`). *Plan D62.*

**When to rebuild** (the stats system): entering the world, equipping or taking off, a command changing a worn item or
a tattoo, a level change, a learned or forgotten skill, a change of the running buffs (`BuffsChanged`), a reconciler's
call (a changed item, shell option, rune, cellon option, tattoo skill, class
constant or base speed, and for a transformed player the specialist tables), transforming and turning back, the worn
card's points spent or level or upgrade changed (`ItemChanged`). Never per hit or per packet. *Plan D62, D110.*

### 3.2 The sources (`sources/`, one file each)

| Source | Adds | Source of the rule |
|---|---|---|
| `base` | §2 | ref |
| `item`, a weapon (main or secondary slot) | its definition's least and most damage, hit rate, critical chance and damage, and its rarity bonus's damage and hit rate, to **its own attack** (profile numbers `main.weapon.*` / `secondary.weapon.*`); its upgrade to `main.upgrade` / `secondary.upgrade` | ref: player entity, damage and hit rate per weapon; item instance's additional values |
| `item`, the armour | its defences and dodge (one dodge, to melee and ranged) and its rarity bonus's, to the stats `defence.flat.*`, `dodge.flat.*`; its upgrade to `armor.upgrade`; its own numbers (definition + rarity) kept for the upgrade lead | ref: player statistics (armour defence and dodge) |
| `item`, any other slot | its defences and dodge, and its rarity bonus's, to the same stats | ref: player statistics (every other worn item's defence and dodge) |
| `item`, every slot | its resistances to `resistance.<element>`; each effect slot, decoded for the slot (D60), as an effect (§3.3) | ref: player statistics (resistances of every worn item); catalogue §4.2 |
| `sum` | a glove's or boot's fused resistances (`Lines::resistances`, D145 version 3), what the sum added from the items it absorbed, to `resistance.<element>` | ref: the sum (fused resistances join the item's); task 7.5 ([`../upgrades/equipment.md`](../upgrades/equipment.md) §5) |
| `shell` | each line: its option (`ShellOptionDef::option`) decoded with `value + weight × upgrade_bonus` (the shell upgrade's weight 0 to 2, the option's bonus from `shells.toml`; D148, `docs/spec/upgrades/shells.md` §4) by `effects::decode::shell` | catalogue §5; owner decisions (S-% and race shells before defence) in the decode rules; the second reference server's shell upgrade bonus provider |
| `rune` | each line: the rune's slot at the line's tier (`RuneDef::at_tier`), decoded by the content as a rune | catalogue §1 (runes are BCards) |
| `cellon` | each line: its option decoded with its value by `effects::decode::cellon` | ref: cellon options |
| `fairy` | the worn fairy's element; its definition's rate and its instance's extra rate to `element.fairy` (96.1 effects add to the same stat) | ref: element rate (fairy item rate + instance rate + fairy-element effects) |
| `passive` | each slot of each learned passive skill (kind `passive`) as the content decoded it (`Container::Tattoo` with the slot's cast type: passive at cast 0, procs otherwise; the reader declares `Skills`). A skill the content no longer has adds nothing | reference server: passive skills' BCards join the permanent effects ("refresh passive BCards"); task 5.6 |
| `buff` | each active effect of each running buff, in the order they landed (a side effect once its delay is over), resolved with its caster's level (`StatSheet::effect_at`); a monster's buffs make its overlay instead (`StatSheet::rebuild_overlay`: this source alone, D88) | reference server: a buff's BCards join its holder's effects with its caster's level; task 5.7 ([`../combat/buffs.md`](../combat/buffs.md) §3) |
| `tattoo` | each of the tattoo skill's slots as the content decoded them for a tattoo (`View::tattoo_effects`: `Container::Tattoo` with the slot's cast type, passive at cast 0, procs otherwise; the reader declares `Skills` and `Tattoos`) | plan D57 (tattoos are skills); catalogue §4.2; `effects.md` §3.2 |
| `family` | the family's attack and defence upgrade (task 8.5): its percent `v` (the highest level bought, `families.toml` `[[upgrade]] attack_defence`) `+v` to the bucket `dmg.total.family` and `−v` to `dmg.total.received`, for a member and for its companions (§3.9) | the client's upgrade texts (items 9679–9684); reference servers, the damage extension (attacker's multiplier `+v`, defender's received multiplier `−v`) |

- **Values resolve with the holder's level** (×L, L÷), for items, runes and tattoos alike. *Catalogue §0.*
- **Inert sources add nothing**: an item whose definition is gone (D67); a shell line, rune line or cellon line whose
  option or rune (or tier) is gone; a tattoo whose skill no design names (plan, "A removed tattoo design, shell
  option, rune or cellon option ... makes that line inert"). Tests `an_item_without_a_definition_is_inert`,
  `rune_lines_add_at_their_tier`, `cellon_lines_add_by_their_option`, `a_tattoo_adds_its_skills_effects`.
- **A specialist card adds nothing untransformed** (D76), neither numbers nor effects; transformed, the `specialist`
  source adds it (§3.6). Test `a_specialist_card_adds_nothing_untransformed`.
- **Dormant stats** (fishing, cooking, pet trainer, raid and miniland gains; D61) are summed like every other stat: the
  sheet collects every decoded stat whether a system reads it or not. The specialist points (`sp_points.*`) are read
  since task 6.3 (§3.6).

### 3.3 Folding an effect (stacking, catalogue §2.1)

| Effect | Goes to | Rule |
|---|---|---|
| `Stat` / `Damage`, passive, no condition, `Op::Add`, `Stacking::Sum` | the totals / buckets: added | **R2** sources add |
| the same with `Stacking::Max` (`see_hidden.*`) | the totals: the highest source | catalogue §2.5 ("max") |
| `Stat` / `Damage` with a condition | `conditional` | plan D62 (conditional apart); a total never includes them |
| `Stat` / `Damage`, no condition, any other stacking (`UniquePerSource`: R3 chances, R4 thresholds and ids, R6 counters; `HighestLevelWins`; `Override`) or another operation (`Multiply`, `Set`, `Cap`) | `apart`, one entry per source | **R3**, **R4**: never summed |
| `Stat` / `Damage` on a trigger, an interval or an aura's own cadence (`Activation::Every`) | `procs` | the effect acts on its event or its clock |
| `Proc` | `procs`, chance and amount resolved (a card applied by the holder's HP share, `Action::ApplyCardByHp`, has the proc chance 100 and rolls its own) | R3: each source rolls its own chance (Phase 5) |
| `State`, passive, no condition | the state set | — |
| `State` with a condition / on a trigger | `conditional` / `procs` | — |
| `Special` | `specials` | — |
| `Inert(Unknown)` | `unknown` | catalogue §6.1 |
| `Inert(Marker / ClientOnly / Empty)` | nothing, not recorded | they do nothing on the server |

- **R1** (buff groups, highest level wins) concerns buffs: Phase 5.
- **R5** (stated caps) apply when a total is read (§3.4). **R7** (per-buff scaling) carries its condition
  (`per.buff_on_holder`, ...) and is conditional. **R8** (damage kinds): values within a bucket add; the buckets of a
  stage are the kinds the pipeline multiplies, each floored (owner decision, 2026-12-04).
- Each kind goes where its kind says, whatever its row: a PvP stat without a condition (`dodge.pvp.magic`, shell 86)
  is a total the pipeline reads in PvP only; the PvP guaranteed dodge (shell 87) carries `Condition::Pvp` and is
  conditional; a rune power is a proc naming its card in its args; a double summon is its own action
  (`Summon::Two`); a heal that skips its caster carries `Condition::TargetNotCaster`. *`effects.md` (the decode
  table), council P4A.* Tests `the_pvp_dodge_shells_count_in_pvp_only`, `a_rune_power_is_a_proc_naming_its_card`,
  `a_tattoo_slot_with_a_cast_type_is_a_proc`.
- An `x2` value is its own row and its own sign (3.12 "all attacks are decreased" lowers `attack.flat.all`); the sheet
  never derives it. *Catalogue §0, D60.*
- Tests: `crates/rules/tests/stats/stacking.rs`, one per rule.

### 3.4 Stated caps (R5)

`stat_bounds`, `bucket_bounds`: cooldown reduction (17.4 `x2`, 81.3 `x2`: negative `cooldown.pct`,
`cooldown.magic_pct`) at most 80 %; PvP damage received (71.4 `x1`, 128.1 `x2`: negative `dmg.total.pvp_taken`) reduced
by at most 75 % (both conditional: the pipeline bounds what it sums for a hit). The other R5 caps bound a value per hit
or per use, not a total: Phase 5. *Catalogue §2.1 R5, from the client's texts.*

### 3.5 Shell values per weapon

A shell line on a weapon adds its flat weapon attack (`attack.flat.weapon`), critical chance and critical damage to
**that weapon's attack only**; the same stats from any other source (a BCard's 5.1 on a rune, a ring) count for both
attacks. The totals list every source. *Ref: the window reads each weapon's own shell values; BCards for both.* Test
`shell_crits_stay_on_their_weapon`.

Every other always-on value of a weapon's shell lines (S-%, damage against a race, ...) is also kept by weapon
(`StatSheet::weapon_share`), and each contribution knows the weapon whose shell it comes from
(`contribution_weapon`): a hit leaves out the totals, the conditional and apart entries and the procs of the shell of
the weapon it is not made with (`Fighter::weapon`, the pipeline's attacker sums: [`../combat/damage.md`](../combat/damage.md)).
*Council P5B (W11); same rule as above.* Test `a_weapon_shell_counts_for_its_own_weapon_only`.

### 3.6 A transformed player's card (`sources/specialist.rs`, task 6.3, D110)

Only while transformed (`Gear::transformed`: the worn card the transformation names, its level, upgrade and spent
points); `Source::Specialist { instance, vnum, part }`. Tables: `specialists.toml` (`StatsContent::specialists`).
Rules: [`../specialists/points.md`](../specialists/points.md) §4–§6.

| Part | Adds | Source of the rule |
|---|---|---|
| `definition` | the card's resistances to `resistance.<element>`; its `specialist.speed` to `move.speed.flat` | ref: resistances and speed while transformed |
| `effect` | each effect slot of the card's definition (its BCards), decoded for the slot | ref: the card's BCards join while transformed |
| `level`, `upgrade` | the free points of the card's level and upgrade to the profile number `specialist.free_points` | ref: a card's points (level, then upgrade) |
| `points` (by kind) | the effective level's value by the kind's effect table: attack to `attack.flat.all`, defence to `defence.flat.all`, element to `element.fairy`, HP and MP to `hp.specialist_pct` and `mp.specialist_pct` | ref: the attack's tiered damage, the defence's tiered defence, the element's rate, the HP and MP percent |
| `bonus` (by kind and level) | each fixed bonus at or below the kind's effective level: damage to `attack.flat.all`, hit rate to `hit.flat.melee` and `hit.flat.ranged` (not a mage's concentration), critical chance to `crit.chance`, critical damage to `dmg.physical.crit_damage`, dodge to `dodge.flat.all`, defence to `defence.flat.all`, magic defence to `defence.flat.magic`, resistances to `resistance.all`, element rate to `element.fairy`, HP and MP to `hp.specialist` and `mp.specialist`; the critical dodge is left out (points.md question 2) | ref: the specialist statistics' level bonuses |
| `perfection` (by value) | the card's perfection values (task 7.7, D139) times `[perfection_effects]`: attack to `attack.flat.all`, defence to `defence.flat.all`, element to `element.fairy`, HP/MP to `hp.specialist` and `mp.specialist`, fire, water, light, shadow to their resistances; a value above 50 counts as 50 | ref: `SpDamage × 10`, `SpDefence × 10`, `SpElement`, `SpHP × 100`, `Sp<resistance>` while transformed |

- **Effective level** of a kind: the points spent turned into a level by its cost table, plus `sp_points.<kind>` and
  `sp_points.all` (shells, BCards, buffs), within 0 and the upgrade's cap (100 up to +15, 105 to 120 above: the
  content's `level_cap` bands, task 7.7). Kept on the sheet
  (`StatSheet::specialist()`: element, spent, added, levels, cap) for the stats API.
- **The attacker's element** (`StatSheet::attack_element`): a transformed player's card's element when it has one,
  else the fairy's; the rate is `element.fairy`'s total. *Ref: the fairy's element and rate, plus the card's element
  level and bonuses; the card's element without a fairy is the plan's (D110).*
- Untransformed the source does not run; an inert card (its definition gone) adds nothing (D67).
- Tests: `crates/rules/tests/stats/specialist.rs` (each table's boundaries, the cap, the sheet's points, HP and MP,
  the element, the perfection values, the caps above +15).

### 3.7 A companion's base (`sources/companion.rs`, task 6.5, D119)

`StatSheet::rebuild_companion(&CompanionHolder, &dyn Gear, &dyn StatsContent)`: a team companion's own sheet, on its
mate. `Source::CompanionBase { vnum, level }` (kind `companion`) adds its monster's numbers at its level (pet and
partner branches, HP and MP curves) to the profile fields `companion.min`, `companion.max`, `companion.hit`,
`companion.crit_chance`, `companion.crit_damage` (folded into the main attack) and to defences, dodge, resistances,
HP, MP and speed; both attacks are its monster's one kind (`StatSheet::kinds`). A partner's worn items are
`Source::Item` as a player's; a transformed partner's card gives its element (the fairy slot) and its effects. Rules,
formulas and sources: [`../companions/stats.md`](../companions/stats.md). Tests: `crates/rules/tests/stats/companion.rs`.

### 3.9 The family's attack and defence (`sources/family.rs`, task 8.5, D163)

`Source::Family { percent }` (kind `family`): a family member's sheet and each of its companions' sheets add the
family's attack and defence percent `v` as two always-on numbers: `+v` to `dmg.total.family` (a type A kind of the
attacker's side, [`../combat/damage.md`](../combat/damage.md)) and `−v` to `dmg.total.received` (the defender's side).

| Rule | Source |
|---|---|
| Only the **highest level bought** counts: its value from `families.toml` (`[[upgrade]] kind = "attack_defence"`, official 1, 2, 4, 6, 8, 10 %) | the client's Salim texts ("lower level ones will no longer be applied"); reference servers, the upgrade purchase |
| The families system works the percent out (the upgrades the realm's card names, the content's values) into the player's social cache (`FamilySummary::attack_defence`); the sheet reads it through the gear (`Gear::family`), a companion's through its holder (`CompanionHolder::family`). The player row holds no copy | ours (D163: live state holds IDs; the cache is the families system's) |
| A change of the family (joined, left, an upgrade bought, the family rules reloaded) raises `Event::FamilyChanged`: the stats system rebuilds the player's sheet and the companions system its companions' | ours |

Tests: `crates/rules/tests/stats/` (the source's two numbers), `scenarios/families/warehouse.luau` (a bought upgrade
on a member's sheet).

## 4. Profiles: what the window shows and the pipeline reads

### 4.1 Attacks

For each of the two attacks, with the class's kinds (§2):

- least / most damage = the weapon's own (definition + rarity) + `attack.flat.all` + `attack.flat.<damage kind>` +
  `attack.flat.weapon` (its own shells, §3.5; the base is in `attack.flat.<kind>`);
- hit rate = the weapon's own + `hit.flat.all` + `hit.flat.<hit kind>`; the mage's main attack: `concentration.flat`
  instead of the kind (ref: 4.4 "magical concentration" is the mage's main hit rate in its window);
- critical chance = the weapon's own + `crit.chance`; critical damage = the weapon's own + `dmg.physical.crit_damage`;
  **none on the mage's main attack** (ref: its main critical values are 0);
- upgrade = the weapon's upgrade; `weapon` = the weapon's own numbers; `attack()` = the attack without the weapon (the
  research's `P`: the window shows `P + W`, research §6.2).

*Ref: player statistics (3.x all / melee / ranged / magic by class and weapon; 4.x; 5.x); research §6.2 (the window
shows the pipeline's intermediates).*

### 4.2 Defences

Melee, ranged and magic defence = `defence.flat.all` + `defence.flat.<kind>`; melee and ranged dodge =
`dodge.flat.all` + `dodge.flat.<kind>`; resistances = `resistance.all` + `resistance.<element>`; the armour's upgrade
and own numbers (the upgrade lead raises the armour's defence only, research §4.1 step 2). *Ref: player statistics
(9.x, 10.x, 13.x and the second resistance family).*

### 4.3 HP, MP, speed

- Maximum HP = `⌊B × (100 + hp.max.pct) / 100⌋ + hp.max.flat` (cellons add to `hp.max.flat`), at least 0, where
  `B = ⌊hp.base × (100 + hp.specialist_pct) / 100⌋ + hp.specialist` (a transformed player's card first; untransformed
  both are 0); MP the same. *Ref: maximum HP and MP (while transformed the base times the card's percent plus its
  bonuses, then the other percents, the flat values and the cellons).*
- Speed = `(speed.base + move.speed.flat) × (100 + move.speed.pct) / 100`, cut toward zero, within 0 to 59; a
  transformed player's card's speed is in `move.speed.flat` (§3.6). *Ref: speed.* Vehicles, costume sets and map
  bonuses are later sources.

### 4.4 What Phase 5's pipeline reads

The sheet carries what the owner's decisions need (research, "Owner decisions"): shell S-% and race shells in
`dmg.base.s_pct` (always-on in the bucket, race shells conditional), the tattoo's and every "all attacks +X %" in their
`dmg.base.attack_pct.*` buckets, all **before defence** (the decode table places them; `Bucket::stage`); each type-A
kind its own bucket (multiplied); the weapon's own numbers per attack and the armour's own numbers (upgrade lead);
`attack.level` / `defence.level` (3.5, 9.5) for the lead; the upgrade table `upgrade_bonus_pct(lead)`: +1 to +13 =
10, 15, 22, 32, 43, 54, 65, 90, 120, 200, **220, 245, 300** % (research §4.1 step 2; +11 to +13 official: +11 read in the official item window, owner 2026-12-06, +12 and +13 Act 10 patch notes). Hidden
defence, morale and the range and boss cuts are pipeline constants, not sheet values.

## 5. The window (`window(&sheet) -> Window`)

| Client field | From |
|---|---|
| `sc`: main attack code, upgrade, least, most, hit rate, critical chance, critical damage | `main()` |
| `sc`: the same for the secondary attack | `secondary()` |
| `sc`: armour upgrade, melee defence, melee dodge, ranged defence, ranged dodge, magic defence, fire, water, light, shadow resistance | `defence()` |
| `stat`: HP and MP maxima | `vitals()` |
| `cond`: speed | `vitals()` |

`Window::sc_differs`, `maxima_differ`, `speed_differs` tell the stats system which packet to send after a rebuild.
`presence` stops building `sc` itself (task 4.7). *Plan D62.*

## 6. Texts (`explain`)

`explain(&contribution, &texts, lang) -> Explained { text, ours }`, for the API and `$stats` only (it allocates).

- **A BCard**: its sub-type's template for the **sign of the stored first value** (`x2`: the negative text), in the
  asked language (missing keys fall back to `uk`, D59); each `%s` takes the next value of the template's value format:
  0 none; 1 the first; 2 both; 3 the first (a monster's name for type 46) and a monster's name; 4 the first and a
  card's name; 5 a race (`race <code>`) and the second; 6 the first and a skill's name; 7 two cards' names; 8 a raid
  (`raid <n>`) and the second. Values are the magnitudes; a level-scaled number is written resolved, then
  `(N × level)` or `(level ÷ N)`. `%%` becomes `%`; a lone `%` stays. *Catalogue §5; plan D64.*
- **A shell or cellon line**: its option's text from the client's constant strings, filled with the line's value's
  magnitude. *Catalogue §5.*
- **Ours** (`ours: true`): `<target> <signed value>` and the condition, e.g. `attack.flat.melee +10`, for the base, an
  item's own numbers, rarity and upgrade, a template that is missing or empty, and the editor's notes 20.5 `x1`, 55.1,
  55.3, 55.4 `x2` (catalogue §5).
- A template with more `%s` than values leaves the rest empty; one with fewer drops the remaining values (languages
  differ, catalogue §5). *Ours.*
- Names: cards and skills through the view (`Cards`, `Skills`); a monster's name needs `Monsters`, which the stats
  reader does not read: written `monster <n>` there.

## 7. Cost

- **No allocation once warm**: the sheet keeps its buffers; a rebuild clears and refills them and decodes shell and
  cellon lines on the stack (the content holds the tattoo slots already decoded). Measured (`a_sheet_rebuild_allocates_nothing_once_warm`, testkit's counting
  allocator): **0 allocations in 2,000 warm rebuilds** of full synthetic gear (both weapons with rarity, upgrade, shell
  and rune lines, armour with a shell, a hat, a ring with three cellons, a fairy, a specialist card, two tattoos: 49
  contributions, 3,296 heap bytes). Budget `stat_recompute_allocations` = 0 (D71; task 4.7 gates it).
- **Time**: about **1.1 µs** per rebuild of that gear optimised (`--cargo-profile release`, 2,000 rebuilds), about
  18 µs in the test profile. The gate `stat_recompute_ns` comes with task 4.7's bench (D71).
- **Full content** (nightly, `NOSVIBE_FULL_CONTENT`; `geared_characters_of_the_full_content_have_sane_sheets`): every
  class at levels 1, 50, 99 in the best non-heroic gear of its level with shells, runes, cellons and two tattoos: 34 to
  107 contributions, no unknown effect, every contribution with a text in `uk` and `de`.
- Size: `StatSheet` is 1,632 bytes inline (the totals, buckets and profiles), plus its lists (`heap_bytes`).

## 8. Tests

`crates/rules/tests/stats/`: `base.rs` (the formula at hand-evaluated levels, the level-1 table, the class kinds),
`sources.rs` (one per source and the inert cases), `stacking.rs` (one per stacking rule, the caps, determinism),
`window.rs` (HP, MP, speed, what changed), `explain.rs` (templates, signs, levels, names, shells, our texts, the
upgrade table). `crates/testkit/tests/cases/sheet.rs`: the allocation and time measurement, the full-content checks
(sane geared sheets, the level-1 table).

## 9. Contract changes

- `rules` depends on `ids` and `effects` (edges the crate graph allows).
- `world` depends on `rules` (an edge the crate graph allows): `Inventory` implements `rules::stats::Gear`.
- `testkit` dev-depends on `rules` (the measurement and the full-content check).

No change to `effects`, `content`, `ids`, `game-api`, `packets` or migrations.

## 10. Open questions

1. **The secondary hit rate of adventurers and martial artists** (settled, owner, 2026-12-05, official server): the
   ranged hit rate, as the swordsman's and mage's. The reference server's base gives them the melee one (a level-1
   adventurer's secondary hit rate 10); the official window shows 20, the ranged base (another reference server's
   tables agree at every level), and the reference server's own effect routing already adds ranged hit-rate effects
   (4.3) to it. So 4.3 raises their secondary hit rate and 4.2 does not.
2. **Concentration (4.4).** The reference server shows it as the mage's main hit rate; the catalogue reads it as
   resistance to cast interruption. The sheet shows it in the window; what it does in combat is Phase 5's.
3. **Two shell lines of the same option on one item.** The sheet adds them (R2); the reference server keeps the last
   one. Whether the game allows it (draw tables can draw an option twice) is unknown.
4. **Percent stats in the window.** `hit.pct`, `dodge.pct`, `concentration.pct`, `resistance.pct.*` and the defence
   percent buckets are not in the window: the reference server's window leaves them out (its 94.x stat window and
   combat disagree, catalogue §2.4). Whether the official window shows them is for owner question 3.
5. **The martial artist's `sc` codes.** The reference server's generator sets none (0 and 0) although the secondary
   attack deals ranged damage; the official client decides.
6. **The HP and MP curves' constants** (the human race's `205`, `15.5`, `9.25`, `50.75`, ...) are in code; only the
   class modifiers are in `classes.toml`. Move them to the content if the owner wants them tunable.
7. **Hero level.** No source adds the hero level to base stats; the plan's `base(class, level, hero_level, ...)` takes
   no hero level until one does.
8. **Tattoo level.** The reference server adds the tattoo's level to the card a 25.1 effect applies; whether the level
   changes any passive value of a tattoo is unknown. The sheet keeps the level in the source; task 5.7 applies the card
   offset when the proc fires (`rules::procs::tattoo_card`, `Assumed`: [`../combat/buffs.md`](../combat/buffs.md) §6).
9. **Fairy rate above its maximum.** The definition's `max_rate` is not applied to the total (the reference server
   does not either).
10. **Level-scaled values in texts.** What the client shows for a ×L value is not known; the API writes the resolved
    value and `(N × level)`.
11. **Race and raid names** (value formats 5 and 8): the client's race names were not found in the imported texts; the
    API writes `race <code>` and `raid <n>`.
12. **Placeholder mismatches between languages** (14 keys, catalogue §5): extra `%s` stay empty, extra values are
    dropped; the uk template is not used instead.
13. **A transformed player's passive HP and MP.** The reference server adds the passive skills' HP before the card's
    percent; the sheet adds them (`hp.max.flat`) after it, as before transforming. The difference is the percent of
    the passive HP (task 6.3).
