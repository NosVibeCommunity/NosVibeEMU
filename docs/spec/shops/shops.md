# NPC shops

Task 7.4 (`docs/plan/phase-7.md`, D135, D136): what an NPC's shop lists, sells, teaches and takes back. Code:
`crates/systems/shops` (`listing`, `buy`, `sell`, `price`, `items`, `commands`), `crates/packets/src/shops`,
`crates/world/src/progress.rs` (`Standing`). The shop sign over the NPC is the monsters system's
([`../npcs/dialogs.md`](../npcs/dialogs.md) §1); the window record is [`../npcs/windows.md`](../npcs/windows.md)'s;
crafting is [`crafting.md`](crafting.md).

Sources are named per rule: **plan** (the decision), **reference** (the reference server), **client** (what the
client's packet readers read: the reference's dump of the client's handlers), **ours** (a choice made here, with its
reason).

## 1. Packets

Every field checked against the reference's packet classes and generators, and the field count against the client's
reader of each server packet.

| Packet | Direction | Fields | Source |
|---|---|---|---|
| `shopping <tab> 0 <entity kind> <npc>` | C→S | a tab of the shop window (the shop's `tab`), `0`, `2` an NPC, its client ID. A dialog's `shopping <n>` button names the shop's sign instead: the client opens the sign's window (`shoptype.dat`) and its tabs send this | reference (`shopping`: type at 0, NPC at 3); client (its senders `shopping <n> 0 {kind} {id}`; `npctalk.dat` and `shoptype.dat`: council P7A N1) |
| `n_inv 2 <npc> 0 <tax> [<rows>]` | S→C | an item shop's tab: the tax percent (100, 110, 120, 150), then each row: equipment `0.<slot>.<item>.<rarity>.<upgrade>.<price>.0.0`, any other pocket `<pocket>.<slot>.<item>.-1.<price>`; none: the line ends after the tax | reference (NPC shop item listing and its two entry forms); client (reads fields 0, 1, 3 and the rest) |
| `n_inv 2 <npc> 0 <class tab> [<skills>]` | S→C | a skill shop's tab: `1` for a class's tab, the skills' numbers | reference (NPC shop skill listing) |
| `buy 2 <npc> <slot> <amount>` | C→S | an NPC's shop (`1`: a player's, Phase 8), the row's slot (a skill shop: the skill), how many | reference (`buy`: type, owner, slot, amount); client (`buy {int} {long}…`) |
| `sell 2 <npc> <pocket> <slot> <amount>`, `sell 2 <npc> <skill>` | C→S | an item (both slot and amount present) or a skill | reference (`sell`: data at 2, slot at 3, amount at 4); client (`sell {int} {long}…`) |
| `s_memo <kind> <text>` | S→C | the shop window's log: `1` done, `3` refused | reference (memo packet and its type enum); client (reads three fields, the text to the end) |
| `fd <reputation> <icon> <dignity> <dignity icon>` | S→C | after the reputation or dignity changed | reference (`fd` and its generator) |
| `qna #buy^2^<npc>^<skill>^1 <text>` | S→C | the question before an upgrade skill replaces another | reference (the skill shop's confirmation) |
| `guri 19 1 <character> 1326 0` | S→C | the sound of a skill learned | reference (sound packet, its sound enum) |
| `gold <gold> 0`, `ivn`, `ski`, `msg 0`, `say` | S→C | as elsewhere ([`../items/packets.md`](../items/packets.md), [`../combat/skills.md`](../combat/skills.md)) | reference |

## 2. Listing (`shopping`)

| Rule | Source |
|---|---|
| Only an NPC **at hand** (the player alive on its map instance within `[economy] npc_reach`, 5) whose placement has an **item or skill shop** (menu 0 or 1) **with the tab** `<tab>`. Anything else answers nothing. The dialog is not the gate: its `shopping <n>` names the sign, and a click on the sign opens the same window without a dialog; every NPC with a shop shows its sign | plan D131, D132; client (`npctalk.dat`'s `shopping <sign>`, `shoptype.dat`; council P7A N1); reference: neither the reach nor the tab is checked (defects not copied) |
| The listing records the **shop window** on the player (`Shop { tab, tax }`: the tab and the dignity tax listed; the NPC, the content version listed), replacing any window open | plan D133, D135 |
| An item shop lists the rows of the tab in file order; a row's **slot** is its number across the shop's tabs (`ShopItem.slot`). The price is the row's own `price`, else the item's, with the **dignity tax**; an item priced in reputation shows its reputation price, untaxed. A row whose item the content lacks is left out | reference (the listing; its rows' slots); plan D135 |
| Equipment rows carry the row's rarity and its upgrade (a dyeable item's design instead); other rows `-1` and the pocket's code | reference |
| A skill shop lists the tab's skills; any tab but 0 is a class's tab (`class tab` 1) and lists only the skills of the player's class | reference (the skill listing) |
| Prices are whole numbers: the taxed unit price is rounded down (`price::taxed`) | ours: the reference shows `price × 1.1` with its fraction and charges `⌊price × amount × 1.1⌋`; ours shows and charges the same unit (plan D136: "shown and charged alike") |

## 3. Tax (`[economy] tax`)

The first row whose `dignity` the character's dignity is at or below sets the percent paid: −200 110 %, −400 120 %,
−600 and −800 150 % (dignity icons 3 to 6); none, 100 %. *Reference: the dignity icon's factors outside Act 4; Act 4's
higher ones are later.* The dignity icon: 1, 2 at −100 and below, 3 at −200, 4 at −400, 5 at −600, 6 at −800
(`Standing::dignity_icon`; reference: the player's dignity icon).

## 4. Buying an item (`buy`)

| Rule | Source |
|---|---|
| The shop window must be open **at that NPC**, which is at hand now (moving away closes nothing on the client: the next buy is refused) | plan D132, D133; reference: the buy checks the reach only (5) |
| The window must still be **allowed** by the content the step reads: the NPC has an item or skill shop with the listed tab. Else the window is closed and nothing is listed again or bought (a reload that removed the shop or its tab, or made it a family or miniland shop); `sell` checks the same | ours (council P7A N9) |
| **A listing older than the content** the step reads (a reload since `shopping`) is listed again and **nothing is bought**: the player pays only for what it was shown. The whole content version is compared (there is no version per part): any reload re-lists. So does **another dignity tax** than the listing's (the dignity changed since: `player.dignity`, a fight) | plan D135, D136 (shown and charged alike); ours (whole version; the tax: PR #18 F5); the reference keeps a per-player memory of the prices shown |
| Refused, with `s_memo 3`, while a durable answer is held (`Ctx::busy`): "Your last action is still being saved. Try again in a moment." | plan D141; ours (the text: the reference has no such state) |
| The row at `slot` **of the listed tab** (another tab's slot: nothing) | ours (the reference sells any row of the shop) |
| `amount` from 1 to the item's stack size; an item that does not stack (every wearable) is **one item, charged once** whatever the amount sent; an amount above the stack size, 0 or below: nothing | plan D136; reference: equipment's amount forced to 1 but its price × the amount sent (a defect not copied); the reference refuses above 9,999 |
| Cost: `taxed unit × amount` in gold (`price::taxed`, `price::total`, saturating); for an item **priced in reputation** (`flags` `price_in_reputation`): `unit × amount` in reputation, untaxed | reference; plan D136 |
| Every check **before anything changes**, in order: the gold (`s_memo 3` "Not enough gold.") or the reputation (`s_memo 3` "Not enough reputation!", also for a price of 0), then the room for the whole amount (`s_memo 3` "Not enough space in inventory!") | reference (the order and texts); ours: the reference checks the room after the money but nothing changed before either |
| Room: onto the first equal stack with room for all of it or into the first free slot, whichever comes first in slot order (the inventory's `add`). Only a new slot takes an item number | reference (its check for room); ours (no number spent on a stack) |
| The item: the row's rarity and upgrade, its **rarity bonus** rolled for a weapon or armour (`rules::items::rarity::roll`, `$item`'s) | reference (the item factory) |
| A reputation item: its rarity **rolled** (one draw in 0..100: 1 at 30 %, 2 and 3 at 20 %, 4 at 15 %, 5 at 10 %, 6 at 4 %, 7 at 1 %; `rules::items::rarity::reputation_rarity`) for a wearable item, and **bound** to the buyer; the reputation spent: `fd` and a red line "Reputation decreased: -<n>!" | reference (its rarity table `{100, 100, 70, 50, 30, 15, 5, 1}`, the binding); plan owner question 4 (`Assumed`); ours: no rarity on an item that does not take one (a stack) |
| Then gold and item change together: the gold through the gold path (`npc shop <placement> buy`, detail `{"slot","item","amount","tax"}`), the item `created` (or `changed` onto a stack) with the same source and `{"rarity","upgrade","price","reputation"}`; `s_memo 1 You bought <n>x <name>.`, `gold`, the slot's `ivn` (the inventory sends it: `Event::PocketSlotChanged`) | plan D140, D142; reference (the purchase line) |
| Write-behind: a save lost loses the gold and the item together | plan D137 (§9) |

## 5. Selling an item (`sell`)

| Rule | Source |
|---|---|
| Only with the shop window open at that NPC, at hand, and an **item shop** (a skill shop takes skills); refused while busy (`s_memo 3`) | plan D135; reference: sells anywhere (a defect not copied) |
| The item at the pocket and slot; `amount` from 1 to what the slot holds (more: nothing). Worn items are not in a pocket and cannot be named | reference |
| An item priced in reputation: nothing; one marked `cannot_sell`: `s_memo 3` "You can only sell tradable items in a private shop." | reference (its checks and text) |
| Unit price: the item's price for an item of the **sell** kind, else `max(1, price / sell_divisor)` (20) (`price::sale`) | reference; plan D136 |
| Past the gold limit (`[economy] max_gold`, 1,000,000,000): `s_memo 3` "Maximum amount of gold reached!", nothing sold | reference; plan D136 |
| The gold through the gold path (`npc shop <placement> sell`, `{"item","amount","unit"}`), the item `destroyed` (the whole slot) or `changed` (`{"sold","amount":[before,after]}`); `s_memo 1 Transaction successful`, `gold`, the slot's `ivn` | reference; plan D140 |
| No buy-back | plan D135 (none in the sources) |

## 6. The skill shop

| Rule | Source |
|---|---|
| `buy 2 <npc> <skill> <amount>` at a skill shop's open window, the skill on the listed tab. The checks in the reference's order, each refusal before anything changes: transformed ("If you want to learn a skill, you need to remove your Specialist card.", middle); a skill cooling down or a cast in progress ("You need to wait for skill cooldowns to finish before learning new ones.", middle); known already, the class's basic skills included ("You have already learnt this skill.", yellow chat); the gold (middle); the **class points** (not for a passive skill; "Not enough CP.", middle), counted after the swap: an upgrade it would replace (same base and `upgrade_type`) gives its `cp_cost` back first | reference (the skill shop's purchase); the swap and the cast in progress are ours (PR #18 F2, F3: a cast lands with the skills known when it lands) |
| Class points: `40` for a class other than the adventurer, plus 2 per job level, less the `cp_cost` of every learned skill that is not passive (`game_api::skills::class_points`, the number `lev` shows; a purchase or sale sends `lev` again) | reference (the player's class points); council P7A N7 |
| "Known" is one check everywhere (`game_api::skills::knows`): learned, or one of the class's two base skills (always known, never stored), so a base skill's upgrade can be bought (the full content: 25 such upgrades, e.g. 301 and 302 at NPC 1893) and a base skill is never bought again | reference (the base skills are among the character's skills); council P7A N6 |
| A passive skill: the level its class needs (its adventurer level when no other class has one; a martial artist reads the swordsman's) — 0: "You can't learn this skill."; above the level: "Your level is too low!"; a higher passive of its cast ID known: "You can't learn this skill."; the lower ones of its cast ID are forgotten | reference |
| Another skill: of the player's class ("You can't learn this skill."), the job level at least its `level` ("Your job level is too low!"); an upgrade (`upgrade_of`) needs its base ("You need to learn the basic skill first.", yellow chat); an upgrade of the same base and `upgrade_type` known: the question `qna #buy^2^<npc>^<skill>^1`; its Yes (amount 1) replaces it | reference (its check, the confirmation when the amount is not 1) |
| Then the gold (`npc shop <placement> skill`, `{"skill"}`), the skills forgotten and learned (`Event::SkillsTaught`: combat sends `ski` and raises `SkillsChanged`), "You learned a new skill!" (middle), the sound 1326, `gold` | reference |
| `sell 2 <npc> <skill>` at a skill shop's open window: transformed, a skill cooling down or a cast in progress refused with their texts; a skill not known: nothing; a basic skill (200, 201, 220, 221, 240, 241, 260, 261, 1525, 1529), a capture skill (209, 235, 236, 237, 1565) or a passive skill: "You can't refund this skill!" (yellow chat). Otherwise it is forgotten with its upgrades, **no refund**; `ski` | reference (the sell handler's skills); plan D135; the cast in progress is ours (PR #18 F3) |

## 7. Reputation and dignity

The character's reputation and dignity are in the world (`world::Standing` on the progress), stored in the
`characters.reputation` column and `extra.dignity` (a stored fraction is cut toward zero at entry: the game shows it
whole), and recorded (`earned=`, format 13). `player.reputation` and `player.dignity` (−1000 to 200, the reference's
limits) set them and send `fd`.

## 8. Tests

`crates/systems/shops/tests` (prices; the simulator: the listing and its tax, out of reach, equipment charged once,
stacks and their limits, a buy without a listing or gold, the reputation item, selling only at an open shop, the gold
limit and unsellable items, the skill shop's checks and replacement, selling skills), `crates/packets/tests/cases/
shops.rs` (every packet's layout), `crates/rules/tests/items.rs` (the reputation rarity), `scenarios/shops/`
(`buy_sell`, `reputation`, `reload`, `skills`, `busy`; `crafting`), the budget `buy_allocations`
([`../toolkit/budgets.md`](../toolkit/budgets.md)).

## 9. Open questions

1. **The amount of a skill purchase.** The reference takes amount 1 as the confirmation of a replacement and asks
   otherwise; what the client sends for a plain skill purchase is not in the sources. If it sends 1, the question is
   never asked (the replacement happens at once). The live rung settles it.
2. **Reputation items that do not take a rarity.** The reference rolls a rarity for every reputation item; ours only
   for wearables (a stack with a rarity would not stack with its kin). The official shop may differ (owner question
   4: correct it in the play test).
3. **The reputation rarity table** is a constant of `rules::items` (`REPUTATION_RARITY`), not content: no content
   kind holds it yet (7.1 is closed); it moves to `[economy]` if it ever needs tuning.
4. **The reputation icon** in `fd` is 0 until the reputation ranks are content (as `c_info`'s,
   [`../world/entry.md`](../world/entry.md)); `lev` still shows reputation 0 (its class points are settled: council
   P7A N7).
5. **Act 4's tax** (150 % to 200 % by dignity icon) waits for Act 4.
6. **Miniland shops** (menu kind 4 of the reference) list nothing and sell or buy nothing (only menus 0, 1 and 5
   are shops here: `listing::MENUS` and `family::FAMILY_MENU`): no source system exists. The **family shop** (menu
   5) is §10.
7. **The wire tab of each service.** The real shops' tabs (`shops/<map>.toml`, converted from the reference data:
   weapons 10, armour 11, other gear 12, everything else 0, a skill shop's class tab 1) are what the client sends;
   no source here maps a `shoptype.dat` service to its tab, so the check is the shop's own tabs, not the sign's
   services.
8. **A row's design.** A shop row's `design` is what the listing shows for a dyeable item (in place of its upgrade),
   but an item instance has no design yet: the item bought is undyed whatever the row shows. The real content has no
   designs, so nothing shows wrong today; when designs come (the dye items' phase), the item made from a row takes
   the row's design. Council P7A N13.

## 10. The family shop (menu 5, task 8.5, D163)

Salim's shop (sign 48, `menu = 5`) sells the family upgrades: items with a `family_upgrade` (`[min family level,
upgrade before, kind, level]`, the client's `Item.dat`). Code: `crates/systems/shops/src/family.rs`; the purchase
itself is the families system's ([`../families/families.md`](../families/families.md) §8).

| Rule | Source |
|---|---|
| `shopping <tab> 0 2 <npc>` at a family shop lists the tab's upgrades (its items with a `family_upgrade`; a tab without one lists nothing) as `n_inv 2 <npc> 0 <vnum>\|<state>\|<index>…`: the state `0` available, `1` owned, `2` requirements not met (no family, the family's level below the item's, the upgrade before it not bought); the index the row's slot. The shop window is recorded (tax 0) | reference servers, the family shop listing |
| `buy 2 <npc> <slot> …` with that window open (a window whose tab holds no upgrade any more is closed, nothing bought): refused at once (`s_memo 3`) outside a family, for a member who is not the head, without the gold, while a durable answer is held; else the families request goes to the realm (`FamiliesRequest::Buy`), which refuses an upgrade owned, a family level too low, a missing upgrade before it, and reserves the rest; the gold (the row's price, else the item's; no dignity tax) is taken when the reservation comes and saved with the upgrade's row in one write | reference servers, the family upgrade purchase (head only; level; the upgrade before; the gold taken after the family server answered); D163 (one write) |
| Salim's `n_run 1602..1605` buy the warehouse's two levels and the members' two the same way (the item of his shop with that kind and level) | the client's `npctalk.dat`; ours (no reference handles them) |

