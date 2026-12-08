# The family warehouse

Task 8.5 (`docs/plan/phase-8.md`, D164): the warehouse is an escrow of items held by the realm, each item moved in or
out in **one write** with the acting member's save. Code: `crates/realm/src/families.rs` (`plan`, the reservation and
its finalization), `crates/systems/families/src/stash.rs` (the packets) and `reserved.rs` (the member's side),
`crates/game-api/src/stash.rs` (an item as one word), `crates/persistence/src/postgres/families.rs`
(`family_warehouse_items`, `family_warehouse_logs`), the realm audit (`audit.realm`). Scenario:
`scenarios/families/warehouse.luau`. The families: [`families.md`](families.md).

Sources: **reference** (the reference servers; two of them turn the warehouse off, research 2 §0), **client**,
**plan**, **ours**.

## 1. Packets

| Dir | Line | Source |
|---|---|---|
| C→S | `n_run 1600 0 2 <npc>` (open), `n_run 1601 0 2 <npc>` (history) at Salim; `f_deposit <pocket> <slot> <amount> <to> [?]`, `f_withdraw <slot> <amount> [?]`, `f_repos <from> <amount> <to> [?]`, `f_stash_end`, `fslog_cts` | client (dialog 462); reference |
| S→C | `f_stash_all <capacity> <entry>…`; `f_stash <entry>`; an entry `<slot>.<vnum>.<pocket>.` then equipment `<amount>.<rarity>.<upgrade>.<runes>`, a specialist card `<upgrade>.0.0`, anything else `<amount>.0.0.0`; an emptied slot `<slot>.-1.0.0.0` | reference |
| S→C | `fslog_stc -1 <0 put\|1 withdrawn>\|<name>\|<vnum>\|<amount>\|<hours ago>…`, newest first | reference |

## 2. Opening and rights

| Rule | Source |
|---|---|
| `n_run 1600` at Salim (within reach): a member of a family with a warehouse (its upgrade: `[[upgrade]] warehouse`, official 21 then 49 slots; none without it), with at least the **put** right, not trading. The window is kept on the player; `f_stash_end` or leaving the map closes it, and so does accepting a trade; every action needs it open and Salim within reach, and is refused while trading (`../trade/exchange.md` §6) | reference (capacity above 0, the put right, no trade; research 2 §1.10) |
| Rights: the head and deputies put and withdraw; keepers and members as `fauth` sets them (0 none, 1 put, 2 put and withdraw). Moving inside the warehouse needs the put right; reading its history the history right | reference; client ("The Family Head and Family Deputy can set permissions") |

## 3. Actions

Each action is checked by the shard (its own side), then **planned by the realm** against the warehouse (`plan`),
reserved (one durable operation of a family at a time; the family's `version` checked and raised by the write), and
applied by the acting member's shard, which saves the member with the warehouse's rows in one write (`SaveWith`). Its
answer (`f_stash` of each slot changed, the inventory's slot) is held until stored. When the member's side no longer
fits (the item changed or gone, no room, **the window closed meanwhile**: R1-6), nothing changes and no save carries
it: the realm releases the reservation. Nothing of the change is shown before the warehouse's slots are held: the
inventory's slot (`ivn`) waits behind them (D141).

| Rule | Source |
|---|---|
| **Deposit.** From the equipment, main or etc pocket; 1 to 9,999 and at most the stack. Refused: not tradable, not sellable, bound, specialist cards, quest items. Into an empty slot below the capacity, or onto a stack of the same item that stacks (main and etc) up to 9,999. *The same item* is the items' own rule (`ItemInstance::stacks_with`): one definition, rarity, upgrade, bonus, binding and expiry, and no lines on either; only the number and the amount differ (the item's text compared without them). A stack's part is split off with a new number when the action is applied. The item the realm plans with is the whole item as one word (every value and line); when it is applied the inventory's item must still be exactly that (number, amount, values) | reference (the checks, 1..9999, the merge to 9999); D164 (one write; the item checked again) |
| **Withdraw.** The put and withdraw right; 1 to the slot's amount, **at most what one inventory slot holds** (the item's `stack`: the warehouse stacks to 9,999; more is refused with `You can take at most <stack> of this item at once.`, nothing changes: R1-5). The item lands in **a free slot of its pocket** (never onto a stack: its number stays its own); without room the player is told and nothing changes. **Nothing reaches the mail** | reference (the right; the stack checked); ours (room for the amount asked, not the whole stack; the references overflowed to the mail) |
| **Move** (`f_repos`). Into an empty slot: moved whole, or a part split off (a new number); onto the same item that stacks (as for a deposit: equal but for number and amount): merged up to 9,999; onto another item: the two swap (whole only) | reference |
| **History.** Each deposit and withdrawal writes `put`/`withdrawn`, the member, the item, the amount and the time; the newest `[history] max_warehouse_entries` (200) are kept | reference (200) |

## 4. Lineage (`docs/spec/economy/audit.md` §3, D155)

The warehouse is an escrow: the realm audit pairs each item's `sent` with its `received` or with the warehouse's row
that holds it, and refuses an item held by a character and the warehouse at once.

| Rule | Source |
|---|---|
| A deposit **into an empty slot**: the member logs `sent {"to":"family","ref":R}` (R a number taken for the transfer); the warehouse's row keeps the item's number and R | D164 |
| A deposit **merged into a stack**: the member logs `destroyed {"merged_into":<stack>,"to":"family"}`; the stack keeps its own number and reference | D164 |
| A stack's part deposited: first `changed` (the stack's amount) and `created {"split_from":<stack>}` for the part, then as above | D164 |
| A **whole** withdrawal of a slot with a reference: `received {"from":"family","ref":R,"rarity":…,"upgrade":…}` (the transfer paired); without one (an item split inside the warehouse): `created {"from":"family",…}` | D164 |
| A **part** withdrawn: a new number, `created {"from":"family","split_from":<stack>}`; the stack keeps its number and reference | D164 |
| Inside the warehouse items keep their numbers and references; a split takes a new number without a reference. A whole stack with a reference is never merged away: onto a stack without one it takes that stack's place; onto another with one the move is refused | ours (open question 1) |
| The warehouse is stored item by item (`family_warehouse_items`: the item's number unique, its whole value as `jsonb`); an item never stands in `items` and in the warehouse at once | D164 |
| A content change that removes an item counts its instances in a live family's warehouse (and in a parcel neither claimed nor deleted) with the characters' (`ItemRepository::count_by_vnum`, D67; R1-20) | ours |

## 5. Disbanding

A family whose warehouse holds an item may not be disbanded ([`families.md`](families.md) §3).

## 6. Open questions

1. **Two referenced stacks.** Merging two stacks that each came with a transfer would lose one `sent`'s pair; the move
   is refused rather than giving the audit a new kind of pairing.
2. **Other members' windows.** A member's action shows its own slots (`f_stash`); another member with the window open
   sees the change when it opens it again.
3. **Pockets.** Only the equipment, main and etc pockets deposit; whether costumes may go in is not settled by a
   source.
4. **The two trailing fields** of `f_deposit`, `f_withdraw` and `f_repos` are read and ignored (unknown in every
   reference).
