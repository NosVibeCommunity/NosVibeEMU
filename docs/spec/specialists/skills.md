# Specialist cards: skills, the quick bar and the bar

A transformed player's skills (task 6.3, D111), its bar (D115) and its card's experience (D112: rules in
[`../rewards/experience.md`](../rewards/experience.md) §6). The combat system owns the skill set
(`crates/systems/combat/src/card.rs`); the transformation keeps it ([`transformation.md`](transformation.md) §1).

## 1. The card's skill set

| Rule | Source |
|---|---|
| A card's skills: the player skills (kind `player`) whose `upgrade_type` is the card's **item `morph`** and whose `specialist_level` the card's level reached, by cast ID (at most 24, `CARD_SKILLS`). The first is its basic attack | ref: a card's skills (`UpgradeType == item Morph`, a player skill, the level reached; `ski` by cast ID); full content (card 900, item morph 1: skills 800–810 of `upgrade_type` 1, class 32); the level is the content's `specialist_level` (D111, written by the importer) |
| Taken on `Transformed` into the transformation (inline: no allocation beyond its box); rebuilt on the card's `ItemChanged` (a level up, `sp.set`), and by the reconcilers of `Skills` and `ItemAttributes` (a changed skill or item morph: D126); the checker compares it with the version's | plan D111, D126 |
| A rebuild that changes the set: `ski`, the quick bars, every cooldown reset (`sr` each), and `msg 0 You learned a new skill!` when it grew | ref: the card's skills learned again after a level up (`SKILL_SHOUTMESSAGE_LEARNED` when the count changed) |
| A reload that changes the card's item `morph`: both quick bars of the **new** morph, the set changed or not (combat's reconciler runs before the specialists system's, which then keeps the new morph and redraws the look: registry order) | ours (council P6A: the bars of the morph the card has now) |
| An empty set (a card whose skills the content lacks): `ski` keeps the class's base skills, and `u_s` finds nothing | ours (the reference has no case: every card has skills) |

## 2. `ski`, `u_s` and the quick bars

| Rule | Source |
|---|---|
| Transformed: `ski 0 <first> <first> <tattoos> <the card's skills by cast ID> <the learned passive skills>`; untransformed as before ([`../combat/skills.md`](../combat/skills.md) §1). Sent on transforming, turning back and a rebuild of the set. Written on the stack (`transform_allocations`: [`../toolkit/budgets.md`](../toolkit/budgets.md)) | ref: the skill list generator (the card's skills by cast ID and its first skill as the base while transformed; the passive skills after) |
| `u_s` and `u_as` find the cast ID through one lookup (`skills::usable`): the card's set while transformed, the learned and base skills otherwise, then in both states the tattoos' skills; the character's own active skills are not usable while transformed | ref: the skill handler (`GetSkills(useSp)`: the card's skills or the character's, then the tattoos and passives); owner's play test 6 (2026-12-06: a tattoo used transformed, `u_s 40 1 3`, was refused) |
| A tattoo's skill applies its buffs at the tattoo's level: the card its "causes a card" effect names plus the level (as a tattoo's sheet effect: [`../stats/sheet.md`](../stats/sheet.md) question 8) | ref: the buff BCard (`secondData +` the caster's tattoo level of the skill, 0 for any other skill) |
| The class's passive skills stay on the sheet while transformed | ref (passives kept) |
| Quick bars per morph (D111): the bars of the card's item morph while transformed (`Player::quick_morph`, task 6.2's `extra` v4); `qslot` for both bars on transforming and turning back | ref: the quick list sent with the form |
| **Cooldowns**: every cooldown is reset on transforming; turning back forgets the running ones (they are the card's: only its skills are usable transformed); each reset cooldown is told with `sr <cast>` (after `ski` and the quick bars) so the client unlocks its slot | ref: the transform handler (every skill's cooldown reset, `sr` for each); plan D111 |
| **A cast in progress** when the player transforms or turns back (by any path: `sl 0`, both pools empty, the card taken off by a game master or a reload, the abort action) is cancelled: `cancel 0 0 1`, no hit, no cooldown (it belonged to the other skill set); so is one of a card skill a reload takes out of the set (its `upgrade_type`, cast ID, or the card's `morph` changed) | ref: a cast cancelled (`cancel 0 0 1`); the reload case ours (council PR #16) |

## 3. Dashes and combos (`../combat/skills.md` question 2)

| Rule | Source |
|---|---|
| `u_s <cast> <type> <target> <x> <y>` with a cell: refused (`cancel 0 0 1`) unless the skill's attack is a dash, the cell walkable and within the skill's range + 2 of the caster, whatever the skill aims at (a cell on a skill aimed at its caster that is not a dash is refused too); a dash's target is not checked for reach when the cell is given; a targeted dash sent without one does not move its caster and gets the normal reach check (ours: the reference skips it for every dash, so a dash could hit from afar without moving) | ref: the skill handler (the target set to the caster for a skill on itself, then a cell for a non-dash, a blocked cell, one out of `range + 2` cancel; the dash's target not range-checked) |
| A dash aimed at its caster (`target = self`, e.g. an area around the landing) keeps its cell: the caster lands there and the area is centred on it | ref: the skill handler (the dash's position kept for every target kind) |
| A dash lands its caster on the cell before its hits (`move_player`, the spatial index); its `su` names the cell in its two numbers after the hit effect | ref: the hit processing (the caster moved to the dash's position on the first hit; the dash `su` with the caster's cell) |
| A dash that hits no one (its target died or left during the cast, no enemy around its cell) still lands its caster, and the instance sees the cell: `su` of the caster on itself, no damage, mode `-2`, the cell; the cooldown runs | ref: the hit processing (the caster moved before the targets are counted; a hit without targets sends `su` on the caster, mode -2, with the dash's cell, and sets the cooldown) |
| Combos (a skill's `combos`) are not played: question 1 | — |

## 4. The bar (D115)

| Rule | Source |
|---|---|
| One value per transformation (`Transformation::bar`), 0 at transforming, gone on turning back | plan D115 |
| The decoded bar actions (`Action::Resource(<bar>)`, e.g. 60.21 "rage bar increased", 60.22 decreased, 122.51 heat) order `Order::Bar` on their holder; combat (a hit's procs) and buffs (a tick) add the amount to a transformed player's bar, never below 0. The specialist point pool is not a bar a hit fills (`sp_points`: a shell's points on a kill, Phase 7) | ref: the rage bar's BCards (increase, decrease) |
| A transformed player's fighter carries its bar (`Fighter::bar`); `by.rage` holds for it and scales the effect's value by the bar (60.41 "attack increased by the rage bar": the bar's points × the value, added to the flat attack before defence with the "all attacks increased" values, `attack.flat.all`: value 8 at 10 rage is +80 attack, not +80 %) | ref: the damage's rage bar bonus (added to the final attack) |
| The other bars' conditions (`by.heat`, `by.fuel`, `by.tokens`, `by.grav`) do not hold: each is its card's own rule (an interpolation, a threshold, a spent amount), written when the owner's play test reaches the card (plan §8.4) | plan D115 |

## 5. Open questions

1. **Combos.** A skill's `combos` (its hits and animations) are not played; no synthetic skill uses them. To write
   with a card whose skills combo, against the client.
2. **A card's level up and its cooldowns.** The reference resets the card's cooldowns at every level up; we reset them
   when the set changes (a skill opened), not at a level up that opens none.
3. **The bar in the client.** The reference shows the bar with `ftpt <type> <points> <second value>` and needs each
   card's bar kind and maximum (`GetRageBarType`, `MaxBarPoints`, by card): not in the content yet, so `ftpt` is not
   sent and the bar has no maximum. A table per card in `specialists.toml` when the owner's play test reaches a card
   with a bar.
4. **The dash's `su` for a reflection** (the reference's other form: the skill `-1` on the first hit) is not sent: no
   reflection path exists yet.
