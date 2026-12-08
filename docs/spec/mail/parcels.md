# Parcels

Task 8.6 (`docs/plan/phase-8.md`, D165, D156, D155): items the system sends a character (here a game master's
`$parcel`; later rewards and events), held in escrow until the receiver claims or deletes them; a claim is stored with
the receiver's save and the parcel's row in one transaction. Code: `crates/packets/src/mail.rs` (`pcl`, `parcel`),
`crates/systems/mail/src/{parcels,commands}.rs`, `crates/realm/src/mail.rs` (the parcels online, their numbers, the
reservations), `crates/world/src/items/text.rs` (an item as text across the realm), `crates/persistence` and migration
`0009_mail.sql` (`mail_parcels`), `crates/runtime/src/{mail,convert}.rs`, `crates/testkit/src/sim/mail.rs`.

## 1. Packets

| Packet | Layout | Source |
|---|---|---|
| `pcl` C→S | `pcl <2 claim \| 5 delete> <parcel>` | reference (the get-gift packet) |
| `parcel 1` S→C | `parcel 1 1 <parcel> <gift type> 0 <yyMMddHHmm> <sender> <item> <amount> <pocket>`: gift type `4` normal (`1` the item shop); the pocket from the item's definition | reference |
| `parcel 2` / `5` / `7` S→C | `parcel <2 claimed \| 5 no room \| 7 deleted> 1 <parcel>` | reference |

`<parcel>` is a number of the session (1, 2, … in the order listed), never the row's: the realm maps it to the parcel
for that character until it leaves the world; every entry (a channel change too) numbers them from 1 again. *Reference
(the fake id of the mail component); ours: kept by the realm, the one owner of a character's parcels online.*

## 2. Storage (`mail_parcels`, migration 0009)

| Rule | Source |
|---|---|
| One row per parcel: `receiver_id` (`ON DELETE CASCADE`), `sender_name`, `gift_type`, `item_id`, `item_snapshot` (the item whole: its number, values, lines with their version 3), `created_at`, `claimed_at`, `deleted_at` | plan D165 |
| The item keeps its number in escrow and is in no `items` row meanwhile; one active parcel per item (a partial unique index: a claimed or deleted row keeps the number for the history) | plan D155 |
| `id` is the parcel's number, given by the game (a fresh item number of the shard that makes it: unique across shards), the `ref` of its item events | ours: the same numbering as a transfer's `ref` (`../economy/audit.md` §3) |
| Rows change only with a character's save (`save_character_with`), never alone: made with the game master's (`MailParcelCreate`), claimed or deleted with the receiver's (`MailParcelClaim`, `MailParcelDelete`: only while neither claimed nor deleted, else the whole save is refused as unstorable) | plan D156 |

## 3. Claim and delete

| Rule | Source |
|---|---|
| `pcl 2`/`pcl 5` while an earlier answer waits for its save: the yellow busy line, nothing asked | plan D141 |
| The realm reserves the parcel (key `parcel` and its number) for the receiver on the shard that asked, and answers with the item whole; a parcel reserved already: the busy line; the character elsewhere: nothing (`Absent`); a number the session never had: nothing | plan D156 (`../realm/coordinator.md` §5) |
| Claim: the item, whole and with its number, goes into the first free slot of its definition's pocket (never onto a stack: it keeps its number); `received` from `"mail"` (`{"from":"mail","ref":<parcel>,"rarity","upgrade"}`); `parcel 2` and the slot's `ivn` held until the save with `MailParcelClaim` is stored | reference (room checked, `parcel 2`); plan D156, D141 |
| No room (or an item whose definition is gone): `parcel 5` at once, nothing changes, the reservation released (`Abandoned`); the item is never sent back to mail | reference (`parcel 5`); plan D165 (never overflows to mail) |
| Delete: `received` then `destroyed` (`{"reason":"parcel deleted"}`) in the receiver's trail, the item never stored; `parcel 7` held until the save with `MailParcelDelete` is stored | reference (`parcel 7`); plan D165 (the delete audited) |
| A failed save keeps the reservation (another claim of it is busy) and is retried (D141); a logout's final save joins it and stores both | plan D141, D156 |
| A character deleted on the character screen deletes the parcels it had not claimed in the same transaction: each item `received` then `destroyed` (`{"reason":"character deleted"}`, source `character deleted`) in its trail under a save version the deletion takes, so the audit stays clean and no item stays in an escrow nobody can claim. A parcel made for a deleted character is refused (`Unstorable`, the game master's whole save with it); the store locks the receiver's row while it makes one, so a deletion running meanwhile settles it too | ours (PR #21 review) |
| A parcel claimed or deleted is remembered by the realm while its receiver is online: a read of its parcels that started before the claim or the deletion was stored (its entry's, a new parcel's refresh) never lists it again, so it never gets a second number nor a claim that cannot be stored (R1-4) | ours |
| Stored, the parcel leaves the realm's list; the session's numbers of the others stay | ours |

The shard checks room once the parcel is reserved (the only moment the item is known there): the shard keeps no copy
of the realm's parcels. *Ours: the realm owns them; a check before the reservation would read a copy.*

## 4. A game master's parcel (`mail.parcel`, `$parcel <player> <vnum> [amount]`)

| Rule | Source |
|---|---|
| In game only, by a game master; the item must exist, the amount fit its stack (1 for wearables) | reference (the administrator's mail command); ours: the checks of `item.create` |
| The receiver is found by name without case: online by the realm's directory, else in the store (`MailJob::Find`); nobody: `info User not found!` | reference |
| The realm reserves the creation for the game master; its shard takes two fresh item numbers (the parcel's and the item's), logs `created` (`{"rarity":0,"upgrade":u}`) and `sent` to `"mail"` (`{"to":"mail","ref":<parcel>}`) in the game master's trail, and saves with `MailParcelCreate`: the item exists in escrow or not at all | plan D165, D155 |
| The sender's name is the game master's; gift type 4 | reference |
| "Parcel has been sent to <name>." is held until stored; then the realm reads the receiver's parcels again if it is online (any channel) and pushes the new one (`parcel 1` with the session's next number, green "You got a parcel.") | reference (the line, the live arrival on any channel) |
| At every entry: `parcel 1` for each parcel by date, then, when there is any, the green "You have <n> mail(s) in your inbox." | reference (the mail show event and its text) |

## 5. Audit

`audit.realm` reads the active parcels as escrow (`mail_parcels`, `ref` = the parcel's number): a `sent` to `"mail"`
pairs with its active parcel, or with its `received` (claimed, or deleted: then `destroyed` follows in the trail); an
item stored with a character and in an active parcel is `stored_and_escrowed` (`../economy/audit.md` §3). Every store
(PostgreSQL, memory, the simulator's) gives the same answers.

## 6. Tests

`crates/packets/tests/cases/mail.rs`, `crates/persistence/tests/mail.rs` (both stores: made, listed whole, claimed
once, deleted, a duplicate item reported), `crates/realm/tests/mail.rs` (numbers, reservations, creation, text,
recording), `crates/world/tests/items.rs` (an item's text whole), `scenarios/mail/parcels.luau` (cross-channel arrival,
claim, delete, offline parcel at the next entry, nobody), `scenarios/mail/parcel_saves.luau` (a failed claim's retry, a
failed claim stored by the logout's save, a full pocket's `parcel 5`); both modes; `audit.check` and `audit.realm`
clean in each.

## 7. Open questions

1. **Other sources of parcels.** Rewards, the item shop, refunds: each must write its parcel in the same save as its
   source (D165; research 2 §2.3). The bazaar (task 8.8) and the family warehouse never overflow to mail.
2. **A cap on parcels.** The references cap nothing at creation (the client shows 500). None here.
3. **Expiry.** None (as the references).
4. **The simulator and a parked claim.** A claim whose save and logout's final save both fail stays parked in the
   save worker; the runtime's next entry takes the parked state (with the item), the simulator's reads its store. The
   scenarios test the runtime's path only through the logout that stores it.
