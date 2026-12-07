# Using items (`u_i`)

Task 7.3 (`docs/plan/phase-7.md`, D134): the item use packet, its dispatch and the uses built here. Code:
`crates/systems/inventory/src/usage.rs` (`use_item`, `potion`), `crates/systems/inventory/src/equip.rs`
(`wear_from`), `crates/systems/specialists/src/points.rs` (`use_item`), `crates/game-api/src/registry.rs`
(`Registrar::item_use`, `ItemUseCall`, `ItemUsed`).

## 1. Packet

`u_i <entity kind> <user> <pocket> <slot> [<option> …]`, C→S: use the item of a pocket slot (a double click, or the
answer to a question a use asked, `qna #u_i^…`). `entity kind` and `user` are the character's (`1 <character>`); the
fields after the slot are the use's own. *Reference: the item use packet (pocket and slot at the third and fourth
fields, the whole line split for the rest).*

## 2. Dispatch

| Rule | Source |
|---|---|
| The inventory system owns `u_i`. Nothing happens for: a player on no map, dead, an invisible game master; a pocket code no pocket has; an empty slot; an item the content lacks | reference (the handler: dead, invisible, sealed; pockets above 8 ignored) |
| A specialist card (not a partner's) in the specialist pocket, and a costume (`fashion`) in the costume pocket, are **worn from there** (§3) | reference (cards and costumes through its equip event); plan D134, `equipment.md` question 1 |
| Every other item goes to the handler registered for its **kind and use effect** (`Registrar::item_use(kind, effect, handler)`; `effect` the content's `usage.effect`; without one, a NosMerchant Medal `bazaar.toml` lists as a `[[medal]]` takes its tier's, 1003 gold or 1004 silver (`../bazaar/bazaar.md` §2); else 0), one per key, a second refused like a packet header. The handler runs as its own system (`Ctx::dispatch_item_use`) and gets the pocket, slot, item, `usage.value` and the line | reference (its item handlers by item type and effect); plan D134 (the plan says "by effect": the reference's key is the type with the effect, which tells a potion's effect 0 from a special item's) |
| No handler: nothing (debug only) | reference (its container logs a missing handler and answers nothing; the plan's "cannot use" answer is not in the source) |
| The handler answers `ItemUsed::One` to have **one spent**: the inventory takes one from the stack and sends the slot's `ivn`, with a `changed` event (`{"spent":1,"amount":<left>}`) while some are left, `destroyed` for the last; source `use <vnum>`. `ItemUsed::Kept` spends nothing (a refusal, a question asked, an item the use changes itself: the upgrades' items log their own events, D144) | ours (one place for the spending and its events, D140's audit) |
| Not built (later phases, D151): items in a vehicle or morphed by a costume scroll, the "item cannot be used" BCard, special items' BCards and boxes, quests' use-on-target, food, snacks | plan D151 |

## 3. Wearing from the card and costume pockets

The equip rules of [`equipment.md`](equipment.md) §2 (`equip::check`) apply unchanged; an item worn in the slot goes
to the freed slot of the pocket worn from. The bind question of a costume that binds when worn asks with the answer
`u_i 1 <character> <pocket> <slot> 1` (the option `1` is the agreement). *Reference: the equip event with the
pocket; it asks with `wear <slot> 0 1`, which names the equipment pocket's slot: a defect not copied.*

## 4. Uses built here

| Item | Key | Rules | Source |
|---|---|---|---|
| Recovery potion | `potion`, effect 0 | dead: nothing; nothing it restores missing (HP and MP both full; a potion healing only HP at full HP, only MP at full MP): kept; a potion within **500 ms** of the last: kept; otherwise its `heal` (HP and MP), or for a full potion (`world.toml` `[[full_potion]]`) the maximum of each pool it fills, through `Event::HealRequested` (combat's heal path, clamped to the maxima, `stat`), one spent. A potion that restores nothing (no `heal`, not a full potion): "You can't use this item.", kept. The last potion's time is kept in the interaction box (not saved, recorded) | reference (the potion handler: 500 ms, full HP and MP, the item's HP and MP, its full potions by number); council P7A N8; a potion kept when only the other pool is missing is ours (PR #18 F4) |
| Specialist point item | `special`, effects 150 and 152 | the additional pool full: "You can't use this item." in the chat, kept; otherwise `usage.value` points added, capped at the pool's maximum (`specialists.toml`), "You added <n> SP points!" in the middle, `sp`, one spent | reference (the specialist point potion handler; the points are its third data value, the importer's `usage.value`); plan D109 |
| Upgrade items (shells, pearls, erasers, perfume, solvents, purifier, anvil, hammer, scrolls, wings, sigils, gems) | their kinds and effects | tasks 7.5–7.7 | plan D145–D149 |

## 5. Open questions

1. **Potions not built.** The reference heals the player's mates with it, applies recovery modifiers (BCards, the
   armour shell, the family), refuses on PvP and potion-free maps, waits 30 s in Act 4 and refuses full potions
   there. None of those systems exists yet. *Full potions settled (council P7A N8): `[[full_potion]]`.*
2. **The two point effects.** The reference treats 150 and 152 alike; what tells them apart in the client is not known.
3. **Synthetic content.** *Settled (council P7A N15):* it has a specialist point item (1251, effect 150) and a costume
   kept in the costume pocket (76); `scenarios/items/use.luau` covers both.
