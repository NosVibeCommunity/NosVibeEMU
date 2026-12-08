# Items: the game masters' item commands

`item.create` (`$item`), `item.shell` (`$shell`), `item.runes` (`$runes`), `item.cellon` (`$cellon`),
`player.tattoo` (`$tattoo`) and `player.items` (`$items`): a game master makes items and sets their lines and
tattoos by hand until the upgrade systems come (Phase 6). Task 4.7 of `docs/plan/phase-4.md` ("GM commands", D68).

Code: `crates/systems/inventory/src/commands.rs`, `crates/rules/src/items/rarity.rs` (the rarity bonus roll, shared
with the shops and the upgrades since task 7.4: unchanged). Tests: `crates/systems/inventory/tests/rarity.rs`,
`scenarios/items/command_item.luau`, `scenarios/items/command_lines.luau`, `scenarios/stats/sources.luau`; the probe's
activity runs `item.shell`, `item.cellon` and `player.tattoo` (`docs/spec/content/reload.md` §7).

**Sources.** *ref* = the reference server (`AGENTS.md` §1.1); *plan* = `docs/plan/phase-4.md`; *ours* = a choice
made here, with its reason.

## 1. Common rules

- **Who**: game masters and above (`Role::GameMaster`), and the operator. Every command reaches the shard of the
  player (`Reach::Find`). *Plan D68.*
- **The target** is `player=<name>` (any case), always the last parameter; on a `$` line it is the caller when left
  out (`docs/spec/toolkit/commands.md` §6), so the other words fill the parameters by position. The operator names
  it. *Ours: a positional player first would take the first word of every line.*
- **`slot`**: a worn slot's name (`main_weapon`, …, or the short `main`, `secondary`, `sp`, `costume`), or a number:
  the equipment pocket's slot. An empty place is refused ("no item there"), so is an inert item (its definition gone).
- **Draws** use the shard's generator (`Ctx::rng`): a scenario is deterministic. The answer (JSON) names the player
  and lists what was drawn or set.
- **Every change is an item event** in the character's next save: `created` (a new item), `changed` (its lines) or
  `tattoo` (a tattoo slot, §6), with `source` `command <name> by <character>` or `command <name> by operator` and the new values as `detail`
  (`instances.md` §5). *Plan D68.* A changed item's line goes to the client again (`equip` when worn, `ivn` in a
  pocket), and [`Event::ItemChanged`] is emitted: the stats system rebuilds the sheet of a worn item's wearer and sends
  what changed of the window (`docs/spec/stats/api.md` §2). A tattoo change emits `TattooChanged`.
- Answers and refusals on a `$` line are chat lines (`say`, colour 12 for an answer, 11 for a refusal).

## 2. `item.create` (`$item`)

`item.create <vnum> [amount] [rarity] [upgrade] [player=<name>]`

- Into the first free slot of the definition's pocket (`ItemAttributes::pocket`), stacking onto a stack of the same
  item first (`Inventory::add`); `ivn` of the slot. A full pocket is refused, and so is an item a production commit
  that removes it blocks now ("a content change removes that item now; try again": `docs/spec/content/reload.md` §2,
  "Removed items", PR #12 P3). A new item is logged `created` with its
  amount; an amount that went onto a stack made no item: the stack is logged `changed` with the amount added and
  `{"added", "amount"}` as detail (council P4B, Y14).
- `amount`: 1 to the definition's stack (1 for wearables). `rarity`: −2 to 8, only for wearables and shells (other
  kinds refuse anything but 0). `upgrade`: up to the highest: **+13 for weapons and armour** (the official game; the
  sheet's +11/+12/+13 are 220/245/300 %, `sheet.md`), +15 for a specialist card (open question 2), a shell's
  `max_level` for a shell, the definition's own for anything else.
- **The rarity bonus** is rolled once, when the item is made, and kept for the item's life (`RarityBonus`,
  `instances.md`): *ref*, item instance extensions, "set rarity point", in integer arithmetic.
  - Multiplier *m*: rarity −2 → −20, −1 → −10, 1–5 → the rarity, 6 → 7, 7 and 8 → 10.
  - Item level *L*: the definition's level, for a heroic item `100 + ⌊(level − 20) / 4⌋`.
  - Weapon (main or secondary), rarity > 0: attack `⌊(⌊L / 5⌋ + 1 + f) × m⌋` with *f* 0.05 for heroic items, +
    a draw in 40..100 at rarity 8; hit rate a draw in `⌊L·m / 25⌋ .. ⌊(L + 20)·m / 20⌋ + ⌊L·m / 40⌋` (upper bound
    excluded, as the reference server's generator draws); least and most damage `attack − hit`.
  - Armour, rarity > 0: points as the weapon's attack; dodge a draw in `⌊L·m / 75⌋ .. ⌊(L + 30)·m / 30⌋`, magic
    defence in `⌊L·m / 50⌋ .. ⌊(L + 25)·m / 25⌋`, a share in 70..130; the rest split as ranged `⌊rest × share /
    200⌋` and melee the remainder.
  - Rarity < 0: weapons get *m* on both damages, armour *m* on its three defences. Anything else: nothing.
  - The reference server's "booster" (an equipment bomb's upgrade) has no source here: 0.

## 3. `item.shell` (`$shell`)

`item.shell <slot> random|clear|set [grade] [level] [option:value,...] [player=<name>]`

A weapon or an armour only (its side: weapon options or armour options).

- **`random`**: the content's draw table for a full shell of the item's side and rarity (`Shells::draw`); each of its
  lines is drawn with its chance; a line takes one option of its category by weight (each option once a shell), or,
  with a grade given, one of every option of that grade and side. The value is drawn in the option's range at the
  grade, scaled by the level: `⌊uniform(least × level, most × level) / 100⌋`, at least 1. **Each line keeps its own
  grade** (its category's, or the one given), stored with it and shown with its own rank (`packets.md` §3.1). When no
  line of the table can draw anything (a grade with no option of the side: PvP in the content today) the command is
  refused before anything changes, the shell kept (council P4B, Y4). *Ref: shell generation (the draw tables, a
  category per line, the per-level scaling); the shard's generator.*
- **`set`**: `option:value` pairs separated by commas (an option by name, `enhanced_damage`, or number); each option
  of the item's side, once, its value within the range at the grade and level (`⌊least × level / 100⌋ ..
  ⌊most × level / 100⌋`, each at least 1). Without a grade, **each line takes the lowest grade whose range holds its
  value** (open question 3); a value no grade holds is refused. At most
  as many lines as the longest draw table of the side.
- **`clear`**: no shell.
- `level`: 1 and up; default the item's level (at least 1). The grade defaults to the drawn category's.
- The answer and the item event's detail write the shell as `{"level", "lines": [{"grade", "option", "name",
  "value"}, …]}`; `player.items` writes each line `[grade, option, value]`.

## 4. `item.runes` (`$runes`)

`item.runes <slot> <level>|random|clear [player=<name>]`

A weapon or an armour only. Carves the item to `level` (1 to the content's highest carving step; `random` draws one):
for each step from 1 to the level, a rune of the step's kind (plain or power) and the item's side is drawn by weight;
a rune already held goes one tier up, a new one starts at tier 1. A side with as many runes of the kind as its limit
(`Runes::limits`) draws again among the ones it holds. **A rune at its last tier is not drawn** (the reference
re-draws then), so no step is lost to it; a step with nothing left to draw carves nothing (council P4B, Y12). Runes for wands only fit a wand (a main weapon of
mages only) and those for other weapons only fit others (open question 4). `clear` removes the carving. *Ref: rune
carving (the steps, the limits, the re-draw when full); the weights and powers from the content.*

## 5. `item.cellon` (`$cellon`)

`item.cellon <slot> <option> <value> | <slot> clear [player=<name>]`

A jewel with cellon slots only (ring, necklace, bracelet). Adds one line (an option by name or number, a value from 1
to the most of the option's range at the jewel's cellon level, or at the option's last level when the jewel's is
above it) up to the jewel's slots; an option whose first level is above the jewel's is refused; `clear` removes every
line. A bracelet of cellon level 4 takes at most the level-4 range's top (council P4B, Y6). *Ref: cellon
application (the slots, the ranges per cellon level).*

## 6. `player.tattoo` (`$tattoo`)

`player.tattoo <skill> <level> | clear [<skill>] [player=<name>]`

- A skill that is a tattoo of the content (`Tattoos`), at level 0 to 9. A tattoo of the same design replaces the one
  held; otherwise it takes the first empty slot of two; a player with two tattoos of other designs is refused.
- `clear` removes both, `clear <skill>` the one of that skill.
- Emits `TattooChanged` when anything changed: the sheet's tattoo effects follow (`sheet.md`). The tattoos are saved
  with the character (`instances.md`). *Plan D68; the two slots and the design rule: ref, tattoo application.*
- **Each slot that changed is an item event** of kind `tattoo` and no item (`instances.md` §4), saved with the tattoos
  in the same snapshot (the same save version guard, stored once by its event key): `source` the caller, `vnum` the
  design's item (after the change, else before; 0 when the content no longer has the design), `amount` 1 while a
  tattoo is held and 0 once cleared, `detail` `{"slot": <0|1>, "before": <tattoo or null>, "after": <tattoo or null>}`
  with a tattoo as `{"skill", "level"}`. `clear` of both slots logs two events; a command that changes nothing logs
  none. *Plan (every change is an event: D68, §9's audit log); PR #12, P2.*

## 7. `player.items` (`$items`)

`player.items [player=<name>]` (read-only): every item in place order (pockets by code and slot, then the worn
slots) with its instance, vnum, amount, rarity, upgrade, rarity bonus and lines, then the tattoos. For scenarios and
inspection.

## 8. `item.clear` (`$clearinv`) and `item.remove` (`$removeitem`)

| Rule | Source |
|---|---|
| Administrators only | reference server: game administrator commands (D174) |
| `item.clear [pocket] [worn] [player]`: every item of the pocket (`equipment`, `main`, `etc`, `miniland`, `specialist`, `costume`; default `all`) and, unless `worn=no`, every worn item, destroyed: a `destroyed` item event each (source `command item.clear by <character>`), the emptied slots' `ivn`, `equip` and `TakenOff` for each worn slot (the sheet and the look follow); the player saved. A partner's equipment stays. Answer: the player and `items`, how many | reference server: `clearinv` (takes off and deletes everything; the caller only): the pocket, the worn choice and the target are ours |
| `item.remove <pocket> <slot> [amount] [player]`: a pocket slot's item, or a worn one (`worn` and the slot's name or code), whole (`destroyed`) or `amount` of it (`changed`, detail `{"removed", "amount"}`, as a use); `ivn`, or `equip` and `TakenOff`; saved. Answer: the player, place, vnum, name, `removed`, `left` | reference server: `removeitem <target> <slot> <type> [amount]` and `removeitem-equipped` (one command here) |
| Both refuse while the player trades or an earlier answer of its waits for its save, and take no worn item while it is transformed (its card is worn: turn back first), whatever the slot (council R1-11: `item.remove` guarded the card only) | ours (the audit and the trade's escrow stay whole) |

## 9. `item.fairy` (`$fairylevel`, `$flvl`, `$flevel`)

`item.fairy <rate> [player]` (game master): the worn fairy's element rate, from its definition's `element.rate` to its
`element.max_rate` (its own rate when that is lower); what it gains beyond its definition is kept on the item
(`fairy_rate`, saved with it: [`instances.md`](instances.md)), an item event `changed` (`{"fairy_rate": n}`), `equip`,
`ItemChanged` (the sheet follows), and `pairy 1 <id> 4 <element> <rate> <look>` to the player's map (to the player
alone when an invisible game master). Refused without a fairy worn or outside the range. *Reference server: its
`fairy-level` (the worn fairy's rate, `pairy` to the caller; any number). Ours: the rate is the one the player sees
(the definition's plus the item's), within the content's range; `pairy` to the map, which otherwise keeps the old rate
until the next `in` (open question 6).*

## 10. `item.search` (`$searchitem`, `$finditem`)

Items by a part of their English name or `text=<number>`, paged ([`../toolkit/commands.md`](../toolkit/commands.md)
§7, `game_api::search`, D177). *Reference server: `searchitem`.*

## 11. Open questions

1. **The caller of a command across shards.** An item event names the calling character; a game master whose
   command reaches a player on another shard is named `operator` there (the other shard does not know the caller).
2. **A specialist card's highest upgrade**: +15 here (the card's own upgrade scale); the content has no field for it.
3. **`set` without a grade** gives each line the lowest grade that holds its value; the game has no such operation,
   so any rule works. The most lines a shell has are those of the longest draw table of its side.
4. **The wand rule** reads "a main weapon whose classes are mages only" as a wand; the content has no wand flag.
5. **Rarity on non-weapons.** Fashion, jewellery and specialist cards take a rarity and roll no bonus (the reference
   server rolls only weapons and armour); shells take one for their draw table.
6. **`pairy` after `item.fairy`**: to the map here, to the caller alone in the reference server
   (`docs/plan/commands.md` open question 3); the play test should show whether the client of another player needs it.
