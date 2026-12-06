# Combat: effects and the decode table

How raw game data becomes the one effect model: BCards (from items, buff cards, skills, skill upgrades, tattoos,
monsters and carved runes), shell lines and cellon lines. Code: `crates/effects`. The design is [phase 4](../../plan/phase-4.md)
("Effects", D60, D61) and [plan](../../plan.md) §8.1; Phase 5 runs the effects (activation, procs, states, specials,
the damage pipeline).

Sources: **catalogue** (the owner's BCard catalogue, 2026-12-04: research outside the repositories, its section in
brackets), **client** (the client's BCard table: types, sub-types, value formats), **reference server** (its loaders,
its trigger dispatch, its audit of every used BCard), **owner** (decisions of 2026-12-04), **ours** (a choice of this
repository, with its reason). Rules nothing settles are open questions (§7). The tables after §7 are generated from
the code (`cargo run -p effects --example catalogue`; `-- --check` and a test fail when this file is stale): edit the
code, not them.

## 1. The model

- An **effect** (`effects::Effect`) is what it does (`EffectKind`: a stat, a damage bucket, a proc with its chance and
  action, a state, a special, or inert), when it acts (`Activation`: passive, for one cast, once on apply, every
  interval, or on a trigger event), when it counts (`Condition`), how sources combine (`Stacking`), how sure the rule
  is (`Verification`: verified with its evidence, assumed, unknown), its typed numbers (`Args`: amount, chance, card,
  skill, monster, race, raid, level, threshold, limit, stacks, count, cells, seconds, group, param) and its origin
  (the raw slot, for the client's text and the trace). *Plan §8.1; the args are ours: actions carry no numbers, so
  one action covers every sub-type that does the same thing with other values.*
- **Values** (`Value`) are flat, × level or level ÷ value, resolved when the effect becomes active: with the caster's
  level for a buff, the holder's for an item, a passive or a skill. A decrease is a negative value; the stored sign
  never reaches a value (§2). *Catalogue §0; reference server.*
- **Vocabularies** are closed enums with stable names: `StatId` (every stat of catalogue §2 and what shells and
  cellons add; a group and a dormant mark each), `Bucket` (every stage and type-A kind of catalogue §3, with its
  `Stage`), `StateFlag`, `TriggerEvent`, `Condition`, `Action` and its parts, `SpecialId`, `MonsterHook` (Phase 5's
  AI), `BossScript` (Phase 10's raids), `RunePower`. Their names are a contract of the stats API (`stats.schema`).
- **Dormant stats** (D61): fishing, cooking, pet trainer, specialist points, raid and Miniland gains are stats like
  any other, summed and shown, read by no system yet. *Owner, 2026-12-04: "they are still stats on the character".*
- **Conditional effects**: an effect whose condition is not `none` never enters a sheet total; the sheet keeps it
  apart and the pipeline filters it by the hit's context (target race, area, PvP, a card held, an HP threshold, a
  scaling by debuffs, heat, tokens, ...). *Owner, 2026-12-04 (conditional bonuses apart).*

## 2. Raw slots and server ids

1. A raw slot (`RawBCard`) is the sub-type (`type.n`, both from 1), the two values with the client's sign (the stored
   numbers ÷ 4) and the scale of each. The client's table has 132 types, five sub-types each, a sixth on type 85 the
   client never reads, one on type 132: 657 sub-types. *Client; catalogue (summary).*
2. A stored number splits into its value, `|floor(stored ÷ 4)|` with the stored sign, and its scale, the remainder
   with the stored sign: 0 flat, 1, −1 and −3 × level, 2 and −2 level ÷ value; a remainder of 3 has no scale
   (`Scale::split_stored`). Each value scales on its own. *Reference server loaders; catalogue §0.*
3. The sign of the first value selects the **server id**: `type.n1` for 0 or more, `type.n2` for a negative value,
   1,314 in all. The decoder keys on the server id and never derives `x2` as "minus `x1`": the client shows the
   sub-type's negative text for `x2`, and it often means something else (44.2 attack % / defence %, 107.5 dodge % /
   hit rate %, 121.3 water energy / all resistances, 10.5 damage to / damage from, 25.1 apply / remove a card, ...).
   *Catalogue §0, §4.1; D60.*
4. Values are magnitudes: the row decides the sign of the meaning (`-amount` in the table: the amount as a decrease).
   Where a sub-type has no negative text of its own (the client shows the positive one), `x2` decodes as `x1`.
   *Catalogue §1 (texts), ours.*
5. A value the row types as a card, skill, monster, race or raid must be a whole number that fits its id and must not
   scale; otherwise the slot is refused (`DecodeError::BadReference`) and so is the content. A sub-type outside the
   client's table cannot be written (`BCardId::new`). *Catalogue §2.1 R4; D60.*
6. Decoding happens at content load and reload, never per hit. *Plan §8.1.*

## 3. Rows and containers

1. **One row per server id**, as code: `effects/src/decode/bcard/t<first>_<last>.rs`, in table order, built with one
   line each (meaning, value fields, when, party, condition, stacking, verification, a second effect). A test checks
   that each of the 1,314 ids has exactly one row at its own position. Moving a bonus to another bucket or kind is one
   line. *D60.*
2. **When** a row acts depends on its container (`Container`) and its `When`:
   - `held`: passive on a worn item, a running buff card, a tattoo or a carved rune; for the cast on a skill or skill
     upgrade (`Cast` with the target its cast type names: 0 caster, 1 target, 2 the caster when hit, 3 every target
     around, 4 target and caster); on use for a consumable; on a monster by slot (below). *Catalogue §4.2.*
   - `by container`: as `held`, but on a worn item or tattoo the slot's cast type decides: 0 is a passive part of the
     item; 1 and 2 run on hits, on attack for the main and secondary weapon, the specialist card and the weapon skin,
     on defence for the armour, the costume suit, the wings and the hat (`WornSide`); on other slots 1 runs on attack
     and 2 on defence (assumed, §7). On a buff card at its start, or every interval when the slot has one.
     *Reference server trigger dispatch; catalogue §0, §4.2.*
   - `every 1.5 s`: the area auras 104.2 (damage) and 104.5 (cards), both signs, act every 1.5 s while held (a worn
     item, a running buff card, a tattoo, a carved rune), whatever interval the slot stores (card 1482 stores none and
     applies card 1483 around it); `Activation::Every { ms: 1500 }`. *Their client texts ("every 1.5 seconds"); the
     reference server's card loader gives these four ids a tick period of 1.5 s over the stored interval.*
   - a trigger event: sub-types that name their trigger (on hit, when hit, on kill, on dodge, on death, ...) fire on it
     whatever the container. *Reference server ("self-describing triggers"); catalogue §1.*
   - Monsters: odd `basic_effects` slots act when the monster attacks, even slots when it is attacked; `card_effects`
     slot 1 on its first attack, the others when it dies; `mode_effects` when its mode starts. *Catalogue §0.*
3. **Who an action lands on**: the row's own party, or, for rows marked `+ cast` (the card procs 25.1, 30.3, 30.4 and
   the heal of 77.4), the slot's cast type: 0 and 2 the holder, 1 the opponent of the hit, 3 everyone around, 4 the
   target and the holder. *Reference server trigger dispatch and cast types.*
4. **Two effects per slot** where one sub-type means two things: 33.5 (max HP % and max MP %), 58.5 (damage taken by a
   monster holder, a morph for a player holder), 90.2, 90.4, 127.4 (two areas, each its own value), 90.3 (PvP attack
   and speed in Rainbow Battle), 97.5 (attack % and defence % per debuff, or per buff for `x2`). *Catalogue §1, §2.5.*
5. **Stacking** (catalogue §2.1): stats and buckets add (R2) unless a value names an id, a threshold, a level or a
   stack limit, which stay per source (R4); procs, specials and counters keep one entry per source (R3, R6); states
   are set; values that replace (6.5, 37.3, 2.x) never add. Caps (R5) and per-(de)buff scaling (R7) are applied by
   Phase 5 when the total is read; kinds of "all attacks +X %" are separate buckets that multiply (R8, owner).
6. **Verification**: `verified (reference)` where the reference server's handling was found right by its audit or
   fixed after it; `verified (owner)` for the owner's placement decisions (103.x before defence; shell S-% and race
   shells); `verified (calculator)` for rows the community damage calculator's answers settle (phase 5 D94: their
   observations in `evidence/combat/`, the switches they settle in [`damage.md`](damage.md) §8); `assumed` for everything else (read from the client's text and the data: unused ids, ids the audit found
   wrong, partial or untested); `unknown` where no source says what the sub-type does. *Catalogue §1 (reference
   status), owner.*
7. **Unknown and inert**: a sub-type no source explains (61.1, 63.2, 74.2) decodes to an inert effect marked unknown
   and is counted in the coverage report, never refused. Markers (scroll markers, a text whose effect is another
   row's), client-only visuals and empty sub-types decode inert too. *Plan §8.1; D60.*

## 4. Shells and cellons

Shell and cellon options are not BCards: each has its own code and client text (`ShellOption`: 96 codes, weapon
1–50 and armour 51–96; `CellonOption`: 6 codes). `decode::shell` and `decode::cellon` map a line (option, value) to
one effect, passive while the item is worn or a proc on the hit its rule names. The content's option kinds
(`ShellOptionId`, `CellonOptionId`, task 4.2) name these codes; the card a bleeding shell inflicts is server data
(`upgrades/shells.toml`), so the effect names the debuff (`ShellDebuff`), not a card. The shell S-% and the race
shells go to `dmg.base.s_pct`, on the base attack before defence (*owner, 2026-12-04*); every other placement is
assumed. Carved runes and tattoos are BCards (rune powers 105.x, 106.x, 116.x, 117.x exist only in the server's rune
data, which stores the power's card as the second value: those rows type it as a card, both signs, so content refuses
a power naming a missing card). Shell options 86 and 87 dodge in PvP only (client texts 2910 "Dodge magic attacks in
PvP" and 2911 "Dodge all attacks in PvP"; the reference server's dodge check adds them to the PvP dodge chance only):
86 is `dodge.pvp.magic` beside the melee and ranged options 84 and 85, 87 `dodge.guaranteed_chance` under the `pvp`
condition, never in the always-on total. *Catalogue §1, §5; reference server option lists and dodge check.*

## 5. The coverage report

`effects::Coverage` counts the uses of each server id and of each shell and cellon option, in table order, and
classes each used id: **decoded** (a stat, bucket, proc, state or special a planned system reads), **dormant** (a
dormant stat), **inert** (markers, visuals, empty), **unknown**. Reports of several files merge. `content.status`
and `importer check` print it (task 4.2, 4.3); the nightly full-content check prints it for the owner's client.
*Plan §8.1; D60.*

## 6. Where the table differs from the catalogue

The table follows the catalogue's kind, stat and bucket for every sub-type, with these differences (`x1` rows; the
counts per kind are in the generated tables):

1. **70 "special" sub-types are procs with generic actions**, as catalogue §6.3 proposes ("most fold into a handful
   of generic actions"): forced movements (`move`), summons (`summon`), resource bars (`resource`), reflects
   (`reflect`), monster AI hooks (`monster_hook`) and boss scripts (`boss_script`), each with its trigger. What is
   left as `special` is catalogue §6.3's own-code list and the effects of systems outside combat that do something
   rather than add a stat (fullness, pet taming, fishing spot). Hence 264 proc and 42 special `x1` rows against the
   catalogue's 194 and 112.
2. **20.5 `x1` is inert**: its text is an editor note ("do not use this part"); `x2` is the proc.
3. **110.2 is a monster AI hook**, not inert: the Beast King's AI reads it.
4. **Variants of a stat under a condition are the stat with a condition**, not a stat of their own: crit chance
   against a race (24.2), of a skill (70.5), by heat (74.4), while a card is active (118.4) are `crit.chance` with
   their conditions; the same for crit received from a skill (53.5), MP cost while a card is active (121.2), range and
   radius by heat (119.2, 119.3). The catalogue's own names for them describe the same thing.
5. **Damage modifiers by area, race or monster type are one bucket per kind with a condition**:
   `dmg.total.vs_monster_type` (K5) with `target.race`, `target.angel`, `target.kovolt`, ...; `dmg.total.pve_area`
   with `area.act8`, `area.sealed_vessels`, ...; `dmg.total.received` for the defender side.
6. **33.5** adds to `hp.max.pct` and `mp.max.pct` (two effects) instead of a combined stat; **44.2** feeds
   `dmg.total.common` (`x1`) and `dmg.defence.pct` (`x2`); the tattoo loa procs (109.1–109.4) have their own bucket
   `dmg.total.tattoo_proc`; the elemental "damage taken" procs (98.x, 107.2) and the soft defence (11.x) are procs
   that modify the hit's bucket.
7. **37.3 `x2`** (fixed-hit monsters: each hit taken removes f % of the holder's max HP) is a proc on defence that
   takes HP, not a damage setter.
8. **What a row must not drop** (council P4A): an argument, a condition, a count or a cadence the source has.
   - HP-scaled chances: 97.1 rolls a chance of the holder's current (`x1`) or missing (`x2`) HP share times its first
     value (`apply_card_by_hp(pct_current | pct_missing)`, the first value a factor; skill 650's 97.12 has no chance
     at full HP: the reference server's missing-HP chance). Checked alike: 23.1, 34.5, 56.3, 57.3, 73.4, 108.2, 110.5
     (each keeps its HP basis or its `by.missing_hp` condition).
   - Exclusions: 77.4 `x2` heals every receiver but the caster (`target.not_caster`; the reference server's heal
     handler skips the caster). No other sub-type's source excludes the caster.
   - Counts: 104.3 `x2` summons two (`summon(two)`; the reference server summons two for it). 26.3, 26.4 keep their
     count field; 48.2 its count.
   - Cadences: 104.2 and 104.5 tick every 1.5 s (§3). 23.4 `x2` (Bind, "every 2 s") takes the card's stored interval
     (card 99 stores 1: 2 × 1 s), so it stays `by container`.
   - Counted next-hit specials: 128.5 `x2` makes the holder's next attacks hit (`hit_next`), `x1` dodges the next ones
     (`dodge_next`); 36.1 and 58.4 keep their stored values.
   - `x2` rows that are another mechanic have their own special: 23.5 (`food_pool.mp`), 55.1 and 61.4
     (`ends.after_damage`: after an amount of damage taken, not a number of hits), 62.5 (`target_debuff_level`), 131.3
     (`stored_damage.dealt_on_expiry`).
   - `x2` rows that are a named variant or the undoing of `x1`, read by their own code in Phase 5 from the origin's
     sign (no stat, bucket or proc of the sheet differs): 17.2 (halved, unused), 27.2, 30.1, 41.1, 59.4, 68.1 (back to
     normal or removed), 43.1, 58.4, 65.4 (the Iceberg Warning! store), 75.1 (without turning), 79.1 (participant 2),
     82.4, 87.5, 89.1 (Haetae stance), 121.5 (per tick on a card), 126.3 (hardcore tokens included); 81.4 `x2` is the
     same with other cards. Question 32.

## 7. Open questions

Each is decoded as written in its row (`assumed` unless stated) until a source settles it.

1. 2.4: card 449 stores 50 for "magic defence is nullified": full, 50 % or a 50 % chance. (Catalogue §6.1.)
2. 6.5: a fixed crit chance replaces the normal chance (decoded so) or adds to it.
3. 16.3 `x2`: three cards store 1; decoded as "the close-range penalty applies again".
4. 34.x `x2` and 35.x `x2`: a divided attack or defence divides by 1 + n or by n.
5. 45.x `x1`: the debuff amplifier is relative or additive; how the resistance entries of several sources combine
   for one incoming debuff (sum of matching chances or the best).
6. 65.1 `x2`, 65.2: the Team Arena cards' values (100, 30–50) match no text; 65.1 `x2` is decoded unknown values.
7. 66.2: how much the attacker's attack-strengthening buffs are reduced.
8. 75.3–75.5: the unit of "effect duration +X".
9. 77.5: a bonus text on a bad card (probably damage taken from ultimates); decoded as the text says.
10. 92.2: a card value of 0: never or always.
11. 94.x: a percent of the resistance or resistance points.
12. 121.4: 700 on card 1491 for "% of max MP".
13. 129.3: values 5 and 15 on a card whose text uses none.
14. 46.1 `x2`: the values 7 and 20/100 on phantom teleports.
15. 59.1, 59.2: no client text; decoded as a summon with a chance (the reference server's audit reading).
16. 61.1, 63.2, 74.2: no client text, no meaning: unknown.
17. K3 (enhanced fairy, Act 10 passive book): which BCards feed it; `dmg.total.fairy_book` exists with none.
18. Value formats 7 and 8 are inferred from the data (cards from the first value; a raid from the first value).
19. The sub-race names of format 5 (race × 10 + sub-race): where the client keeps them.
20. 44.1 and 101.3 (the same English text): one stat (decoded so) or two kinds.
21. K5 membership: whether the early weapons' 24.1 and the titles' 99.x and 100.x join `dmg.total.vs_monster_type`
    with the runes and costumes, or the shell S-% bracket.
22. 98.x: the elemental damage taken scales the whole hit or the element part only.
23. 84.1 (two defence-ignore procs) and 5.4 (crit received): additive or multiplicative.
24. 37.3 `x1`: the %-of-max-HP hit replaces the hit or adds to it.
25. 17.4 `x2` and 81.3 `x2`: the 80 % cooldown cap combined or per sub-type, and the minimum cooldown.
26. 71.4 `x1` and 128.1 `x2`: one shared 75 % cap.
27. The card interval's unit: the reference server ticks every 2 × interval seconds; `Activation::Periodic` keeps the
    stored interval. *Applied by task 5.7* (`world::MS_PER_INTERVAL`, [`buffs.md`](buffs.md) §3: the first tick on
    the first map tick after the card landed, then every period); still to check in game with one bleeding card
    (`buffs.md` question 7).
28. A worn item's proc with cast type 0 (decoded passive while worn), and cast types 1 and 2 on slots the reference
    server runs no hit triggers for (jewellery, gloves, boots, mask, fairy: decoded by the cast type's side).
29. Cast type 5 (one use in the data): no source; the target is unknown and the party the row's own.
30. Unused `x2` rows of sub-types without a negative text of their own decode as their `x1`: no data checks it.
31. Shell options: every placement but the S-% and the race shells is assumed, in particular 17 (anti magic disorder
    decoded as concentration), 33 (decoded as job experience), 42 (a chance of +15 % PvP damage), 44–47 (percent
    pierce decoded as resistance pierce), 89–92 (chances to ignore an element in PvP), 88 (MP protected in PvP), 93–95 (absorbed damage decoded as
    damage received −%). Whether the bleeding and blackout values are chances.
32. The `x2` variants of §6.8's last list: whether any of them should become its own special before Phase 5 reads
    them (they keep the sign in `Origin::BCard`).
32. Cellon options: whether the official game has options beyond the reference server's six.
33. The content format (task 4.2) writes one `scale` per slot; the client scales each value on its own. A slot whose
    second value scales needs a second scale in the format.

## 8. Generated tables

<!-- generated by `cargo run -p effects --example catalogue`: begin -->
### Counts

| Kind | `x1` rows | `x2` rows | All |
|---|---:|---:|---:|
| stat | 151 | 154 | 305 |
| damage | 125 | 121 | 246 |
| proc | 264 | 266 | 530 |
| state | 60 | 60 | 120 |
| special | 42 | 42 | 84 |
| inert | 15 | 14 | 29 |
| **all** | 657 | 657 | 1314 |

| Verification | Rows |
|---|---:|
| verified (reference) | 460 |
| verified (owner) | 7 |
| verified (game) | 0 |
| verified (calculator) | 5 |
| assumed | 836 |
| unknown | 6 |

| Coverage class | Rows |
|---|---:|
| decoded | 1253 |
| dormant | 32 |
| inert | 23 |
| unknown | 6 |

### Stats

| Stat | Group | Dormant |
|---|---|---|
| `attack.flat.all` | offence |  |
| `attack.flat.melee` | offence |  |
| `attack.flat.ranged` | offence |  |
| `attack.flat.magic` | offence |  |
| `attack.flat.weapon` | offence |  |
| `attack.level` | offence |  |
| `hit.flat.all` | offence |  |
| `hit.flat.melee` | offence |  |
| `hit.flat.ranged` | offence |  |
| `hit.pct` | offence |  |
| `hit.guaranteed_chance` | offence |  |
| `concentration.flat` | offence |  |
| `concentration.pct` | offence |  |
| `crit.chance` | offence |  |
| `crit.fixed_chance` | offence |  |
| `attack.range` | offence |  |
| `aoe.radius` | offence |  |
| `aoe.radius_pct` | offence |  |
| `ambush.range` | offence |  |
| `cooldown.pct` | offence |  |
| `cooldown.magic_pct` | offence |  |
| `mp_cost.pct` | offence |  |
| `effect_duration.pct` | offence |  |
| `effect_duration.melee` | offence |  |
| `effect_duration.ranged` | offence |  |
| `effect_duration.magic` | offence |  |
| `attack_speed.pct` | offence |  |
| `basic_attack.cooldown` | offence |  |
| `defence.flat.all` | defence |  |
| `defence.flat.melee` | defence |  |
| `defence.flat.ranged` | defence |  |
| `defence.flat.magic` | defence |  |
| `defence.level` | defence |  |
| `dodge.flat.all` | defence |  |
| `dodge.flat.melee` | defence |  |
| `dodge.flat.ranged` | defence |  |
| `dodge.pct` | defence |  |
| `dodge.guaranteed_chance` | defence |  |
| `dodge.chance_by_missing_hp` | defence |  |
| `crit.received_chance` | defence |  |
| `crit.received_chance_snipe` | defence |  |
| `crit.received_damage_flat_defence` | defence |  |
| `morale` | defence |  |
| `morale.factor` | defence |  |
| `forced_move_resist` | defence |  |
| `debuff_resist.all` | defence |  |
| `debuff_resist.general` | defence |  |
| `debuff_resist.magic` | defence |  |
| `debuff_resist.poison` | defence |  |
| `debuff_resist.disease` | defence |  |
| `debuff_resist.per_own_buff` | defence |  |
| `buff_resist.card` | defence |  |
| `immune.buff_group` | defence |  |
| `debuff_reflect_chance` | defence |  |
| `enemy_attack_buffs.reduced` | defence |  |
| `shell_resist.minor_bleeding` | defence |  |
| `shell_resist.bleeding` | defence |  |
| `shell_resist.all_bleeding` | defence |  |
| `shell_resist.stun` | defence |  |
| `shell_resist.all_stun` | defence |  |
| `shell_resist.paralysis` | defence |  |
| `shell_resist.freeze` | defence |  |
| `shell_resist.blind` | defence |  |
| `shell_resist.slow` | defence |  |
| `shell_resist.armour_break` | defence |  |
| `shell_resist.shock` | defence |  |
| `shell_resist.poison_paralysis` | defence |  |
| `shell_resist.all` | defence |  |
| `element.energy.fire` | element |  |
| `element.energy.water` | element |  |
| `element.energy.light` | element |  |
| `element.energy.shadow` | element |  |
| `element.energy.all` | element |  |
| `element.fairy` | element |  |
| `resistance.fire` | element |  |
| `resistance.water` | element |  |
| `resistance.light` | element |  |
| `resistance.shadow` | element |  |
| `resistance.all` | element |  |
| `resistance.pct.all` | element |  |
| `resistance.pct.fire` | element |  |
| `resistance.pct.water` | element |  |
| `resistance.pct.light` | element |  |
| `resistance.pct.shadow` | element |  |
| `resistance.pierce.all` | element |  |
| `resistance.pierce.fire` | element |  |
| `resistance.pierce.water` | element |  |
| `resistance.pierce.light` | element |  |
| `resistance.pierce.shadow` | element |  |
| `hp.max.flat` | vitals |  |
| `mp.max.flat` | vitals |  |
| `hp.max.pct` | vitals |  |
| `mp.max.pct` | vitals |  |
| `hp.regen.flat` | vitals |  |
| `mp.regen.flat` | vitals |  |
| `hp.regen.pct` | vitals |  |
| `mp.regen.pct` | vitals |  |
| `hp.regen.rest` | vitals |  |
| `mp.regen.rest` | vitals |  |
| `hp.regen.defending` | vitals |  |
| `recovery_item.pct` | vitals |  |
| `additional_hp.pct` | vitals |  |
| `additional_mp.pct` | vitals |  |
| `additional_hp.max_pct` | vitals |  |
| `move.speed.flat` | vitals |  |
| `move.speed.pct` | vitals |  |
| `move.speed.hidden` | vitals |  |
| `see_hidden.radius` | vitals |  |
| `see_hidden.nearby` | vitals |  |
| `gain.xp` | gains |  |
| `gain.job_xp` | gains |  |
| `gain.combat_and_job_xp` | gains |  |
| `gain.champion_xp` | gains |  |
| `loss.champion_xp_on_death` | gains |  |
| `gain.gold` | gains |  |
| `drop.double_chance` | gains |  |
| `drop.none_chance` | gains |  |
| `gain.reputation` | gains |  |
| `loss.reputation_on_death` | gains |  |
| `loss.dignity_on_death` | gains |  |
| `gain.fairy_xp` | gains |  |
| `raid.extra_token_chance` | gains | yes |
| `raid.extra_box_chance` | gains | yes |
| `miniland.production_cost_pct` | gains | yes |
| `miniland.production_chance_pct` | gains | yes |
| `fishing.catch` | gains | yes |
| `fishing.line_break` | gains | yes |
| `fishing.bait_save` | gains | yes |
| `fishing.extra_fish` | gains | yes |
| `fishing.rare_fish` | gains | yes |
| `gain.fishing_xp` | gains | yes |
| `gain.cooking_xp` | gains | yes |
| `cooking.great_success` | gains | yes |
| `cooking.extra_ingredients` | gains | yes |
| `cooking.extra_meal` | gains | yes |
| `cooking.spice_save` | gains | yes |
| `gain.pet_training_xp` | gains | yes |
| `pet.extra_essence_chance` | gains | yes |
| `gain.pet_trainer_sp_xp` | gains | yes |
| `sp_points.all` | specialist |  |
| `sp_points.attack` | specialist |  |
| `sp_points.defence` | specialist |  |
| `sp_points.element` | specialist |  |
| `sp_points.hpmp` | specialist |  |
| `squad.attack` | companions |  |
| `squad.defence` | companions |  |
| `hero_summon.chance` | companions |  |
| `hero_summon.attack_pct` | companions |  |
| `resistance.pvp.all` | pvp |  |
| `dodge.pvp_pct` | pvp |  |
| `dodge.pvp.melee` | pvp |  |
| `dodge.pvp.ranged` | pvp |  |
| `dodge.pvp.magic` | pvp |  |

### Buckets

| Bucket | Stage |
|---|---|
| `dmg.base.flat.ambush` | base_flat |
| `dmg.base.flat.vs_hidden` | base_flat |
| `dmg.base.flat.per_buff` | base_flat |
| `dmg.base.flat.from_magic_defence` | base_flat |
| `dmg.base.flat.from_weapon_pct` | base_flat |
| `dmg.base.s_pct` | shell_pct |
| `dmg.base.attack_pct.all` | attack_pct |
| `dmg.base.attack_pct.melee` | attack_pct |
| `dmg.base.attack_pct.ranged` | attack_pct |
| `dmg.base.attack_pct.magic` | attack_pct |
| `dmg.base.factor.all` | base_factor |
| `dmg.base.factor.melee` | base_factor |
| `dmg.base.factor.ranged` | base_factor |
| `dmg.base.factor.magic` | base_factor |
| `dmg.base.soft` | soft |
| `dmg.base.soft_received` | soft |
| `dmg.defence.pct` | defence |
| `dmg.defence.pct.melee` | defence |
| `dmg.defence.pct.ranged` | defence |
| `dmg.defence.pct.magic` | defence |
| `dmg.defence.shell_pct` | defence |
| `dmg.defence.factor.all` | defence |
| `dmg.defence.factor.melee` | defence |
| `dmg.defence.factor.ranged` | defence |
| `dmg.defence.factor.magic` | defence |
| `dmg.defence.ignore` | defence |
| `dmg.defence.nullify.all` | defence |
| `dmg.defence.nullify.melee` | defence |
| `dmg.defence.nullify.ranged` | defence |
| `dmg.defence.nullify.magic` | defence |
| `dmg.physical.crit_damage` | crit |
| `dmg.physical.crit_damage_received` | crit |
| `dmg.physical.taken.all` | type_b |
| `dmg.physical.taken.melee` | type_b |
| `dmg.physical.taken.ranged` | type_b |
| `dmg.physical.taken.magic` | type_b |
| `dmg.physical.combo_taken` | type_b |
| `dmg.physical.range` | type_b |
| `dmg.element.fairy` | element |
| `dmg.element.pct.fire` | element |
| `dmg.element.pct.water` | element |
| `dmg.element.pct.light` | element |
| `dmg.element.pct.shadow` | element |
| `dmg.element.pct.all` | element |
| `dmg.element.taken.all` | element |
| `dmg.element.taken.fire` | element |
| `dmg.element.taken.water` | element |
| `dmg.element.taken.light` | element |
| `dmg.element.taken.shadow` | element |
| `dmg.total.common` | type_a |
| `dmg.total.family` | type_a |
| `dmg.total.fairy_book` | type_a |
| `dmg.total.catacombs` | type_a |
| `dmg.total.vs_monster_type` | type_a |
| `dmg.total.pve_area` | type_a |
| `dmg.total.pvp_attack` | type_a |
| `dmg.total.skill` | type_a |
| `dmg.total.proc_attack` | type_a |
| `dmg.total.tattoo_proc` | type_a |
| `dmg.total.received` | type_a |
| `dmg.total.received.below_upgrade.all` | type_a |
| `dmg.total.received.below_upgrade.melee` | type_a |
| `dmg.total.received.below_upgrade.ranged` | type_a |
| `dmg.total.received.below_upgrade.magic` | type_a |
| `dmg.total.pvp_taken` | type_a |
| `dmg.total.soft_defence.all` | type_a |
| `dmg.total.soft_defence.melee` | type_a |
| `dmg.total.soft_defence.ranged` | type_a |
| `dmg.total.soft_defence.magic` | type_a |
| `dmg.total.final_crit` | type_a |
| `dmg.total.final_crit_received` | type_a |
| `dmg.setter.pct_max_hp` | setter |
| `dmg.setter.cap_dealt` | setter |
| `dmg.setter.crit_cap_received` | setter |
| `dmg.dot.taken_per_debuff` | dot |

### States

`cannot_attack`, `cannot_attack.melee`, `cannot_attack.ranged`, `cannot_attack.magic`, `cannot_attack.timed`, `attack_fails_on_miss`, `cannot_dodge`, `crit.always`, `crit.never`, `crit.always_received`, `crit.never_received`, `range_penalty.off`, `range_penalty.on`, `morale.no_effect`, `morale.ignore_target`, `cast_fails`, `cannot_move`, `confused_movement`, `move.speed.max`, `immune.special`, `pvp_enabled`, `cooldown.unaffected`, `monster_group_friendly`, `attack.level_zero`, `defence.level_zero`, `hp.no_loss`, `hp.no_recovery`, `mp.no_cost`, `mp.no_recovery`, `hp_mp.no_loss`, `hp_mp.no_recovery`, `cannot_use_items`, `cannot_die`, `cannot_kill`, `invulnerable`, `harmless`, `hidden`, `hidden.persistent`, `hidden.except_near`, `hidden.vanish`, `hidden.ambush`, `sees_hidden`, `monster.no_damage`, `monster.direct_damage`, `monster.notice_only_when_attacked`, `element.nullify.all`, `element.nullify.fire`, `element.nullify.water`, `element.nullify.light`, `element.nullify.shadow`, `resistance.nullify.all`, `resistance.nullify.fire`, `resistance.nullify.water`, `resistance.nullify.light`, `resistance.nullify.shadow`, `frozen_eternal`, `cannot_receive_buffs`, `cannot_use_buffs`, `basic_attack_only`, `enlightenment`, `unlock.full_moon_skills`, `unlock.lotus_skills`, `unlock.ultimate_skills`, `skill.requires_card`, `skill.no_heat_skills`, `skill.requires_tokens`, `skills_locked.gravitation`, `skills_locked.anti_gravitation`, `token_mode`, `armour_pierced`, `armour_pierced.thorough`, `dies_on_action`, `no_xp`, `attack_element.shadow`, `attack_element.light`

### Trigger events

`attack`, `defend`, `basic_attack`, `attack_skill`, `cast`, `cast_interrupted`, `mp_spent`, `mp_zero`, `skill_hit_taken`, `crit_taken`, `dodge`, `block`, `debuff_received`, `hit_by_shadow`, `after_ambush`, `after_snipe`, `kill`, `death`, `killed_by_player`, `mate_death`, `all_mates_down`, `first_attack`, `mode_start`, `equip`

### Conditions

`none`, `attack.melee`, `attack.ranged`, `attack.magic`, `attack.fire`, `attack.water`, `attack.light`, `attack.shadow`, `attack.magic_or_ranged_skill`, `attack.basic`, `attack.combo`, `weapon.main`, `weapon.secondary`, `pve`, `pvp`, `target.race`, `target.plant`, `target.animal`, `target.enemy`, `target.undead`, `target.small_monster`, `target.big_monster`, `target.low_level_plant`, `target.low_level_animal`, `target.low_level_monster`, `target.low_level_spirit`, `target.low_level_undead`, `target.kovolt`, `target.catsy`, `target.angel`, `target.demon`, `target.high_level_dragon`, `target.level_at_least_own`, `target.level_above`, `target.level_below`, `target.hp_below`, `target.hidden`, `target.pierced`, `target.knocked_down`, `target.normal`, `faction.angel`, `faction.demon`, `from_hiding`, `from_hidden`, `from_sun_wolf`, `attacker.upgrade_below`, `holder.hp_below`, `holder.has_card`, `holder.hidden`, `holder.monster`, `holder.player`, `target.not_caster`, `holder.spirit`, `holder.no_spirit`, `holder.shadow_fairy`, `holder.high_heating`, `sun_wolf.hp_above`, `after_mate_kill`, `mates`, `skill`, `skill.ultimate`, `skill.gravitation`, `skill.anti_gravitation`, `skill.fury_or_frenzy`, `area.act8`, `area.act9`, `area.act10`, `area.land_of_death`, `area.sealed_vessels`, `area.glacernon`, `area.glacernon_normal`, `area.celestial_lair`, `area.catacombs`, `area.rainbow_battle`, `area.team_arena`, `area.raids`, `area.raid`, `area.hardcore_raids`, `area.nezarun_raids`, `per.debuff_on_holder`, `per.buff_on_holder`, `per.debuff_on_target`, `per.buff_on_target`, `by.missing_hp`, `by.distance`, `per.attack`, `per.crit`, `per.sync_level`, `by.rage`, `by.heat`, `by.fuel`, `by.tokens`, `by.grav`

### Specials

`absorb_pool`, `magic_armour_pool`, `food_pool`, `food_pool.mp`, `mana_shield`, `sacrifice.share`, `sacrifice.share_more`, `sacrifice.link`, `morph`, `bear_form`, `stance`, `mark_of_the_moon`, `mark_of_the_full_moon`, `bound_by_full_moon`, `sun_wolf.extend_debuff`, `sun_wolf.shield`, `sun_wolf.resurrect`, `falcon.follow`, `falcon.lowest_hp`, `bomb`, `fire_mines`, `stage_card`, `follow_up_skill`, `attack_all_in_view`, `meteor_count`, `return_to_miniland`, `volcano.fire_skills`, `life_and_death`, `quest_summon`, `gibberish`, `bone_drake`, `charge`, `absorb_as_charge`, `stored_damage.next_skill`, `stored_damage.store`, `stored_damage.on_expiry`, `stored_damage.dealt_on_expiry`, `interrupt_cast`, `capture_pet`, `tame_pet`, `minigame.sheep`, `minigame.acorn`, `teleport_fishing_spot`, `arena.flinch`, `arena.camera`, `ends.on_damage`, `ends.after_hits`, `ends.after_damage`, `ends.after_player_hits`, `ends.after_attacks`, `block_debuffs`, `free_casts`, `dodge_next`, `hit_next`, `duration_on_daze`, `speed_ramp`, `target_effect_level`, `target_debuff_level`, `reveal_hidden`, `item_gift`, `fullness`, `fullness_random`, `holy_breath`, `transform_target`, `fuel.heal`, `fuel.from_max_mp`, `rage.heal`, `heal_to_damage`, `damage_to_heal`, `ignore_block`, `mates.attack`, `mates.defence`, `evade_buff`, `fish_size`, `protect_mp`

### The decode table

One row per server id. *Values*: what the first / second stored values are (`-amount`: the amount as a decrease). *When*: `held` (passive while worn, running or held; for the cast on a skill; on use for a consumable; by slot on a monster), `by container` (also by the slot's cast type and side on a worn item or tattoo, at the start or every interval on a buff card), `every 1.5 s` (an aura's own cadence while held, whatever the stored interval), or the event it always fires on; `+ cast` when the slot's cast type picks who the action lands on. A second effect of the same slot follows `+`.

| Id | Fmt | Kind | Target | Values | When | Condition | Stacking | Verification |
|---|---:|---|---|---|---|---|---|---|
| 1.11 | 0 | state | `cannot_attack` | - / - | held |  | max | verified (reference) |
| 1.12 | 0 | state | `cannot_attack` | - / - | held |  | max | assumed |
| 1.21 | 0 | state | `cannot_attack.melee` | - / - | held |  | max | assumed |
| 1.22 | 0 | state | `cannot_attack.melee` | - / - | held |  | max | assumed |
| 1.31 | 0 | state | `cannot_attack.ranged` | - / - | held |  | max | assumed |
| 1.32 | 0 | state | `cannot_attack.ranged` | - / - | held |  | max | assumed |
| 1.41 | 0 | state | `cannot_attack.magic` | - / - | held |  | max | assumed |
| 1.42 | 0 | state | `cannot_attack.magic` | - / - | held |  | max | assumed |
| 1.51 | 0 | state | `attack_fails_on_miss` | - / - | held |  | max | assumed |
| 1.52 | 0 | state | `attack_fails_on_miss` | - / - | held |  | max | assumed |
| 2.11 | 0 | damage | `dmg.defence.nullify.all` (set) | amount / - | held |  | max | verified (reference) |
| 2.12 | 0 | damage | `dmg.defence.nullify.all` (set) | amount / - | held |  | max | assumed |
| 2.21 | 0 | damage | `dmg.defence.nullify.melee` (set) | amount / - | held |  | max | verified (reference) |
| 2.22 | 0 | damage | `dmg.defence.nullify.melee` (set) | amount / - | held |  | max | assumed |
| 2.31 | 0 | damage | `dmg.defence.nullify.ranged` (set) | amount / - | held |  | max | verified (reference) |
| 2.32 | 0 | damage | `dmg.defence.nullify.ranged` (set) | amount / - | held |  | max | assumed |
| 2.41 | 0 | damage | `dmg.defence.nullify.magic` (set) | amount / - | held |  | max | assumed |
| 2.42 | 0 | damage | `dmg.defence.nullify.magic` (set) | amount / - | held |  | max | assumed |
| 2.51 | 0 | state | `cannot_dodge` | - / - | held |  | max | verified (reference) |
| 2.52 | 0 | state | `cannot_dodge` | - / - | held |  | max | assumed |
| 3.11 | 1 | stat | `attack.flat.all` | amount / - | held |  | sum | verified (reference) |
| 3.12 | 1 | stat | `attack.flat.all` | -amount / - | held |  | sum | verified (reference) |
| 3.21 | 1 | stat | `attack.flat.melee` | amount / - | held |  | sum | assumed |
| 3.22 | 1 | stat | `attack.flat.melee` | -amount / - | held |  | sum | assumed |
| 3.31 | 1 | stat | `attack.flat.ranged` | amount / - | held |  | sum | assumed |
| 3.32 | 1 | stat | `attack.flat.ranged` | -amount / - | held |  | sum | assumed |
| 3.41 | 1 | stat | `attack.flat.magic` | amount / - | held |  | sum | verified (calculator) |
| 3.42 | 1 | stat | `attack.flat.magic` | -amount / - | held |  | sum | assumed |
| 3.51 | 1 | stat | `attack.level` | amount / - | held |  | sum | verified (reference) |
| 3.52 | 1 | stat | `attack.level` | -amount / - | held |  | sum | verified (reference) |
| 4.11 | 1 | stat | `hit.flat.all` | amount / - | held |  | sum | verified (reference) |
| 4.12 | 1 | stat | `hit.flat.all` | -amount / - | held |  | sum | verified (reference) |
| 4.21 | 1 | stat | `hit.flat.melee` | amount / - | held |  | sum | verified (reference) |
| 4.22 | 1 | stat | `hit.flat.melee` | -amount / - | held |  | sum | assumed |
| 4.31 | 1 | stat | `hit.flat.ranged` | amount / - | held |  | sum | verified (reference) |
| 4.32 | 1 | stat | `hit.flat.ranged` | -amount / - | held |  | sum | assumed |
| 4.41 | 1 | stat | `concentration.flat` | amount / - | held |  | sum | verified (reference) |
| 4.42 | 1 | stat | `concentration.flat` | -amount / - | held |  | sum | verified (reference) |
| 4.51 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | pve | sum | verified (reference) |
| 4.52 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | pve | sum | assumed |
| 5.11 | 1 | stat | `crit.chance` | amount / - | held |  | sum | verified (reference) |
| 5.12 | 1 | stat | `crit.chance` | -amount / - | held |  | sum | verified (reference) |
| 5.21 | 1 | damage | `dmg.physical.crit_damage` | amount / - | held |  | sum | verified (reference) |
| 5.22 | 1 | damage | `dmg.physical.crit_damage` | -amount / - | held |  | sum | verified (reference) |
| 5.31 | 2 | proc | `modify_hit(dmg.total.proc_attack)` | chance / amount | attack |  | unique_per_source | verified (reference) |
| 5.32 | 2 | proc | `modify_hit(dmg.total.proc_attack)` | chance / -amount | attack |  | unique_per_source | verified (reference) |
| 5.41 | 1 | stat | `crit.received_chance` | amount / - | held |  | sum | verified (reference) |
| 5.42 | 1 | stat | `crit.received_chance` | -amount / - | held |  | sum | verified (reference) |
| 5.51 | 1 | damage | `dmg.physical.crit_damage_received` | amount / - | held |  | sum | verified (reference) |
| 5.52 | 1 | damage | `dmg.physical.crit_damage_received` | -amount / - | held |  | sum | verified (reference) |
| 6.11 | 0 | state | `crit.always` | - / - | held |  | max | verified (reference) |
| 6.12 | 0 | state | `crit.always` | - / - | held |  | max | assumed |
| 6.21 | 0 | state | `crit.never` | - / - | held |  | max | verified (reference) |
| 6.22 | 0 | state | `crit.never` | - / - | held |  | max | assumed |
| 6.31 | 0 | state | `crit.always_received` | - / - | held |  | max | verified (reference) |
| 6.32 | 0 | state | `crit.always_received` | - / - | held |  | max | assumed |
| 6.41 | 0 | state | `crit.never_received` | - / - | held |  | max | verified (reference) |
| 6.42 | 0 | state | `crit.never_received` | - / - | held |  | max | assumed |
| 6.51 | 1 | stat | `crit.fixed_chance` (set) | amount / - | held |  | override | assumed |
| 6.52 | 1 | stat | `crit.received_chance` (set) | amount / - | held |  | override | assumed |
| 7.11 | 1 | stat | `element.energy.fire` | amount / - | held |  | sum | verified (calculator) |
| 7.12 | 1 | stat | `element.energy.fire` | -amount / - | held |  | sum | assumed |
| 7.21 | 1 | stat | `element.energy.water` | amount / - | held |  | sum | verified (reference) |
| 7.22 | 1 | stat | `element.energy.water` | -amount / - | held |  | sum | verified (reference) |
| 7.31 | 1 | stat | `element.energy.light` | amount / - | held |  | sum | verified (reference) |
| 7.32 | 1 | stat | `element.energy.light` | -amount / - | held |  | sum | verified (reference) |
| 7.41 | 1 | stat | `element.energy.shadow` | amount / - | held |  | sum | verified (reference) |
| 7.42 | 1 | stat | `element.energy.shadow` | -amount / - | held |  | sum | verified (reference) |
| 7.51 | 1 | stat | `element.energy.all` | amount / - | held |  | sum | verified (reference) |
| 7.52 | 1 | stat | `element.energy.all` | -amount / - | held |  | sum | verified (reference) |
| 8.11 | 2 | proc | `modify_hit(dmg.base.soft)` | chance / amount | attack |  | unique_per_source | verified (calculator) |
| 8.12 | 2 | proc | `modify_hit(dmg.base.soft)` | chance / -amount | attack |  | unique_per_source | verified (reference) |
| 8.21 | 1 | stat | `element.energy.fire` | amount / - | held |  | sum | verified (reference) |
| 8.22 | 1 | stat | `element.energy.fire` | -amount / - | held |  | sum | assumed |
| 8.31 | 1 | stat | `element.energy.water` | amount / - | held |  | sum | assumed |
| 8.32 | 1 | stat | `element.energy.water` | -amount / - | held |  | sum | assumed |
| 8.41 | 1 | stat | `element.energy.light` | amount / - | held |  | sum | assumed |
| 8.42 | 1 | stat | `element.energy.light` | -amount / - | held |  | sum | assumed |
| 8.51 | 1 | stat | `element.energy.shadow` | amount / - | held |  | sum | verified (reference) |
| 8.52 | 1 | stat | `element.energy.shadow` | -amount / - | held |  | sum | assumed |
| 9.11 | 1 | stat | `defence.flat.all` | amount / - | held |  | sum | verified (reference) |
| 9.12 | 1 | stat | `defence.flat.all` | -amount / - | held |  | sum | verified (reference) |
| 9.21 | 1 | stat | `defence.flat.melee` | amount / - | held |  | sum | verified (reference) |
| 9.22 | 1 | stat | `defence.flat.melee` | -amount / - | held |  | sum | verified (reference) |
| 9.31 | 1 | stat | `defence.flat.ranged` | amount / - | held |  | sum | verified (reference) |
| 9.32 | 1 | stat | `defence.flat.ranged` | -amount / - | held |  | sum | verified (reference) |
| 9.41 | 1 | stat | `defence.flat.magic` | amount / - | held |  | sum | verified (reference) |
| 9.42 | 1 | stat | `defence.flat.magic` | -amount / - | held |  | sum | verified (reference) |
| 9.51 | 1 | stat | `defence.level` | amount / - | held |  | sum | verified (reference) |
| 9.52 | 1 | stat | `defence.level` | -amount / - | held |  | sum | verified (reference) |
| 10.11 | 1 | stat | `dodge.flat.all` | amount / - | held |  | sum | verified (reference) |
| 10.12 | 1 | stat | `dodge.flat.all` | -amount / - | held |  | sum | verified (reference) |
| 10.21 | 1 | stat | `dodge.flat.melee` | amount / - | held |  | sum | assumed |
| 10.22 | 1 | stat | `dodge.flat.melee` | -amount / - | held |  | sum | assumed |
| 10.31 | 1 | stat | `dodge.flat.ranged` | amount / - | held |  | sum | assumed |
| 10.32 | 1 | stat | `dodge.flat.ranged` | -amount / - | held |  | sum | assumed |
| 10.41 | 1 | damage | `dmg.defence.pct` | amount / - | held |  | sum | verified (reference) |
| 10.42 | 1 | damage | `dmg.defence.pct` | -amount / - | held |  | sum | verified (reference) |
| 10.51 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.act8 | sum | verified (reference) |
| 10.52 | 1 | damage | `dmg.total.received` | -amount / - | held | area.act8 | sum | verified (reference) |
| 11.11 | 2 | proc | `modify_hit(dmg.total.soft_defence.all)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 11.12 | 2 | proc | `modify_hit(dmg.total.soft_defence.all)` | chance / -amount | defend |  | unique_per_source | verified (reference) |
| 11.21 | 2 | proc | `modify_hit(dmg.total.soft_defence.melee)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 11.22 | 2 | proc | `modify_hit(dmg.total.soft_defence.melee)` | chance / -amount | defend |  | unique_per_source | verified (reference) |
| 11.31 | 2 | proc | `modify_hit(dmg.total.soft_defence.ranged)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 11.32 | 2 | proc | `modify_hit(dmg.total.soft_defence.ranged)` | chance / -amount | defend |  | unique_per_source | verified (reference) |
| 11.41 | 2 | proc | `modify_hit(dmg.total.soft_defence.magic)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 11.42 | 2 | proc | `modify_hit(dmg.total.soft_defence.magic)` | chance / -amount | defend |  | unique_per_source | verified (reference) |
| 11.51 | 2 | damage | `dmg.total.final_crit_received` | -amount / stacks | held | per.crit | unique_per_source | verified (reference) |
| 11.52 | 2 | damage | `dmg.total.final_crit_received` | -amount / stacks | held | per.crit | unique_per_source | assumed |
| 12.11 | 2 | damage | `dmg.total.received.below_upgrade.all` | threshold / amount | held | attacker.upgrade_below | unique_per_source | assumed |
| 12.12 | 2 | damage | `dmg.total.received.below_upgrade.all` | threshold / -amount | held | attacker.upgrade_below | unique_per_source | assumed |
| 12.21 | 2 | damage | `dmg.total.received.below_upgrade.melee` | threshold / amount | held | attacker.upgrade_below | unique_per_source | assumed |
| 12.22 | 2 | damage | `dmg.total.received.below_upgrade.melee` | threshold / -amount | held | attacker.upgrade_below | unique_per_source | assumed |
| 12.31 | 2 | damage | `dmg.total.received.below_upgrade.ranged` | threshold / amount | held | attacker.upgrade_below | unique_per_source | assumed |
| 12.32 | 2 | damage | `dmg.total.received.below_upgrade.ranged` | threshold / -amount | held | attacker.upgrade_below | unique_per_source | assumed |
| 12.41 | 2 | damage | `dmg.total.received.below_upgrade.magic` | threshold / amount | held | attacker.upgrade_below | unique_per_source | assumed |
| 12.42 | 2 | damage | `dmg.total.received.below_upgrade.magic` | threshold / -amount | held | attacker.upgrade_below | unique_per_source | assumed |
| 12.51 | 1 | special | `absorb_pool` | limit / card | held |  | unique_per_source | verified (reference) |
| 12.52 | 1 | special | `absorb_pool` | limit / card | held |  | unique_per_source | assumed |
| 13.11 | 1 | stat | `resistance.all` | amount / - | held |  | sum | verified (reference) |
| 13.12 | 1 | stat | `resistance.all` | -amount / - | held |  | sum | verified (reference) |
| 13.21 | 1 | stat | `resistance.fire` | amount / - | held |  | sum | verified (reference) |
| 13.22 | 1 | stat | `resistance.fire` | -amount / - | held |  | sum | verified (reference) |
| 13.31 | 1 | stat | `resistance.water` | amount / - | held |  | sum | verified (reference) |
| 13.32 | 1 | stat | `resistance.water` | -amount / - | held |  | sum | verified (reference) |
| 13.41 | 1 | stat | `resistance.light` | amount / - | held |  | sum | verified (reference) |
| 13.42 | 1 | stat | `resistance.light` | -amount / - | held |  | sum | verified (reference) |
| 13.51 | 1 | stat | `resistance.shadow` | amount / - | held |  | sum | verified (reference) |
| 13.52 | 1 | stat | `resistance.shadow` | -amount / - | held |  | sum | verified (reference) |
| 14.11 | 1 | stat | `resistance.pierce.all` | -amount / - | held |  | sum | assumed |
| 14.12 | 1 | stat | `resistance.pierce.all` | amount / - | held |  | sum | verified (reference) |
| 14.21 | 1 | stat | `resistance.pierce.fire` | -amount / - | held |  | sum | assumed |
| 14.22 | 1 | stat | `resistance.pierce.fire` | amount / - | held |  | sum | verified (reference) |
| 14.31 | 1 | stat | `resistance.pierce.water` | -amount / - | held |  | sum | assumed |
| 14.32 | 1 | stat | `resistance.pierce.water` | amount / - | held |  | sum | verified (reference) |
| 14.41 | 1 | stat | `resistance.pierce.light` | -amount / - | held |  | sum | verified (reference) |
| 14.42 | 1 | stat | `resistance.pierce.light` | amount / - | held |  | sum | verified (reference) |
| 14.51 | 1 | stat | `resistance.pierce.shadow` | -amount / - | held |  | sum | verified (reference) |
| 14.52 | 1 | stat | `resistance.pierce.shadow` | amount / - | held |  | sum | verified (reference) |
| 15.11 | 1 | damage | `dmg.physical.taken.all` | amount / - | held |  | sum | verified (reference) |
| 15.12 | 1 | damage | `dmg.physical.taken.all` | -amount / - | held |  | sum | verified (reference) |
| 15.21 | 1 | damage | `dmg.physical.taken.melee` | amount / - | held |  | sum | verified (reference) |
| 15.22 | 1 | damage | `dmg.physical.taken.melee` | -amount / - | held |  | sum | verified (reference) |
| 15.31 | 1 | damage | `dmg.physical.taken.ranged` | amount / - | held |  | sum | verified (reference) |
| 15.32 | 1 | damage | `dmg.physical.taken.ranged` | -amount / - | held |  | sum | verified (reference) |
| 15.41 | 1 | damage | `dmg.physical.taken.magic` | amount / - | held |  | sum | verified (reference) |
| 15.42 | 1 | damage | `dmg.physical.taken.magic` | -amount / - | held |  | sum | verified (reference) |
| 15.51 | 2 | proc | `restore(hp, pct_max, holder)` | amount / stacks | defend |  | unique_per_source | verified (reference) |
| 15.52 | 2 | proc | `restore(mp, pct_max, holder)` | amount / stacks | defend |  | unique_per_source | verified (reference) |
| 16.11 | 1 | stat | `hit.guaranteed_chance` | amount / - | held |  | unique_per_source | assumed |
| 16.12 | 1 | stat | `hit.guaranteed_chance` | amount / - | held |  | unique_per_source | assumed |
| 16.21 | 1 | stat | `dodge.guaranteed_chance` | amount / - | held |  | unique_per_source | assumed |
| 16.22 | 1 | stat | `dodge.guaranteed_chance` | amount / - | held |  | unique_per_source | assumed |
| 16.31 | 0 | state | `range_penalty.off` | - / - | held |  | max | verified (reference) |
| 16.32 | 0 | state | `range_penalty.on` | - / - | held |  | max | assumed |
| 16.41 | 0 | damage | `dmg.physical.range` | - / - | held | by.distance | sum | assumed |
| 16.42 | 0 | damage | `dmg.physical.range` | - / - | held | by.distance | sum | assumed |
| 16.51 | 1 | damage | `dmg.element.fairy` | amount / - | held | per.debuff_on_target | sum | verified (reference) |
| 16.52 | 1 | damage | `dmg.element.fairy` | -amount / - | held | per.debuff_on_target | sum | assumed |
| 17.11 | 1 | stat | `morale` | amount / - | held |  | sum | verified (reference) |
| 17.12 | 1 | stat | `morale` | -amount / - | held |  | sum | verified (reference) |
| 17.21 | 0 | stat | `morale.factor` (multiply) | param / - | held |  | sum | assumed |
| 17.22 | 0 | stat | `morale.factor` (multiply) | param / - | held |  | sum | assumed |
| 17.31 | 0 | state | `morale.no_effect` | - / - | held |  | max | assumed |
| 17.32 | 0 | state | `morale.no_effect` | - / - | held |  | max | assumed |
| 17.41 | 1 | stat | `cooldown.pct` | amount / - | held |  | sum | verified (reference) |
| 17.42 | 1 | stat | `cooldown.pct` | -amount / - | held |  | sum | assumed |
| 17.51 | 0 | state | `morale.ignore_target` | - / - | held |  | max | assumed |
| 17.52 | 0 | state | `morale.ignore_target` | - / - | held |  | max | assumed |
| 18.11 | 1 | stat | `effect_duration.pct` | amount / - | held |  | sum | verified (reference) |
| 18.12 | 1 | stat | `effect_duration.pct` | -amount / - | held |  | sum | assumed |
| 18.21 | 1 | stat | `mp_cost.pct` | amount / - | held |  | sum | verified (reference) |
| 18.22 | 1 | stat | `mp_cost.pct` | -amount / - | held |  | sum | verified (reference) |
| 18.31 | 1 | stat | `attack_speed.pct` | amount / - | held |  | sum | assumed |
| 18.32 | 1 | stat | `attack_speed.pct` | -amount / - | held |  | sum | assumed |
| 18.41 | 0 | state | `cast_fails` | - / - | held |  | max | assumed |
| 18.42 | 0 | state | `cast_fails` | - / - | held |  | max | assumed |
| 18.51 | 0 | special | `interrupt_cast` | - / - | by container |  | unique_per_source | verified (reference) |
| 18.52 | 0 | special | `interrupt_cast` | - / - | by container |  | unique_per_source | assumed |
| 19.11 | 0 | state | `cannot_move` | - / - | held |  | max | verified (reference) |
| 19.12 | 0 | state | `cannot_move` | - / - | held |  | max | assumed |
| 19.21 | 1 | stat | `move.speed.pct` | amount / - | held |  | sum | verified (reference) |
| 19.22 | 1 | stat | `move.speed.pct` | -amount / - | held |  | sum | verified (reference) |
| 19.31 | 1 | stat | `move.speed.hidden` | amount / - | held | holder.hidden | sum | verified (reference) |
| 19.32 | 1 | stat | `move.speed.hidden` | -amount / - | held | holder.hidden | sum | assumed |
| 19.41 | 1 | stat | `move.speed.flat` | amount / - | held |  | sum | verified (reference) |
| 19.42 | 1 | stat | `move.speed.flat` | -amount / - | held |  | sum | verified (reference) |
| 19.51 | 0 | state | `move.speed.max` | - / - | held |  | max | assumed |
| 19.52 | 0 | state | `move.speed.max` | - / - | held |  | max | assumed |
| 20.11 | 1 | proc | `restore(hp, pct_of_damage, holder)` | amount / - | attack |  | unique_per_source | verified (reference) |
| 20.12 | 1 | proc | `restore(hp, pct_of_damage, holder)` | -amount / - | attack |  | unique_per_source | verified (reference) |
| 20.21 | 1 | proc | `restore(mp, pct_of_damage, holder)` | amount / - | attack |  | unique_per_source | verified (reference) |
| 20.22 | 1 | proc | `restore(mp, pct_of_damage, holder)` | -amount / - | attack |  | unique_per_source | assumed |
| 20.31 | 1 | proc | `restore(hp, pct_of_damage, opponent)` | amount / - | defend |  | unique_per_source | verified (reference) |
| 20.32 | 1 | proc | `restore(hp, pct_of_damage, opponent)` | -amount / - | defend |  | unique_per_source | assumed |
| 20.41 | 1 | proc | `restore(mp, pct_of_damage, opponent)` | amount / - | defend |  | unique_per_source | verified (reference) |
| 20.42 | 1 | proc | `restore(mp, pct_of_damage, opponent)` | -amount / - | defend |  | unique_per_source | verified (reference) |
| 20.51 | 2 | inert | marker | - / - | held |  | unique_per_source | assumed |
| 20.52 | 2 | proc | `restore(mp, pct_current, holder)` | chance / -amount | by container |  | unique_per_source | verified (reference) |
| 21.11 | 2 | proc | `convert(mp, hp)` | amount / param | by container |  | unique_per_source | assumed |
| 21.12 | 2 | proc | `convert(mp, hp)` | amount / param | by container |  | unique_per_source | assumed |
| 21.21 | 2 | proc | `convert(hp, mp)` | amount / param | by container |  | unique_per_source | assumed |
| 21.22 | 2 | proc | `convert(hp, mp)` | amount / param | by container |  | unique_per_source | assumed |
| 21.31 | 2 | proc | `restore(hp, flat, opponent)` | chance / amount | attack |  | unique_per_source | assumed |
| 21.32 | 2 | proc | `drain(hp, flat)` | chance / amount | attack |  | unique_per_source | verified (reference) |
| 21.41 | 2 | proc | `restore(mp, flat, opponent)` | chance / amount | by container |  | unique_per_source | assumed |
| 21.42 | 2 | proc | `drain(mp, flat)` | chance / amount | by container |  | unique_per_source | verified (reference) |
| 21.51 | 1 | proc | `convert(mp, hp)` | amount / - | attack |  | unique_per_source | assumed |
| 21.52 | 1 | proc | `convert(hp, mp)` | amount / - | attack |  | unique_per_source | verified (reference) |
| 22.11 | 1 | proc | `restore(hp, flat, holder)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 22.12 | 1 | proc | `restore(hp, flat, holder)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 22.21 | 1 | proc | `restore(mp, flat, holder)` | amount / - | by container |  | unique_per_source | assumed |
| 22.22 | 1 | proc | `restore(mp, flat, holder)` | -amount / - | by container |  | unique_per_source | assumed |
| 22.31 | 1 | proc | `restore(hp, flat, holder)` | amount / - | cast |  | unique_per_source | assumed |
| 22.32 | 1 | proc | `restore(hp, flat, holder)` | -amount / - | cast |  | unique_per_source | assumed |
| 22.41 | 1 | proc | `restore(hp, flat, holder)` | amount / - | cast_interrupted |  | unique_per_source | assumed |
| 22.42 | 1 | proc | `restore(hp, flat, holder)` | -amount / - | cast_interrupted |  | unique_per_source | assumed |
| 22.51 | 1 | proc | `restore(hp, pct_of_mp_spent, holder)` | amount / - | mp_spent |  | unique_per_source | verified (reference) |
| 22.52 | 1 | proc | `restore(hp, pct_of_mp_spent, holder)` | -amount / - | mp_spent |  | unique_per_source | verified (reference) |
| 23.11 | 1 | proc | `restore(hp, pct_missing, holder)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 23.12 | 1 | proc | `restore(hp, pct_current, holder)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 23.21 | 1 | proc | `restore(mp, pct_missing, holder)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 23.22 | 1 | proc | `restore(mp, pct_current, holder)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 23.31 | 1 | proc | `restore(hp, flat, holder)` | amount / - | by container |  | unique_per_source | assumed |
| 23.32 | 1 | proc | `restore(hp, flat, holder)` | -amount / - | by container |  | unique_per_source | assumed |
| 23.41 | 1 | proc | `restore(mp, flat, holder)` | amount / - | by container |  | unique_per_source | assumed |
| 23.42 | 1 | proc | `restore(mp, flat, holder)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 23.51 | 2 | special | `food_pool` | amount / limit | held |  | unique_per_source | verified (reference) |
| 23.52 | 2 | special | `food_pool.mp` | amount / limit | held |  | unique_per_source | verified (reference) |
| 24.11 | 5 | damage | `dmg.total.vs_monster_type` | race / amount | held | target.race | unique_per_source | assumed |
| 24.12 | 5 | damage | `dmg.total.received` | race / -amount | held | target.race | unique_per_source | assumed |
| 24.21 | 5 | stat | `crit.chance` | race / amount | held | target.race | unique_per_source | assumed |
| 24.22 | 5 | stat | `crit.received_chance` | race / -amount | held | target.race | unique_per_source | assumed |
| 24.31 | 4 | stat | `buff_resist.card` | amount / card | held |  | unique_per_source | verified (reference) |
| 24.32 | 4 | stat | `buff_resist.card` | amount / card | held |  | unique_per_source | assumed |
| 24.41 | 1 | damage | `dmg.total.pvp_attack` | amount / - | held | pvp | sum | assumed |
| 24.42 | 1 | damage | `dmg.total.pvp_attack` | -amount / - | held | pvp | sum | assumed |
| 24.51 | 2 | proc | `cleanse(good, opponent)` | chance / level | attack |  | unique_per_source | verified (reference) |
| 24.52 | 2 | proc | `cleanse(bad, holder)` | chance / level | by container |  | unique_per_source | verified (reference) |
| 25.11 | 4 | proc | `apply_card(holder)` | chance / card | by container + cast |  | unique_per_source | assumed |
| 25.12 | 4 | proc | `remove_card(holder)` | chance / card | by container + cast |  | unique_per_source | verified (reference) |
| 25.21 | 0 | stat | `immune.buff_group` | group / level | held |  | unique_per_source | verified (reference) |
| 25.22 | 0 | stat | `immune.buff_group` | group / level | held |  | unique_per_source | assumed |
| 25.31 | 4 | proc | `apply_card(enemies)` | level / card | by container | target.level_above | unique_per_source | assumed |
| 25.32 | 4 | proc | `apply_card(enemies)` | level / card | by container | target.level_below | unique_per_source | assumed |
| 25.41 | 0 | state | `immune.special` | - / - | held |  | max | verified (reference) |
| 25.42 | 0 | state | `immune.special` | - / - | held |  | max | assumed |
| 25.51 | 0 | proc | `cleanse(group, holder)` | group / level | by container |  | unique_per_source | verified (reference) |
| 25.52 | 0 | proc | `cleanse(category, holder)` | group / level | by container |  | unique_per_source | verified (reference) |
| 26.11 | 3 | proc | `summon(monster)` | count / monster | death |  | unique_per_source | assumed |
| 26.12 | 3 | proc | `summon(monster)` | chance / monster | death |  | unique_per_source | verified (reference) |
| 26.21 | 3 | proc | `summon(monster)` | count / monster | by container |  | unique_per_source | assumed |
| 26.22 | 3 | proc | `summon(monster)` | chance / monster | by container |  | unique_per_source | verified (reference) |
| 26.31 | 3 | proc | `summon(training_dummy)` | count / monster | by container |  | unique_per_source | verified (reference) |
| 26.32 | 3 | proc | `summon(training_dummy)` | count / monster | by container |  | unique_per_source | assumed |
| 26.41 | 3 | proc | `summon(timed)` | count / monster | by container |  | unique_per_source | assumed |
| 26.42 | 3 | proc | `summon(timed)` | count / monster | by container |  | unique_per_source | assumed |
| 26.51 | 2 | proc | `summon(ghost)` | param / param | by container |  | unique_per_source | assumed |
| 26.52 | 2 | proc | `summon(ghost)` | param / param | by container |  | unique_per_source | assumed |
| 27.11 | 1 | proc | `restore(hp, pct_max, killer)` | -amount / - | death |  | unique_per_source | verified (reference) |
| 27.12 | 1 | proc | `restore(hp, pct_max, killer)` | amount / - | death |  | unique_per_source | assumed |
| 27.21 | 1 | proc | `monster_hook(drop_target)` | chance / - | by container |  | unique_per_source | assumed |
| 27.22 | 1 | proc | `monster_hook(drop_target)` | chance / - | by container |  | unique_per_source | assumed |
| 27.31 | 0 | special | `gibberish` | group / - | held |  | unique_per_source | verified (reference) |
| 27.32 | 0 | special | `gibberish` | group / - | held |  | unique_per_source | assumed |
| 27.41 | 0 | state | `pvp_enabled` | - / - | held |  | max | assumed |
| 27.42 | 0 | state | `pvp_enabled` | - / - | held |  | max | assumed |
| 27.51 | 0 | inert | client_only | param / param | held |  | unique_per_source | verified (reference) |
| 27.52 | 0 | inert | client_only | param / param | held |  | unique_per_source | assumed |
| 28.11 | 0 | proc | `special(capture_pet)` | - / - | by container |  | unique_per_source | verified (reference) |
| 28.12 | 0 | proc | `special(capture_pet)` | - / - | by container |  | unique_per_source | assumed |
| 28.21 | 0 | proc | `special(minigame.sheep)` | - / - | by container |  | unique_per_source | assumed |
| 28.22 | 0 | proc | `special(minigame.sheep)` | - / - | by container |  | unique_per_source | assumed |
| 28.31 | 0 | proc | `special(minigame.acorn)` | - / - | by container |  | unique_per_source | assumed |
| 28.32 | 0 | proc | `special(minigame.acorn)` | - / - | by container |  | unique_per_source | assumed |
| 28.41 | 1 | stat | `gain.pet_training_xp` | amount / - | held |  | sum | assumed |
| 28.42 | 1 | stat | `gain.pet_training_xp` | amount / - | held |  | sum | assumed |
| 28.51 | 2 | stat | `pet.extra_essence_chance` | amount / param | held |  | unique_per_source | assumed |
| 28.52 | 2 | stat | `pet.extra_essence_chance` | amount / param | held |  | unique_per_source | assumed |
| 29.11 | 2 | proc | `extra_hit(explosion)` | chance / amount | attack |  | unique_per_source | assumed |
| 29.12 | 2 | proc | `extra_hit(explosion)` | chance / amount | attack |  | unique_per_source | assumed |
| 29.21 | 2 | proc | `damage(flat, enemies)` | cells / amount | by container |  | unique_per_source | assumed |
| 29.22 | 2 | proc | `damage(flat, enemies)` | cells / amount | by container |  | unique_per_source | assumed |
| 29.31 | 2 | proc | `extra_hit(splash)` | chance / cells | basic_attack |  | unique_per_source | verified (reference) |
| 29.32 | 2 | proc | `extra_hit(splash)` | chance / cells | basic_attack |  | unique_per_source | assumed |
| 29.41 | 0 | state | `cooldown.unaffected` | - / - | held |  | max | assumed |
| 29.42 | 0 | state | `cooldown.unaffected` | - / - | held |  | max | assumed |
| 29.51 | 4 | special | `ends.after_attacks` | count / card | held |  | unique_per_source | verified (reference) |
| 29.52 | 4 | special | `ends.after_attacks` | count / card | held |  | unique_per_source | assumed |
| 30.11 | 0 | proc | `monster_hook(taunt)` | - / - | by container |  | unique_per_source | assumed |
| 30.12 | 0 | proc | `monster_hook(taunt)` | - / - | by container |  | unique_per_source | assumed |
| 30.21 | 1 | proc | `move(teleport_radius)` | cells / - | by container |  | unique_per_source | assumed |
| 30.22 | 1 | proc | `move(teleport_radius)` | cells / - | by container |  | unique_per_source | assumed |
| 30.31 | 4 | proc | `apply_card(opponent)` | chance / card | attack + cast | weapon.main | unique_per_source | verified (reference) |
| 30.32 | 4 | proc | `apply_card(opponent)` | chance / card | attack + cast | weapon.main | unique_per_source | assumed |
| 30.41 | 4 | proc | `apply_card(opponent)` | chance / card | attack + cast | weapon.secondary | unique_per_source | verified (reference) |
| 30.42 | 4 | proc | `apply_card(opponent)` | chance / card | attack + cast | weapon.secondary | unique_per_source | assumed |
| 30.51 | 0 | state | `monster_group_friendly` | group / - | held |  | max | assumed |
| 30.52 | 0 | state | `monster_group_friendly` | group / - | held |  | max | assumed |
| 31.11 | 1 | state | `attack.level_zero` | param / - | held |  | max | verified (reference) |
| 31.12 | 1 | state | `attack.level_zero` | param / - | held |  | max | assumed |
| 31.21 | 1 | state | `defence.level_zero` | param / - | held |  | max | verified (reference) |
| 31.22 | 1 | state | `defence.level_zero` | param / - | held |  | max | assumed |
| 31.31 | 1 | damage | `dmg.defence.pct.melee` | amount / - | held |  | sum | verified (reference) |
| 31.32 | 1 | damage | `dmg.defence.pct.melee` | -amount / - | held |  | sum | verified (reference) |
| 31.41 | 1 | damage | `dmg.defence.pct.ranged` | amount / - | held |  | sum | verified (reference) |
| 31.42 | 1 | damage | `dmg.defence.pct.ranged` | -amount / - | held |  | sum | assumed |
| 31.51 | 1 | damage | `dmg.defence.pct.magic` | amount / - | held |  | sum | verified (reference) |
| 31.52 | 1 | damage | `dmg.defence.pct.magic` | -amount / - | held |  | sum | assumed |
| 32.11 | 1 | stat | `hp.regen.flat` | amount / - | held |  | sum | verified (reference) |
| 32.12 | 1 | stat | `hp.regen.flat` | -amount / - | held |  | sum | assumed |
| 32.21 | 1 | stat | `mp.regen.flat` | amount / - | held |  | sum | verified (reference) |
| 32.22 | 1 | stat | `mp.regen.flat` | -amount / - | held |  | sum | assumed |
| 32.31 | 1 | stat | `mp.regen.pct` | amount / - | held |  | sum | assumed |
| 32.32 | 1 | stat | `mp.regen.pct` | -amount / - | held |  | sum | assumed |
| 32.41 | 1 | stat | `hp.max.pct` | amount / - | held |  | sum | verified (reference) |
| 32.42 | 1 | stat | `hp.max.pct` | -amount / - | held |  | sum | assumed |
| 32.51 | 1 | stat | `mp.max.pct` | amount / - | held |  | sum | verified (reference) |
| 32.52 | 1 | stat | `mp.max.pct` | -amount / - | held |  | sum | assumed |
| 33.11 | 1 | stat | `hp.max.flat` | amount / - | held |  | sum | verified (reference) |
| 33.12 | 1 | stat | `hp.max.flat` | -amount / - | held |  | sum | verified (reference) |
| 33.21 | 1 | stat | `mp.max.flat` | amount / - | held |  | sum | verified (reference) |
| 33.22 | 1 | stat | `mp.max.flat` | -amount / - | held |  | sum | assumed |
| 33.31 | 1 | stat | `hp.max.pct` | amount / - | held |  | sum | verified (reference) |
| 33.32 | 1 | stat | `hp.max.pct` | -amount / - | held |  | sum | assumed |
| 33.41 | 1 | stat | `mp.max.pct` | amount / - | held |  | sum | verified (reference) |
| 33.42 | 1 | stat | `mp.max.pct` | -amount / - | held |  | sum | assumed |
| 33.51 | 1 | stat | `hp.max.pct` + `mp.max.pct` | amount / - + amount / - | held |  | sum | verified (reference) |
| 33.52 | 1 | stat | `hp.max.pct` + `mp.max.pct` | -amount / - + -amount / - | held |  | sum | verified (reference) |
| 34.11 | 1 | damage | `dmg.base.factor.all` (multiply) | amount / - | held |  | sum | verified (reference) |
| 34.12 | 1 | damage | `dmg.base.factor.all` (multiply) | -amount / - | held |  | sum | assumed |
| 34.21 | 1 | damage | `dmg.base.factor.melee` (multiply) | amount / - | held |  | sum | verified (reference) |
| 34.22 | 1 | damage | `dmg.base.factor.melee` (multiply) | -amount / - | held |  | sum | assumed |
| 34.31 | 1 | damage | `dmg.base.factor.ranged` (multiply) | amount / - | held |  | sum | verified (reference) |
| 34.32 | 1 | damage | `dmg.base.factor.ranged` (multiply) | -amount / - | held |  | sum | assumed |
| 34.41 | 1 | damage | `dmg.base.factor.magic` (multiply) | amount / - | held |  | sum | verified (reference) |
| 34.42 | 1 | damage | `dmg.base.factor.magic` (multiply) | -amount / - | held |  | sum | assumed |
| 34.51 | 1 | damage | `dmg.total.received` | param / - | held | by.missing_hp | sum | assumed |
| 34.52 | 1 | damage | `dmg.total.common` | param / - | held | by.missing_hp | sum | assumed |
| 35.11 | 1 | damage | `dmg.defence.factor.all` (multiply) | amount / - | held |  | sum | verified (reference) |
| 35.12 | 1 | damage | `dmg.defence.factor.all` (multiply) | -amount / - | held |  | sum | assumed |
| 35.21 | 1 | damage | `dmg.defence.factor.melee` (multiply) | amount / - | held |  | sum | verified (reference) |
| 35.22 | 1 | damage | `dmg.defence.factor.melee` (multiply) | -amount / - | held |  | sum | assumed |
| 35.31 | 1 | damage | `dmg.defence.factor.ranged` (multiply) | amount / - | held |  | sum | verified (reference) |
| 35.32 | 1 | damage | `dmg.defence.factor.ranged` (multiply) | -amount / - | held |  | sum | assumed |
| 35.41 | 1 | damage | `dmg.defence.factor.magic` (multiply) | amount / - | held |  | sum | verified (reference) |
| 35.42 | 1 | damage | `dmg.defence.factor.magic` (multiply) | -amount / - | held |  | sum | assumed |
| 35.51 | 2 | damage | `dmg.total.received` | -amount / limit | held | per.debuff_on_holder | unique_per_source | assumed |
| 35.52 | 2 | damage | `dmg.total.received` | amount / limit | held | per.debuff_on_holder | unique_per_source | assumed |
| 36.11 | 1 | special | `charge` | amount / - | held |  | unique_per_source | verified (reference) |
| 36.12 | 1 | special | `charge` | amount / - | held |  | unique_per_source | assumed |
| 36.21 | 0 | state | `hp.no_loss` | - / - | held |  | max | assumed |
| 36.22 | 0 | state | `hp.no_recovery` | - / - | held |  | max | assumed |
| 36.31 | 0 | state | `mp.no_cost` | - / - | held |  | max | verified (reference) |
| 36.32 | 0 | state | `mp.no_recovery` | - / - | held |  | max | assumed |
| 36.41 | 0 | proc | `cleanse(all_good, opponent)` | - / - | by container |  | unique_per_source | verified (reference) |
| 36.42 | 0 | proc | `cleanse(all_good, opponent)` | - / - | by container |  | unique_per_source | assumed |
| 36.51 | 0 | state | `cannot_use_items` | - / - | held |  | max | verified (reference) |
| 36.52 | 0 | state | `cannot_use_items` | - / - | held |  | max | assumed |
| 37.11 | 1 | proc | `restore(hp, pct_max, holder)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 37.12 | 1 | proc | `restore(hp, pct_max, holder)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 37.21 | 1 | proc | `restore(mp, pct_max, holder)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 37.22 | 1 | proc | `restore(mp, pct_max, holder)` | -amount / - | by container |  | unique_per_source | assumed |
| 37.31 | 1 | damage | `dmg.setter.pct_max_hp` (set) | amount / - | held |  | unique_per_source | verified (reference) |
| 37.32 | 1 | proc | `restore(hp, pct_max, holder)` | -amount / - | defend |  | unique_per_source | verified (reference) |
| 37.41 | 2 | proc | `restore(hp, per_debuff, holder)` | amount / limit | by container |  | unique_per_source | assumed |
| 37.42 | 2 | proc | `restore(hp, per_debuff, holder)` | -amount / limit | by container |  | unique_per_source | assumed |
| 37.51 | 2 | proc | `drain(hp, flat)` | amount / param | by container |  | unique_per_source | assumed |
| 37.52 | 2 | proc | `drain(mp, flat)` | amount / param | by container |  | unique_per_source | assumed |
| 38.11 | 3 | proc | `summon(monster)` | count / monster | mp_zero |  | unique_per_source | verified (reference) |
| 38.12 | 3 | proc | `summon(monster)` | chance / monster | mp_zero |  | unique_per_source | assumed |
| 38.21 | 0 | proc | `boss_script(belial_reflect)` | - / - | by container |  | unique_per_source | assumed |
| 38.22 | 0 | proc | `boss_script(belial_reflect)` | - / - | by container |  | unique_per_source | assumed |
| 38.31 | 1 | damage | `dmg.total.final_crit` | amount / - | held |  | sum | verified (reference) |
| 38.32 | 1 | damage | `dmg.total.final_crit` | -amount / - | held |  | sum | assumed |
| 38.41 | 1 | damage | `dmg.total.final_crit_received` | amount / - | held |  | sum | assumed |
| 38.42 | 1 | damage | `dmg.total.final_crit_received` | -amount / - | held |  | sum | verified (reference) |
| 38.51 | 3 | proc | `summon(npc)` | count / monster | death |  | unique_per_source | verified (reference) |
| 38.52 | 3 | proc | `summon(npc)` | count / monster | death |  | unique_per_source | assumed |
| 39.11 | 0 | state | `cannot_die` | - / - | held |  | max | verified (reference) |
| 39.12 | 0 | state | `cannot_kill` | - / - | held |  | max | assumed |
| 39.21 | 0 | state | `invulnerable` | - / - | held |  | max | assumed |
| 39.22 | 0 | state | `harmless` | - / - | held |  | max | verified (reference) |
| 39.31 | 0 | special | `absorb_as_charge` | - / - | held |  | unique_per_source | assumed |
| 39.32 | 0 | special | `absorb_as_charge` | - / - | held |  | unique_per_source | assumed |
| 39.41 | 1 | stat | `hp.max.pct` | amount / - | held |  | sum | verified (reference) |
| 39.42 | 1 | stat | `hp.max.pct` | -amount / - | held |  | sum | assumed |
| 39.51 | 1 | stat | `mp.max.pct` | amount / - | held |  | sum | assumed |
| 39.52 | 1 | stat | `mp.max.pct` | -amount / - | held |  | sum | assumed |
| 40.11 | 1 | proc | `move(push_back)` | cells / param | by container |  | unique_per_source | verified (reference) |
| 40.12 | 1 | proc | `move(push_back)` | cells / param | by container |  | unique_per_source | assumed |
| 40.21 | 1 | proc | `move(pull)` | cells / param | by container |  | unique_per_source | verified (reference) |
| 40.22 | 1 | proc | `move(pull)` | cells / param | by container |  | unique_per_source | assumed |
| 40.31 | 1 | proc | `move(rush)` | cells / - | by container |  | unique_per_source | assumed |
| 40.32 | 1 | proc | `move(rush)` | cells / - | by container |  | unique_per_source | assumed |
| 40.41 | 0 | proc | `move(flee)` | - / - | by container |  | unique_per_source | assumed |
| 40.42 | 0 | proc | `move(flee)` | - / - | by container |  | unique_per_source | assumed |
| 40.51 | 0 | state | `hidden` | - / - | held |  | max | verified (reference) |
| 40.52 | 0 | state | `sees_hidden` | - / level | held |  | max | verified (reference) |
| 41.11 | 1 | proc | `monster_hook(range_change)` | cells / - | by container |  | unique_per_source | verified (reference) |
| 41.12 | 1 | proc | `monster_hook(range_change)` | cells / - | by container |  | unique_per_source | assumed |
| 41.21 | 0 | state | `monster.no_damage` | - / - | held |  | max | assumed |
| 41.22 | 0 | state | `monster.direct_damage` | - / - | held |  | max | assumed |
| 41.31 | 1 | stat | `basic_attack.cooldown` | amount / - | held |  | sum | assumed |
| 41.32 | 1 | stat | `basic_attack.cooldown` | -amount / - | held |  | sum | verified (reference) |
| 41.41 | 1 | proc | `monster_hook(mode_change)` | chance / - | by container |  | unique_per_source | assumed |
| 41.42 | 1 | proc | `monster_hook(mode_change)` | chance / - | by container |  | unique_per_source | assumed |
| 41.51 | 3 | proc | `summon(jump)` | chance / monster | by container |  | unique_per_source | assumed |
| 41.52 | 3 | proc | `summon(jump)` | chance / monster | by container |  | unique_per_source | assumed |
| 42.11 | 0 | state | `element.nullify.all` | - / - | held |  | max | assumed |
| 42.12 | 0 | state | `resistance.nullify.all` | - / - | held |  | max | assumed |
| 42.21 | 0 | state | `element.nullify.fire` | - / - | held |  | max | assumed |
| 42.22 | 0 | state | `resistance.nullify.fire` | - / - | held |  | max | assumed |
| 42.31 | 0 | state | `element.nullify.water` | - / - | held |  | max | assumed |
| 42.32 | 0 | state | `resistance.nullify.water` | - / - | held |  | max | assumed |
| 42.41 | 0 | state | `element.nullify.light` | - / - | held |  | max | assumed |
| 42.42 | 0 | state | `resistance.nullify.light` | - / - | held |  | max | assumed |
| 42.51 | 0 | state | `element.nullify.shadow` | - / - | held |  | max | assumed |
| 42.52 | 0 | state | `resistance.nullify.shadow` | - / - | held |  | max | assumed |
| 43.11 | 1 | special | `mana_shield` | amount / - | held |  | unique_per_source | verified (reference) |
| 43.12 | 1 | special | `mana_shield` | amount / - | held |  | unique_per_source | assumed |
| 43.21 | 1 | proc | `cleanse(bad, holder)` | level / - | by container |  | unique_per_source | assumed |
| 43.22 | 1 | proc | `cleanse(good, holder)` | level / - | by container |  | unique_per_source | assumed |
| 43.31 | 0 | proc | `damage(flat, opponent)` | - / - | by container | target.undead | unique_per_source | assumed |
| 43.32 | 0 | proc | `restore(hp, flat, opponent)` | - / - | by container | target.undead | unique_per_source | assumed |
| 43.41 | 1 | damage | `dmg.base.flat.ambush` | amount / - | held | from_hiding | sum | verified (reference) |
| 43.42 | 1 | damage | `dmg.base.flat.vs_hidden` | amount / - | held | target.hidden | sum | assumed |
| 43.51 | 1 | damage | `dmg.base.flat.ambush` | amount / - | held | from_hiding | sum | assumed |
| 43.52 | 1 | damage | `dmg.base.flat.vs_hidden` | amount / - | held | target.hidden | sum | assumed |
| 44.11 | 1 | stat | `gain.xp` | amount / - | held |  | sum | verified (reference) |
| 44.12 | 1 | stat | `gain.xp` | amount / - | held |  | sum | assumed |
| 44.21 | 1 | damage | `dmg.total.common` | amount / - | held |  | sum | verified (calculator) |
| 44.22 | 1 | damage | `dmg.defence.pct` | amount / - | held |  | sum | verified (reference) |
| 44.31 | 1 | proc | `monster_hook(drop_on_hit)` | count / - | defend |  | unique_per_source | verified (reference) |
| 44.32 | 1 | proc | `monster_hook(drop_on_hit)` | count / - | defend |  | unique_per_source | assumed |
| 44.41 | 0 | inert | marker | - / - | held |  | unique_per_source | assumed |
| 44.42 | 0 | inert | marker | - / - | held |  | unique_per_source | assumed |
| 44.51 | 1 | stat | `gain.gold` | amount / - | held |  | sum | verified (reference) |
| 44.52 | 1 | stat | `gain.gold` | amount / - | held |  | sum | assumed |
| 45.11 | 2 | stat | `debuff_resist.all` | level / -amount | held |  | unique_per_source | assumed |
| 45.12 | 2 | stat | `debuff_resist.all` | level / amount | held |  | unique_per_source | verified (reference) |
| 45.21 | 2 | stat | `debuff_resist.general` | level / -amount | held |  | unique_per_source | assumed |
| 45.22 | 2 | stat | `debuff_resist.general` | level / amount | held |  | unique_per_source | verified (reference) |
| 45.31 | 2 | stat | `debuff_resist.magic` | level / -amount | held |  | unique_per_source | assumed |
| 45.32 | 2 | stat | `debuff_resist.magic` | level / amount | held |  | unique_per_source | assumed |
| 45.41 | 2 | stat | `debuff_resist.poison` | level / -amount | held |  | unique_per_source | assumed |
| 45.42 | 2 | stat | `debuff_resist.poison` | level / amount | held |  | unique_per_source | verified (reference) |
| 45.51 | 2 | stat | `debuff_resist.disease` | level / -amount | held |  | unique_per_source | assumed |
| 45.52 | 2 | stat | `debuff_resist.disease` | level / amount | held |  | unique_per_source | verified (reference) |
| 46.11 | 0 | proc | `move(teleport_random)` | - / - | by container |  | unique_per_source | assumed |
| 46.12 | 0 | proc | `move(teleport_random)` | param / param | by container |  | unique_per_source | assumed |
| 46.21 | 1 | proc | `move(jump_onto)` | cells / - | by container |  | unique_per_source | verified (reference) |
| 46.22 | 1 | proc | `move(jump_onto)` | cells / - | by container |  | unique_per_source | assumed |
| 46.31 | 4 | proc | `apply_card(allies)` | cells / card | by container |  | unique_per_source | verified (reference) |
| 46.32 | 4 | proc | `apply_card(enemies)` | cells / card | by container |  | unique_per_source | assumed |
| 46.41 | 3 | proc | `monster_hook(transform_monsters)` | monster / monster | by container |  | unique_per_source | assumed |
| 46.42 | 3 | proc | `monster_hook(transform_monsters)` | monster / monster | by container |  | unique_per_source | assumed |
| 46.51 | 0 | state | `monster.notice_only_when_attacked` | - / - | held |  | max | verified (reference) |
| 46.52 | 0 | state | `monster.notice_only_when_attacked` | - / - | held |  | max | assumed |
| 47.11 | 0 | proc | `special(quest_summon)` | - / - | by container |  | unique_per_source | verified (reference) |
| 47.12 | 0 | proc | `special(quest_summon)` | - / - | by container |  | unique_per_source | assumed |
| 47.21 | 2 | proc | `restore(hp, pct_of_damage, holder)` | amount / limit | attack |  | unique_per_source | assumed |
| 47.22 | 2 | proc | `restore(mp, pct_of_damage, holder)` | amount / limit | attack |  | unique_per_source | verified (reference) |
| 47.31 | 1 | stat | `see_hidden.radius` | amount / - | held |  | max | assumed |
| 47.32 | 1 | stat | `see_hidden.radius` | amount / - | held |  | max | assumed |
| 47.41 | 2 | stat | `additional_hp.pct` | amount / limit | held |  | unique_per_source | assumed |
| 47.42 | 2 | stat | `additional_mp.pct` | amount / limit | held |  | unique_per_source | assumed |
| 47.51 | 0 | state | `hidden.except_near` | - / - | held |  | max | assumed |
| 47.52 | 0 | state | `hidden.except_near` | - / - | held |  | max | assumed |
| 48.11 | 0 | special | `bomb` | param / monster | held |  | unique_per_source | verified (reference) |
| 48.12 | 0 | special | `bomb` | param / monster | held |  | unique_per_source | assumed |
| 48.21 | 0 | special | `fire_mines` | count / monster | held |  | unique_per_source | verified (reference) |
| 48.22 | 0 | special | `fire_mines` | count / monster | held |  | unique_per_source | assumed |
| 48.31 | 0 | special | `holy_breath` | param / param | held |  | unique_per_source | assumed |
| 48.32 | 0 | special | `holy_breath` | param / param | held |  | unique_per_source | assumed |
| 48.41 | 4 | proc | `apply_card(opponent)` | chance / card | defend |  | unique_per_source | verified (reference) |
| 48.42 | 4 | proc | `apply_card(opponent)` | chance / card | defend |  | unique_per_source | assumed |
| 48.51 | 4 | proc | `apply_card(opponent)` | chance / card | defend |  | unique_per_source | verified (reference) |
| 48.52 | 4 | proc | `apply_card(opponent)` | chance / card | defend |  | unique_per_source | assumed |
| 49.11 | 0 | inert | marker | - / - | held |  | unique_per_source | verified (reference) |
| 49.12 | 0 | inert | marker | - / - | held |  | unique_per_source | assumed |
| 49.21 | 0 | inert | marker | - / - | held |  | unique_per_source | verified (reference) |
| 49.22 | 0 | inert | marker | - / - | held |  | unique_per_source | assumed |
| 49.31 | 7 | proc | `apply_card(opponent)` | card / card | by container |  | unique_per_source | verified (reference) |
| 49.32 | 7 | proc | `apply_card(opponent)` | card / card | by container |  | unique_per_source | assumed |
| 49.41 | 1 | stat | `sp_points.all` | amount / - | held |  | sum | verified (reference) |
| 49.42 | 1 | stat | `sp_points.all` | -amount / - | held |  | sum | assumed |
| 49.51 | 1 | stat | `gain.pet_trainer_sp_xp` | amount / - | held |  | sum | assumed |
| 49.52 | 1 | stat | `gain.pet_trainer_sp_xp` | amount / - | held |  | sum | assumed |
| 50.11 | 1 | proc | `boss_script(snowstorm)` | param / - | by container |  | unique_per_source | assumed |
| 50.12 | 1 | proc | `boss_script(snowstorm)` | param / - | by container |  | unique_per_source | assumed |
| 50.21 | 1 | proc | `boss_script(earthquake)` | param / - | by container |  | unique_per_source | assumed |
| 50.22 | 1 | proc | `boss_script(earthquake)` | param / - | by container |  | unique_per_source | assumed |
| 50.31 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.celestial_lair | sum | assumed |
| 50.32 | 1 | damage | `dmg.total.received` | -amount / - | held | area.celestial_lair | sum | assumed |
| 50.41 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.high_level_dragon | sum | assumed |
| 50.42 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.high_level_dragon | sum | assumed |
| 50.51 | 0 | state | `cannot_die` | - / - | held |  | max | assumed |
| 50.52 | 0 | state | `cannot_kill` | - / - | held |  | max | assumed |
| 51.11 | 1 | inert | marker | - / - | held |  | unique_per_source | assumed |
| 51.12 | 1 | inert | marker | - / - | held |  | unique_per_source | assumed |
| 51.21 | 1 | proc | `drain(hp, flat)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 51.22 | 1 | proc | `drain(hp, flat)` | amount / - | by container |  | unique_per_source | assumed |
| 51.31 | 2 | proc | `special(sun_wolf.extend_debuff)` | chance / stacks | defend | from_sun_wolf | unique_per_source | verified (reference) |
| 51.32 | 2 | proc | `special(sun_wolf.extend_debuff)` | chance / stacks | defend | from_sun_wolf | unique_per_source | assumed |
| 51.41 | 4 | proc | `apply_card(holder)` | chance / card | defend | from_sun_wolf | unique_per_source | verified (reference) |
| 51.42 | 4 | proc | `apply_card(holder)` | chance / card | defend | from_sun_wolf | unique_per_source | assumed |
| 51.51 | 1 | damage | `dmg.total.received` | amount / - | held | from_sun_wolf | sum | assumed |
| 51.52 | 1 | damage | `dmg.total.received` | -amount / - | held | from_sun_wolf | sum | assumed |
| 52.11 | 2 | proc | `boss_script(distance_damage)` | cells / amount | by container |  | unique_per_source | verified (reference) |
| 52.12 | 2 | proc | `boss_script(distance_damage)` | cells / amount | by container |  | unique_per_source | assumed |
| 52.21 | 2 | special | `sun_wolf.shield` | amount / limit | held |  | unique_per_source | assumed |
| 52.22 | 2 | special | `sun_wolf.shield` | amount / limit | held |  | unique_per_source | assumed |
| 52.31 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | verified (reference) |
| 52.32 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 52.41 | 1 | proc | `special(sun_wolf.resurrect)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 52.42 | 1 | proc | `special(sun_wolf.resurrect)` | amount / - | by container |  | unique_per_source | assumed |
| 52.51 | 2 | damage | `dmg.total.common` | threshold / amount | held | sun_wolf.hp_above | unique_per_source | assumed |
| 52.52 | 2 | damage | `dmg.total.common` | threshold / amount | held | sun_wolf.hp_above | unique_per_source | assumed |
| 53.11 | 1 | proc | `boss_script(lane_damage)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 53.12 | 1 | proc | `boss_script(lane_damage)` | amount / - | by container |  | unique_per_source | assumed |
| 53.21 | 6 | proc | `cast_skill` | chance / skill | by container |  | unique_per_source | assumed |
| 53.22 | 6 | proc | `cast_skill` | chance / skill | by container |  | unique_per_source | assumed |
| 53.31 | 2 | proc | `restore(hp, pct_of_damage, holder)` | amount / limit | defend |  | unique_per_source | verified (reference) |
| 53.32 | 2 | proc | `restore(mp, pct_of_damage, holder)` | amount / limit | defend |  | unique_per_source | verified (reference) |
| 53.41 | 1 | damage | `dmg.setter.cap_dealt` (cap) | amount / - | held |  | unique_per_source | assumed |
| 53.42 | 1 | damage | `dmg.setter.cap_dealt` (cap) | amount / - | held |  | unique_per_source | assumed |
| 53.51 | 6 | stat | `crit.received_chance` | amount / skill | held | skill | unique_per_source | verified (reference) |
| 53.52 | 6 | stat | `crit.received_chance` | amount / skill | held | skill | unique_per_source | assumed |
| 54.11 | 1 | proc | `boss_script(dragon_lanes)` | param / - | by container |  | unique_per_source | verified (reference) |
| 54.12 | 1 | proc | `boss_script(dragon_lanes)` | param / - | by container |  | unique_per_source | assumed |
| 54.21 | 2 | proc | `extra_hit(dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 54.22 | 2 | proc | `extra_hit(dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 54.31 | 2 | proc | `extra_hit(fire_dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 54.32 | 2 | proc | `extra_hit(fire_dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 54.41 | 2 | proc | `extra_hit(ice_dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 54.42 | 2 | proc | `extra_hit(ice_dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 54.51 | 2 | proc | `extra_hit(moon_dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 54.52 | 2 | proc | `extra_hit(moon_dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 55.11 | 0 | special | `ends.on_damage` | - / - | held |  | unique_per_source | assumed |
| 55.12 | 0 | special | `ends.after_damage` | card / amount | held |  | unique_per_source | assumed |
| 55.21 | 0 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 55.22 | 0 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 55.31 | 0 | inert | marker | - / - | held |  | unique_per_source | assumed |
| 55.32 | 0 | inert | marker | - / - | held |  | unique_per_source | assumed |
| 55.41 | 0 | special | `life_and_death` | - / - | held |  | unique_per_source | verified (reference) |
| 55.42 | 0 | special | `life_and_death` | - / - | held |  | unique_per_source | assumed |
| 55.51 | 2 | proc | `extra_hit(light_dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 55.52 | 2 | proc | `extra_hit(light_dragon)` | chance / amount | attack |  | unique_per_source | assumed |
| 56.11 | 2 | proc | `boss_script(area_pct_damage)` | cells / amount | by container |  | unique_per_source | verified (reference) |
| 56.12 | 2 | proc | `boss_script(area_pct_damage)` | cells / amount | by container |  | unique_per_source | assumed |
| 56.21 | 1 | special | `rage.heal` | amount / - | held |  | unique_per_source | assumed |
| 56.22 | 1 | special | `rage.heal` | amount / - | held |  | unique_per_source | assumed |
| 56.31 | 1 | proc | `restore(hp, pct_current, holder)` | -amount / - | attack_skill |  | unique_per_source | verified (reference) |
| 56.32 | 1 | proc | `restore(hp, pct_current, holder)` | -amount / - | attack_skill |  | unique_per_source | assumed |
| 56.41 | 1 | stat | `resistance.pvp.all` | amount / - | held |  | sum | assumed |
| 56.42 | 1 | stat | `resistance.pvp.all` | -amount / - | held |  | sum | assumed |
| 56.51 | 0 | state | `hidden.persistent` | - / - | held |  | max | assumed |
| 56.52 | 0 | state | `hidden.persistent` | - / - | held |  | max | assumed |
| 57.11 | 2 | proc | `monster_hook(summons_attack)` | param / param | by container |  | unique_per_source | assumed |
| 57.12 | 2 | proc | `monster_hook(summons_attack)` | param / param | by container |  | unique_per_source | assumed |
| 57.21 | 2 | proc | `cleanse(random_bad, holder)` | level / chance | defend |  | unique_per_source | verified (reference) |
| 57.22 | 2 | proc | `cleanse(random_bad, holder)` | level / chance | defend |  | unique_per_source | assumed |
| 57.31 | 1 | proc | `restore(hp, pct_of_damage, holder)` | param / - | attack | by.missing_hp | unique_per_source | verified (reference) |
| 57.32 | 1 | proc | `restore(hp, pct_of_damage, holder)` | param / - | attack | by.missing_hp | unique_per_source | assumed |
| 57.41 | 0 | state | `hp_mp.no_loss` | - / - | held |  | max | assumed |
| 57.42 | 0 | state | `hp_mp.no_recovery` | - / - | held |  | max | assumed |
| 57.51 | 2 | special | `speed_ramp` | amount / limit | held |  | unique_per_source | assumed |
| 57.52 | 2 | special | `speed_ramp` | -amount / limit | held |  | unique_per_source | assumed |
| 58.11 | 1 | stat | `hp.max.pct` | amount / - | held |  | sum | assumed |
| 58.12 | 1 | stat | `hp.max.pct` | -amount / - | held |  | sum | assumed |
| 58.21 | 1 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 58.22 | 1 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 58.31 | 1 | stat | `mp.max.pct` | amount / - | held |  | sum | assumed |
| 58.32 | 1 | stat | `mp.max.pct` | -amount / - | held |  | sum | assumed |
| 58.41 | 2 | special | `stored_damage.next_skill` | limit / limit | held |  | unique_per_source | verified (reference) |
| 58.42 | 2 | special | `stored_damage.next_skill` | limit / limit | held |  | unique_per_source | verified (reference) |
| 58.51 | 3 | damage | `dmg.total.received` + `morph` | amount / monster + - / monster | held | holder.monster + holder.player | unique_per_source | assumed |
| 58.52 | 3 | damage | `dmg.total.received` + `morph` | amount / monster + - / monster | held | holder.monster + holder.player | unique_per_source | assumed |
| 59.11 | 3 | proc | `summon(monster)` | chance / monster | by container |  | unique_per_source | assumed |
| 59.12 | 3 | proc | `summon(monster)` | chance / monster | by container |  | unique_per_source | assumed |
| 59.21 | 3 | proc | `summon(monster)` | chance / monster | by container |  | unique_per_source | assumed |
| 59.22 | 3 | proc | `summon(monster)` | chance / monster | by container |  | unique_per_source | assumed |
| 59.31 | 3 | proc | `summon(monster)` | chance / monster | by container |  | unique_per_source | assumed |
| 59.32 | 3 | proc | `summon(timed)` | chance / monster | by container |  | unique_per_source | assumed |
| 59.41 | 1 | special | `bear_form` | param / - | held |  | unique_per_source | verified (reference) |
| 59.42 | 1 | special | `bear_form` | param / - | held |  | unique_per_source | verified (reference) |
| 59.51 | 2 | damage | `dmg.total.skill` | amount / param | held | by.rage | unique_per_source | verified (reference) |
| 59.52 | 2 | damage | `dmg.total.skill` | amount / param | held | by.rage | unique_per_source | assumed |
| 60.11 | 1 | proc | `boss_script(location_damage)` | amount / - | by container |  | unique_per_source | assumed |
| 60.12 | 1 | proc | `boss_script(location_damage)` | amount / - | by container |  | unique_per_source | assumed |
| 60.21 | 1 | proc | `resource(rage)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 60.22 | 1 | proc | `resource(rage)` | -amount / - | by container |  | unique_per_source | assumed |
| 60.31 | 1 | proc | `reset_cooldown(opponent)` | chance / - | skill_hit_taken |  | unique_per_source | assumed |
| 60.32 | 1 | proc | `reset_cooldown(opponent)` | chance / - | skill_hit_taken |  | unique_per_source | assumed |
| 60.41 | 1 | stat | `attack.flat.all` | amount / - | held | by.rage | sum | verified (reference) |
| 60.42 | 1 | stat | `attack.flat.all` | -amount / - | held | by.rage | sum | assumed |
| 60.51 | 1 | proc | `resource(rage)` | amount / - | by container |  | unique_per_source | assumed |
| 60.52 | 1 | proc | `resource(rage)` | -amount / - | by container |  | unique_per_source | assumed |
| 61.11 | 1 | inert | unknown | unknown / unknown | held |  | unique_per_source | unknown |
| 61.12 | 1 | inert | unknown | unknown / unknown | held |  | unique_per_source | unknown |
| 61.21 | 2 | damage | `dmg.dot.taken_per_debuff` | amount / limit | held | per.debuff_on_holder | unique_per_source | verified (reference) |
| 61.22 | 2 | damage | `dmg.dot.taken_per_debuff` | -amount / limit | held | per.debuff_on_holder | unique_per_source | assumed |
| 61.31 | 3 | proc | `special(morph)` | chance / monster | by container |  | unique_per_source | assumed |
| 61.32 | 3 | proc | `special(morph)` | chance / monster | by container |  | unique_per_source | assumed |
| 61.41 | 4 | special | `ends.after_hits` | count / card | held |  | unique_per_source | assumed |
| 61.42 | 4 | special | `ends.after_damage` | amount / card | held |  | unique_per_source | verified (reference) |
| 61.51 | 2 | damage | `dmg.base.flat.per_buff` | amount / limit | held | per.buff_on_target | unique_per_source | assumed |
| 61.52 | 2 | damage | `dmg.base.flat.per_buff` | amount / limit | held | per.debuff_on_target | unique_per_source | assumed |
| 62.11 | 0 | state | `hp.no_loss` | - / - | held |  | max | assumed |
| 62.12 | 0 | state | `hp.no_recovery` | - / - | held |  | max | assumed |
| 62.21 | 2 | damage | `dmg.physical.range` | amount / param | held | by.distance | sum | assumed |
| 62.22 | 2 | damage | `dmg.physical.range` | amount / param | held | by.distance | sum | assumed |
| 62.31 | 2 | stat | `debuff_resist.per_own_buff` | amount / level | held | per.buff_on_holder | unique_per_source | assumed |
| 62.32 | 2 | stat | `debuff_resist.per_own_buff` | -amount / level | held | per.buff_on_holder | unique_per_source | assumed |
| 62.41 | 2 | proc | `restore(hp, per_buff, holder)` | amount / limit | by container |  | unique_per_source | assumed |
| 62.42 | 2 | proc | `restore(hp, per_buff, holder)` | -amount / limit | by container |  | unique_per_source | assumed |
| 62.51 | 1 | special | `target_effect_level` | level / - | held |  | unique_per_source | assumed |
| 62.52 | 1 | special | `target_debuff_level` | level / - | held |  | unique_per_source | assumed |
| 63.11 | 1 | proc | `monster_hook(taunt_area)` | cells / - | by container |  | unique_per_source | assumed |
| 63.12 | 1 | proc | `monster_hook(taunt_area)` | cells / - | by container |  | unique_per_source | assumed |
| 63.21 | 2 | inert | unknown | unknown / unknown | held |  | unique_per_source | unknown |
| 63.22 | 2 | inert | unknown | unknown / unknown | held |  | unique_per_source | unknown |
| 63.31 | 1 | stat | `gain.cooking_xp` | amount / - | held |  | sum | assumed |
| 63.32 | 1 | stat | `gain.cooking_xp` | -amount / - | held |  | sum | assumed |
| 63.41 | 1 | stat | `cooking.great_success` | amount / - | held |  | sum | assumed |
| 63.42 | 1 | stat | `cooking.great_success` | -amount / - | held |  | sum | assumed |
| 63.51 | 1 | stat | `cooking.extra_ingredients` | amount / - | held |  | sum | assumed |
| 63.52 | 1 | stat | `cooking.extra_meal` | amount / - | held |  | sum | assumed |
| 64.11 | 1 | proc | `reflect(max_no_damage)` | limit / - | defend |  | unique_per_source | verified (reference) |
| 64.12 | 1 | proc | `reflect(max_no_damage)` | limit / - | defend |  | unique_per_source | verified (reference) |
| 64.21 | 2 | proc | `modify_hit(dmg.total.proc_attack)` | amount / chance | defend |  | unique_per_source | assumed |
| 64.22 | 2 | proc | `modify_hit(dmg.total.proc_attack)` | -amount / chance | defend |  | unique_per_source | assumed |
| 64.31 | 4 | proc | `apply_card(holder)` | chance / card | kill | skill | unique_per_source | assumed |
| 64.32 | 4 | proc | `apply_card(holder)` | chance / card | kill | skill | unique_per_source | assumed |
| 64.41 | 4 | proc | `apply_card(opponent)` | chance / card | by container | target.knocked_down | unique_per_source | assumed |
| 64.42 | 4 | proc | `apply_card(opponent)` | chance / card | by container | target.normal | unique_per_source | assumed |
| 64.51 | 1 | stat | `debuff_reflect_chance` | param / - | held |  | sum | assumed |
| 64.52 | 1 | stat | `debuff_reflect_chance` | param / - | held |  | sum | assumed |
| 65.11 | 4 | stat | `aoe.radius` | amount / card | held |  | unique_per_source | assumed |
| 65.12 | 4 | stat | `aoe.radius` | unknown / unknown | held |  | sum | assumed |
| 65.21 | 1 | special | `arena.flinch` | count / - | held |  | unique_per_source | assumed |
| 65.22 | 1 | special | `arena.flinch` | count / - | held |  | unique_per_source | assumed |
| 65.31 | 0 | proc | `special(teleport_fishing_spot)` | - / - | by container |  | unique_per_source | verified (reference) |
| 65.32 | 0 | proc | `special(teleport_fishing_spot)` | - / - | by container |  | unique_per_source | assumed |
| 65.41 | 2 | special | `stored_damage.store` | amount / limit | held |  | unique_per_source | verified (reference) |
| 65.42 | 2 | special | `stored_damage.store` | amount / limit | held |  | unique_per_source | verified (reference) |
| 65.51 | 1 | damage | `dmg.total.skill` | amount / - | held | skill.fury_or_frenzy | sum | assumed |
| 65.52 | 1 | damage | `dmg.total.skill` | -amount / - | held | skill.fury_or_frenzy | sum | assumed |
| 66.11 | 2 | special | `volcano.fire_skills` | amount / param | held |  | unique_per_source | assumed |
| 66.12 | 2 | special | `volcano.fire_skills` | amount / param | held |  | unique_per_source | assumed |
| 66.21 | 1 | stat | `enemy_attack_buffs.reduced` | param / - | held |  | sum | assumed |
| 66.22 | 1 | stat | `enemy_attack_buffs.reduced` | param / - | held |  | sum | assumed |
| 66.31 | 1 | proc | `special(evade_buff)` | param / - | dodge |  | unique_per_source | assumed |
| 66.32 | 1 | proc | `special(evade_buff)` | param / - | dodge |  | unique_per_source | assumed |
| 66.41 | 1 | stat | `crit.received_damage_flat_defence` | amount / - | held |  | sum | assumed |
| 66.42 | 1 | stat | `crit.received_damage_flat_defence` | amount / - | held |  | sum | assumed |
| 66.51 | 2 | damage | `dmg.setter.crit_cap_received` (cap) | amount / stacks | held |  | unique_per_source | assumed |
| 66.52 | 2 | damage | `dmg.setter.crit_cap_received` (cap) | amount / stacks | held |  | unique_per_source | assumed |
| 67.11 | 2 | special | `sacrifice.share` | amount / amount | held |  | unique_per_source | assumed |
| 67.12 | 2 | special | `sacrifice.share` | amount / amount | held |  | unique_per_source | assumed |
| 67.21 | 2 | special | `sacrifice.share_more` | amount / - | held |  | unique_per_source | assumed |
| 67.22 | 2 | special | `sacrifice.share_more` | -amount / - | held |  | unique_per_source | assumed |
| 67.31 | 1 | stat | `hp.regen.pct` | amount / - | held |  | sum | verified (reference) |
| 67.32 | 1 | stat | `hp.regen.pct` | -amount / - | held |  | sum | verified (reference) |
| 67.41 | 2 | damage | `dmg.physical.combo_taken` | amount / param | held | attack.combo | sum | verified (reference) |
| 67.42 | 2 | damage | `dmg.physical.combo_taken` | amount / param | held | attack.combo | sum | assumed |
| 67.51 | 1 | proc | `reflect(max)` | limit / - | defend |  | unique_per_source | verified (reference) |
| 67.52 | 1 | proc | `reflect(max)` | limit / - | defend |  | unique_per_source | assumed |
| 68.11 | 6 | proc | `special(follow_up_skill)` | chance / skill | by container |  | unique_per_source | verified (reference) |
| 68.12 | 6 | proc | `special(follow_up_skill)` | chance / skill | by container |  | unique_per_source | assumed |
| 68.21 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 68.22 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 68.31 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 68.32 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 68.41 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 68.42 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 68.51 | 4 | proc | `special(sacrifice.link)` | chance / card | by container |  | unique_per_source | verified (reference) |
| 68.52 | 4 | proc | `special(sacrifice.link)` | chance / card | by container |  | unique_per_source | assumed |
| 69.11 | 3 | proc | `summon(at_location)` | chance / monster | by container |  | unique_per_source | verified (reference) |
| 69.12 | 3 | proc | `summon(at_location)` | chance / monster | by container |  | unique_per_source | assumed |
| 69.21 | 1 | state | `hidden.vanish` | param / - | held |  | max | assumed |
| 69.22 | 1 | state | `hidden.vanish` | param / - | held |  | max | assumed |
| 69.31 | 1 | state | `hidden.ambush` | param / - | held |  | max | verified (reference) |
| 69.32 | 1 | state | `hidden.ambush` | param / - | held |  | max | assumed |
| 69.41 | 1 | special | `falcon.follow` | param / - | held |  | unique_per_source | verified (reference) |
| 69.42 | 1 | special | `falcon.follow` | param / - | held |  | unique_per_source | assumed |
| 69.51 | 1 | special | `falcon.lowest_hp` | param / - | held |  | unique_per_source | verified (reference) |
| 69.52 | 1 | special | `falcon.lowest_hp` | param / - | held |  | unique_per_source | assumed |
| 70.11 | 2 | proc | `restore(hp, pct_of_damage, holder)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 70.12 | 2 | proc | `restore(hp, pct_of_damage, holder)` | chance / -amount | defend |  | unique_per_source | assumed |
| 70.21 | 1 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 70.22 | 1 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 70.31 | 4 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 70.32 | 4 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 70.41 | 6 | damage | `dmg.total.skill` | amount / skill | held | skill | unique_per_source | assumed |
| 70.42 | 6 | damage | `dmg.total.skill` | -amount / skill | held | skill | unique_per_source | assumed |
| 70.51 | 6 | stat | `crit.chance` | amount / skill | held | skill | unique_per_source | verified (reference) |
| 70.52 | 6 | stat | `crit.chance` | -amount / skill | held | skill | unique_per_source | assumed |
| 71.11 | 5 | damage | `dmg.total.vs_monster_type` | race / amount | held | target.race | unique_per_source | assumed |
| 71.12 | 5 | damage | `dmg.total.received` | race / -amount | held | target.race | unique_per_source | assumed |
| 71.21 | 1 | stat | `recovery_item.pct` | amount / - | held |  | sum | verified (reference) |
| 71.22 | 1 | stat | `recovery_item.pct` | -amount / - | held |  | sum | assumed |
| 71.31 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 71.32 | 4 | proc | `remove_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 71.41 | 1 | damage | `dmg.total.pvp_taken` | -amount / - | held | pvp | sum | verified (reference) |
| 71.42 | 1 | damage | `dmg.total.pvp_taken` | amount / - | held | pvp | sum | verified (reference) |
| 71.51 | 1 | damage | `dmg.total.pvp_attack` | amount / - | held | pvp | sum | verified (reference) |
| 71.52 | 1 | damage | `dmg.total.pvp_attack` | -amount / - | held | pvp | sum | verified (reference) |
| 72.11 | 1 | proc | `restore(hp, pct_current, opponent)` | amount / - | by container |  | unique_per_source | assumed |
| 72.12 | 1 | proc | `restore(hp, pct_current, opponent)` | -amount / - | by container |  | unique_per_source | assumed |
| 72.21 | 4 | special | `stage_card` | count / card | held |  | unique_per_source | verified (reference) |
| 72.22 | 4 | special | `stage_card` | count / card | held |  | unique_per_source | assumed |
| 72.31 | 1 | stat | `attack.range` | amount / - | held |  | sum | verified (reference) |
| 72.32 | 1 | stat | `attack.range` | -amount / - | held |  | sum | assumed |
| 72.41 | 1 | state | `confused_movement` | seconds / - | held |  | max | verified (reference) |
| 72.42 | 1 | state | `confused_movement` | seconds / - | held |  | max | assumed |
| 72.51 | 4 | proc | `apply_card(holder)` | chance / card | after_ambush |  | unique_per_source | verified (reference) |
| 72.52 | 4 | proc | `apply_card(holder)` | chance / card | after_ambush |  | unique_per_source | assumed |
| 73.11 | 4 | proc | `apply_card(holder)` | chance / card | after_snipe |  | unique_per_source | verified (reference) |
| 73.12 | 4 | proc | `remove_card(holder)` | chance / card | after_snipe |  | unique_per_source | assumed |
| 73.21 | 1 | stat | `ambush.range` | amount / - | held |  | sum | assumed |
| 73.22 | 1 | stat | `ambush.range` | amount / - | held |  | sum | assumed |
| 73.31 | 4 | proc | `apply_card(holder)` | chance / card | after_ambush |  | unique_per_source | assumed |
| 73.32 | 4 | proc | `apply_card(holder)` | chance / card | after_ambush |  | unique_per_source | assumed |
| 73.41 | 1 | proc | `restore(hp, pct_missing, killer)` | -amount / - | killed_by_player |  | unique_per_source | assumed |
| 73.42 | 1 | proc | `restore(hp, pct_missing, killer)` | amount / - | killed_by_player |  | unique_per_source | verified (reference) |
| 73.51 | 1 | stat | `crit.received_chance_snipe` | amount / - | held |  | sum | assumed |
| 73.52 | 1 | stat | `crit.received_chance_snipe` | amount / - | held |  | sum | assumed |
| 74.11 | 1 | state | `frozen_eternal` | param / - | held |  | max | verified (reference) |
| 74.12 | 1 | state | `frozen_eternal` | param / - | held |  | max | assumed |
| 74.21 | 1 | inert | unknown | unknown / unknown | held |  | unique_per_source | unknown |
| 74.22 | 1 | inert | unknown | unknown / unknown | held |  | unique_per_source | unknown |
| 74.31 | 1 | proc | `boss_script(punishment)` | param / - | by container |  | unique_per_source | assumed |
| 74.32 | 1 | proc | `boss_script(punishment)` | param / - | by container |  | unique_per_source | assumed |
| 74.41 | 2 | stat | `crit.chance` | amount / limit | held | by.heat | unique_per_source | verified (reference) |
| 74.42 | 2 | stat | `crit.chance` | amount / limit | held | by.heat | unique_per_source | assumed |
| 74.51 | 2 | proc | `special(fuel.heal)` | count / amount | by container |  | unique_per_source | verified (reference) |
| 74.52 | 2 | proc | `special(fuel.heal)` | count / amount | by container |  | unique_per_source | assumed |
| 75.11 | 2 | proc | `move(jump_back)` | chance / cells | by container |  | unique_per_source | verified (reference) |
| 75.12 | 2 | proc | `move(jump_back)` | chance / cells | by container |  | unique_per_source | assumed |
| 75.21 | 2 | proc | `move(push)` | chance / cells | by container |  | unique_per_source | verified (reference) |
| 75.22 | 2 | proc | `move(push)` | chance / cells | by container | pvp | unique_per_source | verified (reference) |
| 75.31 | 1 | stat | `effect_duration.melee` | amount / - | held |  | sum | assumed |
| 75.32 | 1 | stat | `effect_duration.melee` | -amount / - | held |  | sum | assumed |
| 75.41 | 1 | stat | `effect_duration.ranged` | amount / - | held |  | sum | verified (reference) |
| 75.42 | 1 | stat | `effect_duration.ranged` | -amount / - | held |  | sum | assumed |
| 75.51 | 1 | stat | `effect_duration.magic` | amount / - | held |  | sum | verified (reference) |
| 75.52 | 1 | stat | `effect_duration.magic` | -amount / - | held |  | sum | assumed |
| 76.11 | 1 | proc | `move(teleport_to_cursor)` | cells / - | by container |  | unique_per_source | verified (reference) |
| 76.12 | 1 | proc | `move(teleport_to_cursor)` | cells / - | by container |  | unique_per_source | assumed |
| 76.21 | 1 | stat | `gain.fairy_xp` | amount / - | held |  | sum | verified (reference) |
| 76.22 | 1 | stat | `gain.fairy_xp` | amount / - | held |  | sum | assumed |
| 76.31 | 1 | stat | `cooking.spice_save` | amount / - | held |  | sum | assumed |
| 76.32 | 1 | stat | `cooking.spice_save` | -amount / - | held |  | sum | assumed |
| 76.41 | 2 | proc | `special(fullness)` | amount / limit | by container |  | unique_per_source | assumed |
| 76.42 | 2 | proc | `special(fullness)` | amount / limit | by container |  | unique_per_source | assumed |
| 76.51 | 2 | proc | `special(fullness_random)` | amount / param | by container |  | unique_per_source | assumed |
| 76.52 | 2 | proc | `special(fullness_random)` | chance / amount | by container |  | unique_per_source | assumed |
| 77.11 | 3 | proc | `summon(monster)` | chance / monster | by container |  | unique_per_source | verified (reference) |
| 77.12 | 3 | proc | `summon(monster)` | chance / monster | by container |  | unique_per_source | assumed |
| 77.21 | 1 | proc | `restore(hp, pct_max, holder)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 77.22 | 1 | proc | `restore(hp, pct_max, holder)` | -amount / - | by container |  | unique_per_source | assumed |
| 77.31 | 1 | proc | `resource(holy)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 77.32 | 1 | proc | `resource(holy)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 77.41 | 1 | proc | `restore(hp, pct_caster_max, allies)` | amount / - | by container + cast |  | unique_per_source | verified (reference) |
| 77.42 | 1 | proc | `restore(hp, pct_caster_max, allies)` | amount / - | by container + cast | target.not_caster | unique_per_source | verified (reference) |
| 77.51 | 1 | damage | `dmg.total.skill` | amount / - | held | skill.ultimate | sum | assumed |
| 77.52 | 1 | damage | `dmg.total.skill` | amount / - | held | skill.ultimate | sum | assumed |
| 78.11 | 2 | proc | `modify_hit(dmg.total.soft_defence.all)` | chance / amount | defend | area.team_arena | unique_per_source | assumed |
| 78.12 | 2 | proc | `modify_hit(dmg.total.soft_defence.all)` | chance / -amount | defend | area.team_arena | unique_per_source | assumed |
| 78.21 | 2 | proc | `modify_hit(dmg.total.proc_attack)` | chance / amount | attack | area.team_arena | unique_per_source | assumed |
| 78.22 | 2 | proc | `modify_hit(dmg.total.proc_attack)` | chance / -amount | attack | area.team_arena | unique_per_source | assumed |
| 78.31 | 2 | proc | `extra_hit(second_basic)` | chance / amount | basic_attack |  | unique_per_source | verified (reference) |
| 78.32 | 2 | proc | `extra_hit(second_basic)` | chance / amount | basic_attack |  | unique_per_source | assumed |
| 78.41 | 2 | proc | `restore(hp, pct_max, holder)` | amount / limit | by container |  | unique_per_source | verified (reference) |
| 78.42 | 2 | proc | `restore(mp, pct_max, holder)` | amount / limit | by container |  | unique_per_source | verified (reference) |
| 78.51 | 2 | damage | `dmg.total.received` | threshold / -amount | held | holder.hp_below | unique_per_source | assumed |
| 78.52 | 2 | damage | `dmg.total.common` | threshold / amount | held | holder.hp_below | unique_per_source | assumed |
| 79.11 | 1 | proc | `special(arena.camera)` | param / - | by container |  | unique_per_source | assumed |
| 79.12 | 1 | proc | `special(arena.camera)` | param / - | by container |  | unique_per_source | assumed |
| 79.21 | 1 | proc | `special(arena.camera)` | param / - | by container |  | unique_per_source | assumed |
| 79.22 | 1 | proc | `special(arena.camera)` | param / - | by container |  | unique_per_source | assumed |
| 79.31 | 1 | proc | `special(arena.camera)` | param / - | by container |  | unique_per_source | assumed |
| 79.32 | 1 | proc | `special(arena.camera)` | param / - | by container |  | unique_per_source | assumed |
| 79.41 | 1 | proc | `special(arena.camera)` | param / - | by container |  | unique_per_source | assumed |
| 79.42 | 1 | proc | `special(arena.camera)` | param / - | by container |  | unique_per_source | assumed |
| 79.51 | 1 | stat | `see_hidden.nearby` | amount / - | held |  | max | assumed |
| 79.52 | 1 | stat | `see_hidden.nearby` | amount / - | held |  | max | assumed |
| 80.11 | 2 | proc | `summon(dark_clones)` | chance / count | by container |  | unique_per_source | verified (reference) |
| 80.12 | 2 | proc | `summon(dark_clones)` | chance / count | by container |  | unique_per_source | assumed |
| 80.21 | 2 | proc | `special(heal_to_damage)` | chance / - | by container |  | unique_per_source | assumed |
| 80.22 | 2 | proc | `special(heal_to_damage)` | chance / - | by container |  | unique_per_source | assumed |
| 80.31 | 2 | proc | `special(damage_to_heal)` | chance / seconds | defend |  | unique_per_source | assumed |
| 80.32 | 2 | proc | `special(damage_to_heal)` | chance / seconds | defend |  | unique_per_source | assumed |
| 80.41 | 2 | proc | `delay_cooldown` | chance / amount | attack |  | unique_per_source | assumed |
| 80.42 | 2 | proc | `delay_cooldown` | chance / amount | attack |  | unique_per_source | assumed |
| 80.51 | 2 | proc | `modify_hit(dmg.element.pct.shadow)` | chance / amount | attack | holder.shadow_fairy | unique_per_source | assumed |
| 80.52 | 2 | proc | `modify_hit(dmg.element.pct.shadow)` | chance / -amount | attack | holder.shadow_fairy | unique_per_source | assumed |
| 81.11 | 4 | proc | `apply_card(holder)` | chance / card | by container | holder.spirit | unique_per_source | verified (reference) |
| 81.12 | 4 | proc | `apply_card(holder)` | chance / card | by container | holder.no_spirit | unique_per_source | verified (reference) |
| 81.21 | 1 | stat | `forced_move_resist` | amount / - | held |  | unique_per_source | verified (reference) |
| 81.22 | 1 | stat | `forced_move_resist` | amount / - | held |  | unique_per_source | assumed |
| 81.31 | 1 | stat | `cooldown.magic_pct` | amount / - | held |  | sum | verified (reference) |
| 81.32 | 1 | stat | `cooldown.magic_pct` | -amount / - | held |  | sum | assumed |
| 81.41 | 7 | proc | `apply_card(holder)` | card / card | by container | holder.has_card | unique_per_source | assumed |
| 81.42 | 7 | proc | `apply_card(holder)` | card / card | by container | holder.has_card | unique_per_source | assumed |
| 81.51 | 4 | damage | `dmg.element.fairy` | amount / card | held | holder.has_card | unique_per_source | verified (reference) |
| 81.52 | 4 | damage | `dmg.element.fairy` | amount / card | held | holder.has_card | unique_per_source | assumed |
| 82.11 | 1 | proc | `special(attack_all_in_view)` | param / - | by container |  | unique_per_source | assumed |
| 82.12 | 1 | proc | `special(attack_all_in_view)` | param / - | by container |  | unique_per_source | assumed |
| 82.21 | 2 | proc | `damage(pct_max, opponent)` | amount / chance | attack |  | unique_per_source | verified (reference) |
| 82.22 | 2 | proc | `restore(hp, pct_of_damage, holder)` | -amount / chance | attack |  | unique_per_source | verified (reference) |
| 82.31 | 2 | state | `cannot_receive_buffs` | chance / level | held |  | max | assumed |
| 82.32 | 2 | state | `cannot_receive_buffs` | chance / level | held |  | max | assumed |
| 82.41 | 1 | state | `basic_attack_only` | param / - | held |  | max | verified (reference) |
| 82.42 | 1 | state | `basic_attack_only` | param / - | held |  | max | verified (reference) |
| 82.51 | 1 | state | `cannot_attack.timed` | seconds / - | held |  | max | verified (reference) |
| 82.52 | 1 | state | `cannot_attack.timed` | seconds / - | held |  | max | assumed |
| 83.11 | 1 | proc | `summon(thorn_bush)` | param / - | by container |  | unique_per_source | assumed |
| 83.12 | 1 | proc | `summon(thorn_bush)` | param / - | by container |  | unique_per_source | assumed |
| 83.21 | 1 | proc | `special(transform_target)` | param / - | by container |  | unique_per_source | assumed |
| 83.22 | 1 | proc | `special(transform_target)` | param / - | by container |  | unique_per_source | assumed |
| 83.31 | 1 | proc | `move(blink_forward)` | cells / - | by container |  | unique_per_source | assumed |
| 83.32 | 1 | proc | `move(blink_forward)` | cells / - | by container |  | unique_per_source | assumed |
| 83.41 | 1 | special | `meteor_count` | count / - | held |  | unique_per_source | assumed |
| 83.42 | 1 | special | `meteor_count` | count / - | held |  | unique_per_source | assumed |
| 83.51 | 1 | proc | `move(group_teleport)` | count / - | by container |  | unique_per_source | assumed |
| 83.52 | 1 | proc | `move(group_teleport)` | count / - | by container |  | unique_per_source | assumed |
| 84.11 | 2 | proc | `modify_hit(dmg.defence.ignore)` | chance / amount | attack |  | unique_per_source | assumed |
| 84.12 | 2 | proc | `modify_hit(dmg.defence.ignore)` | chance / amount | attack |  | unique_per_source | assumed |
| 84.21 | 2 | proc | `modify_hit(dmg.physical.crit_damage_received)` | chance / -amount | crit_taken |  | unique_per_source | assumed |
| 84.22 | 2 | proc | `modify_hit(dmg.physical.crit_damage_received)` | chance / -amount | crit_taken |  | unique_per_source | assumed |
| 84.31 | 1 | proc | `extra_hit(shadow_clone)` | chance / - | attack |  | unique_per_source | verified (reference) |
| 84.32 | 1 | proc | `extra_hit(shadow_clone)` | chance / - | attack |  | unique_per_source | assumed |
| 84.41 | 2 | proc | `steal_buffs` | level / count | attack |  | unique_per_source | verified (reference) |
| 84.42 | 2 | proc | `steal_buffs` | level / count | attack |  | unique_per_source | assumed |
| 84.51 | 2 | proc | `abort_transformation` | chance / seconds | attack |  | unique_per_source | assumed |
| 84.52 | 2 | proc | `abort_transformation` | chance / seconds | attack |  | unique_per_source | assumed |
| 85.11 | 1 | proc | `move(swap_places)` | param / - | by container |  | unique_per_source | assumed |
| 85.12 | 1 | proc | `move(swap_places)` | param / - | by container |  | unique_per_source | assumed |
| 85.21 | 1 | stat | `loss.reputation_on_death` | amount / - | held |  | sum | assumed |
| 85.22 | 1 | stat | `loss.reputation_on_death` | -amount / - | held |  | sum | verified (reference) |
| 85.31 | 1 | stat | `loss.champion_xp_on_death` | amount / - | held |  | sum | assumed |
| 85.32 | 1 | stat | `loss.champion_xp_on_death` | -amount / - | held |  | sum | verified (reference) |
| 85.41 | 1 | damage | `dmg.total.pvp_attack` | amount / - | held | faction.angel | sum | assumed |
| 85.42 | 1 | damage | `dmg.setter.cap_dealt` (cap) | amount / - | held | faction.angel | sum | assumed |
| 85.51 | 2 | damage | `dmg.total.pvp_attack` | amount / param | held | faction.demon | sum | assumed |
| 85.52 | 2 | damage | `dmg.setter.cap_dealt` (cap) | amount / param | held | faction.demon | sum | assumed |
| 85.61 | 2 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 85.62 | 2 | inert | empty | - / - | held |  | unique_per_source | assumed |
| 86.11 | 2 | proc | `reset_cooldown(holder)` | chance / - | attack_skill |  | unique_per_source | verified (reference) |
| 86.12 | 2 | proc | `reset_cooldown(holder)` | chance / - | attack_skill |  | unique_per_source | assumed |
| 86.21 | 4 | proc | `apply_card(allies)` | chance / card | by container |  | unique_per_source | verified (reference) |
| 86.22 | 4 | proc | `remove_card(allies)` | chance / card | by container |  | unique_per_source | assumed |
| 86.31 | 2 | proc | `modify_hit(dmg.total.vs_monster_type)` | chance / amount | attack | target.level_at_least_own | unique_per_source | assumed |
| 86.32 | 2 | proc | `modify_hit(dmg.total.vs_monster_type)` | chance / -amount | attack | target.level_at_least_own | unique_per_source | assumed |
| 86.41 | 2 | special | `block_debuffs` | count / level | held |  | unique_per_source | verified (reference) |
| 86.42 | 2 | special | `block_debuffs` | count / level | held |  | unique_per_source | assumed |
| 86.51 | 4 | proc | `apply_card(allies)` | chance / card | by container |  | unique_per_source | assumed |
| 86.52 | 4 | proc | `apply_card(allies)` | chance / card | by container |  | unique_per_source | assumed |
| 87.11 | 1 | stat | `gain.reputation` | amount / - | held |  | sum | verified (reference) |
| 87.12 | 1 | stat | `gain.reputation` | -amount / - | held |  | sum | assumed |
| 87.21 | 1 | stat | `gain.champion_xp` | amount / - | held |  | sum | verified (reference) |
| 87.22 | 1 | stat | `gain.champion_xp` | -amount / - | held |  | sum | assumed |
| 87.31 | 2 | special | `item_gift` | param / count | held |  | unique_per_source | assumed |
| 87.32 | 2 | special | `item_gift` | param / count | held |  | unique_per_source | assumed |
| 87.41 | 2 | proc | `cleanse(good, opponent)` | chance / param | attack |  | unique_per_source | verified (reference) |
| 87.42 | 2 | proc | `cleanse(good, opponent)` | chance / param | attack |  | unique_per_source | assumed |
| 87.51 | 1 | special | `bone_drake` | param / - | held |  | unique_per_source | assumed |
| 87.52 | 1 | special | `bone_drake` | param / - | held |  | unique_per_source | assumed |
| 88.11 | 2 | proc | `special(return_to_miniland)` | amount / amount | by container |  | unique_per_source | verified (reference) |
| 88.12 | 2 | proc | `special(return_to_miniland)` | amount / amount | by container |  | unique_per_source | assumed |
| 88.21 | 1 | damage | `dmg.base.flat.vs_hidden` | amount / - | held | target.hidden | sum | assumed |
| 88.22 | 1 | damage | `dmg.base.flat.vs_hidden` | amount / - | held | target.hidden | sum | assumed |
| 88.31 | 1 | damage | `dmg.total.received` | amount / - | held | from_hidden | sum | assumed |
| 88.32 | 1 | damage | `dmg.total.received` | -amount / - | held | from_hidden | sum | assumed |
| 88.41 | 1 | proc | `special(reveal_hidden)` | cells / - | by container |  | unique_per_source | verified (reference) |
| 88.42 | 1 | proc | `special(reveal_hidden)` | cells / - | by container |  | unique_per_source | assumed |
| 88.51 | 1 | special | `free_casts` | count / - | held |  | unique_per_source | verified (reference) |
| 88.52 | 1 | special | `free_casts` | count / - | held |  | unique_per_source | assumed |
| 89.11 | 1 | special | `stance` | param / - | held |  | unique_per_source | assumed |
| 89.12 | 1 | special | `stance` | param / - | held |  | unique_per_source | assumed |
| 89.21 | 6 | proc | `reset_cooldown(holder)` | chance / skill | by container |  | unique_per_source | verified (reference) |
| 89.22 | 6 | proc | `reset_cooldown(holder)` | chance / skill | by container |  | unique_per_source | verified (reference) |
| 89.31 | 2 | state | `cannot_use_buffs` | chance / level | held |  | max | assumed |
| 89.32 | 2 | state | `cannot_use_buffs` | chance / level | held |  | max | assumed |
| 89.41 | 1 | stat | `gain.combat_and_job_xp` | amount / - | held |  | sum | verified (reference) |
| 89.42 | 1 | stat | `gain.combat_and_job_xp` | amount / - | held |  | sum | assumed |
| 89.51 | 1 | proc | `extra_hit(magic_arrow)` | chance / - | attack_skill | attack.magic_or_ranged_skill | unique_per_source | verified (reference) |
| 89.52 | 1 | proc | `extra_hit(magic_arrow)` | chance / - | attack_skill |  | unique_per_source | assumed |
| 90.11 | 2 | proc | `modify_hit(dmg.total.received)` | chance / amount | defend | attack.fire | unique_per_source | assumed |
| 90.12 | 2 | proc | `modify_hit(dmg.total.received)` | chance / -amount | defend | attack.fire | unique_per_source | assumed |
| 90.21 | 2 | damage | `dmg.total.pve_area` + `dmg.total.pve_area` | amount / - + - / amount | held | area.sealed_vessels + area.land_of_death | sum | verified (reference) |
| 90.22 | 2 | damage | `dmg.total.pve_area` + `dmg.total.pve_area` | amount / - + - / amount | held | area.sealed_vessels + area.land_of_death | sum | assumed |
| 90.31 | 2 | damage | `dmg.total.pvp_attack` + `move.speed.flat` | amount / - + - / amount | held | area.rainbow_battle | sum | verified (reference) |
| 90.32 | 2 | damage | `dmg.total.pvp_attack` + `move.speed.flat` | amount / - + - / amount | held | area.rainbow_battle | sum | assumed |
| 90.41 | 2 | damage | `dmg.total.pve_area` + `dmg.total.pve_area` | amount / - + - / amount | held | area.sealed_vessels + area.glacernon | sum | assumed |
| 90.42 | 2 | damage | `dmg.total.pve_area` + `dmg.total.pve_area` | amount / - + - / amount | held | area.sealed_vessels + area.glacernon | sum | assumed |
| 90.51 | 2 | proc | `resource(holy)` | threshold / amount | attack | target.hp_below | unique_per_source | verified (reference) |
| 90.52 | 2 | proc | `resource(holy)` | threshold / amount | attack | target.hp_below | unique_per_source | assumed |
| 91.11 | 4 | proc | `apply_card(holder)` | chance / card | dodge |  | unique_per_source | verified (reference) |
| 91.12 | 4 | proc | `apply_card(holder)` | chance / card | dodge |  | unique_per_source | assumed |
| 91.21 | 4 | state | `enlightenment` | param / card | held |  | max | assumed |
| 91.22 | 4 | state | `enlightenment` | param / card | held |  | max | assumed |
| 91.31 | 2 | state | `unlock.full_moon_skills` | param / param | held |  | max | assumed |
| 91.32 | 2 | state | `unlock.full_moon_skills` | param / param | held |  | max | assumed |
| 91.41 | 2 | state | `unlock.lotus_skills` | param / param | held |  | max | verified (reference) |
| 91.42 | 2 | state | `unlock.lotus_skills` | param / param | held |  | max | assumed |
| 91.51 | 4 | special | `mark_of_the_moon` | amount / card | held |  | unique_per_source | verified (reference) |
| 91.52 | 4 | special | `mark_of_the_moon` | -amount / card | held |  | unique_per_source | assumed |
| 92.11 | 4 | proc | `apply_card(holder)` | chance / card | defend |  | unique_per_source | assumed |
| 92.12 | 4 | proc | `apply_card(holder)` | chance / card | defend |  | unique_per_source | assumed |
| 92.21 | 2 | proc | `apply_card(holder)` | chance / param | attack_skill |  | unique_per_source | verified (reference) |
| 92.22 | 2 | proc | `apply_card(holder)` | chance / param | attack_skill |  | unique_per_source | assumed |
| 92.31 | 4 | special | `mark_of_the_full_moon` | amount / card | held |  | unique_per_source | assumed |
| 92.32 | 4 | special | `mark_of_the_full_moon` | amount / card | held |  | unique_per_source | assumed |
| 92.41 | 0 | special | `bound_by_full_moon` | - / - | held |  | unique_per_source | verified (reference) |
| 92.42 | 0 | special | `bound_by_full_moon` | - / - | held |  | unique_per_source | assumed |
| 92.51 | 7 | state | `skill.requires_card` | card / param | held |  | max | verified (reference) |
| 92.52 | 7 | state | `skill.no_heat_skills` | param / param | held |  | max | assumed |
| 93.11 | 1 | damage | `dmg.element.pct.fire` | amount / - | held |  | sum | verified (reference) |
| 93.12 | 1 | damage | `dmg.element.pct.fire` | -amount / - | held |  | sum | assumed |
| 93.21 | 1 | damage | `dmg.element.pct.water` | amount / - | held |  | sum | verified (reference) |
| 93.22 | 1 | damage | `dmg.element.pct.water` | -amount / - | held |  | sum | assumed |
| 93.31 | 1 | damage | `dmg.element.pct.light` | amount / - | held |  | sum | verified (reference) |
| 93.32 | 1 | damage | `dmg.element.pct.light` | -amount / - | held |  | sum | verified (reference) |
| 93.41 | 1 | damage | `dmg.element.pct.shadow` | amount / - | held |  | sum | verified (reference) |
| 93.42 | 1 | damage | `dmg.element.pct.shadow` | -amount / - | held |  | sum | assumed |
| 93.51 | 1 | damage | `dmg.element.pct.all` | amount / - | held |  | sum | verified (reference) |
| 93.52 | 1 | damage | `dmg.element.pct.all` | -amount / - | held |  | sum | verified (reference) |
| 94.11 | 1 | stat | `resistance.pct.all` | amount / - | held |  | sum | assumed |
| 94.12 | 1 | stat | `resistance.pct.all` | -amount / - | held |  | sum | assumed |
| 94.21 | 1 | stat | `resistance.pct.fire` | amount / - | held |  | sum | assumed |
| 94.22 | 1 | stat | `resistance.pct.fire` | -amount / - | held |  | sum | assumed |
| 94.31 | 1 | stat | `resistance.pct.water` | amount / - | held |  | sum | assumed |
| 94.32 | 1 | stat | `resistance.pct.water` | -amount / - | held |  | sum | assumed |
| 94.41 | 1 | stat | `resistance.pct.light` | amount / - | held |  | sum | assumed |
| 94.42 | 1 | stat | `resistance.pct.light` | -amount / - | held |  | sum | assumed |
| 94.51 | 1 | stat | `resistance.pct.shadow` | amount / - | held |  | sum | assumed |
| 94.52 | 1 | stat | `resistance.pct.shadow` | -amount / - | held |  | sum | assumed |
| 95.11 | 1 | stat | `drop.double_chance` | amount / - | held |  | sum | verified (reference) |
| 95.12 | 1 | stat | `drop.none_chance` | amount / - | held |  | sum | verified (reference) |
| 95.21 | 4 | proc | `apply_card(opponent)` | chance / card | attack |  | unique_per_source | verified (reference) |
| 95.22 | 4 | proc | `apply_card(opponent)` | chance / card | attack |  | unique_per_source | assumed |
| 95.31 | 4 | proc | `apply_card(holder)` | chance / card | attack |  | unique_per_source | verified (reference) |
| 95.32 | 4 | proc | `apply_card(holder)` | chance / card | attack |  | unique_per_source | assumed |
| 95.41 | 4 | proc | `apply_card(opponent)` | chance / card | defend |  | unique_per_source | verified (reference) |
| 95.42 | 4 | proc | `apply_card(opponent)` | chance / card | defend |  | unique_per_source | assumed |
| 95.51 | 4 | proc | `apply_card(holder)` | chance / card | defend |  | unique_per_source | verified (reference) |
| 95.52 | 4 | proc | `apply_card(holder)` | chance / card | defend |  | unique_per_source | assumed |
| 96.11 | 1 | stat | `element.fairy` | amount / - | held |  | sum | verified (reference) |
| 96.12 | 1 | stat | `element.fairy` | -amount / - | held |  | sum | assumed |
| 96.21 | 2 | proc | `modify_hit(dmg.element.fairy)` | chance / amount | attack |  | unique_per_source | verified (reference) |
| 96.22 | 2 | proc | `modify_hit(dmg.element.fairy)` | chance / -amount | attack |  | unique_per_source | assumed |
| 96.31 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | pve | sum | verified (reference) |
| 96.32 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | pve | sum | assumed |
| 96.41 | 1 | stat | `fishing.extra_fish` | amount / - | held |  | sum | assumed |
| 96.42 | 1 | stat | `fishing.extra_fish` | amount / - | held |  | sum | assumed |
| 96.51 | 1 | stat | `fishing.rare_fish` | amount / - | held |  | sum | assumed |
| 96.52 | 1 | stat | `fishing.rare_fish` | amount / - | held |  | sum | assumed |
| 97.11 | 4 | proc | `apply_card_by_hp(pct_current)` | param / card | attack |  | unique_per_source | assumed |
| 97.12 | 4 | proc | `apply_card_by_hp(pct_missing)` | param / card | attack |  | unique_per_source | verified (reference) |
| 97.21 | 1 | proc | `resource(ultimate)` | amount / - | attack |  | unique_per_source | assumed |
| 97.22 | 1 | proc | `resource(ultimate)` | amount / - | block |  | unique_per_source | verified (reference) |
| 97.31 | 1 | state | `unlock.ultimate_skills` | param / param | held |  | max | verified (reference) |
| 97.32 | 1 | state | `unlock.ultimate_skills` | param / param | held |  | max | assumed |
| 97.41 | 4 | proc | `apply_card(holder)` | chance / card | hit_by_shadow |  | unique_per_source | assumed |
| 97.42 | 4 | proc | `apply_card(holder)` | chance / card | hit_by_shadow |  | unique_per_source | assumed |
| 97.51 | 1 | damage | `dmg.total.common` + `dmg.defence.pct` | amount / - + amount / - | held | per.debuff_on_holder | sum | assumed |
| 97.52 | 1 | damage | `dmg.total.common` + `dmg.defence.pct` | amount / - + amount / - | held | per.buff_on_holder | sum | assumed |
| 98.11 | 2 | proc | `modify_hit(dmg.element.taken.all)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 98.12 | 2 | proc | `modify_hit(dmg.element.taken.all)` | chance / -amount | defend |  | unique_per_source | assumed |
| 98.21 | 2 | proc | `modify_hit(dmg.element.taken.fire)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 98.22 | 2 | proc | `modify_hit(dmg.element.taken.fire)` | chance / -amount | defend |  | unique_per_source | verified (reference) |
| 98.31 | 2 | proc | `modify_hit(dmg.element.taken.water)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 98.32 | 2 | proc | `modify_hit(dmg.element.taken.water)` | chance / -amount | defend |  | unique_per_source | verified (reference) |
| 98.41 | 2 | proc | `modify_hit(dmg.element.taken.light)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 98.42 | 2 | proc | `modify_hit(dmg.element.taken.light)` | chance / -amount | defend |  | unique_per_source | verified (reference) |
| 98.51 | 2 | proc | `modify_hit(dmg.element.taken.shadow)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 98.52 | 2 | proc | `modify_hit(dmg.element.taken.shadow)` | chance / -amount | defend |  | unique_per_source | verified (reference) |
| 99.11 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.low_level_plant | sum | verified (reference) |
| 99.12 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.low_level_plant | sum | assumed |
| 99.21 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.low_level_animal | sum | verified (reference) |
| 99.22 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.low_level_animal | sum | assumed |
| 99.31 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.low_level_monster | sum | verified (reference) |
| 99.32 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.low_level_monster | sum | assumed |
| 99.41 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.kovolt | sum | verified (reference) |
| 99.42 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.kovolt | sum | assumed |
| 99.51 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.catsy | sum | verified (reference) |
| 99.52 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.catsy | sum | assumed |
| 100.11 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.low_level_spirit | sum | verified (reference) |
| 100.12 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.low_level_spirit | sum | assumed |
| 100.21 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.angel | sum | verified (reference) |
| 100.22 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.angel | sum | assumed |
| 100.31 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.demon | sum | verified (reference) |
| 100.32 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.demon | sum | assumed |
| 100.41 | 1 | damage | `dmg.total.vs_monster_type` | amount / - | held | target.low_level_undead | sum | verified (reference) |
| 100.42 | 1 | damage | `dmg.total.vs_monster_type` | -amount / - | held | target.low_level_undead | sum | assumed |
| 100.51 | 1 | stat | `miniland.production_cost_pct` | -amount / - | held |  | sum | assumed |
| 100.52 | 1 | stat | `miniland.production_cost_pct` | amount / - | held |  | sum | assumed |
| 101.11 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.land_of_death | sum | verified (reference) |
| 101.12 | 1 | damage | `dmg.total.pve_area` | -amount / - | held | area.land_of_death | sum | assumed |
| 101.21 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.sealed_vessels | sum | verified (reference) |
| 101.22 | 1 | damage | `dmg.total.pve_area` | -amount / - | held | area.sealed_vessels | sum | assumed |
| 101.31 | 1 | stat | `gain.xp` | amount / - | held |  | sum | verified (reference) |
| 101.32 | 1 | stat | `gain.xp` | -amount / - | held |  | sum | assumed |
| 101.41 | 1 | stat | `gain.job_xp` | amount / - | held |  | sum | verified (reference) |
| 101.42 | 1 | stat | `gain.job_xp` | -amount / - | held |  | sum | assumed |
| 101.51 | 1 | stat | `dodge.pct` | amount / - | held |  | sum | assumed |
| 101.52 | 1 | stat | `dodge.pct` | -amount / - | held |  | sum | assumed |
| 102.11 | 1 | stat | `sp_points.attack` | amount / - | held |  | sum | verified (reference) |
| 102.12 | 1 | stat | `sp_points.attack` | -amount / - | held |  | sum | assumed |
| 102.21 | 1 | stat | `sp_points.defence` | amount / - | held |  | sum | verified (reference) |
| 102.22 | 1 | stat | `sp_points.defence` | -amount / - | held |  | sum | assumed |
| 102.31 | 1 | stat | `sp_points.element` | amount / - | held |  | sum | verified (reference) |
| 102.32 | 1 | stat | `sp_points.element` | -amount / - | held |  | sum | assumed |
| 102.41 | 1 | stat | `sp_points.hpmp` | amount / - | held |  | sum | verified (reference) |
| 102.42 | 1 | stat | `sp_points.hpmp` | -amount / - | held |  | sum | assumed |
| 102.51 | 1 | stat | `hit.pct` | amount / - | held |  | sum | assumed |
| 102.52 | 1 | stat | `hit.pct` | -amount / - | held |  | sum | assumed |
| 103.11 | 1 | damage | `dmg.base.attack_pct.all` | amount / - | held |  | sum | verified (owner) |
| 103.12 | 1 | damage | `dmg.base.attack_pct.all` | -amount / - | held |  | sum | verified (owner) |
| 103.21 | 1 | damage | `dmg.base.attack_pct.melee` | amount / - | held |  | sum | verified (calculator) |
| 103.22 | 1 | damage | `dmg.base.attack_pct.melee` | -amount / - | held |  | sum | verified (owner) |
| 103.31 | 1 | damage | `dmg.base.attack_pct.ranged` | amount / - | held |  | sum | verified (owner) |
| 103.32 | 1 | damage | `dmg.base.attack_pct.ranged` | -amount / - | held |  | sum | verified (owner) |
| 103.41 | 1 | damage | `dmg.base.attack_pct.magic` | amount / - | held |  | sum | verified (owner) |
| 103.42 | 1 | damage | `dmg.base.attack_pct.magic` | -amount / - | held |  | sum | verified (owner) |
| 103.51 | 1 | stat | `concentration.pct` | amount / - | held |  | sum | assumed |
| 103.52 | 1 | stat | `concentration.pct` | -amount / - | held |  | sum | assumed |
| 104.11 | 2 | proc | `reflect(pct)` | chance / amount | defend |  | unique_per_source | verified (reference) |
| 104.12 | 2 | proc | `reflect(pct)` | chance / amount | defend |  | unique_per_source | assumed |
| 104.21 | 2 | proc | `damage(flat, enemies)` | cells / amount | every 1.5 s |  | unique_per_source | assumed |
| 104.22 | 2 | proc | `damage(flat, enemies)` | cells / amount | every 1.5 s |  | unique_per_source | assumed |
| 104.31 | 3 | proc | `summon(monster)` | chance / monster | defend |  | unique_per_source | assumed |
| 104.32 | 3 | proc | `summon(two)` | chance / monster | defend |  | unique_per_source | verified (reference) |
| 104.41 | 1 | damage | `dmg.total.common` | amount / - | held | mates | sum | assumed |
| 104.42 | 1 | damage | `dmg.total.common` | amount / - | held | mates | sum | assumed |
| 104.51 | 4 | proc | `apply_card(enemies)` | cells / card | every 1.5 s |  | unique_per_source | verified (reference) |
| 104.52 | 4 | proc | `apply_card(allies)` | cells / card | every 1.5 s |  | unique_per_source | verified (reference) |
| 105.11 | 1 | proc | `rune_power(apocalypse)` | chance / card | attack |  | unique_per_source | assumed |
| 105.12 | 1 | proc | `rune_power(apocalypse)` | chance / card | attack |  | unique_per_source | assumed |
| 105.21 | 2 | proc | `rune_power(reflection)` | chance / card | attack |  | unique_per_source | assumed |
| 105.22 | 2 | proc | `rune_power(reflection)` | chance / card | attack |  | unique_per_source | assumed |
| 105.31 | 1 | proc | `rune_power(wolf)` | chance / card | attack |  | unique_per_source | assumed |
| 105.32 | 1 | proc | `rune_power(wolf)` | chance / card | attack |  | unique_per_source | assumed |
| 105.41 | 1 | proc | `rune_power(knockback)` | chance / card | attack | pvp | unique_per_source | assumed |
| 105.42 | 1 | proc | `rune_power(knockback)` | chance / card | defend | pvp | unique_per_source | assumed |
| 105.51 | 1 | proc | `rune_power(explosion)` | chance / card | attack |  | unique_per_source | assumed |
| 105.52 | 1 | proc | `rune_power(explosion)` | chance / card | attack |  | unique_per_source | assumed |
| 106.11 | 1 | proc | `rune_power(agility)` | chance / card | attack |  | unique_per_source | assumed |
| 106.12 | 1 | proc | `rune_power(agility)` | chance / card | attack |  | unique_per_source | assumed |
| 106.21 | 1 | proc | `rune_power(lightning)` | chance / card | attack |  | unique_per_source | assumed |
| 106.22 | 1 | proc | `rune_power(lightning)` | chance / card | attack |  | unique_per_source | assumed |
| 106.31 | 1 | proc | `rune_power(curse)` | chance / card | attack |  | unique_per_source | assumed |
| 106.32 | 1 | proc | `rune_power(curse)` | chance / card | attack |  | unique_per_source | assumed |
| 106.41 | 1 | proc | `rune_power(bear)` | chance / card | attack |  | unique_per_source | assumed |
| 106.42 | 1 | proc | `rune_power(bear)` | chance / card | attack |  | unique_per_source | assumed |
| 106.51 | 1 | proc | `rune_power(frost)` | chance / card | attack |  | unique_per_source | assumed |
| 106.52 | 1 | proc | `rune_power(frost)` | chance / card | attack |  | unique_per_source | assumed |
| 107.11 | 2 | special | `magic_armour_pool` | limit / card | held |  | unique_per_source | assumed |
| 107.12 | 2 | special | `magic_armour_pool` | limit / card | held |  | unique_per_source | assumed |
| 107.21 | 2 | proc | `modify_hit(dmg.element.taken.all)` | chance / amount | defend |  | unique_per_source | assumed |
| 107.22 | 2 | proc | `modify_hit(dmg.element.taken.all)` | chance / -amount | defend |  | unique_per_source | assumed |
| 107.31 | 1 | stat | `additional_hp.max_pct` | amount / - | held |  | sum | assumed |
| 107.32 | 1 | stat | `additional_hp.max_pct` | -amount / - | held |  | sum | assumed |
| 107.41 | 1 | proc | `special(ignore_block)` | chance / - | attack |  | unique_per_source | assumed |
| 107.42 | 1 | proc | `special(ignore_block)` | chance / - | attack |  | unique_per_source | assumed |
| 107.51 | 1 | stat | `dodge.pct` | amount / - | held |  | sum | assumed |
| 107.52 | 1 | stat | `hit.pct` | amount / - | held |  | sum | assumed |
| 108.11 | 2 | proc | `reflect(crit_pct)` | chance / amount | crit_taken |  | unique_per_source | assumed |
| 108.12 | 2 | proc | `reflect(crit_pct)` | chance / amount | crit_taken |  | unique_per_source | assumed |
| 108.21 | 2 | stat | `dodge.chance_by_missing_hp` | amount / param | held | by.missing_hp | unique_per_source | assumed |
| 108.22 | 2 | stat | `dodge.chance_by_missing_hp` | amount / param | held | by.missing_hp | unique_per_source | assumed |
| 108.31 | 2 | damage | `dmg.total.final_crit` | amount / stacks | held | per.crit | unique_per_source | assumed |
| 108.32 | 2 | damage | `dmg.total.final_crit` | amount / stacks | held | per.crit | unique_per_source | assumed |
| 108.41 | 2 | proc | `special(mana_shield)` | chance / amount | defend |  | unique_per_source | assumed |
| 108.42 | 2 | proc | `special(mana_shield)` | chance / amount | defend |  | unique_per_source | assumed |
| 108.51 | 1 | damage | `dmg.base.flat.from_magic_defence` | amount / - | held |  | sum | verified (reference) |
| 108.52 | 1 | damage | `dmg.base.flat.from_magic_defence` | amount / - | held |  | sum | assumed |
| 109.11 | 2 | proc | `modify_hit(dmg.total.tattoo_proc)` | chance / amount | attack |  | unique_per_source | verified (reference) |
| 109.12 | 2 | proc | `modify_hit(dmg.total.tattoo_proc)` | chance / amount | attack |  | unique_per_source | assumed |
| 109.21 | 2 | proc | `modify_hit(dmg.total.tattoo_proc)` | chance / amount | attack |  | unique_per_source | verified (reference) |
| 109.22 | 2 | proc | `modify_hit(dmg.total.tattoo_proc)` | chance / amount | attack |  | unique_per_source | assumed |
| 109.31 | 2 | proc | `modify_hit(dmg.total.tattoo_proc)` | chance / amount | attack |  | unique_per_source | verified (reference) |
| 109.32 | 2 | proc | `modify_hit(dmg.total.tattoo_proc)` | chance / amount | attack |  | unique_per_source | assumed |
| 109.41 | 2 | proc | `modify_hit(dmg.total.tattoo_proc)` | chance / amount | attack |  | unique_per_source | verified (reference) |
| 109.42 | 2 | proc | `modify_hit(dmg.total.tattoo_proc)` | chance / amount | attack |  | unique_per_source | assumed |
| 109.51 | 2 | proc | `modify_hit(dmg.element.pct.all)` | chance / amount | debuff_received |  | unique_per_source | assumed |
| 109.52 | 2 | proc | `modify_hit(dmg.element.pct.all)` | chance / amount | debuff_received |  | unique_per_source | assumed |
| 110.11 | 1 | proc | `restore(hp, flat, holder)` | amount / - | dodge |  | unique_per_source | verified (reference) |
| 110.12 | 1 | proc | `restore(hp, flat, holder)` | amount / - | dodge |  | unique_per_source | assumed |
| 110.21 | 1 | proc | `monster_hook(beast_king_target)` | param / - | by container |  | unique_per_source | assumed |
| 110.22 | 1 | proc | `monster_hook(beast_king_target)` | param / - | by container |  | unique_per_source | assumed |
| 110.31 | 1 | stat | `hp.max.pct` | amount / - | held |  | sum | verified (reference) |
| 110.32 | 1 | stat | `hp.max.pct` | -amount / - | held |  | sum | assumed |
| 110.41 | 1 | stat | `mp.max.pct` | amount / - | held |  | sum | assumed |
| 110.42 | 1 | stat | `mp.max.pct` | -amount / - | held |  | sum | assumed |
| 110.51 | 1 | proc | `restore(hp, pct_missing, holder)` | amount / - | dodge |  | unique_per_source | verified (reference) |
| 110.52 | 1 | proc | `restore(hp, pct_missing, holder)` | amount / - | dodge |  | unique_per_source | assumed |
| 111.11 | 1 | proc | `restore(hp, pct_max, mates)` | amount / - | kill |  | unique_per_source | verified (reference) |
| 111.12 | 1 | proc | `restore(hp, pct_max, mates)` | amount / - | kill |  | unique_per_source | assumed |
| 111.21 | 1 | proc | `restore(hp, pct_max, owner)` | amount / - | mate_death |  | unique_per_source | verified (reference) |
| 111.22 | 1 | proc | `restore(hp, pct_max, mates)` | amount / - | mate_death |  | unique_per_source | verified (reference) |
| 111.31 | 4 | proc | `apply_card(holder)` | chance / card | kill |  | unique_per_source | verified (reference) |
| 111.32 | 4 | proc | `apply_card(mates)` | chance / card | kill |  | unique_per_source | assumed |
| 111.41 | 2 | proc | `special(mates.attack)` | chance / amount | kill |  | unique_per_source | assumed |
| 111.42 | 2 | proc | `special(mates.defence)` | chance / amount | kill |  | unique_per_source | assumed |
| 111.51 | 2 | proc | `restore(hp, pct_max, mates)` | chance / amount | kill |  | unique_per_source | assumed |
| 111.52 | 2 | proc | `restore(hp, pct_max, mates)` | chance / amount | kill |  | unique_per_source | assumed |
| 112.11 | 1 | damage | `dmg.total.common` | amount / - | held | after_mate_kill | sum | assumed |
| 112.12 | 1 | damage | `dmg.defence.pct` | amount / - | held | after_mate_kill | sum | assumed |
| 112.21 | 4 | proc | `apply_card(enemies)` | cells / card | death |  | unique_per_source | verified (reference) |
| 112.22 | 4 | proc | `apply_card(mates)` | cells / card | death |  | unique_per_source | verified (reference) |
| 112.31 | 4 | proc | `apply_card(holder)` | chance / card | all_mates_down |  | unique_per_source | assumed |
| 112.32 | 4 | proc | `apply_card(holder)` | chance / card | all_mates_down |  | unique_per_source | assumed |
| 112.41 | 4 | proc | `apply_card(mates)` | unknown / card | kill |  | unique_per_source | assumed |
| 112.42 | 4 | proc | `apply_card(mates)` | unknown / card | kill |  | unique_per_source | assumed |
| 112.51 | 1 | proc | `summon(squad)` | group / - | by container |  | unique_per_source | assumed |
| 112.52 | 1 | proc | `summon(squad)` | group / - | by container |  | unique_per_source | assumed |
| 113.11 | 2 | stat | `squad.attack` | amount / param | held |  | sum | assumed |
| 113.12 | 2 | stat | `squad.defence` | amount / param | held |  | sum | assumed |
| 113.21 | 4 | proc | `apply_card(mates)` | chance / card | by container |  | unique_per_source | verified (reference) |
| 113.22 | 4 | proc | `apply_card(mates)` | chance / card | by container |  | unique_per_source | assumed |
| 113.31 | 1 | proc | `resource(grav)` | -amount / - | basic_attack |  | unique_per_source | assumed |
| 113.32 | 1 | proc | `resource(anti_grav)` | -amount / - | basic_attack |  | unique_per_source | assumed |
| 113.41 | 0 | state | `skills_locked.gravitation` | - / - | held |  | max | verified (reference) |
| 113.42 | 0 | state | `skills_locked.anti_gravitation` | - / - | held |  | max | verified (reference) |
| 113.51 | 1 | proc | `resource(grav)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 113.52 | 1 | proc | `resource(anti_grav)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 114.11 | 2 | proc | `modify_hit(dmg.total.received)` | chance / amount | defend | attack.fire | unique_per_source | verified (reference) |
| 114.12 | 2 | proc | `modify_hit(dmg.total.received)` | chance / -amount | defend | attack.fire | unique_per_source | verified (reference) |
| 114.21 | 2 | proc | `modify_hit(dmg.total.received)` | chance / amount | defend | attack.water | unique_per_source | verified (reference) |
| 114.22 | 2 | proc | `modify_hit(dmg.total.received)` | chance / -amount | defend | attack.water | unique_per_source | verified (reference) |
| 114.31 | 2 | proc | `modify_hit(dmg.total.received)` | chance / amount | defend | attack.light | unique_per_source | verified (reference) |
| 114.32 | 2 | proc | `modify_hit(dmg.total.received)` | chance / -amount | defend | attack.light | unique_per_source | verified (reference) |
| 114.41 | 2 | proc | `modify_hit(dmg.total.received)` | chance / amount | defend | attack.shadow | unique_per_source | verified (reference) |
| 114.42 | 2 | proc | `modify_hit(dmg.total.received)` | chance / -amount | defend | attack.shadow | unique_per_source | verified (reference) |
| 114.51 | 1 | damage | `dmg.base.soft_received` | -amount / - | held |  | sum | assumed |
| 114.52 | 1 | damage | `dmg.base.soft_received` | -amount / - | held |  | sum | assumed |
| 115.11 | 1 | stat | `fishing.catch` | amount / - | held |  | sum | assumed |
| 115.12 | 1 | stat | `fishing.catch` | -amount / - | held |  | sum | assumed |
| 115.21 | 1 | stat | `fishing.line_break` | amount / - | held |  | sum | assumed |
| 115.22 | 1 | stat | `fishing.line_break` | -amount / - | held |  | sum | verified (reference) |
| 115.31 | 1 | stat | `fishing.bait_save` | amount / - | held |  | sum | verified (reference) |
| 115.32 | 1 | stat | `fishing.bait_save` | amount / - | held |  | sum | assumed |
| 115.41 | 2 | proc | `special(fish_size)` | chance / amount | by container |  | unique_per_source | assumed |
| 115.42 | 2 | proc | `special(fish_size)` | chance / -amount | by container |  | unique_per_source | assumed |
| 115.51 | 1 | stat | `gain.fishing_xp` | amount / - | held |  | sum | verified (reference) |
| 115.52 | 1 | stat | `gain.fishing_xp` | -amount / - | held |  | sum | assumed |
| 116.11 | 1 | proc | `rune_power(cleansing_armour)` | chance / card | defend |  | unique_per_source | assumed |
| 116.12 | 1 | proc | `rune_power(cleansing_armour)` | chance / card | defend |  | unique_per_source | assumed |
| 116.21 | 1 | proc | `rune_power(regeneration)` | chance / card | defend |  | unique_per_source | assumed |
| 116.22 | 1 | proc | `rune_power(regeneration)` | chance / card | defend |  | unique_per_source | assumed |
| 116.31 | 1 | proc | `rune_power(flame)` | chance / card | defend |  | unique_per_source | assumed |
| 116.32 | 1 | proc | `rune_power(flame)` | chance / card | defend |  | unique_per_source | assumed |
| 116.41 | 1 | proc | `rune_power(purity)` | chance / card | defend |  | unique_per_source | assumed |
| 116.42 | 1 | proc | `rune_power(purity)` | chance / card | defend |  | unique_per_source | assumed |
| 116.51 | 1 | proc | `rune_power(resistance)` | chance / card | defend |  | unique_per_source | assumed |
| 116.52 | 1 | proc | `rune_power(resistance)` | chance / card | defend |  | unique_per_source | assumed |
| 117.11 | 1 | proc | `rune_power(blood)` | chance / card | defend |  | unique_per_source | assumed |
| 117.12 | 1 | proc | `rune_power(blood)` | chance / card | defend |  | unique_per_source | assumed |
| 117.21 | 1 | proc | `rune_power(conversion)` | chance / card | defend |  | unique_per_source | assumed |
| 117.22 | 1 | proc | `rune_power(conversion)` | chance / card | defend |  | unique_per_source | assumed |
| 117.31 | 1 | proc | `rune_power(unyielding)` | chance / card | defend |  | unique_per_source | assumed |
| 117.32 | 1 | proc | `rune_power(unyielding)` | chance / card | defend |  | unique_per_source | assumed |
| 117.41 | 1 | proc | `rune_power(instinct)` | chance / card | defend |  | unique_per_source | assumed |
| 117.42 | 1 | proc | `rune_power(instinct)` | chance / card | defend |  | unique_per_source | assumed |
| 117.51 | 1 | proc | `rune_power(healing)` | chance / card | defend |  | unique_per_source | assumed |
| 117.52 | 1 | proc | `rune_power(healing)` | chance / card | defend |  | unique_per_source | assumed |
| 118.11 | 0 | state | `armour_pierced` | - / - | held |  | max | verified (reference) |
| 118.12 | 0 | state | `armour_pierced.thorough` | - / - | held |  | max | verified (reference) |
| 118.21 | 1 | damage | `dmg.total.skill` | amount / - | held | target.pierced | sum | verified (reference) |
| 118.22 | 1 | damage | `dmg.total.skill` | amount / - | held | target.pierced | sum | assumed |
| 118.31 | 4 | damage | `dmg.physical.crit_damage` | amount / card | held | holder.has_card | unique_per_source | verified (reference) |
| 118.32 | 4 | damage | `dmg.physical.crit_damage` | -amount / card | held | holder.has_card | unique_per_source | assumed |
| 118.41 | 4 | stat | `crit.chance` | amount / card | held | holder.has_card | unique_per_source | verified (reference) |
| 118.42 | 4 | stat | `crit.chance` | -amount / card | held | holder.has_card | unique_per_source | assumed |
| 118.51 | 7 | proc | `apply_card(holder)` | card / card | block | holder.has_card | unique_per_source | assumed |
| 118.52 | 7 | proc | `apply_card(opponent)` | card / card | attack | holder.has_card | unique_per_source | assumed |
| 119.11 | 2 | damage | `dmg.total.common` | amount / limit | held | by.heat | unique_per_source | assumed |
| 119.12 | 2 | damage | `dmg.total.common` | amount / limit | held | by.heat | unique_per_source | assumed |
| 119.21 | 2 | stat | `attack.range` | amount / limit | held | by.heat | unique_per_source | verified (reference) |
| 119.22 | 2 | stat | `attack.range` | amount / limit | held | by.heat | unique_per_source | assumed |
| 119.31 | 2 | stat | `aoe.radius_pct` | amount / limit | held | by.heat | unique_per_source | assumed |
| 119.32 | 2 | stat | `aoe.radius_pct` | amount / limit | held | by.heat | unique_per_source | assumed |
| 119.41 | 1 | proc | `move(pull_to_target)` | cells / - | by container | holder.high_heating | unique_per_source | assumed |
| 119.42 | 1 | proc | `move(pull_to_target)` | cells / - | by container |  | unique_per_source | verified (reference) |
| 119.51 | 1 | proc | `restore(hp, pct_of_damage, opponent)` | -amount / - | defend | holder.high_heating | unique_per_source | assumed |
| 119.52 | 1 | proc | `restore(hp, pct_of_damage, opponent)` | -amount / - | defend | holder.high_heating | unique_per_source | assumed |
| 120.11 | 1 | damage | `dmg.total.skill` | amount / - | held | by.heat | sum | verified (reference) |
| 120.12 | 1 | damage | `dmg.total.skill` | amount / - | held | by.heat | sum | assumed |
| 120.21 | 1 | proc | `resource(sharpness)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 120.22 | 1 | proc | `resource(sharpness)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 120.31 | 2 | proc | `resource(grav)` | amount / param | by container |  | unique_per_source | verified (reference) |
| 120.32 | 2 | proc | `resource(anti_grav)` | amount / param | by container |  | unique_per_source | verified (reference) |
| 120.41 | 1 | damage | `dmg.total.skill` | amount / - | held | skill.gravitation | sum | assumed |
| 120.42 | 1 | damage | `dmg.total.skill` | amount / - | held | skill.anti_gravitation | sum | assumed |
| 120.51 | 1 | damage | `dmg.total.skill` | amount / - | held | by.grav | sum | verified (reference) |
| 120.52 | 1 | damage | `dmg.total.skill` | amount / - | held | by.grav | sum | assumed |
| 121.11 | 4 | damage | `dmg.total.common` | amount / card | held | holder.has_card | unique_per_source | assumed |
| 121.12 | 4 | damage | `dmg.total.common` | -amount / card | held | holder.has_card | unique_per_source | assumed |
| 121.21 | 4 | stat | `mp_cost.pct` | amount / card | held | holder.has_card | unique_per_source | assumed |
| 121.22 | 4 | stat | `mp_cost.pct` | -amount / card | held | holder.has_card | unique_per_source | verified (reference) |
| 121.31 | 4 | stat | `element.energy.water` | amount / card | held | holder.has_card | unique_per_source | assumed |
| 121.32 | 4 | stat | `resistance.all` | amount / card | held | holder.has_card | unique_per_source | assumed |
| 121.41 | 2 | proc | `special(fuel.from_max_mp)` | amount / amount | by container |  | unique_per_source | verified (reference) |
| 121.42 | 2 | proc | `special(fuel.from_max_mp)` | amount / amount | by container |  | unique_per_source | assumed |
| 121.51 | 2 | damage | `dmg.total.skill` | count / amount | held | by.fuel | unique_per_source | verified (reference) |
| 121.52 | 2 | damage | `dmg.total.skill` | count / amount | held | by.fuel | unique_per_source | verified (reference) |
| 122.11 | 2 | damage | `dmg.element.pct.shadow` | count / amount | held | by.fuel | unique_per_source | assumed |
| 122.12 | 2 | damage | `dmg.element.pct.shadow` | count / amount | held | by.fuel | unique_per_source | assumed |
| 122.21 | 4 | proc | `apply_card(holder)` | count / card | by container | by.fuel | unique_per_source | verified (reference) |
| 122.22 | 4 | proc | `apply_card(opponent)` | count / card | by container | by.fuel | unique_per_source | verified (reference) |
| 122.31 | 2 | proc | `reset_cooldown(holder)` | count / chance | by container | by.fuel | unique_per_source | verified (reference) |
| 122.32 | 2 | proc | `reset_cooldown(holder)` | count / chance | by container | by.fuel | unique_per_source | assumed |
| 122.41 | 2 | damage | `dmg.defence.ignore` | count / amount | held | by.fuel | unique_per_source | verified (reference) |
| 122.42 | 2 | damage | `dmg.defence.ignore` | count / amount | held | by.fuel | unique_per_source | assumed |
| 122.51 | 1 | proc | `resource(heat)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 122.52 | 1 | proc | `resource(heat)` | -amount / - | by container |  | unique_per_source | verified (reference) |
| 123.11 | 2 | proc | `special(tame_pet)` | level / chance | by container |  | unique_per_source | assumed |
| 123.12 | 2 | proc | `special(tame_pet)` | level / chance | by container |  | unique_per_source | assumed |
| 123.21 | 1 | special | `ends.after_player_hits` | count / - | held |  | unique_per_source | verified (reference) |
| 123.22 | 1 | special | `ends.after_player_hits` | count / - | held |  | unique_per_source | assumed |
| 123.31 | 1 | proc | `restore(hp, pct_current, holder)` | amount / - | by container |  | unique_per_source | assumed |
| 123.32 | 1 | proc | `restore(hp, pct_current, holder)` | amount / - | by container |  | unique_per_source | assumed |
| 123.41 | 0 | state | `dies_on_action` | - / - | held |  | max | verified (reference) |
| 123.42 | 0 | state | `dies_on_action` | - / - | held |  | max | assumed |
| 123.51 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.act9 | sum | verified (reference) |
| 123.52 | 1 | damage | `dmg.total.received` | -amount / - | held | area.act9 | sum | verified (reference) |
| 124.11 | 1 | state | `skill.requires_tokens` | count / - | held |  | max | verified (reference) |
| 124.12 | 1 | state | `skill.requires_tokens` | count / - | held |  | max | assumed |
| 124.21 | 2 | proc | `resource(tokens)` | chance / amount | by container |  | unique_per_source | verified (reference) |
| 124.22 | 2 | proc | `resource(tokens)` | chance / amount | by container |  | unique_per_source | assumed |
| 124.31 | 0 | state | `token_mode` | - / - | held |  | max | verified (reference) |
| 124.32 | 0 | state | `token_mode` | - / - | held |  | max | assumed |
| 124.41 | 1 | proc | `resource(token_gauge)` | amount / - | by container |  | unique_per_source | verified (reference) |
| 124.42 | 1 | proc | `resource(token_gauge)` | -amount / - | by container |  | unique_per_source | assumed |
| 124.51 | 4 | proc | `apply_card(holder)` | count / card | by container | by.tokens | unique_per_source | verified (reference) |
| 124.52 | 4 | proc | `apply_card(opponent)` | count / card | by container | by.tokens | unique_per_source | verified (reference) |
| 125.11 | 2 | damage | `dmg.total.skill` | count / amount | held | by.tokens | unique_per_source | verified (reference) |
| 125.12 | 2 | stat | `sp_points.element` | count / amount | held | by.tokens | unique_per_source | assumed |
| 125.21 | 2 | damage | `dmg.total.common` | count / amount | held | by.tokens | unique_per_source | assumed |
| 125.22 | 2 | damage | `dmg.defence.pct` | count / amount | held | by.tokens | unique_per_source | assumed |
| 125.31 | 2 | proc | `resource(token_gauge)` | amount / stacks | defend |  | unique_per_source | verified (reference) |
| 125.32 | 2 | proc | `resource(token_gauge)` | amount / stacks | defend |  | unique_per_source | assumed |
| 125.41 | 4 | proc | `apply_card(opponent)` | chance / card | attack |  | unique_per_source | assumed |
| 125.42 | 4 | proc | `apply_card(holder)` | chance / card | attack |  | unique_per_source | verified (reference) |
| 125.51 | 2 | damage | `dmg.total.common` | count / amount | held | by.tokens | unique_per_source | assumed |
| 125.52 | 2 | stat | `dodge.pct` | count / amount | held | by.tokens | unique_per_source | assumed |
| 126.11 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | verified (reference) |
| 126.12 | 4 | proc | `apply_card(holder)` | chance / card | by container |  | unique_per_source | assumed |
| 126.21 | 1 | damage | `dmg.base.flat.from_weapon_pct` | amount / - | held | weapon.main | sum | assumed |
| 126.22 | 1 | damage | `dmg.base.flat.from_weapon_pct` | amount / - | held | weapon.secondary | sum | assumed |
| 126.31 | 1 | stat | `raid.extra_token_chance` | amount / - | held |  | sum | assumed |
| 126.32 | 1 | stat | `raid.extra_token_chance` | amount / - | held |  | sum | assumed |
| 126.41 | 1 | stat | `raid.extra_box_chance` | amount / - | held |  | sum | verified (reference) |
| 126.42 | 1 | stat | `raid.extra_box_chance` | amount / - | held |  | sum | assumed |
| 126.51 | 2 | damage | `dmg.total.common` | count / amount | held | by.tokens | unique_per_source | assumed |
| 126.52 | 2 | damage | `dmg.element.pct.fire` | count / amount | held | by.tokens | unique_per_source | assumed |
| 127.11 | 8 | damage | `dmg.total.pve_area` | raid / amount | held | area.raid | unique_per_source | verified (reference) |
| 127.12 | 8 | damage | `dmg.defence.pct` | raid / amount | held | area.raid | unique_per_source | assumed |
| 127.21 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.hardcore_raids | sum | assumed |
| 127.22 | 1 | damage | `dmg.defence.pct` | amount / - | held | area.hardcore_raids | sum | assumed |
| 127.31 | 2 | damage | `dmg.total.common` | count / amount | held | by.tokens | unique_per_source | verified (reference) |
| 127.32 | 2 | stat | `hit.pct` | count / amount | held | by.tokens | unique_per_source | assumed |
| 127.41 | 2 | damage | `dmg.total.pve_area` + `dmg.total.pve_area` | amount / - + - / amount | held | area.sealed_vessels + area.glacernon_normal | sum | verified (reference) |
| 127.42 | 2 | damage | `dmg.total.pve_area` + `dmg.total.pve_area` | amount / - + - / amount | held | area.sealed_vessels + area.glacernon_normal | sum | assumed |
| 127.51 | 1 | damage | `dmg.total.pvp_attack` | amount / - | held | area.glacernon | sum | verified (reference) |
| 127.52 | 1 | damage | `dmg.total.pvp_attack` | -amount / - | held | area.glacernon | sum | assumed |
| 128.11 | 1 | damage | `dmg.total.pvp_attack` | amount / - | held | area.glacernon | sum | assumed |
| 128.12 | 1 | damage | `dmg.total.pvp_taken` | -amount / - | held | area.glacernon | sum | assumed |
| 128.21 | 1 | damage | `dmg.total.catacombs` | amount / - | held | area.catacombs | sum | assumed |
| 128.22 | 1 | damage | `dmg.defence.pct` | amount / - | held | area.catacombs | sum | assumed |
| 128.31 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.act10 | sum | verified (reference) |
| 128.32 | 1 | damage | `dmg.total.received` | -amount / - | held | area.act10 | sum | verified (reference) |
| 128.41 | 7 | proc | `apply_card(holder)` | card / - | equip | holder.player | unique_per_source | assumed |
| 128.42 | 7 | proc | `apply_card(holder)` | card / - | equip | holder.player | unique_per_source | assumed |
| 128.51 | 2 | special | `dodge_next` | chance / stacks | held |  | unique_per_source | verified (reference) |
| 128.52 | 2 | special | `hit_next` | chance / stacks | held |  | unique_per_source | verified (reference) |
| 129.11 | 1 | stat | `dodge.pvp_pct` | amount / - | held |  | sum | assumed |
| 129.12 | 1 | stat | `dodge.pvp_pct` | -amount / - | held |  | sum | assumed |
| 129.21 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.nezarun_raids | sum | assumed |
| 129.22 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.nezarun_raids | sum | assumed |
| 129.31 | 0 | state | `no_xp` | unknown / unknown | held |  | max | assumed |
| 129.32 | 0 | state | `no_xp` | unknown / unknown | held |  | max | assumed |
| 129.41 | 4 | proc | `apply_card(allies)` | chance / card | by container |  | unique_per_source | assumed |
| 129.42 | 4 | proc | `apply_card(allies)` | chance / card | by container |  | unique_per_source | assumed |
| 129.51 | 2 | damage | `dmg.total.common` | amount / stacks | held | per.attack | unique_per_source | verified (reference) |
| 129.52 | 2 | damage | `dmg.defence.pct` | amount / stacks | held | per.attack | unique_per_source | assumed |
| 130.11 | 2 | proc | `extra_hit(hero)` | chance / amount | attack_skill |  | unique_per_source | verified (reference) |
| 130.12 | 2 | proc | `extra_hit(hero)` | chance / amount | attack_skill |  | unique_per_source | assumed |
| 130.21 | 1 | stat | `hero_summon.chance` | amount / - | held |  | sum | verified (reference) |
| 130.22 | 1 | stat | `hero_summon.chance` | amount / - | held |  | sum | assumed |
| 130.31 | 1 | stat | `hero_summon.attack_pct` | amount / - | held |  | sum | verified (reference) |
| 130.32 | 1 | stat | `hero_summon.attack_pct` | amount / - | held |  | sum | assumed |
| 130.41 | 1 | damage | `dmg.total.skill` | amount / - | held | per.sync_level | sum | assumed |
| 130.42 | 1 | damage | `dmg.total.skill` | amount / - | held | per.sync_level | sum | assumed |
| 130.51 | 1 | damage | `dmg.total.common` | amount / - | held | per.sync_level | sum | assumed |
| 130.52 | 1 | damage | `dmg.defence.pct` | amount / - | held | per.sync_level | sum | assumed |
| 131.11 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.raids | sum | verified (reference) |
| 131.12 | 1 | damage | `dmg.total.pve_area` | amount / - | held | area.raids | sum | assumed |
| 131.21 | 1 | special | `duration_on_daze` | seconds / - | held |  | unique_per_source | assumed |
| 131.22 | 1 | special | `duration_on_daze` | seconds / - | held |  | unique_per_source | assumed |
| 131.31 | 2 | special | `stored_damage.on_expiry` | amount / limit | held |  | unique_per_source | verified (reference) |
| 131.32 | 2 | special | `stored_damage.dealt_on_expiry` | amount / limit | held |  | unique_per_source | assumed |
| 131.41 | 1 | state | `attack_element.shadow` | param / - | held |  | max | assumed |
| 131.42 | 1 | state | `attack_element.light` | param / - | held |  | max | assumed |
| 131.51 | 2 | proc | `cleanse(bad, holder)` | count / level | by container |  | unique_per_source | assumed |
| 131.52 | 2 | proc | `cleanse(bad, holder)` | count / level | by container |  | unique_per_source | assumed |
| 132.11 | 2 | damage | `dmg.total.common` | threshold / amount | held | target.hp_below | unique_per_source | verified (reference) |
| 132.12 | 2 | damage | `dmg.total.common` | threshold / amount | held | target.hp_below | unique_per_source | assumed |

### Shell options

| Code | Option | Kind | Target | Value | When | Condition | Verification |
|---:|---|---|---|---|---|---|---|
| 1 | `enhanced_damage` | stat | `attack.flat.weapon` | amount | held |  | assumed |
| 2 | `damage_pct` | damage | `dmg.base.s_pct` | amount | held |  | verified (calculator) |
| 3 | `minor_bleeding` | proc | `shell_debuff(minor_bleeding)` | chance | attack |  | assumed |
| 4 | `bleeding` | proc | `shell_debuff(bleeding)` | chance | attack |  | assumed |
| 5 | `heavy_bleeding` | proc | `shell_debuff(heavy_bleeding)` | chance | attack |  | assumed |
| 6 | `blackout` | proc | `shell_debuff(blackout)` | chance | attack |  | assumed |
| 7 | `freeze` | proc | `shell_debuff(freeze)` | chance | attack |  | assumed |
| 8 | `deadly_blackout` | proc | `shell_debuff(deadly_blackout)` | chance | attack |  | assumed |
| 9 | `vs_plant` | damage | `dmg.base.s_pct` | amount | held | target.plant | verified (owner) |
| 10 | `vs_animal` | damage | `dmg.base.s_pct` | amount | held | target.animal | verified (calculator) |
| 11 | `vs_enemy` | damage | `dmg.base.s_pct` | amount | held | target.enemy | verified (owner) |
| 12 | `vs_undead` | damage | `dmg.base.s_pct` | amount | held | target.undead | verified (owner) |
| 13 | `vs_small_monster` | damage | `dmg.base.s_pct` | amount | held | target.small_monster | verified (owner) |
| 14 | `vs_big_monster` | damage | `dmg.base.s_pct` | amount | held | target.big_monster | verified (owner) |
| 15 | `crit_chance` | stat | `crit.chance` | amount | held |  | assumed |
| 16 | `crit_damage` | damage | `dmg.physical.crit_damage` | amount | held |  | assumed |
| 17 | `anti_magic_disorder` | stat | `concentration.flat` | amount | held |  | assumed |
| 18 | `fire_energy` | stat | `element.energy.fire` | amount | held |  | verified (calculator) |
| 19 | `water_energy` | stat | `element.energy.water` | amount | held |  | assumed |
| 20 | `light_energy` | stat | `element.energy.light` | amount | held |  | assumed |
| 21 | `shadow_energy` | stat | `element.energy.shadow` | amount | held |  | assumed |
| 22 | `element_energy` | stat | `element.energy.all` | amount | held |  | assumed |
| 23 | `reduced_mp_cost` | stat | `mp_cost.pct` | -amount | held |  | assumed |
| 24 | `hp_on_kill` | proc | `restore(hp, flat, holder)` | amount | kill |  | assumed |
| 25 | `mp_on_kill` | proc | `restore(mp, flat, holder)` | amount | kill |  | assumed |
| 26 | `sp_attack` | stat | `sp_points.attack` | amount | held |  | assumed |
| 27 | `sp_defence` | stat | `sp_points.defence` | amount | held |  | assumed |
| 28 | `sp_element` | stat | `sp_points.element` | amount | held |  | assumed |
| 29 | `sp_hpmp` | stat | `sp_points.hpmp` | amount | held |  | assumed |
| 30 | `sp_all` | stat | `sp_points.all` | amount | held |  | assumed |
| 31 | `gain_gold` | stat | `gain.gold` | amount | held |  | assumed |
| 32 | `gain_xp` | stat | `gain.xp` | amount | held |  | assumed |
| 33 | `gain_job_xp` | stat | `gain.job_xp` | amount | held |  | assumed |
| 34 | `pvp_damage_pct` | damage | `dmg.total.pvp_attack` | amount | held | pvp | assumed |
| 35 | `pvp_defence_ignore` | damage | `dmg.defence.ignore` | amount | held | pvp | assumed |
| 36 | `pvp_pierce_fire` | stat | `resistance.pierce.fire` | amount | held | pvp | assumed |
| 37 | `pvp_pierce_water` | stat | `resistance.pierce.water` | amount | held | pvp | assumed |
| 38 | `pvp_pierce_light` | stat | `resistance.pierce.light` | amount | held | pvp | assumed |
| 39 | `pvp_pierce_shadow` | stat | `resistance.pierce.shadow` | amount | held | pvp | assumed |
| 40 | `pvp_pierce_all` | stat | `resistance.pierce.all` | amount | held | pvp | assumed |
| 41 | `pvp_never_miss` | stat | `hit.guaranteed_chance` | amount | held | pvp | assumed |
| 42 | `pvp_damage_at_15` | proc | `modify_hit(dmg.total.pvp_attack)` | chance (size 15) | attack | pvp | assumed |
| 43 | `pvp_drain_mp` | proc | `restore(mp, pct_max, opponent)` | -amount | attack | pvp | assumed |
| 44 | `pierce_pct_fire` | stat | `resistance.pierce.fire` | amount | held |  | assumed |
| 45 | `pierce_pct_water` | stat | `resistance.pierce.water` | amount | held |  | assumed |
| 46 | `pierce_pct_light` | stat | `resistance.pierce.light` | amount | held |  | assumed |
| 47 | `pierce_pct_shadow` | stat | `resistance.pierce.shadow` | amount | held |  | assumed |
| 48 | `sp_on_kill` | proc | `resource(sp_points)` | amount | kill |  | assumed |
| 49 | `precision` | stat | `hit.flat.all` | amount | held |  | assumed |
| 50 | `focus` | stat | `concentration.flat` | amount | held |  | assumed |
| 51 | `melee_defence` | stat | `defence.flat.melee` | amount | held |  | assumed |
| 52 | `ranged_defence` | stat | `defence.flat.ranged` | amount | held |  | assumed |
| 53 | `magic_defence` | stat | `defence.flat.magic` | amount | held |  | assumed |
| 54 | `defence_pct` | damage | `dmg.defence.shell_pct` | amount | held |  | assumed |
| 55 | `resist_minor_bleeding` | stat | `shell_resist.minor_bleeding` | amount | held |  | assumed |
| 56 | `resist_bleeding` | stat | `shell_resist.bleeding` | amount | held |  | assumed |
| 57 | `resist_all_bleeding` | stat | `shell_resist.all_bleeding` | amount | held |  | assumed |
| 58 | `resist_stun` | stat | `shell_resist.stun` | amount | held |  | assumed |
| 59 | `resist_all_stun` | stat | `shell_resist.all_stun` | amount | held |  | assumed |
| 60 | `resist_paralysis` | stat | `shell_resist.paralysis` | amount | held |  | assumed |
| 61 | `resist_freeze` | stat | `shell_resist.freeze` | amount | held |  | assumed |
| 62 | `resist_blind` | stat | `shell_resist.blind` | amount | held |  | assumed |
| 63 | `resist_slow` | stat | `shell_resist.slow` | amount | held |  | assumed |
| 64 | `resist_armour_break` | stat | `shell_resist.armour_break` | amount | held |  | assumed |
| 65 | `resist_shock` | stat | `shell_resist.shock` | amount | held |  | assumed |
| 66 | `resist_poison_paralysis` | stat | `shell_resist.poison_paralysis` | amount | held |  | assumed |
| 67 | `resist_all` | stat | `shell_resist.all` | amount | held |  | assumed |
| 68 | `hp_recovery_rest` | stat | `hp.regen.rest` | amount | held |  | assumed |
| 69 | `hp_recovery` | stat | `hp.regen.flat` | amount | held |  | assumed |
| 70 | `mp_recovery_rest` | stat | `mp.regen.rest` | amount | held |  | assumed |
| 71 | `mp_recovery` | stat | `mp.regen.flat` | amount | held |  | assumed |
| 72 | `hp_recovery_defending` | stat | `hp.regen.defending` | amount | held |  | assumed |
| 73 | `reduced_crit_received` | stat | `crit.received_chance` | -amount | held |  | assumed |
| 74 | `fire_resistance` | stat | `resistance.fire` | amount | held |  | assumed |
| 75 | `water_resistance` | stat | `resistance.water` | amount | held |  | assumed |
| 76 | `light_resistance` | stat | `resistance.light` | amount | held |  | assumed |
| 77 | `shadow_resistance` | stat | `resistance.shadow` | amount | held |  | assumed |
| 78 | `all_resistance` | stat | `resistance.all` | amount | held |  | assumed |
| 79 | `reduced_dignity_loss` | stat | `loss.dignity_on_death` | -amount | held |  | assumed |
| 80 | `reduced_production_cost` | stat | `miniland.production_cost_pct` | -amount | held |  | assumed |
| 81 | `production_chance` | stat | `miniland.production_chance_pct` | amount | held |  | assumed |
| 82 | `recovery_items` | stat | `recovery_item.pct` | amount | held |  | assumed |
| 83 | `pvp_defence_pct` | damage | `dmg.total.pvp_taken` | -amount | held | pvp | assumed |
| 84 | `pvp_dodge_melee` | stat | `dodge.pvp.melee` | amount | held |  | assumed |
| 85 | `pvp_dodge_ranged` | stat | `dodge.pvp.ranged` | amount | held |  | assumed |
| 86 | `ignore_magic_damage` | stat | `dodge.pvp.magic` | amount | held |  | assumed |
| 87 | `dodge_all` | stat | `dodge.guaranteed_chance` | amount | held | pvp | assumed |
| 88 | `pvp_protect_mp` | special | `protect_mp` | amount | held | pvp | assumed |
| 89 | `pvp_immune_fire` | proc | `modify_hit(dmg.element.taken.fire)` | chance (size -100) | defend | pvp | assumed |
| 90 | `pvp_immune_water` | proc | `modify_hit(dmg.element.taken.water)` | chance (size -100) | defend | pvp | assumed |
| 91 | `pvp_immune_light` | proc | `modify_hit(dmg.element.taken.light)` | chance (size -100) | defend | pvp | assumed |
| 92 | `pvp_immune_shadow` | proc | `modify_hit(dmg.element.taken.shadow)` | chance (size -100) | defend | pvp | assumed |
| 93 | `absorb_a` | damage | `dmg.total.received` | -amount | held |  | assumed |
| 94 | `absorb_b` | damage | `dmg.total.received` | -amount | held |  | assumed |
| 95 | `absorb_c` | damage | `dmg.total.received` | -amount | held |  | assumed |
| 96 | `evasion` | stat | `dodge.flat.all` | amount | held |  | assumed |

### Cellon options

| Code | Option | Kind | Target | Value | When | Condition | Verification |
|---:|---|---|---|---|---|---|---|
| 0 | `hp` | stat | `hp.max.flat` | amount | held |  | assumed |
| 1 | `mp` | stat | `mp.max.flat` | amount | held |  | assumed |
| 2 | `hp_recovery` | stat | `hp.regen.flat` | amount | held |  | assumed |
| 3 | `mp_recovery` | stat | `mp.regen.flat` | amount | held |  | assumed |
| 4 | `mp_cost` | stat | `mp_cost.pct` | -amount | held |  | assumed |
| 5 | `crit_damage_received` | damage | `dmg.physical.crit_damage_received` | -amount | held |  | assumed |
<!-- generated: end -->
