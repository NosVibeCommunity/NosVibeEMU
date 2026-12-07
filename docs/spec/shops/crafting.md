# Crafting

Task 7.4 (`docs/plan/phase-7.md`, D137): making items from recipes at NPCs and with producer items. Code:
`crates/systems/shops/src/craft.rs`, `crates/packets/src/shops`. Recipes are content (`recipes.toml`,
`docs/spec/content/format.md`): each makes an amount of an item from materials, at an NPC placement, at every NPC of a
vnum, or with a producer item.

Sources are named per rule as in [`shops.md`](shops.md).

## 1. Packets

| Packet | Direction | Fields | Source |
|---|---|---|---|
| `n_run 14 <arg> 2 <npc>` | C→S | the dialog's crafting button | reference (its run type "open crafting") |
| `wopen 27 0` | S→C | an NPC's crafting window | reference (window type enum) |
| `wopen 28 <slot> 0` | S→C | a producer item's crafting window, with the item's slot | reference (the producer item's handler) |
| `m_list 2 <items>… [-100]` | S→C | the items the recipes make; `-100` ends an NPC's list | reference (recipe list packets); client (compares field 1 with `-100` and its kin) |
| `pdtse <kind> <item> [<unknown> <equipment slot> <option>]` | C→S | `1`: the recipe's materials; `0`: make it | reference (`pdtse` packet and handler) |
| `m_list 3 <amount> <material> <amount>… -1` | S→C | a recipe's materials; `m_list 3 0 -1` when the list has no recipe for the item | reference (recipe materials packet, its empty answer) |
| `pdti 11 <item> <amount> <slot> <upgrade> <rarity>` | S→C | an item crafted | reference (`pdti`, type 11 "item has been produced"); client (reads four fields and two optional) |
| `guri 19 1 <character> 1324 0` | S→C | the crafting sound | reference (sound enum) |
| `shop_end 0` | S→C | closes the item's window | reference (shop end type "player") |

## 2. Opening a list

| Rule | Source |
|---|---|
| `n_run 14` (the npcs system checked the NPC: at hand, its dialog has the button): the recipes of the NPC's **placement**, or when it has none, of its **vnum**; the window `Npc { code: 27 }` recorded on the player, `wopen 27 0`, `m_list 2 <items> -100`. An NPC with no recipe: nothing | reference (the NPC's list, else its monster's); plan D137 |
| A producer item's use (`u_i`, kind `production`, effect 100: `Registrar::item_use`): its recipes, the window `Item { code: 28, pocket, slot }`, `wopen 28 <slot> 0`, `m_list 2 <items>`; the item is kept (`ItemUsed::Kept`: a recipe lists it as a material). An item without recipes: nothing | reference (the producer item's handler: type production, effect 100) |

## 3. `pdtse`

| Rule | Source |
|---|---|
| Only in an **open crafting window**: an NPC's with the NPC still at hand (`Ctx::npc_in_reach`) and still offering crafting (a button `n_run 14` of its dialog, any argument, or its sign's crafting service: `Ctx::npc_offers_run`) with recipes, or a producer item's with an item still at its pocket and slot (the recipes are that item's) and the player alive on a map (as `u_i` checks it). Otherwise nothing | plan D133, D137; reference: the last NPC or item used, checked for neither (a defect not copied); council P7A N11 |
| An NPC's window whose offer a reload took away (the button and the sign's service gone, or its recipes) is **closed** at its next `pdtse`: nothing answered | ours (PR #18 F7) |
| Refused while a durable answer is held (`Ctx::busy`): the busy line in the chat | plan D141 |
| The producer's recipe that makes `item` (the first by number); none: `m_list 3 0 -1` | reference |
| Kind 1: `m_list 3 <amount> <material> <amount>… -1`; the window records that recipe (the item it makes) and the content version its materials were shown under | reference; the record is ours (PR #18 F6, F9) |
| Kind 0 after a reload since the window opened (another content version than the window's), unless this very recipe's materials were shown under the current version: **nothing is made**; its materials are shown (`m_list 3`, as kind 1) and recorded, so the next request makes what was shown. Per recipe: showing one recipe does not clear another (any other recipe is shown first). The whole version is compared, as the shops' listing does | ours (PR #18 F6, F9: the player spends only what it was shown) |
| Otherwise every material held in its pocket (missing one: nothing, as the reference), the result's amount at most its stack size, and room for it in the inventory **as it will be once the materials are taken** (a slot they empty comes before a later equal stack: the result lands there as a new item, with a number of its own; a yellow "Not enough space in inventory!" otherwise); all before anything changes, the item number included | reference (its checks and their order); council P7A N2 (decided before the takes, the result landed in a freed slot as item 0) |
| Then the materials are taken stack by stack in slot order (`destroyed` when a stack empties, else `changed`), the result made (`created`, or `changed` onto an equal stack), each with source `craft <recipe>`; the slots' `ivn`, `pdti 11 …` with the result's slot, the sound 1324, "You have crafted <n>x <name>." (middle) | reference; plan D140, D142 |
| The result: rarity 0, but a **heroic** result takes the recipe's `rarity` (content); its rarity bonus rolled for a weapon or armour (`rules::items::rarity::roll`) | reference (rarity bonus after crafting); ours: the reference rolls a random 0–9 for a heroic result, out of the item range (plan D137, question 1 below) |
| A producer item's recipe closes its window: `shop_end 0`, the record cleared. An NPC's window stays open | reference (`shop_end` for an item recipe) |
| Crafting always succeeds | reference; plan D137 |
| Write-behind: a lost save loses the materials and the result together | plan D137 |

## 4. Tests

`crates/systems/shops/tests/shop.rs` (an NPC's list, its materials and the craft; a producer item's list, its recipe
spending the producer, the window closed), `scenarios/shops/crafting.luau` (both, with the reach checked at use).

## 5. Open questions

1. **Heroic results.** The reference gives a crafted heroic item a random rarity 0–9 and a PvP shell drawn for it,
   and can carry a shell from an equipment slot (`pdtse`'s equipment slot and option). Ours takes the recipe's rarity
   and adds no shell: which the official game does is not in the sources.
2. **Time-space stones** (a recipe whose result opens a time-space) and the reference's quest crafting (an item that
   completes a quest instead of being kept) are later phases.
3. **`m_list 2 … 999`**: the reference ends some producer items' lists with 999 (effect values 109 to 111); what it
   tells the client is unknown, and no synthetic item has such a value.
4. **The producer item's own `ivn`.** The reference sends the producer's slot again after opening its list; ours does
   not (nothing changed in it).
