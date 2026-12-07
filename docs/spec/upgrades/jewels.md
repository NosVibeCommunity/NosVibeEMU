# Upgrades: cellons and the cellon eraser

Task 7.5 (`docs/plan/phase-7.md`, D147): cellon lines on necklaces, rings and bracelets. Code:
`crates/systems/upgrades/src/cellons.rs`. The system's routing, the attempt shape and the rolls:
[`equipment.md`](equipment.md) §2. Content: `cellons.toml` (`[[cost]]` by cellon item and level, the chance by lines
held, the options and their ranges by level, [`../content/format.md`](../content/format.md)). A jewel's lines: D145,
[`../items/instances.md`](../items/instances.md).

## 1. Packets

| Packet | Direction | Fields | Source |
|---|---|---|---|
| `up_gr 3 <jewel pocket> <_> <jewel slot> <_> <cellon pocket> <cellon slot>` | C→S | the jewel's pocket in the second field, its slot in the **fourth**, the cellon's pocket (the main one) and slot in the sixth and seventh | reference (upgrade packet handler, cellon branch: inventory type, slot 2 as the jewel's slot, cellon inventory type and slot) |
| `u_i <kind> <user> <pocket> <slot> <a> <b> <jewel pocket> <jewel slot>` | C→S | the eraser used on a jewel: its place in the seventh and eighth fields after the header, `^` and spaces read alike | reference (general item handler, cellon eraser) |
| `guri 17 0 0 1` | S→C | after the eraser: the client redraws the item's lines | reference (the eraser's guri) |
| `shop_end 1`, `guri 6 1 <id> 0 0` | S→C | as in [`equipment.md`](equipment.md) §1 | reference |

## 2. Rules

| Rule | Source |
|---|---|
| Window 3 (the jewellery NPC's `wopen 3`) open and in reach; busy refused ([`equipment.md`](equipment.md) §2) | plan D144 |
| The jewel: a necklace, ring or bracelet whose definition has cellon slots (`cellons.level`, `cellons.slots`); the cellon: an item of `cellons.toml` `[[cost]]`, in the main pocket. Anything else: the guri, nothing else | reference |
| Refused before anything is spent, in the middle with `shop_end 1`: the cellon's level above the jewel's ("The Cellon level too high for this accessory."), the slots full ("The accessory slots are already full!"), not enough gold ("Not enough gold."). No chance row for the lines held: the guri | reference |
| Spent: the cost row's gold and one cellon (events of source `upgrade cellon`) | reference |
| Roll: the chance of the number of lines already held, as a real chance (`RATE_UNIT` parts); forced `success` succeeds, anything else fails | reference (its test always passes: a defect not copied, D147) |
| On success, in this order (D143): an option drawn among those that have a range at the cellon's level (in content order, at most 64), then its value drawn in that range, both ends included | reference (option generator: one option of the level, a value in its range) |
| An option the jewel holds already: a failure (the cellon is gone) | reference |
| **Success:** the line is added (`changed` event, `ItemChanged`); "Option added." in the middle. **Failure:** "The Cellon has disappeared because you failed to add options." in the middle. Both: the jewel's `ivn`, `shop_end 1`, held until saved | reference; plan D141 |
| Detail: `{"roll":…,"of":10000,"outcome":"success|fail","cellon":<item>,"lines":[before,after],"option":…,"value":…}` (option and value when one was drawn) | plan D142 |

### 2.1 The cellon eraser

| Rule | Source |
|---|---|
| The eraser is an item of kind special, effect 0, number `[cellons] eraser` dispatched by the upgrades system (the (special, 0) use is shared: `items::ITEMS`) | reference; *ours* (the dispatch) |
| A durable action: busy refused (the yellow line, the eraser kept) | plan D141 |
| The target, a jewellery item: with no cellon lines, "You can't erase cellon options because there aren't any." in red and in the middle, nothing spent; anything else not a jewel: nothing | reference |
| The eraser is spent (source `upgrade cellon eraser`), the jewel's cellon lines all cleared (`changed` event `{"lines":[n,0]}`, `ItemChanged`); its `ivn`, "The cellon option has been erased." in the middle, `guri 17 0 0 1`, held until saved | reference |

## 3. Open questions

1. **The chance row past the slots.** The content's chance list decides how many lines can be tried; a jewel with more
   slots than chances is refused silently (the guri). Whether the official table has a chance for every slot count is
   for the content.
2. **The eraser's target pocket.** The reference reads any pocket; ours too (a jewel in the equipment or main pocket).
   Whether the client lets the eraser point at a worn jewel is for the live test.
