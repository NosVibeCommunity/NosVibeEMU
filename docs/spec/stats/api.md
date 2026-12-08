# Stats: the stats system and the stats API

The sheet on each player, the character window sent from it, the reconcilers of the parts it derives from, and the
API that shows every number with its sources: `stats.get`, `stats.show` (`$stats`) and `stats.schema`, and
`monster.inspect`. Task 4.7 of `docs/plan/phase-4.md` ("Character stats": D62, D64, D70; "GM commands": D68). The sheet
itself (sources, stacking, the window's values, texts) is `docs/spec/stats/sheet.md` (task 4.6).

Code: `crates/systems/stats/` (`window.rs`, `reconcile.rs`, `api.rs`, `monster.rs`, `json.rs`), `crates/world/src/
player.rs` (`CharacterStats`, `Player::rebuild_stats`), `crates/control/src/game.rs` (chat lines). Tests:
`crates/systems/stats/tests/`, `scenarios/stats/`, the probe (`crates/testkit/src/probe/`).

**Sources.** *ref* = the reference server (`AGENTS.md` §1.1), named by the part of it in prose; *plan* =
`docs/plan/phase-4.md` with its decision; *ours* = a choice made here, with its reason.

## 1. The sheet on the player

- Each player carries `stats: Box<CharacterStats>`: its `rules::stats::StatSheet` and the window its client was last
  shown (`shown`). It is derived state: never saved, never recorded; a recording's restore rebuilds it from the
  recording's content and takes its window as shown (`recorder.md`). *Plan D62.*
- `Player::rebuild_stats(&content)` rebuilds the sheet from the class, the level, the worn items and the tattoos (the
  inventory is the sheet's `Gear`) and answers the window; the stats system calls it with its view, the restore with
  the whole version.
- **When it is rebuilt** (*plan D62*): at **every map join** (in the `stat` slot, before `cond` and `sc`: a player that
  comes from an instance not reconciled yet reads the version the step runs on, so no reload is missed in transit);
  on `Equipped`, `TakenOff`, `TattooChanged`, `LevelChanged`, and `ItemChanged` of a worn item; by the reconcilers
  (§5). Never per hit or per packet. Once warm a rebuild allocates nothing (`stat_recompute_allocations`).
- **The speed is the sheet's** (`Player::speed` = `window.speed`), set at each rebuild: walks are checked at it and
  others see it in `mv`. The engine sets the class's base speed when a character enters and no longer reconciles it
  (D70; §5).
- **The current HP and MP are cut to the maxima** at every rebuild once the client was shown a window: a lowered
  maximum (an HP ring taken off) cuts them at once, and `stat` shows the cut values. Not at the world entry's join,
  which shows the stored values as they are (open question 1, settled by council P4B Y7). A rebuild that cuts them is
  followed by `stat` even when no maximum changed (a new adventurer's stored MP 221 above its 60, cut when it first
  changes its gear), or the client would keep showing the old values (PR #12, P1).
- The entity budget (`player_entity_bytes`) leaves the sheet out; it is measured on its own (`stat_sheet_bytes`,
  `budgets.md`). *Ours: the sheet is 1.6 kB inline before its lists, more than the whole entity's ceiling.*

## 2. The character window

| Packet | Sent | Values | Source |
|---|---|---|---|
| `stat <hp> <hp max> <mp> <mp max> 0 0` | map join (slot `Stats`); after a rebuild that changed a maximum or cut the current HP or MP | the current HP and MP as stored; the maxima of the sheet (`vitals`) | ref: `stat` generation ("refresh stat"); plan D62 |
| `cond 1 <character> 0 0 <speed>` | map join (slot `Condition`); after a rebuild that changed the speed | the sheet's speed | ref: `cond` generation |
| `sc …` (24 fields) | map join (slot `StatSheet`); after a rebuild that changed an attack, a defence or a resistance | `rules::stats::window`, field for field (`sheet.md` §5) | ref: `sc` generation ("refresh stat char") |

- After a rebuild only the packets whose part of the window changed are sent (`Window::sc_differs`,
  `maxima_differ`, `speed_differs`; `stat` also when the cut lowered the current HP or MP), in the order `stat`,
  `cond`, `sc`; a player between two maps is sent nothing
  (its join sends all three). *Plan D62.*
- `presence` no longer sends these three (its D29 constants are gone: `entry.md` §5 question 4 settled).
- An equipment change sends the inventory's `ivn`/`equip`/`eq` first, then the stats system's packets: the stats
  system subscribes after presence and the inventory (`game::SYSTEMS` order).

## 3. `stats.get`

`stats.get [player] [stat=<name>] [mate=pet|partner] [lang=<code>] [raw=yes|no]` (gm, read-only, `Reach::Find`).
`mate` answers with the player's team pet's or partner's own sheet when it stands on a map (task 6.5, D119;
`not_found` `mate` otherwise): `"mate": "partner", "monster": <vnum>` replace `class`, `level` is the companion's, and
its base is the source `{"kind": "companion", "monster": <vnum>, "level": <level>}`
([`../companions/stats.md`](../companions/stats.md)). `stat` is a stat, bucket
or profile number by name (§5); an unknown name is refused. `lang`: `cz`, `de`, `es`, `fr`, `it`, `pl`, `tr`, `uk`
(default `uk`: open question 2). `raw=yes` lists every stat and bucket, zeros included, with its uncapped total
(`uncapped`: a stat's sum before its cap, a bucket's before its bounds, `StatSheet::raw_bucket`; council P4B, Y15).

```json
{"schema": 1, "player": "Geared", "character": 1, "content": 1, "class": "adventurer", "level": 1, "lang": "uk",
 "window": {"main": {"kind": 0, "min": 260, "max": 268, "hit": 30, "crit_chance": 4, "crit_damage": 70, "upgrade": 13},
            "secondary": {"kind": 1, "min": 55, "max": 59, "hit": 25, "crit_chance": 0, "crit_damage": 0, "upgrade": 0},
            "defence": {"upgrade": 5, "melee": 17, "melee_dodge": 16, "ranged": 15, "ranged_dodge": 16, "magic": 13,
                        "fire": 0, "water": 0, "light": 0, "shadow": 0},
            "hp_max": 621, "mp_max": 60, "speed": 14, "fairy": null},
 "stats": [{"stat": "attack.flat.weapon", "group": "offence", "dormant": false, "total": 180,
            "sources": [{"source": {"kind": "item", "slot": "main_weapon", "vnum": 1, "instance": 1,
                                    "part": {"kind": "shell", "line": 0}},
                         "value": 180, "text": "Enhanced damage: 180", "ours": false, "id": "shell.enhanced_damage"}]}],
 "buckets": [], "profile": [{"field": "main.weapon.min", "total": 20, "sources": ["..."]}],
 "conditional": [{"target": "dmg.base.s_pct", "condition": {"kind": "target.plant", "text": "..."},
                  "source": {"...": 0}, "value": 9, "text": "...", "ours": false, "id": "shell.vs_plant"}],
 "apart": [], "procs": [{"chance": 4, "amount": 0, "trigger": "...", "action": "...", "source": {"...": 0}, "...": 0}],
 "states": [], "specials": [], "unknown": []}
```

- **The window** (`window`): `rules::stats::window` of the sheet, as `sc`, `stat` and `cond` show it, and the fairy's
  element and rate; a transformed player's card as `"specialist": {"vnum", "element", "cap", "free_points", "spent":
  {"attack", "defence", "element", "hp_mp"}, "added": {...}, "levels": {...}}` (the points spent, what the sheet's
  `sp_points.*` add, the effective levels and their cap, the free points left), `null` untransformed (task 6.3; a
  field added, `schema` stays 1).
- **`stats`, `buckets`, `profile`**: one entry per target with a total or a contribution (every one with `raw`), in
  the declaration order of `StatId`, `Bucket`, `ProfileField`; `total` is the capped total (`sheet.md` §3.4) of the
  always-on values; `sources` are the contributions that went into it, in build order. A stat entry carries its group
  and dormant mark, a bucket its stage.
- **A source** (`source`): `{"kind": "base", "class", "level"}`, `{"kind": "item", "slot", "vnum", "instance", "part":
  {"kind": "definition" | "effect" | "rarity" | "upgrade" | "shell" | "rune" | "cellon" | "fairy_rate", "line"?}}`,
  `{"kind": "tattoo", "index", "skill", "level", "effect"}`, `{"kind": "passive", "skill", "effect"}`, `{"kind":
  "buff", "card", "level", "effect"}`, `{"kind": "specialist", "vnum", "instance", "part": {"kind": "definition" |
  "effect" | "level" | "upgrade" | "points" | "bonus", "line"?, "point_kind"?, "level"?}}` (task 6.3: `sheet.md`
  §3.6). *Plan D64; `sheet.md` §1 for the parts.*
- **A contribution** adds `value` (resolved with the holder's level), `text` (`rules::stats::explain` in the asked
  language: the client's own text, or ours with `ours: true`), and `id`: the BCard's server id (`25.11`), a shell or
  cellon line's option (`shell.enhanced_damage`, `cellon.hp`), `null` for our own numbers (base, definition, rarity,
  upgrade).
- **Apart from the totals** (*plan D64: conditional apart*): `conditional` (with the condition as data: `kind`, its
  words, and the race or threshold it reads), `apart` (always on but never added: per-source chances and thresholds,
  factors, setters, caps; with `op` and `stacking`), `procs` (chance, amount, trigger, action, and the `condition` as for `conditional` when the proc counts only under
  one: council P4B, Y11; a field added, `schema` stays 1), `states` (names),
  `specials`, `unknown` (effects no source explains). With `stat` given, only that target's entries, and no procs,
  states, specials or unknowns.
- **Stability**: the names, source kinds and this shape are the API's contract; `schema` goes up on any breaking
  change (a name renamed or removed, a field moved); adding a stat, bucket or field does not. `stats.schema` lists
  every name (§5), and a test keeps this spec's table current. *Plan D64.*
- Rendering allocates and runs only for these commands. *Plan D64.*

## 4. `stats.show` and `$stats`

`stats.show [player] [stat] [mate=pet|partner] [lang=<code>]` (alias `stats`; gm, read-only; `mate` as `stats.get`'s, the first line `Ada's partner (monster 1, level 5): HP …`, a source `companion`): short chat lines, answered as a JSON array
of strings. The `$` front end shows an answer that is a JSON array of strings one string per chat line (each cut at
120 characters, 20 lines in all: `commands.md` §6). *Plan D64 ("`$stats`… one line each… cut at the chat's 20
lines"); ours for the array form: one command answers both front ends without knowing which.*

- Without a stat: `Geared (adventurer 1): HP 621 MP 60 speed 14`; `main: 260-268 hit 30 crit 4% 70% +13`;
  `secondary: …`; `defence: melee … ranged … magic … dodge …/… +5; resistances …/…/…/…`; one line per group with
  its non-zero totals (`offence: attack.flat.all 35, …`); `damage: …` (non-zero buckets); the counts of conditional,
  apart, procs, states, specials and unknown entries.
- With a stat: `attack.flat.weapon = 180`, then one line per contribution: `+180 main_weapon shell 0: Enhanced
  damage: 180` (a conditional one with ` if <condition>`).
- More than 20 lines: the first 19 and `... (stats.get has all)`.
- `stats.get` has no `$` alias: its answer is the API's JSON. *Ours.*

## 5. `stats.schema`

`stats.schema` (gm, read-only): `{"schema", "stats": [{"name", "group", "unit", "dormant", "description"}], "buckets":
[{"name", "stage", "unit", "description"}], "profile": [names], "sources", "item_parts", "slots", "conditions":
[{"name", "description"}], "states"}`. Descriptions are the code's documentation of each variant
(`StatId::description`, `Bucket::description`). The owner's widget builds itself from it. *Plan D64.*

- **Units** come from the name: `percent` for a name with a `pct`, `chance`, `resist`, `resistance`, `factor` or
  `taken` word, and for every `dmg.` bucket but the `.flat` ones; `points` otherwise. *Ours: the catalogue's units
  are not in the code; open question 3.*

The generated table (`cargo run -p system-stats --example schema`; a test fails when it is stale):

<!-- BEGIN GENERATED: stats.schema -->
Schema version 1.

| Stat | Group | Unit | Dormant | Description |
|---|---|---|---|---|
| `attack.flat.all` | offence | points |  | Flat attack, every attack kind. |
| `attack.flat.melee` | offence | points |  | Flat melee attack. |
| `attack.flat.ranged` | offence | points |  | Flat ranged attack. |
| `attack.flat.magic` | offence | points |  | Flat magic attack. |
| `attack.flat.weapon` | offence | points |  | Damage added to the wearing weapon's least and most damage (shell "enhanced damage"). |
| `attack.level` | offence | points |  | Weapon upgrade levels in the upgrade-difference table. |
| `hit.flat.all` | offence | points |  | Flat hit rate, every attack kind. |
| `hit.flat.melee` | offence | points |  | Flat melee hit rate. |
| `hit.flat.ranged` | offence | points |  | Flat ranged hit rate. |
| `hit.pct` | offence | percent |  | Hit rate in percent. |
| `hit.guaranteed_chance` | offence | percent |  | Chance in percent that a non-magic attack always hits (rolled per source, R3). |
| `concentration.flat` | offence | points |  | Concentration while casting magic. |
| `concentration.pct` | offence | percent |  | Concentration in percent. |
| `crit.chance` | offence | percent |  | Crit chance in percentage points. |
| `crit.fixed_chance` | offence | percent |  | A fixed crit chance that replaces the normal one (assumed, catalogue §6.1). |
| `attack.range` | offence | points |  | Attack range in cells. |
| `aoe.radius` | offence | points |  | Area attack radius in cells. |
| `aoe.radius_pct` | offence | percent |  | Area attack radius in percent. |
| `ambush.range` | offence | points |  | Ambush range in cells. |
| `cooldown.pct` | offence | percent |  | Skill cooldowns in percent (negative is shorter; cap 80 %, R5). |
| `cooldown.magic_pct` | offence | percent |  | Magic skill cooldowns in percent (cap 80 %, R5). |
| `mp_cost.pct` | offence | percent |  | MP cost of skills in percent. |
| `effect_duration.pct` | offence | percent |  | Duration of the holder's effects in percent. |
| `effect_duration.melee` | offence | points |  | "Effect duration" of melee attacks (unit open, catalogue §6.1). |
| `effect_duration.ranged` | offence | points |  | "Effect duration" of ranged attacks (unit open). |
| `effect_duration.magic` | offence | points |  | "Effect duration" of magic attacks (unit open). |
| `attack_speed.pct` | offence | percent |  | Attack speed in percent. |
| `basic_attack.cooldown` | offence | points |  | Basic attack time in tenths of a second. |
| `defence.flat.all` | defence | points |  | Flat melee, ranged and magic defence. |
| `defence.flat.melee` | defence | points |  | Flat melee defence. |
| `defence.flat.ranged` | defence | points |  | Flat ranged defence. |
| `defence.flat.magic` | defence | points |  | Flat magic defence. |
| `defence.level` | defence | points |  | Armour upgrade levels in the upgrade-difference table. |
| `dodge.flat.all` | defence | points |  | Flat dodge against melee and ranged attacks. |
| `dodge.flat.melee` | defence | points |  | Flat dodge against melee attacks. |
| `dodge.flat.ranged` | defence | points |  | Flat dodge against ranged attacks. |
| `dodge.pct` | defence | percent |  | Dodge in percent. |
| `dodge.guaranteed_chance` | defence | percent |  | Chance in percent to dodge a non-magic attack, on top of normal dodge (R3). |
| `dodge.chance_by_missing_hp` | defence | percent |  | Dodge chance from missing HP (missing HP % × value ÷ 100). |
| `crit.received_chance` | defence | percent |  | Chance to receive a crit, in percentage points. |
| `crit.received_chance_snipe` | defence | percent |  | Chance to receive a crit from a sniper attack. |
| `crit.received_damage_flat_defence` | defence | points |  | Flat defence against critical damage. |
| `morale` | defence | points |  | Morale. |
| `morale.factor` | defence | percent |  | Morale multiplier (doubled or halved). |
| `forced_move_resist` | defence | percent |  | Chance to resist being pushed or pulled. |
| `debuff_resist.all` | defence | percent |  | Chance to resist bad effects of every kind up to a level. |
| `debuff_resist.general` | defence | percent |  | Chance to resist general bad effects up to a level. |
| `debuff_resist.magic` | defence | percent |  | Chance to resist magic bad effects up to a level. |
| `debuff_resist.poison` | defence | percent |  | Chance to resist very toxic bad effects up to a level. |
| `debuff_resist.disease` | defence | percent |  | Chance to resist disease effects up to a level. |
| `debuff_resist.per_own_buff` | defence | percent |  | Chance to resist bad effects per own buff (cap 30 %). |
| `buff_resist.card` | defence | percent |  | Chance to resist one card and the lower levels of its group. |
| `immune.buff_group` | defence | points |  | Chance to block the bad effects of a card group up to a level. |
| `debuff_reflect_chance` | defence | percent |  | Chance to reflect a bad effect to its caster. |
| `enemy_attack_buffs.reduced` | defence | points |  | How much the attacker's attack-strengthening buffs are reduced (size open). |
| `shell_resist.minor_bleeding` | defence | percent |  | Shell: lower chance of minor bleeding. |
| `shell_resist.bleeding` | defence | percent |  | Shell: lower chance of bleeding and minor bleeding. |
| `shell_resist.all_bleeding` | defence | percent |  | Shell: lower chance of every bleeding. |
| `shell_resist.stun` | defence | percent |  | Shell: lower chance of stun. |
| `shell_resist.all_stun` | defence | percent |  | Shell: lower chance of every stun. |
| `shell_resist.paralysis` | defence | percent |  | Shell: lower chance of paralysis. |
| `shell_resist.freeze` | defence | percent |  | Shell: lower chance of freezing. |
| `shell_resist.blind` | defence | percent |  | Shell: lower chance of blindness. |
| `shell_resist.slow` | defence | percent |  | Shell: lower chance of slowing. |
| `shell_resist.armour_break` | defence | percent |  | Shell: lower chance of armour breaking. |
| `shell_resist.shock` | defence | percent |  | Shell: lower chance of shock. |
| `shell_resist.poison_paralysis` | defence | percent |  | Shell: lower chance of poison paralysis. |
| `shell_resist.all` | defence | percent |  | Shell: lower chance of every bad effect. |
| `element.energy.fire` | element | points |  | Fire energy. |
| `element.energy.water` | element | points |  | Water energy. |
| `element.energy.light` | element | points |  | Light energy. |
| `element.energy.shadow` | element | points |  | Shadow energy. |
| `element.energy.all` | element | points |  | Energy for whatever element the holder attacks with. |
| `element.fairy` | element | points |  | The fairy's element, in percentage points. |
| `resistance.fire` | element | percent |  | Fire resistance. |
| `resistance.water` | element | percent |  | Water resistance. |
| `resistance.light` | element | percent |  | Light resistance. |
| `resistance.shadow` | element | percent |  | Shadow resistance. |
| `resistance.all` | element | percent |  | All four resistances. |
| `resistance.pct.all` | element | percent |  | All resistances in percent (of the value or points: open, catalogue §6.1). |
| `resistance.pct.fire` | element | percent |  | Fire resistance in percent. |
| `resistance.pct.water` | element | percent |  | Water resistance in percent. |
| `resistance.pct.light` | element | percent |  | Light resistance in percent. |
| `resistance.pct.shadow` | element | percent |  | Shadow resistance in percent. |
| `resistance.pierce.all` | element | percent |  | Points taken off the target's resistances (attacker side). |
| `resistance.pierce.fire` | element | percent |  | Points taken off the target's fire resistance. |
| `resistance.pierce.water` | element | percent |  | Points taken off the target's water resistance. |
| `resistance.pierce.light` | element | percent |  | Points taken off the target's light resistance. |
| `resistance.pierce.shadow` | element | percent |  | Points taken off the target's shadow resistance. |
| `hp.max.flat` | vitals | points |  | Max HP. |
| `mp.max.flat` | vitals | points |  | Max MP. |
| `hp.max.pct` | vitals | percent |  | Max HP in percent. |
| `mp.max.pct` | vitals | percent |  | Max MP in percent. |
| `hp.regen.flat` | vitals | points |  | Natural HP recovery per tick. |
| `mp.regen.flat` | vitals | points |  | Natural MP recovery per tick. |
| `hp.regen.pct` | vitals | percent |  | HP recovery in percent. |
| `mp.regen.pct` | vitals | percent |  | MP recovery in percent. |
| `hp.regen.rest` | vitals | points |  | HP recovery while resting (shell). |
| `mp.regen.rest` | vitals | points |  | MP recovery while resting (shell). |
| `hp.regen.defending` | vitals | points |  | HP recovered while defending (shell). |
| `recovery_item.pct` | vitals | percent |  | How much recovery items restore, in percent. |
| `additional_hp.pct` | vitals | percent |  | Food's additional HP in percent. |
| `additional_mp.pct` | vitals | percent |  | Food's additional MP in percent. |
| `additional_hp.max_pct` | vitals | percent |  | Food's maximum additional HP in percent. |
| `move.speed.flat` | vitals | points |  | Movement speed. |
| `move.speed.pct` | vitals | percent |  | Movement speed in percent. |
| `move.speed.hidden` | vitals | points |  | Movement speed while hidden. |
| `see_hidden.radius` | vitals | points |  | Radius in cells within which hidden characters are seen. |
| `see_hidden.nearby` | vitals | points |  | Sees hidden characters nearby. |
| `gain.xp` | gains | points |  | Experience in percent. |
| `gain.job_xp` | gains | points |  | Job experience in percent. |
| `gain.combat_and_job_xp` | gains | points |  | Combat and job experience in percent. |
| `gain.champion_xp` | gains | points |  | Champion experience in percent. |
| `loss.champion_xp_on_death` | gains | points |  | Champion experience lost on death, in percent. |
| `gain.gold` | gains | points |  | Gold earned in percent. |
| `drop.double_chance` | gains | percent |  | Chance that a dropped item drops again. |
| `drop.none_chance` | gains | percent |  | Chance of no loot at all. |
| `gain.reputation` | gains | points |  | Reputation gained in percent. |
| `loss.reputation_on_death` | gains | points |  | Reputation lost on death, in percent. |
| `loss.dignity_on_death` | gains | points |  | Dignity lost on death, in percent (shell). |
| `gain.fairy_xp` | gains | points |  | Fairy experience in percent. |
| `raid.extra_token_chance` | gains | percent | yes | Chance of an extra raid token. |
| `raid.extra_box_chance` | gains | percent | yes | Chance of an extra raid box. |
| `miniland.production_cost_pct` | gains | percent | yes | Miniland production points used, in percent. |
| `miniland.production_chance_pct` | gains | percent | yes | Miniland production chance, in percent (shell). |
| `fishing.catch` | gains | points | yes | Chance to catch a fish. |
| `fishing.line_break` | gains | points | yes | Chance that the line breaks. |
| `fishing.bait_save` | gains | points | yes | Chance that bait is not used. |
| `fishing.extra_fish` | gains | points | yes | Chance of an extra fish. |
| `fishing.rare_fish` | gains | points | yes | Chance of a rare fish. |
| `gain.fishing_xp` | gains | points | yes | Fishing experience in percent. |
| `gain.cooking_xp` | gains | points | yes | Cooking experience in percent. |
| `cooking.great_success` | gains | points | yes | Chance of a great success when cooking. |
| `cooking.extra_ingredients` | gains | points | yes | Chance of extra ingredients. |
| `cooking.extra_meal` | gains | points | yes | Chance of extra meals. |
| `cooking.spice_save` | gains | points | yes | Chance that spices are not used (negative: extra spices used). |
| `gain.pet_training_xp` | gains | points | yes | Pet training experience in percent. |
| `pet.extra_essence_chance` | gains | percent | yes | Chance of an extra essence from a pet. |
| `gain.pet_trainer_sp_xp` | gains | points | yes | Pet trainer specialist experience in percent. |
| `sp_points.all` | specialist | points |  | Every specialist skill point kind. |
| `sp_points.attack` | specialist | points |  | Specialist attack points. |
| `sp_points.defence` | specialist | points |  | Specialist defence points. |
| `sp_points.element` | specialist | points |  | Specialist element points. |
| `sp_points.hpmp` | specialist | points |  | Specialist HP and MP points. |
| `squad.attack` | companions | points |  | Summoned squads' attack (value + level × second value). |
| `squad.defence` | companions | points |  | Summoned squads' defence. |
| `hero_summon.chance` | companions | percent |  | Chance that a hero is summoned. |
| `hero_summon.attack_pct` | companions | percent |  | Summoned hero's attack in percent. |
| `resistance.pvp.all` | pvp | percent |  | All resistances in PvP. |
| `dodge.pvp_pct` | pvp | percent |  | Dodge in PvP, in percent. |
| `dodge.pvp.melee` | pvp | points |  | Dodge against melee attacks in PvP (shell). |
| `dodge.pvp.ranged` | pvp | points |  | Dodge against ranged attacks in PvP (shell). |
| `dodge.pvp.magic` | pvp | points |  | Dodge against magic attacks in PvP (shell). |

| Bucket | Stage | Unit | Description |
|---|---|---|---|
| `dmg.base.flat.ambush` | BaseFlat | points | Flat attack from hiding (B0). |
| `dmg.base.flat.vs_hidden` | BaseFlat | points | Flat attack against a hidden target (B0). |
| `dmg.base.flat.per_buff` | BaseFlat | points | Flat attack per buff or debuff on the target, up to a maximum (B0). |
| `dmg.base.flat.from_magic_defence` | BaseFlat | points | Attack plus a percent of the holder's own magic defence (B0). |
| `dmg.base.flat.from_weapon_pct` | BaseFlat | percent | Attack plus a percent of a weapon's attack (B0). |
| `dmg.base.s_pct` | ShellPct | percent | Shell S-% and race shells: on the base attack, before the +15 and defence, rounded up (owner). |
| `dmg.base.attack_pct.all` | AttackPct | percent | Attack % of every kind before defence (tattoo, weapon skins, wings, runes; owner: before defence). |
| `dmg.base.attack_pct.melee` | AttackPct | percent | Melee attack % before defence. |
| `dmg.base.attack_pct.ranged` | AttackPct | percent | Ranged attack % before defence. |
| `dmg.base.attack_pct.magic` | AttackPct | percent | Magic attack % before defence. |
| `dmg.base.factor.all` | BaseFactor | percent | Attack multiplied (position guessed). |
| `dmg.base.factor.melee` | BaseFactor | percent | Melee attack multiplied. |
| `dmg.base.factor.ranged` | BaseFactor | percent | Ranged attack multiplied. |
| `dmg.base.factor.magic` | BaseFactor | percent | Magic attack multiplied. |
| `dmg.base.soft` | Soft | percent | Soft damage ("bon"): a rolled attack bonus before defence (type C). |
| `dmg.base.soft_received` | Soft | percent | Soft damage of attackers against the holder. |
| `dmg.defence.pct` | Defence | percent | Defence % (buff group). |
| `dmg.defence.pct.melee` | Defence | percent | Melee defence %. |
| `dmg.defence.pct.ranged` | Defence | percent | Ranged defence %. |
| `dmg.defence.pct.magic` | Defence | percent | Magic defence %. |
| `dmg.defence.shell_pct` | Defence | percent | Defence % of shells (its own group, multiplied with the buff group). |
| `dmg.defence.factor.all` | Defence | percent | Defence multiplied. |
| `dmg.defence.factor.melee` | Defence | percent | Melee defence multiplied. |
| `dmg.defence.factor.ranged` | Defence | percent | Ranged defence multiplied. |
| `dmg.defence.factor.magic` | Defence | percent | Magic defence multiplied. |
| `dmg.defence.ignore` | Defence | percent | Part of the target's defence ignored. |
| `dmg.defence.nullify.all` | Defence | percent | The holder's defence counts as 0. |
| `dmg.defence.nullify.melee` | Defence | percent | The holder's melee defence counts as 0. |
| `dmg.defence.nullify.ranged` | Defence | percent | The holder's ranged defence counts as 0. |
| `dmg.defence.nullify.magic` | Defence | percent | The holder's magic defence counts as 0. |
| `dmg.physical.crit_damage` | Crit | percent | Crit damage % of the holder's crits. |
| `dmg.physical.crit_damage_received` | Crit | percent | Crit damage % of crits on the holder (subtracted from the attacker's). |
| `dmg.physical.taken.all` | TypeB | percent | Damage taken from every attack, % (type B). |
| `dmg.physical.taken.melee` | TypeB | percent | Damage taken from melee attacks, % (type B). |
| `dmg.physical.taken.ranged` | TypeB | percent | Damage taken from ranged attacks, % (type B). |
| `dmg.physical.taken.magic` | TypeB | percent | Damage taken from magic attacks, % (type B). |
| `dmg.physical.combo_taken` | TypeB | percent | Damage taken from combo skills, % (type B). |
| `dmg.physical.range` | TypeB | percent | Damage by distance, % (type B). |
| `dmg.element.fairy` | Element | percent | Fairy element points. |
| `dmg.element.pct.fire` | Element | percent | Fire element damage %. |
| `dmg.element.pct.water` | Element | percent | Water element damage %. |
| `dmg.element.pct.light` | Element | percent | Light element damage %. |
| `dmg.element.pct.shadow` | Element | percent | Shadow element damage %. |
| `dmg.element.pct.all` | Element | percent | Every element's damage %. |
| `dmg.element.taken.all` | Element | percent | Elemental damage taken, % (whole hit or element part: open). |
| `dmg.element.taken.fire` | Element | percent | Fire damage taken, %. |
| `dmg.element.taken.water` | Element | percent | Water damage taken, %. |
| `dmg.element.taken.light` | Element | percent | Light damage taken, %. |
| `dmg.element.taken.shadow` | Element | percent | Shadow damage taken, %. |
| `dmg.total.common` | TypeA | percent | K1: the common "all attacks +X %" kind (attack potion, costumes, mini pets). |
| `dmg.total.family` | TypeA | percent | K2: the family bonus (no BCard). |
| `dmg.total.fairy_book` | TypeA | percent | K3: enhanced fairy and the Act 10 passive book (not identified among BCards). |
| `dmg.total.catacombs` | TypeA | percent | K4: the Celestial Spire Catacombs. |
| `dmg.total.vs_monster_type` | TypeA | percent | K5: against a monster type or race. |
| `dmg.total.pve_area` | TypeA | percent | PvE by area (acts, raids, instances). |
| `dmg.total.pvp_attack` | TypeA | percent | PvP attack. |
| `dmg.total.skill` | TypeA | percent | Skill damage. |
| `dmg.total.proc_attack` | TypeA | percent | A rolled "this hit +X %". |
| `dmg.total.tattoo_proc` | TypeA | percent | The tattoo loa procs. |
| `dmg.total.received` | TypeA | percent | Damage received (defender side). |
| `dmg.total.received.below_upgrade.all` | TypeA | percent | Damage received from attacks below an upgrade level. |
| `dmg.total.received.below_upgrade.melee` | TypeA | percent | Damage received from melee attacks below an upgrade level. |
| `dmg.total.received.below_upgrade.ranged` | TypeA | percent | Damage received from ranged attacks below an upgrade level. |
| `dmg.total.received.below_upgrade.magic` | TypeA | percent | Damage received from magic attacks below an upgrade level. |
| `dmg.total.pvp_taken` | TypeA | percent | PvP damage received (shared cap 75 %). |
| `dmg.total.soft_defence.all` | TypeA | percent | Soft defence: rolled reductions of damage taken from every attack, one additive pool. |
| `dmg.total.soft_defence.melee` | TypeA | percent | Soft defence against melee attacks. |
| `dmg.total.soft_defence.ranged` | TypeA | percent | Soft defence against ranged attacks. |
| `dmg.total.soft_defence.magic` | TypeA | percent | Soft defence against magic attacks. |
| `dmg.total.final_crit` | TypeA | percent | Final crit damage of the holder's crits. |
| `dmg.total.final_crit_received` | TypeA | percent | Final crit damage of crits on the holder. |
| `dmg.setter.pct_max_hp` | Setter | percent | The hit deals a percent of the target's max HP. |
| `dmg.setter.cap_dealt` | Setter | percent | The holder deals at most this much per hit. |
| `dmg.setter.crit_cap_received` | Setter | percent | Crits on the holder deal at most this much. |
| `dmg.dot.taken_per_debuff` | Dot | percent | Damage from ongoing debuffs, % (periodic damage only). |

| Profile number |
|---|
| `main.weapon.min` |
| `main.weapon.max` |
| `main.weapon.hit` |
| `main.weapon.crit_chance` |
| `main.weapon.crit_damage` |
| `main.upgrade` |
| `secondary.weapon.min` |
| `secondary.weapon.max` |
| `secondary.weapon.hit` |
| `secondary.weapon.crit_chance` |
| `secondary.weapon.crit_damage` |
| `secondary.upgrade` |
| `armor.upgrade` |
| `hp.base` |
| `mp.base` |
| `speed.base` |
| `hp.specialist_pct` |
| `hp.specialist` |
| `mp.specialist_pct` |
| `mp.specialist` |
| `specialist.free_points` |
| `companion.min` |
| `companion.max` |
| `companion.hit` |
| `companion.crit_chance` |
| `companion.crit_damage` |
<!-- END GENERATED: stats.schema -->

## 6. `monster.inspect`

`monster.inspect <vnum>` (gm, read-only): a monster's or NPC's data as the content holds it (`name` in `uk`, level,
race and sub-race, element, resistances, HP, MP, experience, speed, attack and defence, skills with their chances, AI
settings) and every effect slot: row, slot number, BCard, server id, values, cast type, verification and the decoded
effects. An unknown number is refused. Registered by the stats system (it reads `Monsters` at use). *Plan, "GM
commands".* Nested values without a stable shape (element, attack, decoded effects) are their debug text: an
inspection aid, not part of the API's contract.

## 7. What the stats system reads, and its reconcilers

| Part | Policy | Reconciler, per open instance (every map: `Diff::maps` is `All`) | Source |
|---|---|---|---|
| `ItemStats` | Reconcile | players wearing an item added, removed or changed | plan, reload table |
| `Shells`, `Runes`, `Cellons` | Reconcile | players wearing an item with a line of a changed option or rune | plan |
| `Skills` | Reconcile | players with a tattoo of a changed skill | plan |
| `Tattoos` | Reconcile | players with a tattoo skill whose design (before or after) changed | plan |
| `BaseStats`, `BaseSpeed` | Reconcile | players of a changed class | plan; D70 |
| `Texts`, `Cards`, `Monsters` | ReadAtUse | none: `stats.get`, `$stats` and `monster.inspect` read them at each call | plan |

A reconciler rebuilds the sheets the change reaches (a binary search of each changed ID list per worn item, line and
tattoo; no allocation) and sends what changed of their windows (§2). One checker (registered with `ItemStats`) compares
every placed player's sheet, speed and shown window with a sheet rebuilt from the version the shard runs on, from
all the live rebuild reads (items, tattoos, learned passive skills, running buffs: `Player::rebuild_into`; council P5B). Details:
`docs/spec/content/reload.md` §5.

## 7a. A game master's speed (`player.speed`)

`player.speed [<1-59>|off] [<player>]` (`$speed`, role trial-gm; `../toolkit/commands.md` §7; a word that is neither a speed nor `off` is the player, so `$speed Alice` resets Alice's, `scenarios/stats/speed_override.luau`) sets a game master
override (D175, `world::GmOverrides`): not saved, kept across map changes, gone when the player leaves the world.
While set, the rebuild (§1) makes the player's speed the override instead of the sheet's, so `cond` (sent at once by
the command, and at every join), the walk check (a `walk` announcing another speed is answered with `cond` and still checked, and shown, at the
override: [`../world/movement.md`](../world/movement.md) §2.2 step 1; council R1-14) and the `mv` the others
see all carry it; the sheet and the window shown (`sc`, `stat`) are unchanged. The checker (§7) expects the override
while set. Without a value, or `off`, the override goes and the sheet's speed comes back, with `cond`. Answers the
player, its `speed` and, while overridden, its sheet's (`own`; `null` otherwise). *Reference server: its two `speed`
commands (1 to 59, refusing 0 and above 59; `cond` to the player; without a value the custom speed off and the stats
refreshed); on the caller only there, a target is ours; its custom speed is kept on the player until cleared, ours
until it leaves the world (plan mismatch 5).*

## 8. Cost

- A rebuild of full gear allocates nothing once warm and takes about 1 µs optimised (`sheet.md` §7); measured by
  `xtask mem` and `xtask bench` (`stat_recompute_allocations`, `stat_recompute_ns`, `equip_*`; `budgets.md`).
- A reload that changes a worn item rebuilds the sheets of its wearers only; with 100 wearers on the full content the
  one-item reload stays inside `item_reload_one_ms` (`budgets.md`).

## 9. Tests

`crates/systems/stats/tests/`: the window after each kind of change (only what changed is sent; a pocket item's
change sends nothing), each reconciler's reach, the checker, `$stats`'s lines and their cut, the units, the generated
table (`schema.rs`). `scenarios/stats/`: each class naked at levels 1, 50 and 99 (`stat`, `cond`, `sc` against
`stats.get`); a full set (every source kind, a shell line's text and ID, the proc apart, `$stats` with and without a
stat, nothing for a player); each source changing the window (an item, a shell line, a conditional shell line, runes,
a tattoo, a cellon line, rarity); reloads of a worn item, a shell option, a tattoo skill and a class constant (only
the players reached get `sc`; `content.check` clean); speed from an item. The probe: every part's reconciler ran, every
client's `sc`, `stat` maxima and `cond` speed are its sheet's, and the activity runs the item commands, `stats.get`,
`stats.show` and `monster.inspect`. `scenarios/stats/speed_override` (§7a: `cond`, the walk at the override, `mv`, a
map change, the checker clean, `off`, the range, a player refused); `tests/speed.rs` (the values).

## 10. Contract changes

- `game-api`: `CharacterStats` re-exported; `EngineReads` reads `BaseSpeed` at use (the engine's speed reconciler is
  gone, D70).
- Commands: `stats.get`, `stats.show` (`$stats`), `stats.schema`, `monster.inspect`, `player.speed` (`$speed`, §7a)
  (this system); the item commands
  (`docs/spec/items/commands.md`).
- Dependency edges: `game → system-stats`; `testkit → rules` (normal, was a dev-dependency).
- `effects`: `StatId::description`, and `description` on every named vocabulary (no change of names).

## 11. Open questions

1. *Settled (council P4B, Y7):* **Current HP and MP above a lowered maximum** are cut to it. The reference server's
   `stat` generation cuts the current values to the maxima every time it is sent (an equipment change, a map change,
   ...), except in the first five seconds after the character entered; here every rebuild once the client was shown
   a window cuts them, and the world entry's join shows the stored values (a new character's MP 221 above its level-1
   maximum of 60 is shown at entry and cut at the next rebuild, as the reference server does after its five seconds).
   The cut values are saved from Phase 5 with the rest of HP and MP (task 5.6: `characters/data.md`).
2. **The player's client language.** The world keeps the client's code page, not its language (code page 1252 is
   English, German, French, Spanish and Italian alike), so `stats.get` and `$stats` default to `uk`. The lobby knows the
   client's region at login; carrying it to the world is a small change when the owner wants it.
3. **Units.** Derived from the names (§5); the catalogue lists each stat's unit, but not in the code. Wrong units
   change only the widget's labels.
4. *Settled (task 5.7).* **The proc's action** in `stats.get` is its stable name, `effects::Action`'s text:
   `apply_card(opponent)`, `restore(hp, flat, holder)`, `modify_hit(dmg.base.soft)` ([`../combat/buffs.md`](../combat/buffs.md)
   §6 lists the actions carried out).
