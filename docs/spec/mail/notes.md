# Notes

Task 8.6 (`docs/plan/phase-8.md`, D165): players' text mail, sent by name to a character on any channel or offline,
listed at every entry, read with the sender's look, deleted by each side for itself. No items travel with a note
(official NosTale has no player-to-player item mail; parcels are the system's: [`parcels.md`](parcels.md)). Code:
`crates/packets/src/mail.rs` (`pst`, `post`), `crates/systems/mail/src/notes.rs` (the shard's side), `crates/realm/src/mail.rs`
(cooldown, routing, the write-behind jobs), `crates/runtime/src/mail.rs` (the jobs on the store),
`crates/persistence/src/{mail.rs,postgres/mail.rs,memory/mail.rs}` and migration `0009_mail.sql` (`mail_notes`),
`crates/testkit/src/sim/mail.rs` (the simulator's store).

Sources are named per rule: **reference** (the reference servers), **plan** (D165), **ours** (a choice made here, with
its reason).

## 1. Packets

| Packet | Layout | Source |
|---|---|---|
| `pst` C→S | `pst <argument> <list> <id> [<n> <n> <receiver> <title> <message…>]`: `1` send, `2` delete, `3` read; `<list>` `1` inbox, `2` outbox | reference (the note packet: argument, type, id, two unknown numbers, receiver, the data to the end) |
| | Spaces inside the title and the message travel as `0x0B`, both ways (`NoteText`) | reference |
| | A send is read safely: no receiver or no title is no note (dropped); no message is an empty message; words after the message belong to it | ours: the references read `split[1]` and fail on a title-only line (research 2 §3.2.5) |
| `post 1` S→C | `post 1 <list> <note> 0 <opened 0/1> <yyMMddHHmm> <other's name> <title>`: a note in a list (the sender in the inbox, the receiver in the outbox) | reference |
| `post 2` S→C | `post 2 <list> <note>`: a note left a list | reference |
| `post 5` S→C | `post 5 <list> <note> 0 0 <class> <gender> -1 0 <hair style> <hair colour> <equipment> <sender> <title> <message>` | reference (two of three write the `0` after `-1`; D165 follows them, matching the pinned client) |

`<note>` is the row's number (`mail_notes.id`). `<yyMMddHHmm>` is UTC (`packets::mail::stamp`). *Reference; ours: UTC.*

## 2. Storage (`mail_notes`, migration 0009)

| Rule | Source |
|---|---|
| One row per note, both sides read it: `sender_id`, `receiver_id` (both `ON DELETE CASCADE`), `title`, `message`, `sender_look` (JSON: class, gender, hair style, hair colour, the equipment list), `is_opened`, `deleted_by_sender`, `deleted_by_receiver`, `sent_at` | plan D165 |
| A delete marks its side at once, in the store: a deleted note never comes back after a restart, and the other side keeps its copy | plan D165; ours: fixes a reference's in-memory flags (research 2 §3.2.3) |
| Both sides deleted: the row is removed (the table refuses both flags set) | plan D165 |
| Names are read from `characters` at use (a rename shows at once) | ours, as the relations (D162) |
| Indexes: `(receiver_id, deleted_by_receiver, sent_at)` (inbox), `(sender_id, deleted_by_sender, sent_at)` (outbox) | plan |

## 3. Rules

| Rule | Source |
|---|---|
| Title cut to `[notes] title_max_chars` (30), message to `body_max_chars` (200), by characters | reference (30, 200); content `social.toml` |
| A note to oneself, by name without case, is refused ("You cannot send a note to yourself.") | ours: a reference compares names with case and drops it silently (research 2 §3.2.5) |
| One note per `[notes] send_cooldown_ms` (5 s) per sender; kept by the realm (any channel), started when the note is asked for; a note too soon: "You can send a note only every few seconds." | reference (5 s, silent); ours: the text |
| The receiver is found by name without case among the live characters, online or not; nobody: `info User not found!` | reference |
| `[notes] block_blacklisted` (true): a receiver's blacklist refuses notes from the characters on it ("You have been blocked.", the blacklist's text) | plan D165 (owner question 7); no reference checks it |
| At most `max_inbox` (50) notes in the receiver's inbox and `max_outbox` (50) in the sender's outbox (each side's not-deleted notes); full: "The receiver's inbox is full." / "Your outbox is full." | plan D165; a reference counts the sender's notes only, so an inbox never fills (research 2 §3.2.6) |
| The checks above and the insert run in one transaction of the store, the sender's and receiver's rows locked in id order (two notes between one pair never deadlock or overcount) | ours: research 2 §3.2.4 |
| Sent: the sender gets `post 1 2 …`, the receiver, if online on any channel, `post 1 1 …` and the green "A new note has arrived!" | reference (the note received message) |
| At every entry into the world (a channel change too): `post 1` for every note of both lists not deleted by the player, by date then number | reference |
| The entry's read of the notes and parcels is tried 5 times (200 ms doubling between tries); a mailbox that still does not read stays unloaded (`MailDone::LoadFailed`: nothing listed, no parcel numbered, never an empty list that would hide the saved mail) and the next entry reads it again | ours (PR #21 review; the same retries as the relations' load) |
| `pst 3`: the content (`post 5`) of a note in the player's list; read from the inbox it is marked opened (stored at once). A note not in the list: nothing | reference |
| `pst 2`: deleted from that list; `post 2` back. A note not in the list: nothing | reference |
| Not muted-checked, no expiry | reference (neither) |

## 4. Flow

The shard checks and cuts (`systems/mail`), the realm keeps the cooldown and hands the note to its write-behind worker
(`MailJob::SendNote`, in order with the realm's other writes: a blacklist written just before is read), the worker runs
it on the store and answers the realm (`MailDone::NoteSent`), which routes `post 1` to each side's shard. Reads and
deletes take the same path. The simulator answers the jobs at once from its own store with the same rules.

## 5. Tests

`crates/packets/tests/cases/mail.rs` (layouts, safe parsing, `stamp`), `crates/persistence/tests/mail.rs` (both
stores: both sides, refusals), `crates/realm/tests/mail.rs` (cooldown, routing, text), `scenarios/mail/notes.luau`
(cross-channel send, read, delete kept after relogin on each side, refusals, cuts), `scenarios/mail/note_rules.luau`
(cooldown, offline delivery, blacklist, both limits); both modes.

## 6. Open questions

1. **The note id's width and form.** One reference sends a per-character slot number instead of the database id; we
   send the id (a `bigint`). A capture of the official client would settle it (research 2 §2.1).
2. **The official limits.** 50 and 50 are D165's; whether the official game limits the inbox and the outbox separately,
   and whether notes expire, is not known.
3. **Texts.** The refusals other than "User not found!" have no reference text (the references drop them silently);
   ours are in code until the server has a table of its own texts.
4. **`post 5` with an empty message.** A title-only note's content ends with an empty word; how the client draws it is
   untested.
