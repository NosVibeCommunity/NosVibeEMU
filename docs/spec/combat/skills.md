# Skills: the list, the quick bar, a skill used

The combat system (`crates/systems/combat`, task 5.6): a player's learned skills and quick bar, `u_s` and `u_as`
with their checks, the cast and its cooldown. A hit itself is [`hits.md`](hits.md); the formula is
[`damage.md`](damage.md).

## 1. Learned skills and `ski`

| Rule | Source |
|---|---|
| A player's learned skills are skill numbers on its row (`Progress`), saved in the character's `extra` (version 3: [`../characters/data.md`](../characters/data.md)); live state keeps numbers only, every definition is read at use | plan D57, D89 (state holds IDs) |
| A new character knows its class's `[start.skills]` ([`../content/format.md`](../content/format.md)); the content repository holds the reference server's: adventurer 200, 201, 209; martial artist 1525 to 1528 and 54 | reference server: its starting skills |
| `ski 0 <base> <base 2> [<tattoo>|<level> …] [<skill> …]`: the class's two base skills (`200 + 20 × class`, `201 + 20 × class`; a martial artist 1525 and 1529), each tattoo as its skill and level, then the learned skills: the active ones by cast ID (then number), the passive ones after them by number. A learned skill the content no longer has is left out. Written on the stack, at most 512 skills (`SKI_ENTRIES`; the full content has 132 passive skills, a card at most 24), the active ones first: the list is never cut before the passive ones | reference server: skill list generator (no cap); owner's Phase 4 play test (the tattoos drawn from it); owner's play test 6 (2026-12-06: a game master knowing 129 passive skills lost its active skills, and transformed its card's, to the former cap of 128: an empty skill window) |
| `ski` is the world entry's first slot and is sent again after every change of the skills (`skill.learn`) or of the tattoos (`TattooChanged`, `$tattoo`) | reference server (the skill list refreshed after a learn and a tattoo change); brief |
| A change of the skills raises `SkillsChanged`: the stats system rebuilds the sheet, whose `passive` source holds the learned passive skills' slots ([`../stats/sheet.md`](../stats/sheet.md)) | reference server: passive skills' BCards join the permanent effects |
| A class change (`player.class`, `ClassChanged`) forgets every learned skill but the passive ones whose level needed for the new class is above 0 (one needed by none of swordsman, archer and mage counts its adventurer level; a martial artist keeps none), learns the class's three skills (`200 + 20 × class`, `201 + 20 × class` and 209, 235, 236 or 237 for an adventurer, swordsman, archer or mage; a martial artist 1525, 1529 and 1565), and empties the quick bar of its own form (morph 0; a card's bars stay); `ski`, `SkillsChanged`, `qslot` | reference server: the class change |
| **Upgrades** (kind `upgrade`, `upgrade_of` a skill: bought at a skill shop) are never cast themselves (they share their skill's cast ID: the skill used for a cast ID is never one). Each learned upgrade of the skill cast changes it (`skills::Upgrades`, at most one per upgrade type, by type): its MP cost, cast time, cooldown, range and area are added to the skill's; its element, when not neutral, replaces the skill's (the last upgrade's); its effect slots join the skill's, a slot of the same BCard whose values scale (not a buff) replacing the skill's, a flat one kept beside it (the pipeline adds the two). Transformed, a card's skills take no upgrades. A class's base skills are known without being stored (`game_api::skills::knows`), so their upgrades apply too | reference server: the upgraded skill of a cast (upgrades filed under their skill; their MP, range, area, cast time and cooldown added; flat BCards of the same type summed, scaled ones replaced, the last element); council P7A N5, N6 |
| `skill.learn <vnum>\|all\|forget <vnum>` (`$skill`): a skill of the content, every player and passive skill whose class is the player's (no specialist skills: they come with their card: [`../specialists/skills.md`](../specialists/skills.md)), or one forgotten; `ski` again | plan ("GM commands") |

## 2. The quick bar

| Rule | Source |
|---|---|
| Two bars of thirty slots; a slot holds `<kind>.<group>.<value>` (kind 0 an item: pocket and slot; kind 1 a skill: tab and cast ID or emote), saved in `extra` | reference server: quick list entries |
| `qslot <bar> <30 slots>` for bars 0 and 1 is the world entry's last slot; an empty slot is `0.-1.-1` | reference server: quick list generator |
| `qset 0\|1 <bar> <slot> <group> <value>` puts an item or a skill on a slot, answered `qset <bar> <slot> <kind>.<group>.<value>.0` | reference server: quick list add |
| `qset 2 <bar> <slot> <group> <from>`: the slot `from` of the bar (the last value; the group is not read) moves to `slot`, what `slot` held goes to `from`; both answered (an empty `from` as `0.-1.-1.0`) | reference server: quick list swap |
| `qset 3 <bar> <slot>`: the slot is emptied, answered empty | reference server: quick list remove |
| A bar or slot out of range, an add without its values, a swap from or a removal of an empty slot does nothing (`NotNow`). What a slot names is not checked: a use checks | reference server (it checks nothing either); ours (the range) |

## 3. `u_s`, `u_as` and their checks

`u_s <cast id> <type> <id> [<x> <y>]` uses the learned skill of that cast ID on an entity; `u_as <cast id> <x> <y>`
uses a skill aimed at no one ("non target") on a cell. The checks run in the reference server's order; the first
that fails answers `cancel 0 0 1` and nothing else happens.

| # | Check | Refusal | Source |
|---|---|---|---|
| 1 | the player stands on a map | `no_map` | reference server: skill handler, basic checks |
| 2 | it is alive | `dead` | same |
| 2b | no state of its buffs keeps it from attacking (`cannot_attack`; after the skill is known, `cannot_attack.melee`, `.ranged`, `.magic` for a skill of that kind) | `held` | reference server: the skill handler's first check (able to fight); ours: the per-kind states ([`buffs.md`](buffs.md) question 5) |
| 3 | it is not an invisible game master | `invisible` | same |
| 4 | it is not casting a skill | `casting` | same |
| 5 | it knows a skill of that cast ID that is not passive, aimed at no one for `u_as` and at someone for `u_s`: a learned one, or one of its class's two base skills (always known, learned or not: a row saved before skills were saved has none learned), else one of its tattoos' skills (transformed too: [`../specialists/skills.md`](../specialists/skills.md) §2) | `unknown_skill` | same (the learned skill by cast ID, then the tattoos'); plan D89 (base skills always); owner's play test 6 (2026-12-06: a tattoo on the quick bar, `u_s 40 1 3`, was refused) |
| 6 | its MP covers the cost: the skill's `mp_cost` changed by the sheet's `mp_cost.pct` | `no_mana` | reference server: mana check (the cost reduction applied) |
| 7 | the skill is not cooling down | `cooling` | reference server: cooldown check |
| 8 | `u_as`: the cell lies within the skill's range (octile distance) | `out_of_reach` | ours (open question 3) |
| 8 | `u_s` with a skill aimed at its caster (`target = self`): the target is the player, whatever the packet names | — | reference server: self-target skills |
| 9 | `u_s`: the target is on the player's instance (a player by character, a monster or NPC by client ID) | `no_target` | reference server: target lookup |
| 10 | a monster lives (HP above 0) | `no_target` | reference server: alive check |
| 11 | a monster lies within `range + 3 + its cell size` (`ai` row `cell_size`), octile distance, truncated | `out_of_reach` | reference server: range check (`range + 7` for a player target, `+ 3 + cell size` for a monster) |
| 12 | a monster is not of the fixed race (8: totems, stones, collectables) | `fixed_race` | reference server: fixed race refused |
| 13 | the target is an enemy: a monster. Another player is refused (no map of this phase allows fighting players; the PvP stages of the pipeline wait for one), an NPC too; the player itself only for a skill aimed at "self or target" | `not_enemy` | brief (PvP refused); reference server: ally and enemy check |

The refusal names are what a traced player's game master sees ([`trace.md`](trace.md)). The reference server also
plays a sound and writes "Not enough mana points!" for a refusal of MP: not sent (open question 4).

## 4. The cast

| Rule | Source |
|---|---|
| A use that passed pays its MP (`stat` to the player when it cost any) and marks the player's last skill use (regeneration waits after it: [`hits.md`](hits.md) §6) | reference server: the skill's execution |
| `ct <caster> <target> <cast animation> <cast effect> <skill>` to the instance (each `-1` when 0), for a skill aimed at an entity; `ct_n <caster> 3 -1 <cast animation> <cast effect> <skill>` (the stored values as they are) for a skill used on a cell (`u_as`) | reference server: cast packet generators (`ct`, and `ct_n` of a skill on a position) |
| A skill with a cast time lands `cast_time × 100` ms later; meanwhile another use is refused (`casting`). A player that leaves its map drops the cast (it never lands) | reference server: cast end time (`cast_time × 100` ms); ours (the cast dropped on a map change) |
| A cast in progress whose caster a state of its buffs now holds (check 2b: `cannot_attack`, or the state of the skill's kind) is cancelled on the next tick: `cancel 0 0 1` to the caster, no hit, no cooldown (its MP stays paid). A death drops it too | plan ("a cast in progress is cancelled by the caster's death or a state that stops casting"); reference server: a cancelled cast (`cancel`, no hit, no cooldown) |
| A skill without a cast time lands at once | same |

## 5. The landing and the cooldown

| Rule | Source |
|---|---|
| A landing skill starts its cooldown: usable again `cooldown × 100` ms later, the cooldown changed by the sheet's `cooldown.pct`; `sr <cast id>` when it is over | reference server: the cooldown set when the skill lands, the skill reset packet |
| Its targets by its hit kind: `target_only`, the monster aimed at, if it still lives on the instance; `enemies_in_area`, every living monster not of the fixed race within the skill's area (octile distance) around the target, the cell (`u_as`) or the caster (a skill aimed at itself), 50 at most, in the spatial index's order, a monster aimed at first; `special_area`, the monster aimed at first, then (when the skill has an area) the enemies within its area around that monster, or around the cell (`u_as`), 50 at most; a miss on the first target stops the others. The other hit kinds (allies, zones) hit no one yet | reference server: target list (at most 50), the hit processing of a special area (the main target first, the enemies around it within the area, a miss on the main target cancelling the rest); open question 7 (the client's own list of extra targets) |
| Each target takes one hit ([`hits.md`](hits.md)), `su` to the instance. Hit modes: the first target of a skill aimed at an entity as a single hit's (0 a hit, 1 a miss, 3 a crit), the others an area's (5, 4, 6); every target of an area around its caster (aimed at `self`, `enemies_in_area`) an area's; the first target of a skill on a cell 5, 1, 3, the others an area's. Owner's play test 6 (2026-12-06): an area skill's hit animation did not show while every target was sent an area's modes (question 8) | reference server: the hit processing (the main target put first among the enemies in range) and the `su` hit modes by first target and skill target |
| An area around its caster shows on the caster before its first target: `su` of the caster on itself, no damage, mode -2 (the client draws the area's hit there), once, also when it hits no one. A skill used on a cell lands there before its first target: `bs <caster> <x> <y> <skill> <cooldown> <hit animation> <hit effect> 0 0 1`, once, also when the area holds no one. Monsters' and companions' area skills around themselves show the same `su` | reference server: the hit processing (`su` of the caster on itself with "no damage, fail" on the first target of a skill aimed at its user hitting the enemies around; `bs` on the first target of a skill on a position; either alone for a hit without targets); owner's play test 6 (2026-12-06: the second animation of area skills did not show) |
| A **debuff for enemies** (`affects = "debuff_for_enemies"`) deals no damage and rolls nothing: aimed at a monster, `su` on it without damage (mode -1) and, for `enemies_in_area`, on each enemy within its area around it (mode 5); aimed at its caster or a cell, `su` of the caster on itself (mode -2), then each enemy within its area (mode 5). Its effects aimed at the targets land on each ([`buffs.md`](buffs.md) §6: cards, a pull or a push back), its effects on the caster once. A skill aimed at its user that draws the enemies around (a taunt: 40.2, cards on each) works so | reference server: the debuff path (no damage roll; `su` modes; the BCards "after attack, all targets" on each target); its double `su` (-2 then -1) to an aimed monster is one here, as a monster's debuff (`hits.md` question 6); owner's play test 6 (2026-12-06: Provoke dealt damage and drew no one) |
| A skill aimed at "self or target" cast on its caster works as one aimed at its user (`self`): it hits no one, shows on its caster, and its effects aimed at the target run on the caster | reference server: the buff path of a skill on its caster |
| A skill aimed at its caster that hit no one shows on the caster: `su` on itself, no damage, mode -1 (success without damage); an area around its caster, mode -2 (above) | reference server: the buff path's `su` on the caster (mode `-1`); a hit without targets (mode `-2`) |
| `skill.reset_cooldowns` (`$sr`, `$resetcd`, `$resetcooldown`, `$skillreset`): every running cooldown of the player ends at once, each with its `sr <cast id>` (as a cooldown's end); nothing cooling, nothing sent. Its negative buffs stay (a cooldown reset is no cleanse: `buff.apply clear`) | reference server: its `skillreset` (the cooldowns cleared, `sr` per skill; it sends `sr` for every skill, cooling or not, and removes the negative buffs: neither copied, `docs/plan/commands.md` mismatch 11) |
| **No timers.** A cast landing, a cooldown's `sr`, a regeneration and a dead player's revival are deadlines on the player's row (`Fight`) that the combat system's map tick runs (every 100 ms): the state is plain data, which a recording writes down ([`../toolkit/recorder.md`](../toolkit/recorder.md), format 9); nothing is left to cancel when a player dies or leaves. A deadline lands on the first tick at or after it. Every player of the instance is visited on every tick, however many stand there (no buffer: by its place in the instance's list) | ours: a recording refuses system timers; times are in tenths of a second anyway |

## 6. Cost

The use path allocates nothing once warm: the skill's effects go into a stack array (10 at most: five slots of two
effects), an area's targets into another (50), the packets through the engine's buffers. Measured:
`skill_dispatch_allocations` 0, `skill_dispatch_ns` 2329 (budget 3494) ([`../toolkit/budgets.md`](../toolkit/budgets.md)).

## 7. Open questions

1. **Weapons and ammunition.** The reference server checks that the weapon is "loaded" (an archer's arrows, a
   gunner's bullets) between the MP and the cooldown. Ammunition is not modelled: nothing is checked.
2. **Dashes and combos.** *Dashes settled (task 6.3):* a dash's cell is checked (a dash skill, walkable, within
   `range + 2`) and the caster lands on it before the hit, its `su` naming the cell
   ([`../specialists/skills.md`](../specialists/skills.md) §3). Combos (a skill's `combos`) are not played yet (there,
   question 1).
3. **`u_as`.** The reach of a cell aimed at is the skill's range (ours). *Ground packets settled (play test 6):*
   `ct_n` and `bs` are sent as the reference server does (§4, §5).
4. **The refusal's message.** Not enough MP: the reference server sends a sound and a yellow chat line besides
   `cancel`. Not sent.
5. **A self skill that hits no one.** Settled (council P5B): `su` on the caster with mode -1, as the reference
   server's buff path sends it; an area around the caster, mode -2 (play test 6, §5). Its per-cast effects on the caster (its self buffs) run once per use (task 5.7,
   [`buffs.md`](buffs.md) §6).
6. **Specialist skills** and their bars. *Settled (task 6.3):* transformed, the skills are the card's (by its item
   morph and level), `ski` and the quick bars of the card's morph, cooldowns reset; one lookup serves `u_s` in both
   states; the rage bar's condition holds ([`../specialists/skills.md`](../specialists/skills.md)).
7. **A special area's extra targets.** The client may send `mtlist <count> <type> <id> …` before a special area's
   `u_s`: the reference server adds those targets (enemies within the skill's cell width and height of the caster,
   or of the target for a "cell reverse" skill) to the ones above. `mtlist` is not handled: a special area hits its
   target and the enemies within its area. To settle with a martial artist in the real client.
8. **What draws an area skill's hit.** Play test 6 (2026-12-06): area skills' hit animation did not show. Fixed by
   the reference server's packets (§5: the main target's single-hit modes, `su` -2 on the caster of an area around
   it, `bs` on a cell); which of them the client draws the hit from is not known. To confirm in the real client.
9. **Forced movement.** A pull or a push back (§5) ignores the target's resistance to forced movement (the reference
   rolls it, a BCard not decoded yet), the push of a target on its caster's cell (the reference pushes it along the
   caster's facing) and a sitting target's standing up. To add when a source in play reaches them.
6. **An upgrade's buff and animations.** The reference replaces a skill's chance buff (25.1) with an upgrade's buff of
   the same card group and keeps both otherwise; ours keeps both always (the card groups are not compared). Its
   upgrades' cast and hit animations are not taken either (`ct` and `su` show the skill's). Council P7A N5.
