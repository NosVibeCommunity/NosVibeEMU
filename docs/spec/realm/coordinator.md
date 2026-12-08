# The realm coordinator

Task 8.2 (`docs/plan/phase-8.md`, D153, D154, D156): one owner for the state that spans channels by nature (who is
online where, cross-channel messages, the reservations of durable operations; later friends, families, mail and the
bazaar), reached by messages, as deterministic as a shard. Code: `crates/realm` (the coordinator and its contract,
`msg.rs`), `crates/game-api/src/ctx.rs` (`Ctx::realm`, `Ctx::realm_broadcast`, `Ctx::save_with`), the
`Registrar::realm_answer` registration, `crates/shard/src/{sequence,shard,dispatch}.rs` (presence reports, the realm's
answers), `crates/runtime/src/realm_host.rs` (the thread), `crates/testkit/src/sim/mod.rs` (the simulator's step).

Sources are named per rule: **plan** (`docs/plan/phase-8.md`, the decision), **plan §3** (`docs/plan.md`: one owner per
piece of state, messages between owners), **reference** (the reference server), **ours** (a choice made here, with
its reason).

## 1. What it is

| Rule | Source |
|---|---|
| One realm per server. It owns its state alone; shards reach it only by messages (`Outbound::Realm` → `RealmInbound::Request`), and it reaches them only by answers (`RealmOutbound::ToShard` → `Inbound::Realm`). No shard reads its state, it reads none of theirs | plan D153, plan §3 |
| `Realm::handle(message, now) -> Vec<RealmOutbound>` is a pure step: no wall clock (the host gives `now`, a `Tick` in milliseconds that never goes back), no randomness, no I/O, `BTreeMap`/`BTreeSet` only. The same messages in the same order give the same answers | plan D153; `AGENTS.md` §1.6 |
| Its parts: the online directory (§3), routing (§4), the reservation ledger (§5), and slots the later tasks fill: `friends` (8.3: the relations over `character_relations`, loaded per character at its first entry through the write-behind worker (`RealmOutbound::Load` → `RealmInbound::Loaded`), the friend and blacklist decisions: [`../social/friends.md`](../social/friends.md)), `chat` (8.3: whispers and shouts, [`../chat/chat.md`](../chat/chat.md)), `families` (8.5), `mail` (8.6: the notes' cooldown and routing, the parcels online with their session numbers and
their reservations, [`../mail/notes.md`](../mail/notes.md), [`../mail/parcels.md`](../mail/parcels.md)), `bazaar` (8.8). The crate depends on `ids` only (`docs/architecture/crate-graph.md`) | plan 8.2 |
| Nothing of it is saved by itself: the directory is rebuilt by the shards' presence reports, a reservation lives from its request to its save's answer. What must survive goes into rows written with a character's save (§5) or by its write-behind (§7) | ours: the database stays the authority, as for the shards |

## 2. Messages

| Direction | Message | Meaning |
|---|---|---|
| shard → realm | `Presence(Entered { character, profile })` | after the entry's map join, before `EnteredWorld`: name, channel, map, level, hero level, class, gender, social options, mute, family |
| | `Presence(Updated { character, profile })` | a level or class change (`LevelChanged`, `ClassChanged`), or `Ctx::presence_changed` |
| | `Presence(MapChanged { character, map })` | every map join but the entry's |
| | `Presence(Left { character })` | after the player left the shard (an exit, a channel move's leave) |
| | `Broadcast { audience, text }` | a packet's text for a `RealmAudience` (§4); `Ctx::realm_broadcast` encodes the packet once |
| | `Reserve { character, op }` | a durable operation to decide (§5) |
| | `Chat(Whisper \| Shout)` | task 8.3: a whisper to route by name, a speaker, item speaker or hero line to shout ([`../chat/chat.md`](../chat/chat.md)) |
| | `Friends(Invite \| Answer \| Delete \| Block \| Unblock \| Talk)` | task 8.3: friends and blacklist ([`../social/friends.md`](../social/friends.md)) |
| | `Mail(SendNote \| OpenNote \| DeleteNote \| Claim \| Delete \| Parcel)` | task 8.6: notes and parcels; a claim, a delete and a game master's parcel are answered `Reserved` (`RealmOp::MailParcel`, the item whole) or `Refused` (kind `Mail`) |
| | `Bazaar(Search \| Mine \| Quote)` | task 8.8: a page of a search, of one's own listings, a listing as it is for a price change's question ([`../bazaar/bazaar.md`](../bazaar/bazaar.md) §4) |
| realm → shard | `Deliver { to, text }` | the shard's share of a broadcast: `All`, `AllExcept(character)`, `Channel(channel)`, `Characters(list)`; the engine writes the text to each player in its codepage (no system sees it) |
| | `Reserved { character, op_id, op }` / `Refused { character, kind, why }` | the operation's answer, dispatched to the handler registered for its kind (`Registrar::realm_answer`); `why`: `Busy` (the inbox was full), `Taken` (its key is reserved), `Failed` (the realm faulted), `Absent` (the character is not in the world on the shard that asked); task 8.8 adds the bazaar's decisions: `Changed` (the listing is gone or not as the player saw it), `Limit` (the seller's most listings), `Forbidden` (not the player's to do) |
| realm → shard | `Chat(…)`, `Friends(…)` | task 8.3: whisper outcomes, shouts per shard, notices, invitations, lists, online status, friend chat |
| realm → shard | `Bazaar(Search \| Mine \| Quote \| Sold)` | task 8.8: the pages, the quote, and a sale told to its seller's shard wherever it plays |
| write-behind → realm | `Mail(MailDone)` | task 8.6: a mail job's outcome (`RealmOutbound::Mail(MailJob)`: a character's notes and parcels at each entry, a note sent, opened or deleted, a parcel's receiver found, a receiver's parcels read again), in order after every write queued before it. Never refused |
| write-behind → realm | `Loaded { character, relations }` | task 8.3: a character's relations as stored, with names now, answering `RealmOutbound::Load` after every write queued before it. Never refused |
| save worker → realm | `WriteDone { op, result }` | `Stored`, `Failed` (kept: a later snapshot writes it), `Abandoned` (the session no longer held the character) |
| shard → realm (through its host) | `Outbound::Abandoned { op_id }` → `WriteDone { op, Abandoned }` | a `Reserved` answer handled without a `SaveWith` for it (§5), or one that reached a stopped shard |

The answer kinds are a closed list (`RealmAnswerKind`): `Deliver` is the engine's (a system registering it is refused
at build time), `Probe` is the development probe's (§8); the later tasks add theirs: task 8.8 `Bazaar` (the pages) and
one per bazaar operation (`BazaarList`, `BazaarBuy`, `BazaarClaim`, `BazaarModify`), so a `Refused` names the
operation refused. A kind registered twice is refused
(`RegistryError::DuplicateRealmAnswer`). An answer for a character no longer on the shard is dropped. *Plan D154.*

## 3. The directory (D153, D154)

| Rule | Source |
|---|---|
| One entry per online character: its shard, its profile and its map, and the name's lowercase fold for lookups by name (`Directory::by_name`: whisper, invitations, `finfo` in 8.3). Apart from the host's `Hub.presences` (sessions) | plan D153 |
| `Entered` replaces an entry of the same character (a channel move's arrival may come before the old shard's `Left`) | ours: the order between two shards' messages is not fixed |
| `Updated`, `MapChanged` and `Left` apply only when they come from the shard the entry names: a late `Left` of the shard the character moved away from removes nothing; a report about an unknown character is dropped | ours: same reason |
| The entry's own join is not reported as a map change (the entry report carries the map) | ours: one message instead of two, and none about a character the realm does not know yet |

## 4. Routing and the upgrade shout (D154)

| `RealmAudience` | Delivered as |
|---|---|
| `All` | `Deliver::All` to every shard with an online character |
| `AllExcept(character)` | `Deliver::AllExcept(character)` to the character's shard, `Deliver::All` to every other shard with an online character |
| `Channel(channel)` | `Deliver::Channel(channel)` to the shards with a character on that channel |
| `Character(character)` | `Deliver::Characters([character])` to its shard; nothing when offline |
| `Family(family)` | the online members (by their profiles' family), grouped by shard |
| `Friends(character)` | the online characters it has as friends (the relations cache), grouped by shard |

Shards are visited in index order, characters in id order. A broadcast reaches only the shards that have someone to
deliver to. *Plan D154; ours: the orders.*

**The upgrade shouts** (`msg 5`, every `answer.shout` of `systems/upgrades`: the +10 equipment shout and the others)
go through the realm (`RealmAudience::AllExcept(player)`): every channel sees them at once; the player's own copy is
held with its answer (D141). This settles `docs/spec/upgrades/equipment.md` §10 Q1. *Reference: the shout is
server-wide; plan D154.* `scenarios/realm/upgrade_shout.luau` checks it across two channels.

## 5. Reservations (D156)

A durable operation that touches realm rows (a bazaar listing, a parcel's claim, a family warehouse move) runs in
three steps:

1. **Reserve.** The shard asks (`Reserve { character, op }`). A character that is not in the directory on the shard
   that asks (it left, or a takeover moved it) is answered `Refused(Absent)` and nothing is reserved: nobody there
   could save it. Else the realm checks the operation's key (`RealmOp::key`: a domain and an id) against the ledger:
   taken, it answers `Refused(Taken)`; free, it records the reservation (its shard, character, operation, number
   `op_id`, time) and answers `Reserved`, always to the shard that asked. Concurrent operations on one key settle in
   arrival order. *Plan D156; ours: `Absent` (review R1-1).*
2. **Save with.** The shard's handler applies the character's side, holds its answer (D141) and asks
   `Ctx::save_with(player, op_id, write)`: one forced save of the player with the operation's realm rows, written in
   one transaction (`CharacterRepository::save_character_with`, `../economy/durability.md` §6). The save must be
   asked while the `Reserved` answer is handled: the shard settles the answer's work and, when no `SaveWith` for
   `op_id` came out of it (the character left before the answer came, the handler gave up or faulted, nobody handles
   the kind), it outputs `Abandoned { op_id }`, which its host turns into `WriteDone { op, Abandoned }`. A stopped shard
   does the same for every `Reserved` it receives, and the realm's host does it for an answer it cannot put in a
   shard's inbox. So every reservation ends: final, or released. *Ours: review R1-1.*
3. **Finalize.** The save worker tells the realm (`WriteDone`): `Stored` makes the operation final (the realm applies
   its rows to its own state and drops the reservation, freeing the key); `Failed` keeps the reservation (the key stays
   taken: the character's next snapshot writes the barrier again, D141's retry); `Abandoned` releases it. The worker
   tells the realm **before** it answers the shard: the `WriteDone` is in the realm's inbox before the shard releases
   what the save held (`rc_reg 1`, `rc_buy 1`…), so a request the client sends on seeing it (a `c_slist`) is handled
   after the operation is final. *Plan D156; ours: the order (review R1-7).*

The bazaar (task 8.8, [`../bazaar/bazaar.md`](../bazaar/bazaar.md) §5) is the first owner of realm rows: its
operations' key is `("bazaar", <listing>)`; the realm **decides** each one before reserving it (`Bazaar::decide`:
refusals `Changed`, `Limit`, `Forbidden`) and fills in the rows its save writes; `Stored` applies them to the listings
(`Bazaar::finalize`) and may answer the seller (a sale, its listings after a price change).

The development probe (`realm.probe <player> <key>`, `RealmOp::Probe`, no rows) runs the three steps end to end
(`scenarios/realm/save_with.luau`).

## 6. Faults (D153)

`handle` runs each message under `catch_unwind`. A panic drops what the step had output, releases the reservations the
step made (and the one a `WriteDone` settled), answers the requester `Refused(Failed)` when its request has an answer,
counts it, and outputs a `Fault { during, message, released }` that the host logs. The realm goes on with the next
message. *Plan D153.* `RealmOp::Probe { key: PROBE_FAULT }` reserves and then panics, for the tests.

## 7. Hosts

| Rule | Source |
|---|---|
| **Runtime:** one thread, `realm-0`, reading its inbox (an `mpsc` channel). A shard's request takes one of `inbox_limit` places (the shards' setting); when none is free it is refused at once and its requester answered as the realm would with `Refused(Busy)` (a broadcast has no answer: dropped and counted). Presence reports and `WriteDone` are never refused: the directory and the ledger must not go stale | plan D153 |
| Its answers go into the shards' inboxes (`Hub::send`); an answer for a shard that stopped is dropped. `Persist` writes (relations today) go to a write-behind task on the network runtime: each in order, five attempts with a doubling wait, then logged and dropped. `Load` reads (task 8.3) go through the same task, in the same order, so a load reads every write before it. Its queue is **bounded** (`WRITE_BEHIND_LIMIT`, 4096): when full, the realm's thread waits for a place (a row is never dropped for room) | plan D153, plan §6 (bounded queues); ours: the attempts, the bound |
| The stop: the realm halts after the shards stopped and the saves were written, so the last `Left` reports and `WriteDone`s are in its inbox first; its thread's end closes the write-behind queue, and the stop **waits for the rows queued before** until its deadline (at least 100 ms more when the deadline is gone), before the store closes. Rows still queued then are counted in `Stopped::realm_writes_unfinished` and logged as lost | ours (review R1-7) |
| **Start (task 8.8):** `Runtime::start` reads every bazaar listing (`RealmRepository::load_bazaar_listings`, with the sellers' names now) with the families, before any thread starts, and computes their search keys from the content; five attempts with a doubling wait, then the world does not start (`RuntimeError::Bazaar`) rather than open a bazaar without its stored listings (`../bazaar/bazaar.md` §4, Q9) | plan D167; owner (Batch C, Q9 settled); ours: the attempts (review R1-14) |
| **Simulator:** the realm is one more participant of each round: after every shard ran, the requests they sent it (in shard order, then the order sent) and the save worker's answers are handled in one realm step, its answers queued into the shards' inboxes for the next round. Its inbox has no bound (nothing refuses in the simulator). Multi-channel scenarios are as deterministic as single-shard ones | plan D153 |
| Commands (host): `realm.status` (`$realm`: directory size, reservations, operations made final, counters, recording), `realm.record.start`, `realm.record.stop` (§8) | ours |

## 8. Recording

`realm.record.start` starts recording the realm: its state at that point (the directory's entries, the relations, the
characters whose relations are loaded, the loads in flight with the changes made meanwhile (`loading`, `pending`), the
friend invitations pending (`invitation`) and the names known (task 8.3), the bazaar's listings
(`listing <text>`, task 8.8: the listing's fields comma-joined, escaped; added lines, so earlier recordings still
read), the reservations with the ledger's counters), then each message with its time and the answers it gave. `realm.record.stop`
writes it to the recordings folder as `realm-<ms>.nvrealm` (`nosvibe-realm-recording 14`: format 14's realm part, the
shard recordings' text conventions). `RealmRecording::replay` runs the messages on a realm restored from the state and
reports the first answer that differs (`RealmDivergence`). A shard's recording (format 14) records the realm's answers
it received as `realm` lines (`../toolkit/recorder.md`). *Plan D153.*

## 9. Tests

`crates/realm/tests/` (directory rules, routing, reservations and finalize, fault containment and release, the
recording's round trip and replay), `crates/shard/tests/realm.rs` (presence reports, deliveries, the joint save and
the save with rows, answers for departed characters, a reservation never saved told abandoned), `crates/runtime/tests/saves.rs` (barriers), the scenarios of
`scenarios/realm/` in both modes.

## 10. Open questions

1. **Reservations of a character who left.** A reservation whose save failed stays until a later snapshot of the
   character stores it; if the character never comes back before a restart, the realm forgets it (the store never
   had it: the operation never happened). Should the realm also release a `Failed` reservation after a while, or on
   `Left`, when the barrier is still parked? Today: kept until the server stops.
2. **The realm after a crash of its thread.** Faults inside `handle` are contained; a panic outside it (the host's
   loop) ends the thread and the shards' requests are refused as `Busy` from then on. Restarting it with a directory
   rebuilt from the shards (each re-reporting its players) is not built.
3. **The simulator's inbox has no bound**, so `Refused(Busy)` is tested only in the runtime's link, not in a scenario.
4. **Realm recordings from the command line.** `scenario replay` takes a shard's recording; a realm recording replays
   through `RealmRecording::replay` in tests only.
