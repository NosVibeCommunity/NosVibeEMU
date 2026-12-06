# Items: equipment

Wearing and taking off: the equip rules, `wear` and its bind question, `remove`, what the player and the map are sent,
and the events the stats system follows. Task 4.5 of `docs/plan/phase-4.md` ("Inventory and equipment"). The packets
are [`packets.md`](packets.md); the pockets and other moves [`inventory.md`](inventory.md).

Code: `crates/systems/inventory/src/equip.rs` (the rules are one pure function, `equip::check`), the look to others
`crates/systems/presence/src/look.rs`. Tests: `crates/systems/inventory/tests/rules.rs` (one per rule),
`handlers.rs`; `scenarios/items/{wear_each_slot,refusals,bind_dialog,take_off_full,others_see}.luau`.

**Sources.** *ref* = the reference server (`AGENTS.md` §1.1), its part named in prose; *plan* = `docs/plan/phase-4.md`
with its decision; *ours* = a choice made here, with its reason.

## 1. The rules

`wear <slot> <pet> [<bind>]` wears the item of the equipment pocket's `slot`. `equip::check` decides, in this order
(the reference server's equip handler, except where marked):

| # | Rule | Answer | Source |
|---|---|---|---|
| 1 | an inert item (definition removed) | "You can't wear this item." | ours: D67 (the reference server cannot hold such an item) |
| 2 | not something worn (kind not weapon, armour, fashion, jewellery or specialist, or no slot) | nothing | ref |
| 3 | a partner's specialist card | nothing | ref (partners are Phase 7) |
| 4 | a specialist card of rarity −2 (destroyed) | `msg 0` "You can't wear destroyed Specialist Card." | ref |
| 5 | the level below the item's (the **hero level** for a heroic item) | "You can't wear this item." | ref |
| 6 | the sex does not fit (an item for men or women) | "You can't wear this item." | ref |
| 7 | the class is not one of the item's; **not checked** for jewellery, gloves and boots | "You can't wear this item." | ref |
| 8 | bound to another character | "You can't wear this item." | ref checks it for weapons and armour; ours for every item (a bound item never changes owner, so this is a guard) |
| 9 | the job level below the item's | "Your job level is too low!" | ref |
| 10 | `bind` given for an item already bound (a stale answer) | nothing | ref |
| 11 | a mini-pet not bound | the bind question; with `bind`, worn and bound | ref |
| 12 | an item that **binds when worn** (below) and asks | the bind question; with `bind`, worn and bound | ref; plan |
| 13 | otherwise | worn; bound when it binds without asking | ref |

"You can't wear this item." and "Your job level is too low!" are information lines (`say 1 <character> 10`). A
refusal answers nothing else and changes nothing.

**What binds when worn** (an item not bound yet):

| Items | Asks first | Source |
|---|---|---|
| timed (`duration` set) costume hats, costume suits and weapon skins | yes | ref: equip handler |
| heroic main weapons, secondary weapons and armour of rarity 1 and above | yes | ref |
| mini-pets | yes (rule 11) | ref |
| timed jewellery (any item of the jewellery kind: necklaces, rings, bracelets, amulets, fairies) | **no**: bound on wear | ref |
| fairies whose highest element rate is 70 or 80 % | **no** | ref |

The plan says these items "ask first"; the reference server asks only for the costume and heroic cases and binds
timed jewellery and 70/80 % fairies silently. We follow the reference server (it is what the client expects; the plan
names it as the source of the rules).

The question is `qna #wear^<slot>^0^1 Do you want to wear that item? It will bind this item to your character and make
it unavailable for trading.`; Yes sends `wear <slot> 0 1`, and the rules run again (the item may have moved).

**While transformed** (task 6.2, [`../specialists/transformation.md`](../specialists/transformation.md) §5): a
specialist card is refused without an answer (rule 3; ref: the equip handler); a fairy whose element the card does not
accept (`content::Specialist::accepts_fairy`: a neutral card any, else its own element or its `fairy_elements`) is
refused with `msg 0 The fairy element is different than the SP element!` (after rule 9; ref: equip handler; plan
D113). Untransformed, any fairy is worn.

**Not modelled now**: partner equipment (`pet` ≠ 0) is refused without an answer (Phase 7).

## 2. Wear

When the rules allow it: the item goes to its definition's slot; an item worn there goes to the freed pocket slot (a
swap, `world::items::Inventory::move_item`). A binding sets `bound` to the wearer and logs item event `changed`,
source `client wear`, detail `{"bound":<character>}` (saved with the next save). Then:

- into an empty slot: `ivn` empties the pocket slot, then `equip`;
- over a worn item: `equip`, then `ivn` of the pocket slot with the item taken off;
- `Event::Equipped { player, slot }` (§5): presence sends the map the new look (§4).

*Ref: `wear` handler and equip handler (the order of `ivn` and `equip` in each case).* Wearing is only from the
equipment pocket; the reference server also wears specialist cards and costumes from their own pockets through its
item use (`u_i`), which is not this task's (open question 1).

## 3. Take off

`remove <slot> <pet>`: the item of a worn slot goes to the first free slot of its definition's pocket (the equipment
pocket for an inert item). The client gets `equip`, then that pocket slot's `ivn`; `Event::TakenOff` is emitted.
A full pocket refuses: `msg 0 Not enough space in inventory!` and the same as an information line, nothing moves.
Refused without an answer: `pet` ≠ 0, a code no slot has, nothing worn there, a player on no map. *Ref: `remove`
handler and take-off handler (the room check, then `equip`, then the item's `ivn`; its message in both places).*
The specialist card is not taken off while transformed: `say … 10 You can't change Specialist Card now!` (plan D107;
the reference turns back first: [`../specialists/transformation.md`](../specialists/transformation.md) question 4).

## 4. What others see

Presence follows `Equipped` and `TakenOff` (`look::show_change`): the player's new `eq` to its map (and a linked
map), and `pairy` when the slot is the fairy's; to the player alone when the others do not see it (an invisible game
master). At every map join the joiner gets its `eq` (slot "equipment look") and `pairy` (slot "fairy"), and `in` of a
player carries its worn items, marks and fairy ([`packets.md`](packets.md) §2). *Ref: equip and take-off handlers
(`eq` to the map, the fairy packet to the map); map join (its fairy refresh on every join); player `in` generation.*
The reference server sends the fairy packet after every take-off; we only when the fairy's slot changed (the others
show the same fairy otherwise). *Ours.*

## 5. Events (contract, `game-api`)

| Event | Emitted by | When | Followed by |
|---|---|---|---|
| `Equipped { player, slot }` | inventory | an item was put on (a swap took the old one off: no `TakenOff` for it) | presence (§4); the stats system (task 4.7: recompute, `sc`/`stat`) |
| `TakenOff { player, slot }` | inventory | the slot is empty now | presence; stats |
| `ItemChanged { player, instance }` | what changes an item's values (rarity, upgrade, lines, binding): the GM item commands (4.7), upgrades (Phase 6) | a worn item's change changes the sheet | stats |
| `TattooChanged { player }` | the tattoo commands (4.7) | | stats |
| `LevelChanged { player }` | what changes a level (4.7's GM commands, experience later) | | stats |

This task emits `Equipped` and `TakenOff`. A wear that binds emits `Equipped` only: the item changed with its place,
and `Equipped` already names the slot. A partner's equipment (§8) emits `PartnerGearChanged { player, partner }`
instead (contract, task 6.5): the companions system rebuilds the partner's sheet and sends its window. No other handler of this task changes a worn item's values. *Plan, "Events".*
A player's event runs in the fault scope of the instance it stands on (`docs/spec/world/runtime.md` §4).

## 6. Messages

English, from the reference server's game dialog texts (the key in brackets): "You can't wear this item."
(`ITEM_MESSAGE_CANT_WEAR`), "You can't wear destroyed Specialist Card." (`ITEM_SHOUTMESSAGE_CANT_WEAR_SP_DESTROYED`),
"Your job level is too low!" (`INFORMATION_MESSAGE_LOW_JOB`), the bind question (`ITEM_DIALOG_ASK_BIND`), "Not enough
space in inventory!" (`INTERACTION_MESSAGE_NOT_ENOUGH_PLACE`); for a partner (§8) "Your partner can't wear this item."
(`PARTNER_CANT_WEAR`), "Partner Specialist Card is in cooldown - n sec." in the middle, "You can't change Specialist
Card now!". Other languages come with the server's translations
(`docs/spec/world/portals.md`).

## 7. Open questions

1. **Wearing from the specialist and costume pockets** (`u_i` of a card or a costume): the reference server's item use
   wears them; here only `wear` from the equipment pocket. With the item use (a later task).
2. **`expires_at` on binding**: a timed item that binds when worn starts its time then in the reference server; we
   keep no wall clock in the world (`AGENTS.md` §1.6) and expiry is Phase 6 (D78): `expires_at` is left as it is.
3. **The order of `sc` against `equip`**: the reference server sends the sheet before `equip`; ours comes from the
   stats system after the event (task 4.7). Whether the client minds is for the live test.
4. **The bound-to-another check on every item** (rule 8) is ours; the reference server checks weapons and armour.
5. **The equip allocation budget**: a binding allocates (its event); the budgets of the equip path are task 4.7's.
6. **Taking off a transformed partner's card**: the reference server turns the partner back first; ours refuses
   ("You can't change Specialist Card now!") so the transformation ends only by `psl`.
7. **The partner item kind rule** (rule 4 of §8): every synthetic item a partner can reach is of an allowed kind, so
   the rule has no test item; it is kept for the content's sake.
8. **A secondary weapon on a partner** needs no partner list (the reference checks only the main weapon and armour
   lists) and is worn as its weapon: whether the client shows it is for the live test.

## 8. A partner's equipment (task 6.5, D118)

`wear <slot> <partner>`, `wear_pc <slot> <partner>` and `remove <slot> <partner>` with `partner` the partner's slot
plus one (any of the owner's partners, in the team or the kennel). The items go to the owner's inventory places
`ItemPlace::Partner { mate, part }` (weapon, armour, gloves, boots, specialist card: D118); an item it wore there goes
to the freed pocket slot. Code: `crates/systems/inventory/src/partner.rs` (`check`, one pure function); tests
`crates/systems/inventory/tests/partner.rs` (each refusal), `crates/systems/companions/tests/gear.rs`.

| Rule (in the reference's order) | Source |
|---|---|
| 1. An item of a slot a partner has not (anything but weapon, armour, gloves, boots and a card) is refused: "Your partner can't wear this item." | ref: the partner equip handler |
| 2. A main weapon must be one of `[partner_gear].weapons`, an armour one of `armours` (`companions.toml`); a secondary weapon, gloves and boots need no list (a secondary weapon is worn as the weapon) | ref: the mate's wear checks |
| 3. A card: not a partner's card, or the partner transformed, is refused silently; its `partner_class` (0 melee, 1 ranged, 2 magic) must be the partner's attack kind; not while its cooldown after turning back runs ("Partner Specialist Card is in cooldown - n sec." in the middle) | ref: the partner card wear handler |
| 4. The item's kind must be a weapon, armour, fashion item or card | ref: the mate's wear checks (question 7) |
| 5. A heroic item needs the owner's hero level and a partner of `heroic_level`; another item the partner's level | ref: the mate's wear checks |
| 6. A weapon's or armour's classes must name the partner's attack kind (none or swordsman: melee; archer: ranged; mage: magic; any other set fits no partner); gloves, boots and a secondary weapon: any | ref: the mate extensions (an item's class to a partner's kind) |
| `remove`: the card is not taken off while the partner is transformed ("You can't change Specialist Card now!") or while its cooldown runs; a full pocket refuses as for the character | ref: the partner take-off handler (question 6) |
| `eqinfo 7 <slot> <partner>` shows a partner's worn item | ref: the `eqinfo` handler |
