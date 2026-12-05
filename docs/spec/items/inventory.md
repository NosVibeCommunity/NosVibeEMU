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
inert item, an item without a form (a potion), and the kinds of later phases: an NPC's shop, the trade window, a
player's shop, a partner's items and the warehouses. *Ref: `eqinfo` handler; plan: others' items with Phase 8's
trade.*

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

## 6. Allocation

`mvi` (move, swap, merge), `mve`, `wear` with a swap and `remove` allocate nothing once warm: pocket entries are
`Copy` values in arrays on the stack, lent to the packet. A split (a new item), a binding and the item events they log
allocate (their events hold strings). The `inv` listing at world entry writes into one stack array. The allocation
budgets of equip are task 4.7's (`docs/spec/toolkit/budgets.md`).

## 7. Tests

`crates/systems/inventory/tests/handlers.rs`, through the simulator: the listing at entry; wearing into an empty slot
and over a worn item; the refusals; the bind question; taking off and a full pocket; `mvi` (move, swap, split, merge);
`mve` and its refusals; `b_i`'s steps; each `e_info` form on the synthetic items; inert items; what others see.
`rules.rs`: the equip rules, one test each ([`equipment.md`](equipment.md) §1). Scenarios (`scenarios/items/`, both
modes): `entry`, `wear_each_slot`, `refusals`, `bind_dialog`, `take_off_full`, `moves`, `destroy`, `item_info`,
`others_see`, `definitions`.

## 8. Open questions

1. **Sorting and other moves**: `sortopen`, `repos`, dropping and picking up (`put`, `get`) are later (plan).
2. **`b_i` of a worn item and of the specialist card in use**: the reference server's handler reads a pocket only;
   worn items are refused here too.
3. **Pocket sizes beyond 48**: backpacks (Phase 6) change `exts` and the slot limit.
4. **What the client shows of an inert item**: it draws the number from its own files; whether a number the client
   does not know breaks its windows is for the live test.
