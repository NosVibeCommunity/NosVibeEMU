# Combat: the damage pipeline

The formula of one hit: `rules::combat::hit(&HitContext, &Constants, &mut dyn Rolls, &mut dyn Trace) -> HitOutcome`
(plan §8.3; [phase 5](../../plan/phase-5.md) "The damage pipeline", D91–D94; task 5.4). The structure is code
(`crates/rules/src/combat/`), the numbers and the open placements are content (`formula.toml`, kind `Formula`,
read at use: [`content/format.md`](../content/format.md) §2).

**Sources.** The owner's damage research (outside the repositories; its labels are kept here): *V1*, a video
walkthrough of the damage order with worked numbers read from the game; *S1*/*S2*, a 2011 guide and its 2019 repost;
*S4*, a 2024 guide ("tested every single component"); *S5*–*S11*, other guides and spot tests; *S7*, the one
measured official hit; the reference server (its pipeline is a reconstruction: behaviour, not evidence of the game);
the client's texts (`effects.md`). **The owner's decisions** (2026-12-04, research end and plan §8.6): shell S-% and
race shells before defence; the tattoo's and every 103.x attack % before defence; kinds of "all attacks +X %" multiply,
values within a kind add (R8); the hidden defence right after the crit; the range penalty and the boss reduction also
cut morale.

**Marks.** *Verified (owner)*: the owner's decision. *Verified (video)*: numbers V1 reads from the game. *Assumed*:
every other rule, until task 5.5's calculator evidence or a game check marks it `Verified(calculator)` or
`Verified(game)`. Each open placement is one switch (§4).

## 1. Structure

| File | What |
|---|---|
| `context.rs` | `HitContext`: the two sides (`Fighter`: kind, level, race, boss, element and rate, `Attack`, `Defence`, HP, counts of good and bad effects, running states, up to two `Layer`s of modifiers), the skill (`SkillUse`: kind, element, basic, combo, secondary weapon, its own decoded effects), the distance. `Layer` is a player's `StatSheet`, or a monster's shared sheet and its buff overlay (task 5.2); `Plain` is a layer of plain numbers (tests, the lab) |
| `outcome.rs` | `HitOutcome`: `Landing` (miss, normal, crit), the damage `su` shows, the HP loss, the named intermediates (`Values`: `roll`, `base`, `defence`, `physical`, `level_correction`, `morale`, `physical_after_b`, `element`, `sum`, `total`), the actions (`Actions`, at most 16, fixed) |
| `rolls.rs` | `Rolls` (`hit`, `crit`, `range`, `proc(source)`, `low_damage`): `SeededRolls` over the shard's generator, `Forced` (fixed answers; a 0 % or 100 % chance keeps its own answer), `Enumerate` (every path with its probability) |
| `trace.rs` | `Trace`: `Off` (nothing; asked once per hit), `Recorded` (every stage with its inputs, output and rounding; every modifier with its side, layer, contribution index, value, how it entered and its decode row's verification; every roll) |
| `conditions.rs` | whether an effect's `Condition` holds, from its holder's side (§3) |
| `modifiers.rs` | a side's sum of a stat or bucket for the hit (§3) |
| `procs.rs` | the hit's procs (§2.2) |
| `pipeline.rs` | the stages in order, top to bottom |
| `stages/` | each stage a small pure function of numbers with its rounding: `hit`, `crit`, `upgrade`, `base`, `defence`, `physical`, `type_b`, `element`, `type_a`, `finish` |
| `constants.rs` | `Constants` = `content::Formula` |

**Direction.** Player → monster (§2, hidden defence), monster → player (§2.17, the monster's level bonus after
everything; no hidden defence), player → player (PvP: §2.15; no level correction), monster → monster (none). PvP is
written and tested; no map allows it in Phase 5 (owner question 3, D91).

**What the context holds.** `Attack.own` and `.hit`, `.crit_chance`, `.crit_damage` and `Defence` hold every
always-on value of the side's layers (a player's: the sheet's profiles, `stats/sheet.md` §4); the pipeline adds to them
only what the hit makes count (conditional entries it meets, procs that fired, the skill's own effects). Values the
profiles do not hold (S-%, attack %, buckets, energies, morale) are summed from the layers' totals as well.

## 2. The stages, player → monster

Notation: `⌊x⌋` floor, `⌈x⌉` ceiling; percentages are integers; every product is computed in 64 bits and saturates.
"Floor" means toward negative infinity. A decrease (a negative percentage) rounds as `decrease_rounding` says
(default floor).

| # | Stage (`Step`) | Rule | Rounding | Source | Mark |
|---|---|---|---|---|---|
| 2.1 | Hit (`hit`) | Magic never misses. Melee and ranged: `100/π × atan(0.015 × gap + 2) + 50` %, at least 40 %, `gap = (hit rate + 4 × morale_a) − (dodge + 4 × morale_d)`, morale = level + `morale` stat; hit rate and dodge × (1 + `hit.pct` / `dodge.pct`). A target that cannot dodge is always hit. A miss rolls the target's `dodge` procs and ends the hit (0 damage, `su` mode 1 or 4) | hundredths of a percent, floor | every source (magic); the reference server (the curve; Q-new-1: three candidates); V1 (morale counts in hit and dodge) | Assumed |
| 2.2 | Crit (`crit`) and procs (`procs`) | No crit for magic (every source). Chance = the attack's crit chance + conditional/procced/skill `crit.chance` + the target's `crit.received_chance` (added; `crit_received_chance` switch), within 0 and `crit.max_chance`; the states `crit.always`/`crit.never` (holder) and `crit.always_received`/`crit.never_received` (target) force it. Then the procs: the attacker's on `attack` and on `basic_attack` or `attack_skill`, the skill's per-target procs (cast on the target, around, or both), the target's on `defend`, `crit_taken` (a crit), `skill_hit_taken` (a skill), `hit_by_shadow` (a shadow skill); each rolled on its own (R3), once per hit (plan §8.4); a proc that modifies the hit (`modify_hit`, or a non-passive stat or bucket row) joins that side's sums, the others become actions | percent | research §4.1 step 1; catalogue R3 | Assumed |
| 2.3 | Upgrade lead (`upgrade`) | `lead = (weapon upgrade + attack.level) − (armour upgrade + defence.level)`, a side's level 0 under `attack.level_zero` / `defence.level_zero`. `T` = `upgrade.pct[|lead|]` (last value beyond 13). Lead > 0: each end of the weapon's range `⌊end × (1 + T)⌋`; without a weapon (a monster) the whole damage. Lead < 0: the armour gains `⌊armour's own defence × T⌋` | floor per end | V1 2:26–4:29 (398–443 at +7 → 656–730); +1 to +10 every source; +11 to +13 the Act 10 patch notes; armour only: the reference server and the guides | Verified (video) for +7 and the floor; Assumed for the rest |
| 2.4 | Crit midpoint (`crit_midpoint`) and roll (`roll`) | On a crit the weapon range's least becomes `⌊(least + most) / 2⌋`, after the upgrade (`crit_midpoint` switch). The roll is uniform in `own.min + weapon.min ..= own.max + weapon.max` | floor | V1 6:58–7:27, S4 (after); the reference server (before); uniform: both servers | Assumed |
| 2.5a | Base flat (`base_flat`) | `B0` = roll + conditional, procced and skill flat attack (`attack.flat.all`, by kind, `attack.flat.weapon`) + `dmg.base.flat.ambush`, `.vs_hidden`, `.per_buff` + `⌊own magic defence × dmg.base.flat.from_magic_defence %⌋` + `⌊roll × dmg.base.flat.from_weapon_pct %⌋` | floor | research §4.1 step 5 | Assumed (the last two: their base is a guess) |
| 2.5b | S-% (`shell_pct`) | `B1 = ⌈B0 × (1 + dmg.base.s_pct)⌉`: the weapon's S-% and the race shells met by the target's race (conditional, §3) | **ceil** (`s_pct_rounding`) | owner (before defence); V1 13:11 (the one value rounded up); S4, S9 | Verified (owner) for the place; Assumed for the rounding |
| 2.5c | +15 (`plus_15`) | `B2 = B1 + base.bonus` (15), after S-% (`plus15` switch: inside the bracket per S4); a monster's base too (`monster_plus15`) | exact | every source (the +15); V1 13:00 (after S-%) | Assumed |
| 2.5d | Attack % (`attack_pct`) | `B3 = ⌊B2 × (1 + dmg.base.attack_pct.all + by kind)⌋`: the tattoo's and every 103.x | floor | owner (before defence); V1 | Verified (owner) for the place |
| 2.5e | Factors (`base_factor`) | each always-on or met `dmg.base.factor.*` entry with `Op::Multiply`: × N (N < 0 divides) | floor | research §4.1 step 5 (34.x: position a guess); catalogue §6.1 (the sign convention) | Assumed |
| 2.5f | Soft damage (`soft`) | `G = ⌊B × (1 + dmg.base.soft + the target's dmg.base.soft_received)⌋`: procced "bon" (8.x) | floor; its own multiplier (`attack_pct_and_soft`: or summed with 2.5d) | V1, S1, S4, S5, the reference server | Assumed |
| 2.6 | Defence (`defence`) | `V`: the target's defence against the kind + conditional flat defence, + the armour's gain (2.3), × (1 + `dmg.defence.pct` + by kind), × each `dmg.defence.factor.*`, × (1 − the attacker's `dmg.defence.ignore`), × (1 + `dmg.defence.shell_pct`); 0 when a `dmg.defence.nullify.*` entry (`Op::Set`, non-zero) holds; never below 0 | floor per group (decreases: `decrease_rounding`) | S1/S2 (buff group × shell group: 101 → 126 → 151); the reference server | Assumed |
| 2.7 | Physical (`physical`) | `N = max(0, G − V)` | exact | every source but one server | Assumed |
| 2.8 | Crit damage (`crit_damage`) | on a crit `N = ⌊N × (1 + max(0, crit damage + the target's dmg.physical.crit_damage_received))⌋` (a reduction subtracts; `crit_received_damage` switch: multiply) | floor | V1 6:05–8:19; S1, S4, S5, the reference server | Assumed |
| 2.9 | Hidden defence (`hidden_defence`) | player → monster: `H = level × factor` of the monster's band (×0 below 45, ×1 from 45, ×2 from 56, ×5 from 65); `N = max(0, N − H)` right after the crit (`hidden_defence` switch: from the total after type A) | exact | owner (placement); V1 5:19, 7:58 (57 → 114); S1, the reference server (bands) | Verified (owner) for the place; Verified (video) for 57 → 114; Assumed for the band edges (55, 60–69: Q-new-10) |
| 2.10 | Morale (`morale`) | `M = (level + morale)_attacker − (level + morale)_target`; a side under `morale.no_effect` counts 0, and the target's under the attacker's `morale.ignore_target` | exact | every source (level difference); S1, the reference server (buffs both sides) | Assumed |
| 2.11 | Type B (`type_b`) | on `N + M` (`morale_in_type_b`; else on `N`, `M` added after), each its own factor: × (1 + the target's `dmg.physical.taken.all` + by kind), × (1 + `combo_taken`) for a combo skill, × (1 + `range_penalty.pct`) for a ranged attack within `range_penalty.max_distance` cells (lifted by `range_penalty.off`), × (1 + the attacker's `dmg.physical.range`) | floor (decreases: `decrease_rounding`) | owner (morale inside); V1 17:45–18:09, S4; range ×0.7 at ≤ 2: S1 and the reference server | Verified (owner) for morale; Assumed for the values |
| 2.12 | Element (`element`) | only an attacker with an element (a player: a fairy), not nullified (`element.nullify.*`). `rate` = element rate + conditional `element.fairy` + `dmg.element.fairy` procs; `F = ⌊(G + 100) × rate⌋` when the skill's element is the attacker's (`element_mismatch`: else 0, energies kept); `E0` = `element.energy.<el>` + `element.energy.all` + F; `⌊E0 × adv⌋` (matrix below); `⌊× (1 − res)⌋` with `res` = the target's resistance + conditional − the attacker's `resistance.pierce.*` (0 under `resistance.nullify.*`), ≥ 100 → 0, negative amplifies; × (1 + `dmg.element.pct.all` + by element); × (1 + the target's `dmg.element.taken.*`) (`element_taken` switch: on the whole hit in type A); never below 0 | floor per step | every source but one server; V1 10:35–12:48; S7 (963) | Assumed (S7's arithmetic reproduced) |
| 2.13 | Sum (`sum`) | `T = max(0, P2 + E)` | exact | every source | Assumed |
| 2.14 | Type A (`type_a`) | each kind its own multiplier, values within a kind added: the attacker's `dmg.total.common`, `.family`, `.fairy_book`, `.catacombs`, `.vs_monster_type`, `.pve_area`, `.pvp_attack`, `.skill`, `.proc_attack`, `.tattoo_proc`, `.final_crit` (crits); the target's `.received`, `.received.below_upgrade.*` (all and the kind), `.pvp_taken` (PvP, at least −`pvp.taken_cap` %), `.final_crit_received` (crits); then the target's soft defence pool (`dmg.total.soft_defence.all` + the kind): −100 % or less → 1 | floor per kind | owner (R8); V1 13:21–16:43; S4, S10, S1's +75 %; soft defence pool: S1/S2 | Verified (owner) for R8; Assumed for the membership of each kind (catalogue §3) |
| 2.15 | PvP (`pvp`) | `⌊T × pvp.damage_pct⌋` (50 %); `su` shows it (`pvp_display`: or the whole hit, the HP losing the half) | floor | every source on PvP; S5 (display) | Assumed |
| 2.16 | Low damage (`low_damage`) | at or below `low_damage.threshold` (5): a roll in `min..=max` (1–5) | — | S1/S2, both servers (S6: threshold 0) | Assumed |
| 2.17 | Monster bonus (`monster_bonus`) | monster → player: `+ level × factor` of the monster's band (`monster_bonus`, the hidden defence's bands by default), after everything | exact | S1, S8 (outside every multiplier), the reference server | Assumed |
| 2.18 | Setters (`setter`) | the attacker's `dmg.setter.pct_max_hp` (the largest): the damage replaced by that share of the target's maximum HP (`pct_max_hp`: or added); the attacker's `dmg.setter.cap_dealt` and, on a crit, the target's `dmg.setter.crit_cap_received` (`Op::Cap`, the lowest) | floor | the reference server (replace) vs another reconstruction (add): Q-new-12 | Assumed |

**Monster → player** (research §4.2) runs the same stages: the monster's damage is its `Attack.own` (no weapon: the
lead scales it whole), no hidden defence, its element and rate from its definition, then 2.17. A monster's basic
attack carries the monster's own element (the combat system sets `SkillUse.element`), else the mismatch rule (2.12)
leaves it only its energies.

**The element matrix** (`[element].matrix`, percent; rows the attacker, columns the defender): neutral → anything
100; against neutral 130; fire ↔ water 200; light ↔ shadow 300; fire → shadow, water → light, light → fire,
shadow → water 150; otherwise 100. *Every source agrees (research §3 row 25).* Assumed.

**The `su` hit mode** (`HitOutcome::hit_mode`): 0 a hit, 1 a miss, 3 a crit; in an area 5, 4, 6. *Reference server.*

## 3. Modifiers and conditions

- **A side's sum** of a stat or bucket for the hit: each layer's always-on total; its conditional entries with
  `Op::Add` whose condition holds (× their count for "per buff/debuff" conditions); the modifiers its procs gave this
  hit; on the attacker's side, the skill's own `Stat`/`Damage` effects that are passive or cast on the target (the
  attacker's level resolves them). Factors, setters and caps (`Op::Multiply`, `Set`, `Cap`) are read apart, from the
  layers' apart and conditional lists. Entries apart with `Op::Add` (per-source chances, thresholds: R3/R4) never add.
- **Conditions** are read from the holder's side: "the target" is the other side of the hit. Implemented: attack kind,
  skill element, basic, combo, main or secondary weapon, PvE, PvP, the target's race code (race × 10 + sub-race), the
  race groups below, a boss (big monsters), the target's level against the holder's or a number, the target's and the
  holder's HP share below a threshold, the attacker's weapon upgrade below a number (a defence), holder monster or
  player, a named skill, per buff or debuff (counts on the context). **Every other condition does not hold** (areas,
  hidden and ambush states, factions, mates, specialist bars, card groups): their effects stay out of the hit until
  the system that knows them fills the context (open question 6).
- **Race groups** (*reference server*): plants, animals, "enemies" = sub-race 0, 1, 2 of races 0 (low level) and 1
  (high level); undead = race 5; small monsters = race 0, undead 5.0, spirits 6.0 and 6.2; Kovolt 2.0, Catsy 2.2,
  angel 4.0, demon 4.1. Assumed.

## 4. The switches and constants (`formula.toml`)

Each default is the owner's decision where one exists, else the research's most likely option (§4.4, §5). The lab
(task 5.5) compares candidates by flipping one line.

| Switch | Default | Other values | Source of the default | Research |
|---|---|---|---|---|
| `plus15` | `after_s_pct` | `inside_s_pct` | V1 13:00 | §4.4 row 1 |
| `s_pct_rounding` | `ceil` | `floor` | V1 13:11 | §4.4 row 2 |
| `decrease_rounding` | `floor` | `ceil` | S1, the reference server | Q-new-9 |
| `attack_pct_and_soft` | `separate` | `summed` | V1's "kinds" logic (a guess) | §4.4 row 3, Q-new-7 |
| `crit_midpoint` | `after_upgrade` | `before_upgrade` | V1 6:58, S4 | §4.4 row 7 |
| `crit_received_chance` | `add` | `multiply` | both reconstructions | Q-new-2 |
| `crit_received_damage` | `add` | `multiply` | V1 8:19, S1, the reference server | §3 row 17 |
| `hidden_defence` | `after_crit` | `at_end` | **owner** | §4.4 row 4 |
| `morale_in_type_b` | `true` | `false` | **owner** | §4.4 row 5 |
| `element_mismatch` | `energies_only` | `nothing`, `everything` | the reference server, S4 | Q-new-4 |
| `element_taken` | `element` | `total` | a guess (the client text: "element damage taken") | catalogue `98.x` |
| `pct_max_hp` | `replace` | `add` | the reference server | Q-new-12 |
| `pvp_display` | `halved` | `full` | the reference server | §6.2 |
| `monster_plus15` | `true` | `false` | the reference server | — |

| Constant | Default | Source |
|---|---|---|
| `base.bonus` | 15 | every source |
| `upgrade.pct` | 0, 10, 15, 22, 32, 43, 54, 65, 90, 120, 200, 225, 245, 300 | every source to +10; Act 10 patch notes for +11–13 |
| `hidden_defence`, `monster_bonus` | from 45 ×1, from 56 ×2, from 65 ×5 | S1, the reference server, V1 (57 → 114); S4 has ×2 to 69 (Q-new-10) |
| `element.matrix` | §2 | every source |
| `hit` | slope 0.015, offset 2, morale × 4, at least 40 % | the reference server (Q-new-1; V1 says morale × 10) |
| `crit.max_chance` | 100 | ours |
| `range_penalty` | ≤ 2 cells, −30 % | S1, the reference server (S4: −25 %; V1: < 3 cells) |
| `low_damage` | ≤ 5 → 1–5 | S1/S2, both servers |
| `pvp` | 50 %, cap 75 % | every PvP source; the client text 71.41 "max. 75 %" |

## 5. The worked examples (tests, `crates/rules/tests/combat/`)

| Example | Source | Test |
|---|---|---|
| 398–443 at +7 → 656–730 (and 671–745 with the +15) | V1 2:26–4:29 | `stages::the_upgrade_lead_raises_each_end_of_the_weapon_floored`, `pipeline::the_upgrade_example_end_to_end` |
| level 57 → hidden defence 114, and the bands' edges | V1 5:19 | `stages::hidden_defence_follows_the_level_bands`, `pipeline::hidden_defence_comes_off_the_physical_damage_after_the_crit` |
| the measured hit: 336 + 84 + 543 = 963 | S7 | `stages::element_damage_of_the_measured_hit`, `pipeline::the_measured_hit_end_to_end` |
| defence 101 → 126 → 151 | S1/S2 | `stages::defence_floors_the_buff_group_and_the_shell_group_apart` |
| §4.4's decision tests (135 vs 138, 116 vs 117, ×1.155 vs ×1.15, 63 vs 60) | research §4.4 | `stages::*` per switch |

Every stage's rounding has a boundary test (`stages.rs`); every owner placement an end-to-end test (`pipeline.rs`).

## 6. Cost

No allocation per hit with tracing off: procs and actions in fixed arrays on the stack (32 modifiers, 16 actions;
more are counted in `dropped`), the trace asked once (`Trace::enabled`) and each stage's inputs built only when it
records. Measured: `hit_pipeline_allocations` 0, `hit_pipeline_instructions` 3700 (budget 5550) on a fully geared
player against a buffed monster ([`toolkit/budgets.md`](../toolkit/budgets.md)). The arc tangent of the hit chance is
our own series (additions, multiplications, divisions), so every platform gives the same bits.

## 7. Open questions

1. **The hit chance formula** (Q-new-1): the reference server's curve with morale × 4 (default), a cubic on dodge over
   hit rate, or a linear 48 % + (H − D)/5; V1 says morale is worth 10 hit and 10 dodge per level. *Test in game:*
   hit and miss counts at three known gaps, 200 swings each.
2. **Every switch of §4** not marked owner: task 5.5's calculator sweeps (research §4.4) decide what the calculator
   reaches; the rest are in-game checks for the owner (the crit received chance with and without Paralysis; the range
   penalty at 1, 2, 3 cells; the PvP display; the band edges with a 0-defence character hit by level 55, 60, 65, 69
   monsters).
3. **Type A membership.** Which buckets form one kind (pet buffs and the common kind; family; the K5 race bonuses of
   runes and early weapons with the shell race %) is the decode table's (catalogue §3, `effects.md`); the pipeline
   multiplies the buckets it is given.
4. **Concentration** (`stats/sheet.md` question 2): no source gives it a role in the hit; unused.
5. **The flat attack from a weapon's percent** (2.5a) takes the whole roll as its base: no source says which part.
6. **Conditions the hit cannot see** (§3) hold nowhere yet: areas (tasks of later phases), hidden and ambush states,
   factions, mates, specialist bars. Their effects never count until the context carries them.
7. **States that end a hit before the formula** (invulnerable, "cannot die", "monster takes no damage") are the combat
   system's (task 5.6, `hits.md`), not the pipeline's.
8. **Charge, combo bonus, mana shield, absorb pools**: specials (task 5.7); the pipeline gives no place for stored
   damage yet (Q-new-6, Q-new-13).
