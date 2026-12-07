# Trade: the two-player exchange

Task 8.7 (`docs/plan/phase-8.md`, D155, D156, D157, D166): two players of one map instance put items and gold into a
trade window, confirm, and both sides move at once, stored by one joint save. Code: `crates/systems/trade` (the
system), `crates/packets/src/trade.rs` (the packets), `crates/systems/inventory/src/info.rs` (`eqinfo 5`), the holds
in `crates/systems/movement/src/walk.rs`, `crates/systems/inventory`, `crates/systems/npcs/src/run.rs` and
`crates/systems/shops/src/listing.rs`. Each side lives in its player's boxed interaction (`world::TradeSide`, D157:
nothing on the player row; `player_entity_bytes` unchanged); invitations in the shard's social side table
(`InviteKind::Trade`). Scenarios: `scenarios/trade/`.

**Sources.** *Ref* is the reference server (its exchange request, `exc_list`, register, join and transfer handlers;
its invitation handler; its `eqinfo` and walk handlers; its English game dialog texts). *Research* is the Phase 8 research
note on trade (its A1–A5; the client binary's analysis for `req_exc 3`/`4`). *Ours* is a rule no source settles,
chosen here.

## 1. Packets

| Packet | Dir | Layout | Source |
|---|---|---|---|
| `req_exc <type> [<id>]` | C→S | 1 ask, 2 accept, 3 confirm, 4 cancel, 5 decline; 3 and 4 come bare (no id); 0 is never sent and is malformed | ref (request type enumeration); research A1 (client: bare 3/4) |
| `dlg #req_exc^2^<id> #req_exc^5^<id> <text>` | S→C | the invitation to the one asked; Yes accepts, No declines | ref (invitation handler) |
| `modal 0 <text>` | S→C | to the asker: "You asked for a trade with {0}." (a cancel box) | ref |
| `exc_list 1 <id> -1` | S→C | the empty window, to both sides when the invitation is accepted | ref (empty window generator) |
| `gbex <bank/1000> <gold> <rank> <penalty>` | S→C | with the empty window, to both: `gbex 0 <gold> 0 0` (no bank) | ref (join handler); D166 |
| `exc_list <gold> <bank/1000> [<pocket> <slot> <amount>]…` | C→S | a side's offer, at most 10 triplets; more, or a triplet cut short, is malformed; gold and bank gold are read signed (the rules refuse a negative) | ref (`exc_list` handler, the line split by hand); research A1 (client) |
| `exc_list 1 <id> <gold> <bank/1000> <items or -1>` | S→C | the offer `id` registered, to the other side. Equipment `j.0.vnum.rarity.upgrade.runes`, stacks `j.pocket.vnum.amount.0` (`j` the index, `runes` the carved rune level), **one space between every two entries** | ref (window generator); ours: the space after an equipment entry (research A4.7) |
| `exc_close <0\|1>` | S→C | the window closes: 0 cancelled or refused, 1 done; to both | ref |
| `eqinfo 5 <index>` | C→S | the other side's listed item, answered with its `e_info` (or `slinfo`) | ref (`eqinfo` handler) |

## 2. Asking, accepting, declining, cancelling

`req_exc 1 <id>` asks; the one asked must be another player of this shard. Refused, in this order, with what the asker
is told:

| Check | Told | Source |
|---|---|---|
| both on one map instance of a **base** map (`maps.toml` `flags`) | nothing | ref (same instance; base map flag) |
| both alive, neither waiting for a durable answer (D141) | nothing | ours (D141: a held answer refuses economy actions) |
| both blacklists known on the shard (the realm answered at entry) | nothing (fail closed) | ours (D162) |
| the asker blacklists the other / the other blacklists the asker | `info This player is on your blacklist.` / `info You have been blocked.` | ref |
| either side already trading | `modal 0 This player is already trading.` | ref |
| the other side hit or was hit in the last **10 s** (`Fight::last_skill`, `last_damage`) | `info Player {0} is in battle.` | ref |
| the asker hit or was hit in the last 10 s | `info You can't trade during combat.` | ref |
| the other side blocks trades (`gop 1`, `ExchangeBlocked`) | `say` in red: `User has blocked trades!` | ref |
| the same invitation already waits | nothing (ignored) | ref |

Then the invitation is recorded for **60 s** (`rules::INVITE_TIMEOUT_MS`), the asker gets the cancel box and the other
the dialog (`Player {0} [{1}(+{2})Lv.] wants to trade with you.`: name, level, hero level). *Ref; ours: the deadline
(D161's for every social invitation; the reference keeps invitations until answered).*

`req_exc 2 <id>` accepts: the invitation is **taken first** (missing or expired: nothing), then every check above
again from the accepter's side (the accepter is told), and an accepter that blocks trades since is refused silently.
Then both sides trade with each other: a window an NPC opened for either is closed (`Player::close_window`: no shop or
upgrade acts during a trade), and each gets the empty window, then `gbex`. *Ref (join handler: the empty windows, then
`gbex`); ours: every check again (the reference checks only the map and a trade), the windows closed (§6).*

`req_exc 5 <id>` declines: the invitation goes; the asker (on this shard) gets `say` in yellow `Player {0} refused your
trade request.` and the one who declined `Trade refused.`. *Ref.*

`req_exc 4` cancels: the trade ends for both (§6). *Ref.*

## 3. The offer (`exc_list`)

Ignored outside a trade and once the side registered (**locked**: a registered offer never changes). Otherwise checked
whole; any failure **closes the trade** (§6):

| Rule | Told | Source |
|---|---|---|
| the partner still trades with this side | nothing | ref |
| the side waits for no durable answer | nothing | ours (D141) |
| bank gold is 0 (no bank yet) | nothing | D166 (research A1: the reference refuses bank gold above what the bank holds, 0 here) |
| 0 ≤ gold ≤ the gold carried | `msg 0 Not enough gold.` above it; nothing below 0 | ref (it returns without closing; ours: closes) |
| each pocket is equipment, main or etc | nothing | ref |
| **no `(pocket, slot)` listed twice** | nothing | ours (research A4.1: the reference moves a repeated slot twice, a duplication) |
| the item is there, 1 ≤ amount ≤ its stack, and a part of a stack only for an item without lines (it cannot be split) | nothing | ref; ours: the lines |
| tradable: the definition exists and has no `cannot_trade`, the item is not bound, not a destroyed specialist card | `msg 0 Item can't be traded.` | ref (`IsTradable`, `IsBound`); ours: the inert item and the card |

Kept on the side: each item's pocket, slot, **item number** and amount (`TradeItem`), the gold, `registered`. The other
side gets the filled window. *Ref (register handler).*

`eqinfo 5 <index>` (the inventory, reading the world's trade state): the partner's listed item at `index`, while both
trade with each other, the partner registered, `index` < its count (ref: one past the end is read, research A4.6), and
the place still holds the item listed (`../items/inventory.md` §4).

## 4. The confirmations

`req_exc 3` is ignored until **both** sides registered. The first notes `confirmed` and tells its side
`info Waiting for {0}...`; the second runs the transfer. A side whose partner no longer trades with it ends its trade.
*Ref.*

## 5. The transfer

Every check is made **before anything changes**, on copies of both inventories; a refusal closes the trade (§6) and
changes nothing:

1. Neither side waits for a durable answer (`Ctx::busy`, D141). Told nothing.
2. Each listed item is still at its place, **the same item** (its number), with at least the amount listed, and still
   tradable **under the content of now** (a reload since the listing may have made it untradable: `msg 0 Item can't be
   traded.` to its side). *Ours (research A4: the reference keeps no item check; a swap after the window was seen
   is refused).*
3. **Net gold**, each side: what it carries ≥ what it offers (`msg 0 Not enough gold.` to it), and what it carries −
   what it gives + what it receives ≤ `world.toml` `[economy] max_gold` (`msg 0 Maximum amount of gold reached!` to
   both). *Ref (the message to both); ours: net, not gross (research A4.8).*
4. A number for the transfer (`ref`, a fresh item number: never given twice across the shards, `../economy/audit.md`
   §3), and one for each part of a stack given (`Ctx::new_item_id`; the numbers of a refused transfer stay unused).
5. Both sides' gifts are taken out of the copies **first** (the slots they free count), then each side's received items
   go into its copy **as the inventory adds an item** (`Inventory::add`: onto the first equal stack with room for all
   of it, else the first free slot of the definition's pocket; equipment never stacks). A side without room refuses the
   trade (`msg 0 Not enough space in inventory!` to it). **Nothing is ever sent elsewhere** (no mail). *Ours (research
   A4.2: the reference remembers one free slot per pocket, ignores stacks and freed slots, and mails the rest).*

Then, in one step: both copies replace the inventories, both sides' trade state goes, the gold moves, both answers are
**held** (`exc_close 1`, `gold`, then each changed slot's `ivn`), and `Ctx::save_joint(a, b)` stores both characters in
**one PostgreSQL transaction** (`../economy/durability.md` §6). Neither client sees the outcome until both are stored; a
failed save tells each once and is written again with the next snapshot of either (a retry, or the final save of one
that left), never one side without the other. *Plan D156; ours against research A4.3 (gold first, then items one by
one, no rollback).*

**Lineage (D155).** An item given whole **keeps its number**: the giver logs `sent` (`{"to":<receiver>,"ref":<ref>}`),
the receiver `received` (`{"from":<giver>,"ref":<ref>,"rarity":r,"upgrade":u}`). A part of a stack is split first: the
part is a new item, `created` on the giver (`{"split_from":<stack>,"rarity":r,"upgrade":u}`), then sent whole; it keeps
every value of its stack (binding, expiry: research A4.4). A received item that goes onto an equal stack is then
`destroyed` into it (`{"merged_into":<stack>}`), as a merge of `mvi`. Each event's source is `trade <ref>`. **Gold**:
one gold event per side for its net change (none when it is 0), source `trade <ref>`, detail
`{"with":<other>,"trade":<ref>}`. `audit.check` of each side and `audit.realm` are clean after a trade.

## 6. The end of a trade, and what a trade holds

A trade ends with `exc_close 0` to both sides and both states gone on: `req_exc 4`; any refusal of §3 or §5; a side
that **leaves its map** (`LeftMap`: a portal, a teleport, a channel move), **leaves the world** (`LeavingWorld`) or
**dies** (`Died`). *Ref (cancel, map leave, disconnection); ours: death (the reference keeps the trade).*

While a player trades: `walk` is held (refused, the client put back with `tp`; `../world/movement.md`); `mvi`, `mve`,
`b_i`, `u_i`, `wear` and `wear_pc` are refused silently; `n_run` and `shopping` are refused, so no NPC window opens (and
the one open was closed at the acceptance); the family warehouse's `f_deposit`, `f_withdraw` and `f_repos`
([`../families/warehouse.md`](../families/warehouse.md)) and NosBazaar's `c_skill`, `c_reg`, `c_buy`, `c_scalc` and
`c_mod` ([`../bazaar/bazaar.md`](../bazaar/bazaar.md)) are refused too, and the acceptance closes an open bazaar window
as it closes an NPC's (`n_run 60` cannot open it again meanwhile). `remove` and `get` stay allowed: they take room the
transfer checks again. *Ref (each of these handlers refuses in an exchange).*

## 7. Reads

`ItemAttributes` (the flags, the pocket and stack an item goes to), `WorldSettings` (`[economy] max_gold`) and
`MapAttributes` (base maps), all **read at use**: a side keeps places, numbers and amounts only, so a reload shows at the
next check. A reload that removes or changes an item's definition between the offer and the transfer is caught at the
transfer (§5.2).

## 8. Reference defects not copied (research A4)

1. A place listed twice moved twice (duplication): refused (§3).
2. The space check reused slots and ignored stacks and freed slots, mailing the rest: exact net check on copies (§5).
3. Not atomic (gold, then items one by one, separate saves): one step and one joint save (§5).
4. Items re-created with new numbers (a stack losing its binding and expiry): numbers and values kept (§5).
5. Gold as a 32-bit number: `i64` on the wire, `u64` kept.
6. `eqinfo 5` read one past the end: refused (§3).
7. No space after an equipment entry in the window: one space between all entries (§1).
8. Gross gold check: net (§5).

## 9. Tests

`crates/packets/tests/cases/trade.rs` (every packet both ways, the client's bare lines, the 10-item bound, hostile
input); `crates/systems/trade/tests` (the lockout's boundary, the pockets, what may be listed, net gold);
`crates/shard/tests/record.rs` (a trade side with its item numbers in a recording). Scenarios: `exchange` (a whole
trade: equipment with runes, rarity and upgrade, a split stack, `eqinfo 5`, the held answers, the audits), `cancel`
(decline, expiry, cancel, the held walk, the refused moves, death, map change, leaving), `refusals` (`gop 1`,
blacklists, already trading, a slot listed twice, bank gold, gold, `cannot_trade`, a reload before the transfer, net
space, net gold), `combat` (the 10 s lockout both ways), `durability` (a failed joint save, its retry, a side leaving
with its answer held).

## 10. Open questions

1. **Range.** No reference checks a distance (one map instance is enough); does the official game?
2. **`gbex`.** Sent as `gbex 0 <gold> 0 0` with the window; whether the client needs it to draw the window is for the
   play test (D166).
3. **Walking while trading.** Refused (the reference); the official client may expect the trade to close instead.
4. **NPC windows at the acceptance.** The plan names "an open window" among the refusals; the server's window state
   outlives the client's (it is cleared only by the next window or a map change), so refusing on it would refuse anyone
   who visited a shop on that map. The acceptance closes it instead, and no window opens during a trade (§6).
5. **Timed items.** An item with an expiry trades (the reference does not check it) and keeps its expiry.
6. **Where.** Base maps only; the reference also allows the miniland and faction-disabled maps (Phase 10's maps).
7. **Content values.** The 10 s lockout and the 60 s invitation are code constants (sourced); `social.toml` could hold
   them with the next content format.
8. **Stacking on receipt.** A received stack goes onto one equal stack with room for all of it, else a free slot (as
   every new item); topping up a nearly full stack and putting the rest elsewhere is not done.
9. **A line on success.** The reference sends no chat line with `exc_close 1`; none is sent.
