# Upgrades: the system, equipment, the sum, partner conversion, perfume

Task 7.5 (`docs/plan/phase-7.md`, D141–D146): the upgrades system's routing and the shape of every attempt, and the
upgrades of weapons, armour, gloves and boots. Code: `crates/systems/upgrades` (`route`, `attempt`, `amulet`,
`equipment`, `sum`, `conversion`, `perfume`, `items`), `crates/packets/src/upgrades`. Rarity gambling:
[`rarity.md`](rarity.md); cellons: [`jewels.md`](jewels.md). Content: `upgrades/equipment.toml`
([`../content/format.md`](../content/format.md) §2). The durable answer: [`../economy/durability.md`](../economy/durability.md).

Sources are named per rule: **plan** (the decision), **reference** (the reference server), **client**, **ours** (a
choice made here, with its reason).

## 1. Packets

| Packet | Direction | Fields | Source |
|---|---|---|---|
| `up_gr <type> <pocket> <slot> [<pocket 2> <slot 2> <pocket 3> <slot 3>]` | C→S | the type, then six numbers each type reads its own way (§3–§7, [`jewels.md`](jewels.md)) | reference (`up_gr` packet: upgrade type, inventory type, slot, inventory type 2, slot 2, cellon inventory type, cellon slot) |
| `shop_end <kind>` | S→C | `0` the player's window (stays: a scroll is left), `1` an NPC's window, `2` an item's window (its scroll is gone) | reference (shop end packet and its type enum) |
| `pdti <kind> <item> <amount> <slot> <upgrade> <rarity>` | S→C | the sum's fused item: kind `10` | reference (production information packet; `ResistancesAreFused` 10) |
| `guri 6 1 <character> 0 0` | S→map | the end of the working animation | reference (end-dancing guri) |
| `guri 18 1 0 <character>` | S→C | perfume: the client asks for the item | reference (perfume item handler, generic guri packet) |
| `guri 205 <argument> <slot> <pocket>` | C→S | the item perfume is used on | reference (perfume guri handler: the slot in the user field, the pocket in the data) |
| `eff 1 <character> <effect>` | S→C, map | `3005` a success, `3004` a fixed item or a protected failure | reference (effect type enum `UpgradeSuccess`, `UpgradeFail`) |
| `bf 1 <character> <charges>.62.<uses> <level>` | S→C | the worn amulet's charges after one is spent (`0.62.0` when gone) | reference (the amulet buff packet) |
| `msg 5 <text>` | S→every channel | the +10 shout | reference (global shout, `BottomRed`) |

## 2. The system: one packet, one table, one shape

| Rule | Source |
|---|---|
| `up_gr` is the upgrades system's alone; `route::TYPES` maps each type to its handler and its **gate**. A type outside the table, or with its gate closed: `guri 6 1 <id> 0 0` to the map, nothing else | plan D144; reference (an unknown type or missing item: the end-dancing guri) |
| **Gates** (`route::Gate`): `Window(codes)`: a window of one of those `wopen` codes is open: an NPC's, its NPC on the player's instance, alive, within reach (`Ctx::npc_in_reach`, D132), or an item's, its item still at its place; `Item`: the client opened the window itself from an item (the scroll variants of 7.6 and 7.7), the handler checks the item. Dead or on no map: closed | plan D133, D144; reference: no window or distance check (a defect not copied) |
| **A protection scroll's `u_i`** opens its own window anywhere: `guri 12 1 <character> <window> 0` with the client's window code (26 the equipment protection scroll, 61 the gold scroll; the card scrolls 27, 28, 100, the tattoo safeguard 90, the rune scrolls 93, 89, 107); the scroll is kept (the attempt spends it). The scroll types (`20`, `21`, `43`, `25`, `26`, `90`) are gated by the scroll (`Item`): each handler checks it is carried before it spends anything | reference (the upgrade item handler sends the scroll's effect value as `guri 12`; its item loader gives those scrolls these values, the client's data has none); council P7B U4 |
| The table of this task: `0` partner conversion (window 0), `1` the upgrade (window 1), `3` cellons (window 3), `7` rarity (window 7), `8` the sum (window 8), `20` the upgrade with the scroll, `21` rarity with the scroll, `43` the upgrade with the gold scroll (gate `Item`: from the scroll's own window or the NPC's). The fairy upgrade, enchantment and creation (`50`–`52`) are the owner's: their rows go in the same table (D151) | plan D144, D151; reference (upgrade packet type and window type enums) |
| **Busy:** after the gate, `Ctx::durable`: while an earlier answer is held, the yellow line "Your last action is still being saved. Try again in a moment." and the end-dancing guri; nothing else | plan D141; *ours* (the text: the reference has no hold) |
| **The shape** of every handler (`attempt`): **check** every refusal first, with its message (sent at once: nothing changed); **spend** (`Cost`: the gold through the gold path, one gold event of the attempt's source; each item taken from the pockets' stacks in pocket and slot order, a `changed` event when some is left, else `destroyed`, detail `{"spent":n}`); **roll** (`attempt::roll`, §2.1); **apply** (the item's change and its `changed` or `destroyed` event with the roll in its detail); **answer** through the hold (`Answer`). A refusal after spending would be a bug: no handler has one | plan D144, D142 |
| **The answer** is held until the save that holds the outcome is stored (D141): `gold`, each changed slot's `ivn`, `eff`, the chat and middle lines, `shop_end`, the end-dancing guri. What the map or the shard sees (the effect, the end of the animation, the shout) goes to the others at once; the player's own copy waits with the answer | plan D141; *ours* (others' copies: the outcome is the player's to see first, the map's view is not an answer) |
| Event sources: `upgrade equipment`, `upgrade rarity`, `upgrade sum`, `upgrade partner conversion`, `upgrade perfume`, `upgrade cellon`, `upgrade cellon eraser`; every item and gold event of one attempt shares it and its save version | plan D140, D142 |
| An event's detail is written on the stack and boxed once (`attempt::Detail`, at most 256 bytes) | *ours* (`upgrade_attempt_allocations`) |

### 2.1 Rolls (D143)

| Rule | Source |
|---|---|
| Rates are parts of 10,000. The outcome is rolled **first**: a number in `0..10000`; the table's rates are bands in the order the handler names (equipment: fixed, then fail), the rest succeeds | plan D143 |
| Later draws (a new rarity, a cellon option, its value) come after, in the order each handler writes down, each `attempt::draw(bound)` | plan D143 |
| `upgrade.force` (development only): the outcome roll takes the player's next forced outcome whatever it is (`success`, `fail`, `fixed`, …; a number forces the roll's number, capped at 9,999); a later draw takes the next forced outcome only when it is a number (capped below its bound), so `upgrade.force success` then `upgrade.force 3` forces the outcome and the first draw | plan D143; *ours* (how a queue of forced values meets the draws) |
| An outcome a handler does not have reads as its failure (`destroy`, `ruin`, `downgrade` on the equipment upgrade: a failure) | *ours* |

## 3. The equipment upgrade (`up_gr 1`, `20`, `43`)

`up_gr <type> <pocket> <slot>`; the item must be in the equipment pocket (`0`).

| Rule | Source |
|---|---|
| A main weapon, secondary weapon or armour (its definition's slot); the content's row for its upgrade in `[[upgrade]]`, or `[[upgrade_heroic]]` for a heroic item. No row: refused (the reference data's rows stop below +10: **NPC upgrades stop at +10**; +11 to +13 stay `$item`'s until the official table is content rows) | reference; plan D146 (the heroic table read, not the reference's loaded-and-unread one); owner question 1's recommendation |
| A **fixed** item (`Lines::fixed`) only with the reinforcement amulet (`[protection] reinforcement_amulet`) worn; refused otherwise: the yellow line "You can't gamble with fixed level items." (the reference's text for both), `shop_end 1`, the guri | reference |
| Cost: the row's gold and materials; `20` adds the protection scroll (`[protection] scroll`), `43` the gold scroll, which leaves `percent` % (rounded down) of the gold and of its listed materials (`gold_scroll.materials`: the cella), the rest whole. Missing: "Not enough gold." or "Not enough items - <n>x <item>." in the chat in yellow, the guri | reference (gold and cella halved; the gem not) |
| Spent before the roll: the cost; with a scroll, `shop_end 2` when none is left, else `shop_end 0`; on a fixed item, one charge of the amulet ([§3.1](#31-amulet-charges)) | reference |
| Roll: band 0 the row's `fixed` (on a fixed item: none, its share fails), band 1 `fail`, the rest success | reference; plan D146 |
| **Success:** upgrade +1; `eff 3005`; "Upgrade successful!" green in the chat and in the middle; at +10 and above, the shout "Congratulations! <name> has upgraded their <item> to +<n>!" (`msg 5`) to every channel | reference (its shout goes server-wide); D154: the player's own copy is held with its answer, everyone else's goes through the realm (`RealmAudience::AllExcept`) |
| **Fixed:** `Lines::fixed` set; `eff 3004`; "Level fixed." red and in the middle | reference |
| **Fail, unprotected:** the item is destroyed (`destroyed` event); "Upgrade failed!" red and in the middle | reference |
| **Fail, protected:** kept; `eff 3004`; "Protection Scroll has been used!" red, "Upgrade failed but the item was saved." in the middle | reference |
| Then the end-dancing guri and `shop_end 1` | reference |
| Detail: `{"roll":…,"of":10000,"outcome":"success|fixed|fail","upgrade":[before,after],"protected":…}` (`roll` −1 when forced) | plan D142 |

The **release scroll** (`[protection] release`: 1219), `u_i` pointed at a wearable of the equipment pocket: busy
refused; not fixed: "This item's level is not fixed." in red (*ours*: the reference answers the gambling refusal's
text, which says the opposite), nothing spent; else the scroll spent (`upgrade release`), the item no longer fixed
(`changed` `{"fixed":[true,false]}`), its `ivn`, `eff 3003`, `guri 17 1 <slot> <character>` and "Your item is no
longer level fixed!" in green, held until stored (D141). *Reference: the upgrade item handler; council P7B U11.*

### 3.1 Amulet charges

| Rule | Source |
|---|---|
| An amulet's uses left are `Lines::charges` (D145); a new one's are its item's `uses` (at least 1), the one source: the rarity amulet rows name none (the reference's item factory takes the item's usages; its box and craft paths write 3, 1 for the increase amulets, over them: not copied, so 498 has 2) | plan D145; reference (durability points); council P7B U16 |
| A use spends one: a `changed` event `{"charges":[before,after]}` and `bf 1 <id> <after>.62.<uses> <level>`; the last one destroys it (`destroyed` event), then `equip`, the modal "CAUTION: The protection amulet has expired because all uses have been spent." and `TakenOff` (the sheet) | reference (amulet buff packet, card 62; the removal and its modal) |
| `e_info` of an amulet shows its charges left ([`../items/packets.md`](../items/packets.md) §3) | reference |

## 4. Texts

The reference server's English game dialog texts (key named in `messages.rs`), but the busy line, the sum's, partner
conversion's and perfume's refusals (*ours*: the reference answers those silently, D146 "every refusal answered").

## 5. The sum (`up_gr 8 <pocket> <slot> <pocket 2> <slot 2>`)

| Rule | Source |
|---|---|
| Two different items of the equipment pocket, both gloves or both boots; the content's `[[sum]]` row for their upgrades' sum (the reference data stops below 6). Refused otherwise: "These items can't be combined." in yellow and the guri | reference; plan D146 (every refusal answered, *ours* text) |
| Cost: the row's gold and materials (river sand) | reference |
| Roll: the row's `success`; forced `success` succeeds, anything else fails | reference |
| **Success:** the left item's upgrade becomes left + right + 1; its `Lines::resistances` gain the right item's definition resistances and what sums fused into it; the right item is destroyed; `pdti 10 <left vnum> 1 <left slot> <upgrade> 0`; "Combination successful!" green and in the middle; `eff 3005` | reference (its `pdti` names the right slot: *ours* the left, the item that stays) |
| **Failure:** both destroyed; "Combination failed." red and in the middle | reference |
| Then the guri and `shop_end 1` | reference |
| The fused resistances are D145's version 3 value `resistances` (fire, water, light, shadow): the stat sheet adds them as the item's part `sum` (`docs/spec/stats/sheet.md`), `e_info` adds them to the definition's | plan D146 (the sum's resistances needed a place: *ours*, added to `Lines` v3) |

## 6. Partner conversion (`up_gr 0 <pocket> <slot>`)

| Rule | Source |
|---|---|
| An item of the equipment pocket, a main weapon, secondary weapon or armour of exactly **one** class (the reference switches on the class: an item of several or none has no partner version), not a partner item already; its partner version from `[partner_conversion] result` (slot, class, heroic). Refused: "This item can't be changed into partner equipment." (*ours*), `shop_end 1`, the guri | reference |
| Cost: `gold_base + gold_per_level × level` gold and `level` of the material | reference (`300 × level + 2000`, river sand × level) |
| Always succeeds. The item is replaced by a **new** item (a new number: `destroyed` and `created` events, detail `{"converted":[old,new],"into":<id>}`) of the partner version with its rarity, upgrade, rarity bonus and carved runes; its shell and cellon lines go; not bound | reference (options cleared, binding cleared); *ours*: a new item, so the audit never sees a definition change under one number |
| The new item keeps the **source item** (`lines.original`, version 3): its numbers (damage, hit rate, defences, crit, the item's own effects) and tooltip are the source definition's, wherever they are read (the player's and the partner's sheets: `ItemInstance::stats_vnum`; `e_info`: the source's numbers, kind and price, the template's number and the source's as `original`, so the client lists that item's effects); the template gives the type and the look. A content change of the source's definition refreshes the sheets that wear it | reference (the instance's item resolved through its original number; `e_info`'s original item field); council P7B U10 (the template's own 0 damage was shown and used) |
| "The item has been changed into partner equipment." in the middle; `shop_end 1` | reference |

## 7. Perfume

| Rule | Source |
|---|---|
| The perfume item (`[perfume] item`) used: `guri 18 1 0 <id>`, nothing spent | reference |
| `guri 205 <argument> <slot> <pocket>`: busy refused; the item at that place, a weapon, armour, jewel or fashion item **bound to another character**; the content's band for its level (normal or heroic) and its row for the item's rarity; otherwise "Perfume can't be used on this item." (*ours*) | reference (its heroic override, `rarity × 40 + level` perfumes and 100,000 gold, is the content's heroic bands, `Assumed`, plan D146) |
| Cost: the band's gold and the row's perfumes | reference |
| The item is bound to the user (`changed` event `{"bound":[other,me]}`), its `ivn`, then `info` "You have removed the previous owner's smell and made it your own." | reference |

## 8. Tests

`crates/systems/upgrades/tests/main.rs` (simulator, synthetic content): success, the gold scroll's halves, the fixed
mark and the reinforcement amulet's charges, the heroic table, failures with and without the scroll, the gates, busy,
the sum, conversion, perfume, cellons, rarity; the store's audit clean after each. `crates/packets/tests/cases/
upgrades.rs` (the layouts). `crates/testkit/tests/cases/budgets.rs` (`upgrade_attempt_allocations`).
`scenarios/upgrades/{equipment,jewels,rarity}.luau`: every outcome forced, the refusals, a save that fails then is
stored, one unforced attempt each; `world.audit` clean after each.

## 9. Contract changes

`items.lines` version 3 and recorder format 13's item words (`ead5146`, `c93ac79`); packets (`dbddf3b`); the crate
graph (`systems/upgrades`, `96e679c`, with `Audience::ShardExcept` in `world`).

## 10. Open questions

1. ~~**The shout's audience.**~~ *Settled in Phase 8 (D154, task 8.2):* the shout goes server-wide as the
   reference's: the player's own copy is held with its answer (`ctx.hold`), everyone else's goes through the realm
   coordinator (`ctx.realm_broadcast(RealmAudience::AllExcept(player), …)`) to every channel, each shard writing it in
   its players' codepages (`docs/spec/realm/coordinator.md` §4; `scenarios/realm/upgrade_shout.luau`). Players on the
   upgrading player's own shard get it one realm round later than before (no client-visible difference).
2. **+11 to +13** (owner question 1): no source gives their rows; adding them to `[[upgrade]]` needs no code.
3. **Where the client opens the windows.** The full content's `dialogs.toml` (imported from the client's
   `npctalk.dat`) has no `n_run 2`, `10` or `12` button: the upgrade, rarity, jewellery, sum and card windows open as
   service tabs of the NPC's shop sign (`shoptype.dat`, `SERVICE_RUNS`, council P7A N1). **The partner conversion
   window (`wopen 0`) has no real route** (council P7B U6, not fixed): no `npctalk.dat` button sends `n_run 12 0` (the
   full content's dialogs have no `n_run 12` at all, nor does the reference data's `npctalk.dat`), no `shoptype.dat`
   service is a conversion (its list names 5 partner equipment and 19 pets/partners, both shop tabs; 28 and 31
   "weapon and armour combination" are not mapped to any window by any source), no item opens it, and the reference
   sends `wopen 0` only from its generic `n_run 12 <window>` handler, which no real dialog reaches. Until the live
   client shows which service or button sends it, `up_gr 0` works only where the content offers `n_run 12 0` (the
   synthetic dialog).
4. **The scroll variants from the NPC's window:** the scroll types are gated by the scroll alone (the reference checks
   no window for any type); whether the client also sends 20 and 43 from the NPC's window 1 when the scroll is held is
   for the live test (either way it is allowed).
5. **A sound after the sum** (the reference sends one): no sound packet exists here; none sent.
6. **Perfume on a fairy or an item of another kind:** "a wearable item" (reference) is read as weapon, armour, jewel
   or fashion; a specialist card bound to another is not perfumed.
