# Items: the inventory system

What a player sees of its pockets and does with them: the listing at world entry, moves within a pocket (`mvi`) and
between the special pockets (`mve`), destroying an item (`b_i`), the information window (`eqinfo`), inert items and
what the system reads. Task 4.5 of `docs/plan/phase-4.md` ("Inventory and equipment"). Wearing and taking off are
[`equipment.md`](equipment.md); the packets are [`packets.md`](packets.md); the instance and its pure moves are
[`instances.md`](instances.md).

Code: `crates/systems/inventory` (`listing.rs`, `moves.rs`, `destroy.rs`, `info.rs`, `messages.rs`). Tests:
`crates/systems/inventory/tests/` (`handlers.rs`: each handler through the simulator). Scenarios: `scenarios/items/`.

**Sources.** *ref* = the reference server (`AGENTS.md` §1.1), its part named in prose; *plan* = `docs/plan/phase-4.md`
with its decision; *ours* = a choice made here, with its reason.

## 1. The listing

| Rule | Source |
|---|---|
| World entry slot "inventory extensions": `exts 0 48 48 48 0` (the base size of each pocket, no raid pocket) | ref: inventory extensions packet; plan: 48 until Phase 6's backpacks |
| World entry slot "inventory": one `inv` per pocket, equipment, main, etc, miniland, specialist, costume, each with its items by slot; an empty pocket is sent too (`inv <pocket>`) | ref: the startup inventory |
| Map join slot "equipment": `equip` ([`equipment.md`](equipment.md) §5) | ref: map join |
| After any change of a pocket slot: that slot's `ivn`, its item as it is now or emptied | ref: inventory add and remove packets |
| Worn items are never in `inv` or `ivn`: the client's equipment window is `equip` | ref |

The world entry packets are not visible to the scenario API (`client.join` holds the map join only); the golden
transcripts hold them (`scenarios/items/entry.transcript`).

## 2. Moves

**`mvi <pocket> <slot> <amount> <to>`** (within a pocket). Refused without an answer: amount `0`, the same slot, the
miniland pocket, a code no pocket has, a slot beyond 47, an empty slot, more than the item holds. Otherwise:

| `to` holds | Then | Source |
|---|---|---|
| nothing, `amount` is all of it | the item moves | ref: item move |
| nothing, `amount` is part of it | it splits: a new item of `amount` (numbered from the shard's block, item event `created`, source `client mvi`, detail `{"split_from":<id>}`) | ref: item move; plan D66 for the number |
| an item it stacks with (`stacks_with`, `instances.md` §1), in the main or etc pocket | as much as fits moves onto it, up to the definition's stack size; a stack emptied that way is item event `destroyed` (detail `{"merged_into":<id>}`); a full stack refuses | ref: item move and its stackable check (only the main and etc pockets stack) |
| any other item | the two change places | ref: item move |

The client gets the `ivn` of the slot moved from, then of the slot moved to; a swap writes the slot moved to first.
*Ref: item move.* An item with lines (shell, runes, cellons) never splits: one instance keeps one set of values
(`instances.md` §1). A stack of an inert item (its definition removed) moves, swaps and does not merge (its stack size
is unknown). *Ours.*

**`mve <pocket> <slot> <to pocket> <to>`** (between the equipment pocket and the specialist and costume pockets).
Only a specialist card goes to the equipment or specialist pocket, only fashion to the equipment or costume pocket.
Onto an item, the two change places when each may lie in the other's pocket. The client gets the `ivn` of the slot
moved from, then of the slot moved to. Refused without an answer: the same place, another pocket, a slot beyond 47,
an empty slot, an inert item, an item the pocket does not take, a swap the first pocket does not take. *Ref: `mve`
handler (only specialist cards and fashion move between these pockets); ours: each kind only to its own special pocket
(the reference server does not check which pocket, and would put a hat among the specialist cards).*

## 3. Destroying an item: `b_i`

| Step | Server | Source |
|---|---|---|
| `b_i <pocket> <slot>` | `dlg #b_i^<pocket>^<slot>^1 #b_i^0^0^5 Do you want to delete this item?` | ref: `b_i` handler, its first dialog |
| `b_i <pocket> <slot> 1` (first Yes) | `dlg #b_i^<pocket>^<slot>^2 #b_i^<pocket>^<slot>^5 Are you sure you want to delete this item? …` | ref: its second dialog |
| `b_i <pocket> <slot> 2` (second Yes) | the whole item is removed; `ivn` empties the slot; item event `destroyed`, source `client b_i` | ref: `b_i` handler (the whole amount); plan §9 for the event |
| `5` (a No) or any other step | nothing | ref |

Refused without an answer: a code no pocket has, an empty slot, a player on no map. A worn item cannot be destroyed
(it is not in a pocket). The event goes into the next save with the item rows ([`instances.md`](instances.md) §6).

## 4. Information: `eqinfo`

`eqinfo <kind> <slot>`: the player's own item at `kind` `0` (a worn slot), `1` (equipment pocket), `10` (specialist
pocket), `11` (costume pocket), answered with its form ([`packets.md`](packets.md) §3). Nothing for an empty place, an
inert item, an item without a form (a potion), and the kinds of later phases: an NPC's shop, a player's shop and the
warehouses. *Ref: `eqinfo` handler.*

`eqinfo 5 <index>`: the item the player's trade partner listed at `index` (0-based, in the order listed), read from the
world's trade state: only while both trade with each other and the partner's offer is registered, for an index below
its count (the reference reads one past the end), and while the place still holds the item listed. *Ref: `eqinfo`
handler (kind 5); ours: the bound and the item check (task 8.7, [`../trade/exchange.md`](../trade/exchange.md) §3).*

While its player trades, `mvi`, `mve`, `b_i`, `u_i`, `wear` and `wear_pc` are refused without an answer, so what the
other side was shown is what the trade moves; `remove` and `get` are not (they only take room the transfer checks
again). *Ref: the move, destroy and use handlers refuse in an exchange; task 8.7.*

## 5. Reads and inert items (D67)

The system declares `ItemStats`, `ItemAttributes` and `Runes`, every one **read at use**: it keeps nothing derived
from content. An item's pocket, stack size, duration and uses are its `ItemAttributes` (`../content/format.md` §2);
the equip rules' numbers and the `e_info` values its `ItemStats`. A changed definition shows in the next packet that reads it (the next `e_info`, `inv`, `ivn`); nothing
is sent when it changes (`scenarios/items/definitions.luau`). What the stat sheet derives from worn items is the stats
system's to reconcile (task 4.6). *Plan: the reload table.*

An item whose definition was removed is **inert**: it stays where it is, listed by its number (the client draws it
from its own files), moved by `mvi`, taken off into the equipment pocket, destroyed by `b_i`; it cannot be worn (the
refusal is "You can't wear this item."), `mve` refuses it and `eqinfo` answers nothing. *Plan D67; ours for each
case.*

## 6. Picking up: `get`

`get <picker type> <picker id> <id>` picks up an item of the player's instance's ground
([`../rewards/drops.md`](../rewards/drops.md) §3). *Task 5.8; reference server: the pickup handler.*

| Rule | Source |
|---|---|
| Nothing happens, and nothing is said, for a picker that is not the player itself (its pets: Phase 7), a dead player, an ID that is no item of its instance, or an item farther than 5 cells (octile distance, truncated) | reference server: the pickup handler (a player picks up within 5 cells; a pet by its own rules) |
| Gold (`[gold] item`): before its owner-only time is over, another's is refused ("This item is not yours!", chat, yellow); gold that would pass 1,000,000,000 is refused ("Maximum amount of gold reached!", in the middle); else it is taken off the ground, `get 1 <character> <id> 0` to the instance, the gold added, "Acquired: Gold x{amount}" (chat, green) and `gold <gold> 0` | reference server: the pickup handler's gold, its limit (`MaxGold`), `INFORMATION_CHATMESSAGE_NOT_YOUR_ITEM`, `INFORMATION_MESSAGE_MAX_GOLD`, `INVENTORY_CHATMESSAGE_X_ITEM_ACQUIRED` |
| An item: first the room (a free slot of its pocket, or a stack of it with room), else "Not enough space in inventory!" (chat, yellow, and in the middle); then the owner check as for gold | reference server: the pickup handler (the room checked before the owner) |
| Then the item is made (a new item number, rarity 0, the definition's upgrade), added to its pocket as `item.create` adds (onto a stack, or the first free slot), `get` to the instance, `icon 1 <character> 1 <vnum>` to the player, the slot's `ivn`, "Acquired: {name} x{amount}" (chat, green; the item's English name) | reference server: the pickup handler (`get`, `icon`), adding to the inventory with its message |
| An item event: `created` with the amount, or `changed` for a stack (`{"added":n,"amount":m}`), source `drop <monster vnum>` (`ground` for an item no monster dropped) | plan ("Drops and experience"); [`instances.md`](instances.md) item events |
| A wearable is one item whatever amount its drop names | ours (question 5) |
| An amount above the item's stack limit is taken wherever there is room: first onto the equal stacks of its pocket that are not full, in slot order (each topped up, a `changed` item event), then in parts of at most a stack into free slots, each added as above (each its own item event and `ivn`); any room at all lets the pickup start. What does not fit stays on the ground with the amount left (no `get` then), and the chat line names the amount taken | ours: the reference server checks room for the whole amount once and adds it as one item (its drops never pass a stack); a stack's limit is the definition's |
| The owner-only time is `[ground] owner_ms` from when it was dropped: a deadline read at the pickup, not a timer | plan D100 |

Gold is ordinary progress: it changes `Earned::gold` on the player's progress, saved with the character's `gold`
column ([`../world/saves.md`](../world/saves.md)).

## 6a. Slots another system changes

A system other than the inventory that changes a pocket slot (the shops' purchases and sales, crafting: task 7.4)
logs its own item events and raises `Event::PocketSlotChanged { player, pocket, slot }`; the inventory answers it with
the slot's `ivn` as it is then ([`../shops/shops.md`](../shops/shops.md)). *Ours: systems cannot call each other, and
one place writes the slot's form.*

## 7. Allocation

`mvi` (move, swap, merge), `mve`, `wear` with a swap and `remove` allocate nothing once warm: pocket entries are
`Copy` values in arrays on the stack, lent to the packet. A split (a new item), a binding and the item events they log
allocate (their events hold strings). The `inv` listing at world entry writes into one stack array. The allocation
budgets of equip are task 4.7's (`docs/spec/toolkit/budgets.md`).

## 8. Tests

`crates/systems/inventory/tests/handlers.rs`, through the simulator: the listing at entry; wearing into an empty slot
and over a worn item; the refusals; the bind question; taking off and a full pocket; `mvi` (move, swap, split, merge);
`mve` and its refusals; `b_i`'s steps; each `e_info` form on the synthetic items; inert items; what others see.
`rules.rs`: the equip rules, one test each ([`equipment.md`](equipment.md) §1). Scenarios (`scenarios/items/`, both
modes): `entry`, `wear_each_slot`, `refusals`, `bind_dialog`, `take_off_full`, `moves`, `destroy`, `item_info`,
`others_see`, `definitions`; the pickup's in `crates/systems/rewards/tests/play.rs` and `scenarios/rewards/drops`.

## 9. Open questions

1. **Sorting and other moves**: `sortopen`, `repos` and dropping one's own items (`put`, Phase 8) are later (plan).
2. **`b_i` of a worn item and of the specialist card in use**: the reference server's handler reads a pocket only;
   worn items are refused here too.
3. **Pocket sizes beyond 48**: backpacks (Phase 6) change `exts` and the slot limit.
4. **What the client shows of an inert item**: it draws the number from its own files; whether a number the client
   does not know breaks its windows is for the live test.
5. **A wearable dropped with an amount above 1.** The reference server makes an item instance with the drop's amount,
   which a wearable ignores; here a wearable picked up is one item. Whether the official game drops several of a
   wearable at once (several ground items?) is not known.
6. **Rarity of a dropped item.** The reference server draws a weapon's or an armour's rarity at the pickup from its
   drop rarity configuration, which is not imported; here a dropped item has rarity 0.
