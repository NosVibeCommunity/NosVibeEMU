# Shells

Task 7.6 (`docs/plan/phase-7.md`, D148): identifying a shell, putting it on a weapon or an armour, erasing it, and the
shell upgrade. Code: `crates/systems/upgrades/src/{shells,shell_upgrade}.rs`, the pure rules in
`crates/rules/src/items/shells.rs`, the sheet in `crates/rules/src/stats/sources/shell.rs`, `e_info`'s leading value
in `crates/systems/inventory/src/info.rs`. Data: `upgrades/shells.toml` (`[identify]`, `[apply]`, `[[upgrade]]`,
`[upgrade_modes]`, `[upgrade_items]`, each option's `upgrade_bonus`; `docs/spec/content/format.md`).

Sources per rule: **reference** (the main reference server), **second reference** (the second reference server the
owner named for the shell upgrade only, 2026-12-06), **client** (the client's texts), **ours** (a choice made here,
with its reason). Every action is a durable action ([`../economy/durability.md`](../economy/durability.md)): a busy
player is told so and nothing happens; the answer is held until its save is stored; every item change is an item
event of the action's source (`upgrade shell identify`, `upgrade shell apply`, `upgrade shell eraser`, `upgrade
shell`, `upgrade shell solvent`, `upgrade shell purifier`), every gold change a gold event.

## 1. Identification

| Rule | Source |
|---|---|
| The rainbow pearl's `u_i` answers `guri 18 0 0 <character>`; the client lets the player pick the shell and sends `guri 204 <argument> <slot> <pocket>` | reference (general item handler; guri 204 handler: slot in the user field, pocket in the data field) |
| Only an item of the **shell kind** without lines is identified; another item: nothing (not the reference's any wearable item) | plan D148; reference defect |
| Already identified: "Options of this shell are already identified." in the middle, nothing spent | reference |
| Pearls: `level / levels_per_pearl + rarity` (the shell's level is its upgrade field); at least one held | reference |
| The lines are drawn from `[[draw]]` of the shell's kind and side at its rarity, by [`rules::items::shells::draw`]: each line of the table in order, its chance (a number below 100, drawn only for a chance below 100), an option not drawn yet by weight, its value `⌊uniform(least × level, most × level) / 100⌋`, at least 1 | reference (shell generation); Phase 4's `item.shell` (`docs/spec/items/commands.md`) |
| The draw comes before anything is spent: a shell without a table, or whose draw gives no line, "This shell couldn't be identified." (`info`) and nothing is spent | reference (its order: draw, then spend) |
| Success: the pearls spent, the lines set (weights 0), "Shell identified!" in the middle, the effect 3005 | reference |

## 2. Putting a shell on

| Rule | Source |
|---|---|
| The shell's `u_i` names its target in the seventh and eighth fields after the header: `u_i 1 <user> <pocket> <slot> <answer> 1 <target pocket> <target slot>` (the reference splits the raw line, whose first field is the keep-alive number, so its indices 8 and 9 are these) | reference (shell item handler, use item packet handler, packet deserializer) |
| Not identified: "The shell must be identified before using." | reference |
| A weapon shell only on a weapon, an armour shell only on an armour, each refusal with its message | reference |
| Answer `0` (the first use): `qna #u_i^1^<user>^<pocket>^<slot>^1^1^<target pocket>^<target slot> <question>`, the question "add" or, when the item has a shell, "replace" (50 %) | reference (shell options question) |
| Answer `1`, refused before anything is spent, in this order: bound to another ("use perfume first"), the item's rarity below the shell's, a heroic item, the item's level below the shell's level | reference |
| An item that has a shell loses the new one at `[apply] loss` (5,000: one time in two): the outcome roll, its first `loss` numbers; "The shell was destroyed because you failed to insert it." | reference (`RandomNumber() >= 50`) |
| A secondary weapon drops the main weapon's four options (anti magic disorder, more experience, more job experience, more gold) from the lines it takes; none left: the weapon has no shell (not an empty one: council P7B U17) | reference |
| Success: the item's shell replaced (weights 0), the item bound to the user, the shell destroyed; `guri 17 0 0 1` and "Shell options have been added." once per line | reference |
| The shell's rarity is not kept on the item: `e_info`'s shell rarity field stays 0 (open question 2) | ours |

## 3. The magic eraser

| Rule | Source |
|---|---|
| `u_i` with the target fields: a weapon or an armour with a shell; its shell lines removed, carved runes kept; the eraser spent; "The option has been erased."; `guri 17 0 0 1` | reference (general item handler, magic eraser) |
| No shell: "You can't erase shell options because there aren't any." in the chat (red) and the middle, the eraser kept | reference |

## 4. The shell upgrade

| Rule | Source |
|---|---|
| `up_gr 104 <pocket> <slot> <mode>`: the item at that slot of the equipment pocket (the pocket field is not read); mode 0 normal, 150 premium, 151 powerful, 152 divine, anything else refused | second reference (upgrade packet handler, its mode in the third field) |
| A scroll's `u_i` opens the window: `guri 12 1 <character> 118 <mode>` | second reference (upgrade item handler) |
| `req_info 14 <slot>`: `su_suc 1 <side> <total weight> <count> <rank.option.value.weight>… 100` (side 0 weapon, 1 armour; an armour option less 50, ranks as `e_info`); other kinds of `req_info` are not built | second reference (information request type 14, `su_suc` generator) |
| Refused before anything is spent (the end of the working animation), in this order: not a main weapon, secondary weapon or armour; not heroic; bound to another (an exclusive item: client text 12862; our words); no shell lines; the total weight at the most ("The shell is already at maximum upgrade level."); no eligible line ("There are no shell options that can be upgraded."); the mode's scroll not held; no row for the total weight; the materials and gold | second reference; client (texts 12736–12862) |
| Every line is filled: the second reference's empty placeholders do not exist in our shells, so its "fill every option" check never refuses | ours (our shell model) |
| The most total weight: `2 × (highest rank + 1)`, ranks C 0, B 1, A 2, S 3 (C 2 to S 8); a line holds at most 2 | second reference |
| An eligible line: below 2, and either weighted already or the only weighted one of its grade ("one weighted line per category": the second reference's category is our grade) | second reference |
| Gold: the row's, less `gold × gold_reduction / 10,000` (powerful: half); gold and the mode's scroll always spent | second reference |
| The outcome: divine always succeeds (nothing drawn); else `success = 10,000 − fail − downgrade`, the mode's `success_bonus` adds `success × bonus / 10,000` taken from fail, never more than fail (not an event bonus that leaves fail its share: reference defect); the first `downgrade` numbers downgrade, the next `fail` fail, the rest succeed | second reference; plan's defect list |
| The materials are spent, except a failure keeps them at the mode's `keep_materials` (powerful: 5,000) | second reference |
| Success: one eligible line drawn gains a weight, becomes the last raised line (`shell.last`), the solvent mark clears; "Shell upgrade succeeded." (chat green, middle), the effect 3005, `su_suc 2 …` | second reference |
| Downgrade: protected by premium and powerful ("… protection prevented ruin."); otherwise the last raised line loses a weight, or, when no line is marked as last raised or it has no weight left (after a solvent, an earlier ruin), the last weighted line in order; the mark then stays on a line that still has a weight (the same one, else the last weighted one), none without ("… the item was ruined."); a shell without any weight loses nothing and is told "Shell upgrade failed."; the effect 3004 | second reference (its "ruin" is the downgrade; it lowers the most recent of its per-line marks and may lower nothing: ours keeps one mark, council P7B U13) |
| Fail: nothing changes; "Shell upgrade failed."; the effect 3004 | second reference |
| The item is bound to the user if it was not; `shop_end 2` when the mode's scroll is gone, else `shop_end 0` | second reference (binding); ours (the scroll windows' close, as the equipment upgrade's) |
| Draws in order (D143): the outcome; on a failure of a mode that keeps materials, a number below 10,000; on a success, the line | ours (written order) |
| On the sheet a line counts `value + weight × upgrade_bonus` (`docs/spec/stats/sheet.md`) | second reference (shell upgrade bonus provider) |
| `e_info`'s shell part starts with `most × 10 + total`, which the client shows as `(total/most)`; written for heroic items only (0 for the others) | reference (client notes on the field); second reference (`max × 10 + current`); ours (heroic only: the others cannot be upgraded) |

## 5. Solvent and purifier

| Rule | Source |
|---|---|
| The solvent's `u_i` on a weapon or armour: the last raised line loses one weight, the mark clears and `solvent_used` is set: once until the next upgrade | second reference; client text 12747 |
| The purifier's: every weight back to 0, the mark clears | second reference |
| No shell: the eraser's "no shell" text; nothing to lower: "There are no shell options that can be upgraded." (chat red and middle); the item is kept. Success: "Shell option downgraded." or "Shell purified." and `guri 17 0 0 1` | second reference |

## Open questions

1. **The window of the normal mode.** Only the three scrolls open the shell upgrade window in our sources; an NPC or
   client button that opens it without a scroll is not known, so `up_gr 104 … 0` needs no window (the attempt checks
   the item and pays the full cost).
2. **The shell's rarity on the item.** `e_info` has a shell rarity field (the reference stores the shell's rarity on
   the item); `Lines` keeps none, so it is sent as 0.
3. **Per-line weight in `e_info`.** The second reference sends `rank.option.value.weight` per line in `e_info` too; the
   reference's client notes name three parts. We send three parts and the leading value; the real client decides.
4. **PvP lines' rank.** The second reference ranks every category C to S; ours keep PvP apart and rank it as C.
