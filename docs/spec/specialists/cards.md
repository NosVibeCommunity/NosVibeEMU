# Specialist cards: the card's progress

A card's progress lives on its item instance (task 6.2, D106): `world::items::Lines::specialist` for a player's card,
`Lines::partner` for a partner's. What the card *gives* on the sheet (free points, effective levels, what a level
gives) is [`points.md`](points.md) §4 and task 6.3's.

## 1. What a card keeps

| Rule | Source |
|---|---|
| A player's card: `SpecialistProgress { level, xp, points: [u16; 4], wings }`; `level` 1 to 99, `xp` towards the next level, the points spent on attack, defence, element, HP and MP (the order of `sl 10` and `slinfo`), the wings' design (0 none). `points` are `u16`, not the plan's `u8`: one kind may take every free point a +15 card at level 99 has (79 × 3 + 173 = 410) | plan D106; reference server: the specialist instance (`SpLevel`, `Xp`, `SlDamage`, `SlDefence`, `SlElement`, `SlHP`, `WingsDesign`); ours for the width |
| A partner's card: `PartnerProgress { agility, skills: [Option<{ skill, rank }>; 3] }`; agility 0 to 100, rank 1 (F) to 7 (S). Kept and saved now; learning and use are task 6.5's | plan D106, D123 |
| A card without progress in its lines reads as a new one: level 1, nothing spent, no wings (`ItemInstance::specialist()`): a card made by `$item`, a fixture, the starting items, and every card stored before `items.lines` version 2 | plan D106 ("the client's minimum") |
| Lines with progress never stack (`stacks_with`); cards never stack anyway | plan D106 |
| Stored in `items.lines` (jsonb) version 2: `specialist: { level, xp, points, wings }`, `partner: { agility, skills }`, each left out when absent; version 1 reads as version 2 without them; a newer version is refused (`RepoError::Corrupt`). No migration | plan D106; [`../items/instances.md`](../items/instances.md) |
| Phase 7 adds (`items.lines` v3, D145): `destroyed` (a failed upgrade's mark, D138), `perfection { count, values: [8] }`, `gem_element`, `wings_look` (the look a look item drew; 0 the design's own). The rules: [`../upgrades/specialists.md`](../upgrades/specialists.md) | plan D138, D139, D145 |

## 2. `slinfo`

`slinfo` (items packets §3.2) now sends the card's progress: its **item** `morph` (the look, not `specialist.morph`:
§5), its level, its experience and what the next level needs (its table: `specialist.xp_table`), its skills (the
player skills whose `upgrade_type` is the item morph and whose `specialist_level` the card reached, by number, the
first, the basic attack, left out, at most 10), its transport number (its instance number: `sl 10` names it), its
free points (its level's and upgrade's less what it spent), the level each kind's spent points buy by its cost table
(task 6.3), its wings' design. A change of the worn card (`ItemChanged`: `sp.set`, the points spent, a card level up)
sends its `slinfo` again; when the player is transformed with it, also its look (`c_mode`: the upgrade and wings'
design may have changed; presence), `lev` (its level in the job fields; rewards: after a card level up's `ski`), and
the wings' buffs of its design (the specialists system lands the missing ones, the buffs system ends those of a
design it no longer has; council P6A). *Source: reference server, `slinfo` generation (`UpgradeType == item Morph`, the level
reached, entries 1 to 10; `SlPoint(spent, kind)` for each kind, `SpPointsBasic − spent`, the card's transport ID;
sent again after the points are spent).*

Task 7.7 adds the destroyed mark, the perfection count and values, the gem element, the wings item of the design and
the look item with its reset mark ([`../upgrades/specialists.md`](../upgrades/specialists.md) §8). The weapon shell's
points (`shell_points`) stay `0` ([`points.md`](points.md) question 4).

## 3. Game masters

| Command | Does | Source |
|---|---|---|
| `sp.set <what> <value> [<defence> <element> <hp>] [<player>]` (`$sp`; answers the player's name with the progress) | sets the worn card's `level` (1 to 99; its experience to 0), `xp`, `points` (attack in `value`, then defence, element, HP), or `wings`; not checked against the free points; logs the item event `changed`, emits `ItemChanged` (the sheet, `slinfo`; transformed with it: the look, `lev`, the wings' buffs); answers the progress as JSON. `agility` (a partner's card) comes with task 6.5 | plan D127 |
| `sp.points <normal> [<additional>] [<player>]` (`$sppoints`, `$setsp`) | sets the pools (each up to the content's maximum), `sp` | plan D127; `setsp` the reference server's name |
| `sp.level <1-99> [<player>]` (`$splvl`, `$splevel`) | `sp.set level`'s change (the level, its experience 0, the item event `changed` from `command sp.level`, `ItemChanged`), then `eff 1 <id> 8` to the map (the player alone when invisible); refused without a card; answers the player, the card's `vnum` and `level` | reference server: its `splevel` (refuses 0 and no card; the card's level, its experience 0, `lev`, effect 8 in range). Not copied: its end of every skill cooldown (`sp.cooldown`, `skill.reset_cooldowns` do it), its `in` and `gidx` (neither shows the card's level) |
| `sp.perfection <count> <attack> <defence> <element> <hp_mp> <fire> <water> <light> <shadow> [<player>]` (`$perf`, `$perfection`) | the worn card's perfection: the count (0 to 100) and the eight values (0 to 50 each), in the card's order; the item event `changed`, `ItemChanged` (`slinfo`, the sheet while transformed); refused without a card or past the limits; answers the player, `vnum`, `count`, `values` | reference server: its `sp perf` (the stone upgrade count, then the eight values, on the worn card; refused without one); its values unchecked: ours within the content's limits (`content::PERFECTION_LIMITS`, D139); its role on a target a game administrator's, ours a game master's (D174) |
| `sp.cooldown [<player>]` (`$spcd`) | the transformation's cooldown ended (`Fight::specialist_ready` cleared), `sd 0`; no chat line (the cooldown's end message is the tick's); answers the player and `was_cooling` | reference server: its `spcd` (the cooldown's end set to now, `sd 0`) |

## 4. Open questions

1. **Effective levels in `slinfo`.** *Settled (task 6.3):* `slinfo` sends each kind's level by its cost table (the
   reference's `SlPoint`), the free points, the experience the next level needs and the card's instance number as
   its transport number (`sl 10` names it). The weapon shell's points (`shell_points`) stay 0
   ([`points.md`](points.md) question 4).

## 5. The card's look: item `morph`, not `specialist.morph`

Checked on the full content (2026-12-06), all 60 player cards: the item `morph` (`Item.dat` `INDEX`, column 5) is
`specialist.morph` (`DATA` 12) + 1 for every card, and it is the `upgrade_type` of the card's skills (pyjama 900:
morph 1, skills 800–810 of class 32 with `upgrade_type` 1; warrior 901: morph 2, skills 811– with `upgrade_type` 2).
The reference server sends the item `Morph` in `c_mode`, `in`, `c_info` and `slinfo`, and picks a card's skills by
it. So every reader here uses the item `morph`; `specialist.morph` is kept as data and read by nothing.
The synthetic content's cards have their item `morph` since task 6.3 (50: 1, its skills 300, 301, 303; 1051: 3, its
skill 302), so they transform; 6.2's tests and scenario still add their own test card.
