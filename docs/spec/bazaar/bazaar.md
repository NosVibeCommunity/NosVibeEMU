# NosBazaar

The bazaar (task 8.8, plan D155, D156, D157, D167): players list items for gold, others on any channel find and buy
them, sellers claim the unsold rest and the gold. Two halves:

- the **realm** (`crates/realm/src/bazaar.rs`) holds every listing and its search index, loaded at start, and decides
  every operation on a listing in arrival order (its reservations, [`../realm/coordinator.md`](../realm/coordinator.md));
- the **shard's system** (`crates/systems/bazaar`) keeps the player's side: the window, the NosMerchant Medal, the
  checks against `bazaar.toml` ([`../content/format.md`](../content/format.md) §"`bazaar.toml`", read at use), and once
  the realm reserved an operation, the item and the gold, held and saved with the listing's row in **one transaction**
  (`Ctx::save_with`, D156).

"Ref" below is the reference servers' bazaar handlers; "client" is the client's text table (CS numbers, research 3
§B); "D167" is the plan's decision, which fixes the references where they are wrong (the global sort, the sale fee).

## 1. Packets

`crates/packets/src/bazaar.rs`; round trips in `crates/packets/tests/cases/bazaar.rs`.

| Line | Direction | Fields | Source |
|---|---|---|---|
| `n_run 60 <arg> 2 <npc>` | C→S | NosBazaar's NPC dialog button (the npcs system checks the NPC and its reach) | ref: the NPC dialog handler |
| `c_skill` | C→S | open with a medal | ref: `c_skill` handler |
| `c_close [<0\|1>]` | C→S | the window closed; the field ignored | ref |
| `wopen 32 <medal> <hours>` | S→C | medal tier (0 none, 1 silver, 2 gold), whole hours left (999 at most and for a medal without end) | ref: the bazaar window packet |
| `c_blist <page> <category> <sub> <level> <rarity> <upgrade> <order> <n> <codes…> <m> <vnums…>` | C→S | a search; the `n` category codes the name matched are skipped, the `m` vnums are the name search (none: every item). Counts and lists are read safely: a word or a count past the line is malformed, never a panic | ref: the `c_blist` parser (which throws on a word: ours refuses) |
| `rc_blist <page>[ <listing>|<seller>|<name>|<vnum>|<left>|<package>|<price>|<minutes>|2|0|<rarity>|<upgrade>|<runes>|0|<info>]…` | S→C | the info body is the item's `e_info` without its header, spaces as `^`; `<runes>` the carved rune level (as the inventory lists it), empty for an item without an `e_info` | ref: the search response generator; review R1-12 (the level, not the lines' count) |
| `c_reg <type> <pocket> <slot> _ _ <duration> <package> <amount> <price> <tax> _` | C→S | pocket code 4 is the equipment's 0; codes above 7 lose 8 (`pocket_code`); `<tax>` is the fee the client computed | ref: the `c_reg` handler |
| `rc_reg 1` | S→C | listed | ref |
| `c_slist <page> <filter>` | C→S | own listings; filter 0 all, 1 for sale, 2 sold out, 3 expired (above 3: 3) | ref |
| `rc_slist <page>  0[ <listing>|<seller>|<vnum>|<sold>|<amount>|<package>|<price>|<status>|<minutes>|<medal>|0|<rarity>|<upgrade>|<runes>|0|<info> ]…` | S→C | the **double space** after the page (the client reads an empty field there); each entry followed by a space; status 1/2/3, minutes −1 when not for sale; `<runes>` the rune lines' count | ref: the own listings generator |
| `c_buy <listing> <vnum> <amount> <price>` | C→S | the price the buyer saw | ref |
| `rc_buy 1 <vnum> <seller> <amount> <price> 0 <upgrade> <rarity>` / `rc_buy 0 0  0 0 0 0 0` | S→C | bought / refused: the same eight fields, the seller empty (review R1-2: the client reads eight) | ref |
| `c_scalc <listing> <vnum> <amount> <max amount> <price>` | C→S | claim | ref |
| `rc_scalc 1 <price> <sold> <amount> <fee> <profit> <vnum>` / `rc_scalc 0 -1 -1 -1 -1 -1 ` | S→C | claimed / refused (a trailing space) | ref |
| `c_mod <listing> <vnum> <amount> <price> <0\|1>` | C→S | 0 asks, 1 confirms | ref; D167 (owner question 5: the confirmation and the fee) |
| `qna #c_mod^<listing>^0^0^<price>^1 <text>` | S→C | the question, with the new listing fee | ours (Q3) |

## 2. The window and the medal

| Rule | Source |
|---|---|
| `n_run 60` at the NPC opens the window (`WindowKind::Bazaar`, the NPC noted), `wopen 32` with the medal in force, then the notice in the middle of the screen (CS 11868) | ref; client |
| `c_skill` opens it anywhere: refused without a medal in force (`info`, CS 11869), off a general map (`info You can only do this on a general map.`), and silently while trading or waiting for a save | ref: the `c_skill` handler |
| `c_close` closes the bazaar's window (another window is left open); leaving the map closes it as every window | ref |
| Every request (`c_blist`, `c_slist`, `c_reg`, `c_buy`, `c_scalc`, `c_mod`) is checked at use: the bazaar's window open, and its NPC still in reach (D132) **or** a medal in force; else the window closes, silently, and with a window opened by a medal whose medal ended, CS 11844 | ref: `HasNosBazaarOpen`; D132 (the reach the reference does not check) |
| Throttles: `c_blist`, `c_reg`, `c_buy` and a confirmed `c_mod … 1` take `request_throttle_ms` (1 s), `c_slist` `list_throttle_ms` (3 s); `c_scalc` and the price change's question (`c_mod … 0`) none, so Yes clicked at once goes through. **Each kind has its own stamp** (`WindowKind::Bazaar { throttles }`: search, own listings, list, buy, price change), so a search never holds a purchase back. A request inside its throttle is dropped silently, but a `c_buy` is answered `rc_buy 0` so the client's window does not wait. The stamps are game time on the window, so they end with it | ref configuration; review R1-6 (a stamp per kind, the question free, `rc_buy 0`) |
| Medal items: `u_i` of an item `bazaar.toml` lists as `[[medal]]` gives its days from now and its tier (`Ledger` medal, `characters.extra` v5); the item is spent; refused while a medal is in force (the item kept, `A NosMerchant Medal is already active.`). The item reaches the system by its use effect: 1003 (gold) and 1004 (silver); an item without one (the client's data gives the medals none) that `[[medal]]` lists is dispatched by the inventory as its tier's (`MedalTier::use_effect`), so the medal list in `bazaar.toml` is the one source | ref: the medal handlers (effects 1003 gold, 1004 silver; the reference's item reader sets them per item); D167 |
| At login a medal in force is announced in the chat (CS 11845) | ref: the login messages |
| A medal is read against the host's wall time (`Ctx::wall_now`) at every use: it ends by itself | D157 |

## 3. Listing (`c_reg`) and a listing's life

Checks, in order (the first that fails is told, `info`; nothing is reserved):

| Check | Told | Source |
|---|---|---|
| The pocket is the equipment, main, etc or specialist pocket | CS 11839 | ref |
| An item at the slot | CS 11834 | ref |
| `1 ≤ amount ≤ max_amount` of the tier (999) | CS 11839 | ref; D167 |
| `amount ≤` the item's amount | CS 11834 | ref |
| The item is listable: not `cannot_sell`/`cannot_trade`, not bound, not a quest item; a specialist card only with `allow_specialist_cards` and not destroyed; a part of an item with lines (shell, runes…) is refused | CS 11839 | ref; D167 (owner question 4: cards allowed) |
| The duration code names one of the tier's `durations` (without a medal, 1 day; with one, 1/7/15/30) | CS 11839 | ref |
| `1 ≤ price ≤ max_unit_price` (1,000,000 without a medal; none with one) | CS 11829 | client 11829 |
| `price × amount ≤ max_total_price` (100,000,000 / 1,000,000,000), no overflow | CS 3464 | client 3464 |
| The fee recomputed (`BazaarRules::listing_fee`) equals the client's `<tax>` | `The listing fee has changed. Try again.` | ref (`BAZAAR_INFO_RESYNC`) |
| The gold covers the fee | CS 11833 | ref |

The listing's number is a fresh **item number** from the shard's block (`ctx.new_item_id`): unique across shards and
never reused. The realm then reserves `("bazaar", listing)` and counts the seller's listings **and its listings
reserved and not stored yet** against `max_listings` (30 / 100; refused: CS 11840). The request carries the item the
seller chose (`BazaarOp::source`: its pocket, slot and number). Once reserved, the shard checks again: the window
still open (its NPC in reach or a medal) and no trade open (else `The NosBazaar is busy. Try again.`); the item at
that place, in a listable pocket, still that item (its number), still listable, with the same values and as many (a
part: more than the part, without lines), and the gold (else CS 11831). Then in one step it takes the item out: a part
of a stack is split first (§6); a whole stack that grew meanwhile (a pickup, a merge) gives the listing its amount
under its number and keeps the rest under a new number (`created`, split from it), so no unit is destroyed. It pays
the fee (gold log `bazaar fee <listing>`), holds `rc_reg 1`, `gold`, the yellow `<n>x <item> added` line and CS
11828, and saves with `RealmWrite::BazaarList` (the row). *Ref; D156 (one transaction); D167; review R1-3, R1-4 (a
worn item, another stack, a grown stack, a trade meanwhile).*

`c_reg`'s package flag is kept on the listing (`package`): a package is bought only whole (§5). *Ref; review R1-1.*

A listing's status at a time: **2 sold out** once nothing is left, else **3 expired** once `expires_at` passed, else
**1 for sale**; minutes left are whole minutes, −1 unless for sale. An expired listing is not found, not bought, not
repriced; it stays until its seller claims it (`expired_storage_days` absent: never destroyed). *D167 (owner question
5).*

A character with a listing (for sale, sold out or expired, until claimed), or with one being listed, is **not deleted**
on the character screen (`WorldGate::has_bazaar_listings`, asked of the realm: its listings and its reserved
`List` operations; `info` `A character with NosBazaar listings cannot be deleted: claim every listing first.`). A
soft-deleted seller's listing would stay searchable and buyable, and its gold never claimed. *Review R1-5; the
reference removes the listings at the deletion instead (`../characters/selection.md` §4).*

## 4. The search and one's own listings (realm)

| Rule | Source |
|---|---|
| The realm loads every row at start (`RealmRepository::load_bazaar_listings`, the seller's current name joined), before it answers anything; the runtime computes each listing's search keys from the content then (`BazaarRules::search_keys`). `Runtime::start` reads them with the families, before any thread starts: five tries, then the world does not start (`RuntimeError::Bazaar`), as it does not without its families (Batch B, R1-19) | D167; owner (Batch C, open question 9 settled) |
| A listed item counts against a content change that removes its definition (`ItemRepository::count_by_vnum`: every `bazaar_listings` row, whoever its seller, as the realm loads them all), as items in the family warehouse and in parcels do | D67; Batch B R1-20 |
| Index: by item (`(vnum, listing)`), by seller (`(seller, listing)`) and by category (`(category, listing)`), B-trees: fixed order | D167; rule 6; review R1-13 (the category) |
| A search with item numbers reads only those items' listings; without, and with a category, only that category's; else every listing. It keeps those for sale whose keys match: category (0 all) and subcategory (0 all, or one of the item's two), level band (0 all; 11 matches every champion band), rarity band, upgrade band | ref: the search filters |
| Then **one global order** over everything found: order 0 price ascending, 1 descending, 2 left ascending, 3 descending, ties by listing number; the page (`page_size`, 30) is that order's slice. Only the page's window is sorted: the listings before and after it are partitioned (`select_nth_unstable_by`), linear in what was found | D167 (the references sort and page per item: research 3 §B6.7); review R1-13 (the selection) |
| Search keys come from the item's definition and values (`content::BazaarRules::search_keys`): the category by item kind and type (the references' mapping, `category_of`), the class bits, the specialist's morph, the level band (by tens, champion bands), rarity + 1, upgrade + 1 (a card's perfection band instead of rarity) | ref: the bazaar filter enums |
| A committed content change that touches the item definitions (`ItemStats`, `ItemAttributes`) or `bazaar.toml` recomputes the keys: once every shard runs the version, the host computes every listing's keys from it (the stored ones and those reserved and not stored yet) and gives the realm those that changed (`RealmInbound::ReindexBazaar`); each moves in the index, and a reserved one is stored with its new keys. Until then a search uses the keys before | plan §7 (live state follows a reload); review R1-10 |
| Own listings (`c_slist`): the seller's, newest first, filtered by status at the time, paged | ref |
| Each entry's information body is the item's own `e_info`, written by the inventory system through the `item_info` hook (`Ctx::item_info_text`), header off, spaces as `^` | ref |

## 5. Operations: buy, claim, reprice

Every operation is a realm reservation on `("bazaar", listing)`, decided by the realm before it is reserved
(`Bazaar::decide`), then done by the player's shard and **final only when its save is stored**
(`WriteDone::Stored` → `Bazaar::finalize`). A held key refuses a second operation (`Refusal::Taken`); an answer the
shard never saves is abandoned and the key released. So two buyers on two channels, or a buy and a claim, never both
win: the realm's arrival order settles them. Once reserved, every operation's shard checks again that the window is
still open (its NPC in reach or a medal) and that no trade opened meanwhile: else it is refused (`The NosBazaar is busy.
Try again.`, with `rc_buy 0` / `rc_scalc 0`) and abandoned, so nothing moves mid-trade. *D156; D167; review R1-4.*

| Operation | Shard first | Realm decides | Shard once reserved, in one save | Source |
|---|---|---|---|---|
| **Buy** (`c_buy`) | gold for `price × amount` (CS 11833) and room for the item: a free slot, or a stack of the item with room for the amount (CS 11841, never a parcel) | the listing exists and is for sale, its price is the one the buyer saw, `1 ≤ amount ≤ left`, a package bought whole (else `Changed`: CS 11831 and `rc_buy` refused); not one's own (`Forbidden`: `You cannot buy your own items.`) | gold and room checked again; a **new item** (fresh number) of the listing's values, onto an equal stack with room when one comes first in slot order (as a pickup; review R1-9); gold `bazaar buy <listing>`; held `rc_buy 1`, `gold`; `RealmWrite::BazaarBuy` (sold and gold held raised, version checked) | ref; D167 |
| **Claim** (`c_scalc`) | — | the seller's own (`Forbidden`) | gold of the sold part less the sale fee: refused past `max_gold` (CS 11835, never the bank); the unsold rest back (its number; onto an equal stack with room when one comes first, review R1-9) refused without room (CS 11841, never a parcel); gold `bazaar claim <listing>`; held `rc_scalc 1 …`; `RealmWrite::BazaarClaim` (the row deleted) | ref; D167 |
| **Reprice** (`c_mod … 0`) | the realm's view of the listing (`BazaarRequest::Quote`) | — | `qna` with the new listing fee, or `Item price change failed. Try again.` | D167 (owner question 5) |
| **Reprice** (`c_mod … 1`) | — | the seller's own and nothing sold (`Forbidden`), for sale, price above 0 (`Changed`) | the price within the listing's tier (its unit and total limits), the new fee paid (`bazaar mod <listing>`); `RealmWrite::BazaarMod`; once stored the realm sends the seller's first own page again | D167 |

The **sale fee** is taken at the claim: `fee = ⌊gold_held × sale_fee_percent / 100⌋` (5 % without a medal, 0 % with
one, the tier's percent frozen on the listing), the profit the rest (`claim::profit`, computed without overflow).
*D167 (the references' per-item fee times the sold share is wrong); client 3454.*

A sale tells the seller at once, on whatever channel it plays: the realm routes `BazaarAnswer::Sold` to the seller's
shard, which writes the green line `Your item <n>x <item> has been sold in NosBazaar.` *Ref; D167 (cross-channel).*

Every refusal names its operation (`RealmAnswerKind::BazaarList/Buy/Claim/Modify`): a refused buy or claim also
sends its `rc_buy 0` / `rc_scalc 0`, so the client's window does not wait. A realm that is busy or failed:
`The NosBazaar is busy. Try again.`

## 6. Escrow, lineage and audit

A listed item is in **escrow**: it is in no inventory, and its row in `bazaar_listings` holds its values (the
`items` snapshot as JSON) and its number (`item_id`, unique). Every row is an escrow row for the realm audit
(`audit.realm`, [`../economy/audit.md`](../economy/audit.md)). The item events keep its lineage:

| Step | Item events | Gold log |
|---|---|---|
| List a whole item X | `sent` X (to the bazaar, ref L) | `bazaar fee L` −fee |
| List a part of stack X | `created` Y (split from X), `sent` Y | `bazaar fee L` −fee |
| Buy n | `created` Z (from the bazaar, ref L, split from the listed item) for the buyer | `bazaar buy L` −price×n |
| Buy n onto an equal stack S | `created` Z as above, `destroyed` Z (`merged_into` S), `changed` S (its new amount) | `bazaar buy L` −price×n |
| Claim with items left | `received` X (the rest) | `bazaar claim L` +profit |
| Claim onto an equal stack S | `received` X, `destroyed` X (`merged_into` S), `changed` S | `bazaar claim L` +profit |
| Claim of a sold-out listing | `received` X amount 0, then `destroyed` X | `bazaar claim L` +profit |
| Reprice | — | `bazaar mod L` −fee |

**A deviation from the brief, on purpose:** a buyer always gets a fresh number, also when buying everything, and a
sold-out listing's item is received empty and destroyed at the claim. The listed number stays in its row until the
claim; giving it to a buyer would put one number both in `items` and in an escrow row, which the audit forbids (and
`item_id` is unique). *D142 (no item in two places); here.*

The realm audit pairs each escrow row with its `sent` event, and checks every listing's `gold_held == price × sold`
(`RealmMismatch::GoldHeld`). *D142; D167.*

## 7. Persistence

Migration `0010_bazaar.sql`: `bazaar_listings` (id, seller, item id unique, item snapshot, amount, sold, price,
package, medal, days, listed and expiry times, gold held, sale fee percent, version), indexed by seller and by expiry.
The writes (`RealmWrite::BazaarList/BazaarBuy/BazaarClaim/BazaarMod`) go with the character's save
(`save_character_with`): a buy, claim or reprice updates or deletes the row **at the version the realm saw**; zero
rows touched fails the whole transaction (`Unstorable`). The writer must be the row's seller for list, claim and
reprice (`check_actor`). Both backends (PostgreSQL, the memory store) and the simulator's store do the same; shared
tests in `crates/persistence/tests/bazaar.rs`.

## 8. Commands

`bazaar.medal` (alias `medal`, game masters, every mode): `{ player, days }` sets a gold medal (tier 2) `days` days
from now (0 clears it; at most 3650), and saves the player at once; the answer is `{ player, medal_until }`
(microseconds since the epoch, `null` when cleared). For tests and support.
See [`../toolkit/commands.md`](../toolkit/commands.md).

## 9. Budgets

`bazaar_bytes_per_listing` ([`../toolkit/budgets.md`](../toolkit/budgets.md)): 282 bytes measured (a +7 weapon without
lines, a twelve-character seller name, the three index entries; 266 before the category index, review R1-13), budget
399 (first measure × 1.5, under the plan's 512).

## 10. Tests

- Realm: `crates/realm/tests/bazaar.rs` (the global sort and filters, own listings, buy races across channels, buy
  against claim, the limit with pending listings, reprice and its refresh, the quote, every message's text, a
  recording with listings replayed).
- Content: the search keys from an item's definition (`crates/content/tests/phase8.rs`).
- Persistence: `crates/persistence/tests/bazaar.rs` on both backends.
- Packets: round trips of every bazaar packet.
- System: the sale fee without overflow, a throttle stamp per request kind (`crates/systems/bazaar/tests/rules.rs`).
- Scenarios (`scenarios/bazaar/`, simulator twice and live): `list_buy_claim` (list a part, cross-channel search and
  buy, the seller told at once, a changed price refused, own listings, the claim with the sale fee, audits);
  `medal` (the medal item and `$medal`, `c_skill`, its refusals, the medal tier's limits and fee, `e_info` bodies);
  `modify` (the question and fee, a price out of the tier, the change at once after its question and its refresh, a
  purchase at once after a search and a second one throttled with `rc_buy 0`, no change once sold);
  `races` (two buyers on two channels, buy against claim, a failed save released and retried);
  `expiry_refusals` (an expired listing not found nor bought, status 3 and −1, claims refused for room and for the gold
  limit, then done; the listing limit); `reindex` (a content reload moves a live listing to its new category);
  `package` (a package found as one, refused in part, bought whole).
- Simulator (`crates/testkit/tests/cases/bazaar.rs`, one batch of lines puts a change between a request and its
  reservation): a weapon listed then worn is not listed; a whole stack that grew keeps the rest under a new number; a
  trade accepted meanwhile stops a listing, a purchase, a claim and a price change; a full pocket takes a purchase and
  a claim onto an equal stack, both audits clean.

## 11. Open questions

1. **The listing limit without a medal.** The reference configuration says 30, the client's text 11840 says 100 with a
   medal; the configuration's 90 with one is not used. Official numbers unconfirmed.
2. **Storage of expired listings.** `expired_storage_days` is read by the content but nothing destroys a listing after
   it: with it absent (the official value), listings are kept until claimed. Destroying value needs an owner decision
   and a realm-initiated write (no character save carries it).
3. **The `c_mod` question's text.** No source gives the client's text for the question: ours is English with the new
   fee. The `qna` layout (`#c_mod^<listing>^0^0^<price>^1`) follows the client's answer packet.
4. **A specialist card's information body.** A listed card's body is its `e_info`; the client may expect the
   `slinfo` body in the bazaar. Unverified without a capture.
5. **The constants of `rc_blist`** (the `2|0` after the minutes and the `0` before the body) are copied from the
   reference without a meaning.
6. **Medal items in the full content.** *Settled (Batch C):* the content repository's medals 5060–5062 and
   9066–9068 carry no use effect (the client's data has none, and a re-import would drop a hand-written one); the
   inventory dispatches an item `[[medal]]` lists by its tier's effect, so the synthetic medal 1272 carries none
   either.
7. **Search keys across a content reload.** *Settled (review R1-10):* a committed change to the item definitions or
   `bazaar.toml` reindexes the live listings (§4); `scenarios/bazaar/reindex` moves a listing to its new category.
8. **Boxes and perfection bands.** Where boxes are searched (misc or their own subcategory) and the exact bands of a
   card's perfection follow one reference; others differ.
9. **A failed load at start.** *Settled (Batch C):* the listings are read in `Runtime::start` with the families; after
   five failed tries the world does not start (`RuntimeError::Bazaar`) rather than open a bazaar without its stored
   listings (§4).
