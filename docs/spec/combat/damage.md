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

**Marks.** *Verified (owner)*: the owner's decision. *Verified (video)*: numbers V1 reads from the game. *Verified
(calculator)*: the community calculator's answers explain it (§8; ranked below the game and the official patch notes).
*Assumed*: every other rule, until a game check marks it `Verified(game)`. Each open placement is one switch (§4).

## 1. Structure

| File | What |
|---|---|
| `context.rs` | `HitContext`: the two sides (`Fighter`: kind, level, race, boss, element and rate, `Attack`, `Defence`, HP, counts of good and bad effects, running states, up to two `Layer`s of modifiers, the weapon a player hits with: the other weapon's shell values are left out of its attacker sums, `../stats/sheet.md` §3.5), the skill (`SkillUse`: kind, element, basic, combo, secondary weapon, its own decoded effects), the distance. `Layer` is a player's `StatSheet`, or a monster's shared sheet and its buff overlay (task 5.2); `Plain` is a layer of plain numbers (tests, the lab) |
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
everything; no hidden defence), player → player (PvP: §2.15; no level correction), monster → monster (none).
Companions (task 6.6, D120): companion → monster (`MateToMonster`) runs the player → monster stages with the
companion's side (its morale is its level, as a player's: reference), the hidden defence behind the switch
`mate_hidden_defence` (`Assumed`); monster → companion (`MonsterToMate`) runs the monster → player stages, the
monster's level bonus included. A companion and a player never hit each other (a pair of them would be PvP's).
Condition `Mates` (BCard 104.4) holds for a companion holder only. PvP is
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
| 2.3 | Upgrade lead (`upgrade`) | `lead = (weapon upgrade + attack.level) − (armour upgrade + defence.level)`, a side's level 0 under `attack.level_zero` / `defence.level_zero`. `T` = `upgrade.pct[|lead|]` (last value beyond 13). Lead > 0: each end of the weapon's range `⌊end × (1 + T)⌋`; without a weapon (a monster) the whole damage. Lead < 0: the armour gains `⌊armour's own defence × T⌋` | floor per end | V1 2:26–4:29 (398–443 at +7 → 656–730); +1 to +10 every source; +11 the official client's item window (owner, 2026-12-06: "+220%"); +12, +13 the Act 10 patch notes; armour only: the reference server and the guides; the calculator (+1 to +13, the weapon only, floor per end) | Verified (video) for +7 and the floor; Verified (calculator) for the weapon side, +1 to +10, +12, +13; Verified (game) for +11 (220 %: the owner's reading of the official item window, 2026-12-06; the calculator agrees, §8.4); Assumed for the armour side |
| 2.4 | Crit midpoint (`crit_midpoint`) and roll (`roll`) | On a crit the weapon range's least becomes `⌊(least + most) / 2⌋`, after the upgrade (`crit_midpoint` switch). The roll is uniform in `own.min + weapon.min ..= own.max + weapon.max` | floor | V1 6:58–7:27, S4 (after); the reference server (before); uniform: both servers | Assumed |
| 2.5a | Base flat (`base_flat`) | `B0` = roll + conditional, procced and skill flat attack (`attack.flat.all`, by kind, `attack.flat.weapon`) + `dmg.base.flat.ambush`, `.vs_hidden`, `.per_buff` + `⌊own magic defence × dmg.base.flat.from_magic_defence %⌋` + `⌊roll × dmg.base.flat.from_weapon_pct %⌋` | floor | research §4.1 step 5 | Assumed (the last two: their base is a guess) |
| 2.5b | S-% (`shell_pct`) | `B1 = ⌈B0 × (1 + dmg.base.s_pct)⌉`: the weapon's S-% and the race shells met by the target's race (conditional, §3) | **ceil** (`s_pct_rounding`) | owner (before defence); V1 13:11 (the one value rounded up); S4, S9; the calculator (one bracket with the race shells, before the +15) | Verified (owner, calculator) for the place and the race shells inside; Assumed for the rounding (the calculator answers both ends, §8.3) |
| 2.5c | +15 (`plus_15`) | `B2 = B1 + base.bonus` (15), after S-% (`plus15` switch: inside the bracket per S4); a monster's base too (`monster_plus15`) | exact | every source (the +15); V1 13:00 (after S-%); the calculator (`plus15_after_s_pct`) | Verified (calculator) |
| 2.5d | Soft damage (`soft`) | `B3 = ⌊B2 × (1 + dmg.base.soft + the target's dmg.base.soft_received)⌋`: procced "bon" (8.x), **before attack %** | floor; its own multiplier (`attack_pct_and_soft`: or summed with 2.5e) | V1, S1, S4, S5, the reference server; the calculator (on the base with the +15, its own multiplier, before attack %: `base/attack_pct_and_soft_1001` and `_1014`, §8.3) | Verified (calculator) |
| 2.5e | Attack % (`attack_pct`) | `B4 = ⌊B3 × (1 + dmg.base.attack_pct.all + by kind)⌋`: the tattoo's and every 103.x | floor | owner (before defence); the calculator (after the +15 and soft damage, its own multiplier after S-%); V1 puts it before soft damage, the calculator after (§8.3) | Verified (owner, calculator) for the place |
| 2.5f | Factors (`base_factor`) | each always-on or met `dmg.base.factor.*` entry with `Op::Multiply`: `G = B4 × N` (N < 0 divides) | floor | research §4.1 step 5 (34.x: position a guess); catalogue §6.1 (the sign convention) | Assumed |
| 2.6 | Defence (`defence`) | `V`: the target's defence against the kind + conditional flat defence, + the armour's gain (2.3), × (1 + `dmg.defence.pct` + by kind), × each `dmg.defence.factor.*`, × (1 − the attacker's `dmg.defence.ignore`), × (1 + `dmg.defence.shell_pct`); 0 when a `dmg.defence.nullify.*` entry (`Op::Set`, non-zero) holds; never below 0 | floor per group (decreases: `decrease_rounding`) | S1/S2 (buff group × shell group: 101 → 126 → 151); the reference server | Assumed |
| 2.7 | Physical (`physical`) | `N = max(0, G − V)` | exact | every source but one server | Assumed |
| 2.8 | Crit damage (`crit_damage`) | on a crit `N = ⌊N × (1 + max(0, crit damage + the target's dmg.physical.crit_damage_received))⌋` (a reduction subtracts; `crit_received_damage` switch: multiply) | floor | V1 6:05–8:19; S1, S4, S5, the reference server | Assumed |
| 2.9 | Hidden defence (`hidden_defence`) | player → monster: `H = level × factor` of the monster's band (×0 below 45, ×1 from 45, ×2 from 56, ×5 from 65); `N = max(0, N − H)` right after the crit (`hidden_defence` switch: from the total after type A) | exact | owner (placement); V1 5:19, 7:58 (57 → 114); S1, the reference server (bands); the calculator (before type A) | Verified (owner, calculator) for the place; Verified (video) for 57 → 114; Assumed for the bands (§8.4) |
| 2.10 | Morale (`morale`) | `M = (level + morale)_attacker − (level + morale)_target`; a side under `morale.no_effect` counts 0 for its whole `level + morale`, and the target's under the attacker's `morale.ignore_target`; Step 0 (§2.1) reads the same two terms | exact | every source (level difference); S1, the reference server (buffs both sides) | Assumed |
| 2.11 | Type B (`type_b`) | on `N + M` (`morale_in_type_b`; else on `N`, `M` added after), each its own factor: × (1 + the target's `dmg.physical.taken.all` + by kind), × (1 + `combo_taken`) for a combo skill, × (1 + `range_penalty.pct`) for a ranged attack within `range_penalty.max_distance` cells (lifted by `range_penalty.off`), × (1 + the attacker's `dmg.physical.range`) | floor (decreases: `decrease_rounding`) | owner (morale inside); V1 17:45–18:09, S4; range ×0.7 at ≤ 2: S1 and the reference server; the calculator (×0.7 at 1 cell only, on `N + M`, the decrease rounded up) | Verified (owner, calculator) for morale; Verified (calculator) for the range penalty; Assumed for the other factors |
| 2.12 | Element (`element`) | only an attacker with an element (a player: a fairy), not nullified (`element.nullify.*`). `rate` = element rate + conditional `element.fairy` + `dmg.element.fairy` procs; `F = ⌊(G + 100) × rate⌋` when the skill's element is the attacker's (`element_mismatch`: else 0, energies kept); `E0` = `element.energy.<el>` + `element.energy.all` + F; `⌊E0 × adv⌋` (matrix below); `⌊× (1 − res)⌋` with `res` = the target's resistance + conditional − the attacker's `resistance.pierce.*` (0 under `resistance.nullify.*`), ≥ 100 → 0, negative amplifies; × (1 + `dmg.element.pct.all` + by element); × (1 + the target's `dmg.element.taken.*`) (`element_taken` switch: on the whole hit in type A); never below 0 | floor per step | every source but one server; V1 10:35–12:48; S7 (963); the calculator (fairy share of `G + 100`, energies added, fire on neutral 130, fire on water 200, a negative resistance amplifies, a mismatch keeps nothing) | Verified (calculator) for those; Assumed for the rest of the matrix and the element %s |
| 2.13 | Sum (`sum`) | `T = max(0, P2 + E)` | exact | every source | Assumed |
| 2.14 | Type A (`type_a`) | each kind its own multiplier, values within a kind added: the attacker's `dmg.total.common`, `.family`, `.fairy_book`, `.catacombs`, `.vs_monster_type`, `.pve_area`, `.pvp_attack`, `.skill`, `.proc_attack`, `.tattoo_proc`, `.final_crit` (crits); the target's `.received`, `.received.below_upgrade.*` (all and the kind), `.pvp_taken` (PvP, at least −`pvp.taken_cap` %), `.final_crit_received` (crits); then the target's soft defence pool (`dmg.total.soft_defence.all` + the kind): −100 % or less → 1 | floor per kind | owner (R8); V1 13:21–16:43; S4, S10, S1's +75 %; soft defence pool: S1/S2; the calculator (44.21 on the total after defence) | Verified (owner) for R8; Verified (calculator) for the common kind's place; Assumed for the membership of each kind (catalogue §3) |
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
  hit; on the attacker's side, the skill's own `Stat`/`Damage` effects that are passive, cast on the target, around,
  or on the caster (question 10, settled by the calculator: a skill's own attack it gives its caster counts for that
  hit; the attacker's level resolves them). Factors, setters and caps (`Op::Multiply`, `Set`, `Cap`) are read apart, from the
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
| `plus15` | `after_s_pct` | `inside_s_pct` | V1 13:00; **calculator** (§8.2) | §4.4 row 1 |
| `s_pct_rounding` | `ceil` | `floor` | V1 13:11 | §4.4 row 2 |
| `decrease_rounding` | `ceil` (was `floor`) | `floor` | **calculator**: the range penalty's decrease (§8.2); S4. For floor: S1, the reference server | Q-new-9 |
| `attack_pct_and_soft` | `separate` | `summed` | **calculator** (summed explains neither pair; their order: §8.3) | §4.4 row 3, Q-new-7 |
| `crit_midpoint` | `after_upgrade` | `before_upgrade` | V1 6:58, S4 | §4.4 row 7 |
| `crit_received_chance` | `add` | `multiply` | both reconstructions | Q-new-2 |
| `crit_received_damage` | `add` | `multiply` | V1 8:19, S1, the reference server | §3 row 17 |
| `hidden_defence` | `after_crit` | `at_end` | **owner**; **calculator** (§8.2) | §4.4 row 4 |
| `morale_in_type_b` | `true` | `false` | **owner**; **calculator** (§8.2) | §4.4 row 5 |
| `element_mismatch` | `nothing` (was `energies_only`) | `energies_only`, `everything` | **calculator** (§8.2). For energies kept: the reference server, S4 | Q-new-4 |
| `element_taken` | `element` | `total` | a guess (the client text: "element damage taken") | catalogue `98.x` |
| `pct_max_hp` | `replace` | `add` | the reference server | Q-new-12 |
| `mate_hidden_defence` (task 6.6) | `true` | `false` | plan D120 (`Assumed`: as for a player; the reference server's mate → monster hit takes the player's path) | [`../companions/combat.md`](../companions/combat.md) question 1 |
| `pvp_display` | `halved` | `full` | the reference server | §6.2 |
| `monster_plus15` | `true` | `false` | the reference server | — |

| Constant | Default | Source |
|---|---|---|
| `base.bonus` | 15 | every source |
| `upgrade.pct` | 0, 10, 15, 22, 32, 43, 54, 65, 90, 120, 200, 220, 245, 300 | every source to +10; +11 the official item window (owner, 2026-12-06), the calculator agrees; Act 10 patch notes for +12–13, the calculator agrees |
| `hidden_defence`, `monster_bonus` | from 45 ×1, from 56 ×2, from 65 ×5 | S1, the reference server, V1 (57 → 114); S4 has ×2 to 69 (Q-new-10) |
| `element.matrix` | §2 | every source |
| `hit` | slope 0.015, offset 2, morale × 4, at least 40 % | the reference server (Q-new-1; V1 says morale × 10) |
| `crit.max_chance` | 100 | ours |
| `range_penalty` | ≤ 1 cell (was 2), −30 % | **calculator** (§8.2); S1, the reference server: ≤ 2 (S4: −25 %; V1: < 3 cells) |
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
2. **The switches and constants the calculator could not settle**, and the ones where it disagrees with the order of
   the stages or with an official source: §8.3–§8.5; each has an in-game check for the owner (§8.6).
9. **The order of soft damage and attack %** (§8.3): settled. The calculator puts 8.x before 103.x
   (`base/attack_pct_and_soft_1001`, `_1014`: 1573 and 1593 seen, attack % first gives 1574 and 1594); V1 puts 103.x
   first. The pipeline follows the calculator (brain, 2026-12-06): soft damage is 2.5d, attack % 2.5e. Kept as the
   owner's in-game check 3 (§8.6).
10. *Settled (task 5.6):* **A skill's own effects cast on the caster** count for its hit (§3, §8.3 item 2): the
    calculator counts them (`element/self_cast_skill_effects_count`, 1213), so the pipeline adds a skill's `Stat` and
    `Damage` effects of cast type 0 to the attacker's sums. *Verified(calculator).*
3. **Type A membership.** Which buckets form one kind (pet buffs and the common kind; family; the K5 race bonuses of
   runes and early weapons with the shell race %) is the decode table's (catalogue §3, `effects.md`); the pipeline
   multiplies the buckets it is given.
4. **Concentration** (`stats/sheet.md` question 2): no source gives it a role in the hit; unused.
5. **The flat attack from a weapon's percent** (2.5a) takes the whole roll as its base: no source says which part.
6. **Conditions the hit cannot see** (§3) hold nowhere yet: areas (tasks of later phases), hidden and ambush states,
   factions, mates. Their effects never count until the context carries them. *Specialist bars (task 6.3):* a
   transformed player's fighter carries its bar; `by.rage` holds and scales by it, the heat, fuel, token and
   gravitation bars wait for their cards' rules ([`../specialists/skills.md`](../specialists/skills.md) §4). A
   transformed defender's element and defence levels' cuts of the damage (the reference's) are not stages yet
   ([`../specialists/points.md`](../specialists/points.md) question 5).
7. **States that end a hit before the formula** (invulnerable, "cannot die", "monster takes no damage") are the combat
   system's (task 5.6, `hits.md`), not the pipeline's.
8. **Charge, combo bonus, mana shield, absorb pools**: specials (task 5.7); the pipeline gives no place for stored
   damage yet (Q-new-6, Q-new-13).

## 8. Evidence and the damage lab

Task 5.5 (phase 5 D92–D94). The lab is `tools/damage-lab`; the evidence is `evidence/combat/<topic>/*.toml`.

### 8.1 Observations and the lab

- **An observation** is one hit we chose and what was seen of it: the attacker and the target (kind, level, attack
  without the weapon, weapon range and upgrade, defences, resistances, race, element and rate), the skill (kind,
  element, its own effects), the distance, the landing (crit or not, procs fired or not) and the least and most damage
  seen. Modifiers are written as the client stores them (`bcard = "8.11"` with its two values and cast type, or
  `shell = "damage_pct"` with its value) and decoded by `effects`, so the evidence checks the decode table's rows too.
  A monster is named by its vnum and every number the hit reads is written: no content row (`AGENTS.md` rule 3).
  Each file has one `source` (`game`, `video`, `wiki`, `calculator`) and a `reference`.
- **`damage-lab check`** replays every observation through `rules::combat` with forced landing (hit; crit and procs as
  written; a 0 % or 100 % chance keeps its own answer) and every damage roll enumerated, so the pipeline's least and
  most hit are exact. `game`, `video` and `wiki` must match exactly; a `calculator` observation passes when the
  pipeline's range lies within the calculator's (it answers `a ~ a + 1` where a hit has a fraction it does not round:
  §8.3). A missed `game` observation, or one that cannot run, fails the check; it runs in `xtask check` (`--quiet`).
  The candidates of `evidence/combat/candidates.toml` (the code's defaults with their own lines) are counted beside
  the formula in use: one per option of §4 and of research §4.4 ("plus15 inside S-%: explains 44 of 58").
- **`damage-lab eval`** (JSON observation or list in; least, most and the least hit's intermediates out),
  **`explain`** (every stage, modifier with its mark, and roll of the least hit), **`coverage`** (the rows the
  observations touch with their marks; the rows combat reads that none touches: `--all` lists them).
- **`damage-lab calc`** builds the calculator's form from an observation (monster vnum, class, level, distance,
  weapon, upgrade, skill) and its `form` table (buffs, shells, fairy), sends it with `curl` (at most one request per
  5 s), caches each answer by the form's FNV-1a hash outside the repositories (`~/.cache/nosvibe-calc`,
  `NOSVIBE_CALC_CACHE`), and with `--write` records the row it reads into the observation. Never run by CI or tests.

**The calculator** (owner, 2026-12-04: scripting allowed, slowly and cached) is a closed server-side PvE engine behind
a web form answering JSON with HTML inside: one row for the plain hit and one per proc it knows (soft damage, a
monster's own procs). It shows **no crit row** for the inputs tried (a crit rune, a crit buff, a crit-damage shell),
no hit chance, no PvP and no intermediate values. 66 requests were made (2026-12-05).

### 8.2 What the calculator settles

The attacker's attack without a weapon is the class formula's (`rules::stats::base`); the target's defences are read
from plain hits (the chicken, vnum 333: melee 18, ranged 17, magic 13), and each question is then a difference
between two hits.

| Question (research) | Answer | Evidence (`evidence/combat/`) | Change |
|---|---|---|---|
| +15 inside or after S-% (§4.4 row 1) | after | `base/` `plus15_after_s_pct` (1209; inside 1212) | none (default kept) |
| race shells with S-% (§5) | one bracket | `base/` `race_shell_inside_s_pct` | none; shell 10 `Verified(calculator)` |
| 103.x after the +15, its own multiplier after S-% | yes | `base/` `attack_pct_after_plus15`, `s_pct_then_attack_pct` | none; 103.21 `Verified(calculator)` |
| 103.x and soft: one multiplier or two (§4.4 row 3) | two | `base/` `attack_pct_and_soft_*` (summed: 1521) | none (order: §8.3) |
| hidden defence after the crit or at the end (§4.4 row 4) | before type A | `hidden_defence/` (1546 → 1700 with +10 %; at the end: 1738) | none |
| morale inside type B (§4.4 row 5) | inside | `range/` `range_distance_1_level_50` (844; outside 859) | none |
| range penalty: value and distance (§4.4 row 6) | ×0.7 at 1 cell; none at 2, 3, 4 | `range/` | `range_penalty.max_distance` 2 → 1 |
| rounding of a decrease (Q-new-9) | up (`1332 − ⌊399.6⌋ = 933`, three cases) | `range/` | `decrease_rounding` `floor` → `ceil` |
| a skill of another element than the fairy's (Q-new-4) | no element damage, energies included | `element/` `mismatch_*` | `element_mismatch` `energies_only` → `nothing` |
| the element part | `⌊(G + 100) × rate⌋` + energies, × 1.3 on neutral, × 2 fire on water, × (1 − res) with a negative resistance amplifying | `element/` | none; 3.41, 7.11, shell 18 `Verified(calculator)` |
| upgrade table, weapon side | as the table, floor per end, the weapon only | `upgrade/` | none (+11 since 220 %: §8.4) |
| type A common kind (44.21) | on the total after defence | `type_a/` | none; 44.21 `Verified(calculator)` |
| soft damage (8.11) | on the base with the +15, its own multiplier | `base/` `soft_proc_fired` | none; 8.11 `Verified(calculator)` |

`decrease_rounding` is one switch for every decrease; the evidence is the range penalty's alone. The worked examples
of research §5 are observations too (`worked/video.toml`: V1's upgrade range and 57 → 114; `worked/wiki.toml`: S7's
963).

### 8.3 Where the calculator disagrees with the pipeline's structure

Reported by `damage-lab check` as misses of `calculator` observations; a stage's order or reach is structure,
decided with the brain:

1. **Soft damage before attack %** (changed: the brain's decision, 2026-12-06). With 103.21 +35 % and an 8.11 proc of
   +15 %: B2 = 1026 gives 1573 (soft then attack %: ⌊⌊1026 × 1.15⌋ × 1.35⌋ − 18), where attack % first gives 1574;
   B2 = 1039 gives 1593, not 1594 (`base/attack_pct_and_soft_1001`, `_1014`). V1 puts 103.x first; the calculator
   the other way. The pipeline now applies soft damage first (2.5d, 2.5e) and explains both; the factors (×N, no
   observation) stay after attack %.
2. **A skill's own effects cast on the caster count.** Skill 262 stores +200 magic attack (3.41) and +150 fire energy
   (7.11) with cast type 0 (on the caster); the calculator counts both (`element/self_cast_skill_effects_count`:
   1213), as it counts skill 240's +20 ranged attack (3.31). The pipeline counts them since task 5.6 (§3; question
   10): the observation passes. The other skill observations write those effects with cast 1 so the element
   questions stay readable.
3. **S-% rounding** is not settled: where `B0 × (1 + S)` has a fraction the calculator answers both ends
   (`1210 ~ 1211` for 1213.2): `ceil` stays `Assumed`.

### 8.4 Conflicts, and what stays `Assumed`

- **+11 upgrade** (settled): the calculator gives 220 % (`upgrade/upgrade_11`, 3207), the official Act 10 patch notes
  225 %. The owner read a +11 weapon in the official client's item window (2026-12-06: "+220%"): the default is 220,
  the observation passes; the patch notes' 225 is outdated.
- **Hidden defence bands** (Q-new-10): the calculator shows a monster's defence and its hidden defence only as a
  sum. For monsters whose defence level is 1 (as the chicken's, 18), level 99 with a weapon of 1000 reads `V + H` =
  91 at level 50, 401 at 70, 485 at 85, 585 at 99, so `H` = 73, 383, 467, 567 if `V` were 18; the default bands give
  50, 350, 425, 495. Not settled: their real defences are not known.
- **Not reached by the calculator**: everything about crits (chance received, crit midpoint, crit damage received,
  the final crit kind), the hit chance, the monster bonus (monster → player), the defence groups (2.6), the other type B
  factors, type A kinds other than the common one (the pair 44.21 + the rune's "all attacks %" sums: one kind, but
  the rune option's BCard is not known), setters, PvP, the low-damage rule. They stay `Assumed`.

### 8.5 Counts

58 observations (55 calculator, 2 video, 1 wiki); the formula in use explains 58 (57 while +11 was 225 %, §8.4;
56 before a skill's self-cast effects counted, task 5.6, §8.3; 54 before soft damage
moved before attack %).

### 8.6 In-game checks for the owner

Each check: what to do, what to read, which option each result means. `damage-lab eval` gives the exact numbers of
each option for the owner's own character.

1. **Range penalty** (§8.2): an archer hits a 0-defence monster with a ranged skill at 1, 2 and 3 cells. Read the
   least damage. Lower only at 1 cell: the calculator (`max_distance = 1`); lower at 1 and 2: the guides
   (`max_distance = 2`).
2. **+11** (§8.4): done. The owner read a +11 weapon's item window in the official client (2026-12-06: "+220%").
3. **Soft damage before or after attack %** (§8.3): with a 103.x attack buff (a wing or a tattoo) and a soft-damage
   proc, note the damage of hits where the proc fires; the two orders differ by 1 on most bases: `damage-lab eval` with
   the observation `base/attack_pct_and_soft_1001` gives both.
4. **A skill's self-cast effects** (§8.3): a mage hits a chicken with fireball and with the basic attack, same weapon.
   Fireball deals about its +200 more (plus 150 fire energy × 1.3 with a fire fairy): they count; else they do not.
5. **Element on a mismatch** (§8.2): a neutral skill with a fire fairy and fire energy (shell) on a neutral monster.
   No element damage at all: `nothing`; the energy × 1.3 added: `energies_only`.
6. **S-% rounding**: a weapon with S-% where (attack + weapon) × (1 + S) has a fraction; the least damage on a
   chicken is the rounded-up or the rounded-down value (they differ by 1).
7. **Crit chance received** (Q-new-2): a 20 % crit weapon against a monster with and without Paralysis (+50 % crit
   received): about 70 % crits: added; about 30 %: multiplied. 200 hits each.
8. **Crit midpoint**: a weapon with an odd range at +7 on a 0-defence monster; the least crit damage tells whether the
   midpoint is taken after the upgrade (default) or before.
9. **Hidden defence bands** (Q-new-10): a 0-defence character hit by monsters of level 55, 60, 65 and 69; the least
   damage minus the monster's least attack is the bonus: × 1, 2 or 5 of the level per band.
10. **Hit chance** (§7.1): hit and miss counts at three known gaps, 200 swings each.
11. **PvP display**: one arena hit; compare the `su` number with the HP lost.
