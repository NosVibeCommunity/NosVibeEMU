# The gold log and the audit

Task 7.2 (`docs/plan/phase-7.md`, D140, D142): every change of gold is in an append-only log, and an audit checks a
character's stored gold and items against its logs. Code: `crates/persistence/migrations/0006_gold_events.sql`,
`crates/persistence/src/gold.rs` (the event, the audit's data and rules), `crates/persistence/src/postgres/gold.rs`,
`crates/persistence/src/memory.rs`, `crates/runtime/src/commands/economy.rs` (`audit.check`),
`crates/testkit/src/sim/store.rs` (the simulator's store). Task 8.2 (`docs/plan/phase-8.md`, D155): items that move
between characters (`sent`, `received`), an ordered audit of each item's trail, and `audit.realm` (§3). Code:
`crates/persistence/migrations/0007_social_transfers.sql`, `crates/persistence/src/realm.rs`,
`crates/persistence/src/postgres/realm.rs`.

## 1. `gold_events` (migration 0006, D140)

| Column | Meaning |
|---|---|
| `character_id` | the character (a live or deleted row: the log stays) |
| `at` | when, wall-clock (the host converts the shard's time) |
| `delta` | the change, never 0 |
| `balance` | the gold after it, never below 0 |
| `source`, `detail` | what did it; a JSON object or null |
| `save_version`, `seq` | the key: the first snapshot that carried it and its order among that snapshot's gold events; unique per character |

Written inside the character's versioned save, in the same transaction as the core columns, the items, the item
events and the mates: a stale save writes none of it; an event carried again by a later snapshot is stored once (`ON
CONFLICT DO NOTHING`). Both stores keep the same rules (the shared suite, `crates/persistence/tests/gold.rs`). A save
refuses, writing nothing, an event whose delta is 0, whose balance or key does not fit, or whose detail is not an
object. *Plan D140.*

## 2. The audit (D142)

`audit.check [<player>]` (`$audit`; MCP; a game master's, read only) reads, in one repeatable-read snapshot of the
store, the live character of that name (without case): its stored gold and items, its gold log and its item events,
each by key (the order the world logged them). It answers JSON:

```json
{"character":7,"name":"Ada","clean":false,"gold":100,"gold_events":4,"items":5,"item_events":9,
 "mismatch":{"kind":"gold_stored","balance":80,"gold":100}}
```

The checks, in order; the first that fails is the answer's `mismatch` (`null` when clean):

| Kind | Rule |
|---|---|
| `gold_chain` | each gold event's `balance` is the previous one's plus its `delta`; the first one's start (`balance - delta`: the history before the log) is not below 0 |
| `gold_stored` | the last event's `balance` is the stored gold (no events: nothing to chain) |
| `not_created` | every stored item arrived: a `created` or a `received` event names it |
| `stored_but_destroyed` | every stored item is **held** at the end of its trail (below): its last `destroyed` or `sent` is followed by a `received` |
| `changed_without_values` | every `changed` event's detail is a JSON object |
| `values` | the last `rarity` and `upgrade` the item's `created` and `changed` details name (a number, or the last of `[before, after]`) are its stored ones |
| `lost` | every item held at the end of its trail is stored |

**The trail** (D155): each item's events, walked **in key order** (the order the world logged them), hold the item from
a `created` or `received` to a `destroyed` or `sent`; an item may come back (`sent`, then `received` again). The
`values` check reads the `rarity` and `upgrade` of `created`, `changed` and `received` details (a transfer carries the
item's values). *Plan D155; ours: one state machine instead of "ever destroyed", so an item that left and came back
is not reported.*

Item events of no item (tattoo changes) are not checked. What the world has not saved yet is not in the store: an
audit of a player in the world checks its last stored state, which is whole (a save is one transaction). *Plan D142;
ours: the `lost` check and the order (the plan names the first three).* The simulator audits its own store with the
same rules (`SimStore::audit`; the scenario API's `world.audit`).

**Details of an attempt** (7.5 onwards): the roll, its range, the outcome, the values before and after:
`{"roll": 4231, "of": 10000, "outcome": "fixed", "upgrade": [5, 5]}`; the audit reads `upgrade` and `rarity` there.

## 3. Transfers and `audit.realm` (migration 0007, D155)

An item that moves between characters **keeps its number**: the giver logs `sent`, the receiver `received`, both with
the transfer's number `ref` in the detail (`{"to":<character>,"ref":<n>}`, `{"from":<character>,"ref":<n>,"rarity":…,
"upgrade":…}`), and both are written in one joint save (`durability.md` §6). The number is a fresh item number
(`Ctx::new_item_id`), never given twice across shards, so an item that goes back and forth pairs each `sent` with its
own `received`. A partial stack is split first (the part sent gets a new item number and its `created`). Migration
0007 adds the two kinds to `item_events.kind`, and a partial index of the transfer events. *Plan D155.*

Escrow (items the realm holds between two steps: a parcel, a listing, a family warehouse) lives in tables of their
owners (Phase 8's mail, bazaar, families), never as an item row without a character. *Plan D155.*

`audit.realm` (`$audit_realm`; MCP; a game master's, read only) reads every transfer event and where each transferred
item is stored, in one repeatable-read snapshot, and answers:

```json
{"clean":true,"sent":2,"received":2,"escrowed":0,"mismatch":null}
```

| Kind | Rule |
|---|---|
| `stored_and_escrowed` | no item is stored with a character and in an escrow table at once |
| `unpaired` | each `sent` (item, ref) pairs with a `received` of the same item and ref, or with an escrow row holding the item |
| `duplicate_received` | no (item, ref) is received twice |
| `received_without_sent` | each `received` has its `sent` |
| `gold_held` | each bazaar listing holds the gold of what it sold: `gold_held == price × sold` (`{"kind":"gold_held","listing":…,"held":…,"expected":…}`) |

The first mismatch, in item order. The simulator audits its store with the same rules (`SimStore::audit_realm`; the
scenario API's `world.audit_realm`). The escrow rows, read in the same snapshot: the family warehouse's
(`family_warehouse_items`, task 8.5: [`../families/warehouse.md`](../families/warehouse.md) §4), the active mail
parcels (`mail_parcels`, task 8.6: a `sent` to `"mail"` pairs with its active parcel, or with its `received` once
claimed or deleted, [`../mail/parcels.md`](../mail/parcels.md) §5) and the bazaar's listings. *Plan D155.*

Every `bazaar_listings` row (migration 0010) holds its listed item (`item_id`) and counts in `escrowed`. Listing logs
`sent` (ref: the listing), the claim `received` with the same ref (amount 0, then `destroyed`, for a listing sold out);
a buyer's item is a new number, `created` from the bazaar, so no listed number is ever stored and escrowed at once
([`../bazaar/bazaar.md`](../bazaar/bazaar.md) §6). *Plan D155, D167.*

## 4. Open questions

1. **Nightly soak.** The plan runs `audit.check` on every bot at the end of the economy soak (plan §13.2); the swarm's
   `--economy` comes with the upgrades.
2. **`audit.realm` reads every transfer of the server**, which grows without end; a window (transfers since a time,
   or of the characters given) will be needed before the nightly soak runs it on many bots.
