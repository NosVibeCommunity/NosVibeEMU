# Rune carving

Task 7.6 (`docs/plan/phase-7.md`, D149): carving runes into a main weapon or an armour, removing them, repairing a
ruin, and the solvent. Code: `crates/systems/upgrades/src/runes.rs`, the carving draw in
`crates/rules/src/items/runes.rs` (shared with `item.runes`, `docs/spec/items/commands.md`). Data:
`upgrades/runes.toml` (`[carving]`, `[[step]]`, `[scrolls]`, the rune lines and levels).

Sources per rule: **reference** (the main reference server: its upgrade packet handler, weapon and armour carving,
remove, repair and solvent handlers, the upgrade item handler, the carving configurations), **ours**. Every action is
durable ([`../economy/durability.md`](../economy/durability.md)); sources of events: `upgrade runes`, `upgrade runes
remove`, `upgrade runes anvil`, `upgrade runes solvent`.

## 1. Packets

| Rule | Source |
|---|---|
| `up_gr <type> <mode> _ <slot>`: the item at the third field's slot of the equipment pocket; type 83 plain, 84 premium, 86 the fortune scroll, 91 super premium; mode 1 carves, mode 2 removes (with the hammer) whatever the type | reference |
| A carving scroll's `u_i` opens its window: `guri 12 1 <character> <window> 0` with the client's window code (fortune 93, premium 89, super premium 107), from which the client sends `up_gr` 86, 84 or 91 | reference (scrolls by effect value; its item loader gives them these values, the client's data has none); council P7B U5 (the `up_gr` type was sent) |
| The anvil, hammer and solvent are used on an item: `u_i` with the target in the seventh and eighth fields ([`shells.md`](shells.md) §2) | reference |
| No NPC window is recorded for these types: the client opens the carving window itself; the attempt checks the item and pays its cost (open question 1) | ours |

## 2. Carving

| Rule | Source |
|---|---|
| A main weapon (weapon side) or an armour (armour side); refused in this order, before anything is spent: bound to another ("Use perfume … before carving runes."), the side's `min_level` and `heroic` (heroic asked: heroic and the level; not asked: a heroic item passes, others need the level), the type's scroll not held (the first of its list held: the limited copies are listed first), ruined ("The equipment is damaged…"), at +21 or nothing left to draw ("You can't carve any more runes…"), no step for its level, the materials and gold | reference; plan (the bounded draw) |
| Gold: the step's; premium (84) pays `premium_gold_percent` (50 %) | reference |
| Bonus to success: fortune `fortune_bonus` (500), premium the side's `premium_bonus`, super premium `super_premium_bonus`, plain none; `success = 10,000 − fail − ruin`, the bonus adds `success × bonus / 10,000` taken from fail, never more than fail (the reference lets it pass fail and its random bag rescales every share: not copied) | reference; plan's defect list |
| The outcome: the first `ruin` numbers ruin, the next `fail` fail, the rest succeed | ours (written order) |
| Gold and the scroll are spent; the materials too, except a protected attempt (types 84, 86, 91) spends them only at `protected_materials` (5,000: one time in two) | reference (`RandomBool`) |
| Success: one level more, the step's rune drawn by [`rules::items::runes::step`] (a rune of the step's kind and side by weight; a held rune one tier up and moved to the end of the lines, a new one at tier 1 at the end (so the newest step is the last line of its kind, what the solvent undoes: council P7B U14); a full side draws among its runes; **a rune at its last tier is never drawn**, the reference's spin defect), the solvent mark clears; the effect 3005 and `ru_suc 0 <type.sub.first×4.second×4.tier> 2448 <item> <level>`; at +21 the server-wide shout | reference |
| Fail: "The rune upgrade failed. All materials have been used up."; the effect 3004 | reference |
| Ruin: unprotected, the item is ruined ("… the equipment has been damaged …"); protected, kept ("… the scroll kept the equipment from being damaged."); the effect 3004 | reference |
| The item is bound to the user if it was not; `shop_end 1` while a scroll of the mode's list is still held (the limited copy spent, the other left: council P7B U17), else `shop_end 2` | reference |
| Draws in order (D143): the outcome; on a success, the rune; for a protected attempt, a number below 10,000 for the materials | ours (written order; the reference's order) |

## 3. Removal, repair, solvent

| Rule | Source |
|---|---|
| Removal (`… 2 …` or the hammer's `u_i`): an item carved to +1 or more and the hammer held; the runes, their ruin and the solvent's mark go; the hammer is spent; the effect 3005, "The runes have been removed." (chat yellow) | reference |
| The anvil: a ruined main weapon or armour; the ruin repaired, the anvil spent, the effect 3003, "The damaged equipment has been repaired."; not ruined: "This equipment is not damaged." | reference |
| The solvent: carved ("This equipment has no runes."), not used since the last carving ("Rune Solvent can't be used on this equipment again until a new rune is carved."); one level off and one tier off the last line of that level's kind (a line at tier 1 removed: [`rules::items::runes::undo`]) | reference (the newest rune taken off, the level down); ours (which line: the instance keeps no carving time) |

## Open questions

1. **What opens the carving window.** The reference records no window for these types and the client data names no
   `n_run` for them; found later, a `Gate::Window` row replaces `Gate::Item`.
2. **The solvent's line.** The reference takes off the rune last changed and draws one again a level lower; our lines
   keep no time, so the last line of the removed level's kind loses a tier (no draw).
