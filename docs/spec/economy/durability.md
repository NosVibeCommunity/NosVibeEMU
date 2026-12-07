# Durable answers and the gold path

Task 7.2 (`docs/plan/phase-7.md`, D140, D141, D143): one way gold changes, and actions whose answer the client sees
only once the save that holds their outcome is stored. Task 8.2 (`docs/plan/phase-8.md`, D155, D156): actions of two
characters, or of a character and the realm, stored in one write (§6). Code: `crates/world/src/progress.rs` (`Progress::change_gold`,
gold events), `crates/world/src/interaction.rs` (`Interaction`: the held answer, forced outcomes),
`crates/world/src/world.rs` (`World::hold`, the release), `crates/game-api/src/ctx.rs` (`Ctx::change_gold`,
`Ctx::durable`, `Ctx::busy`, `Ctx::hold`, `Ctx::take_forced`), `crates/shard/src/{sequence,shard,dispatch}.rs` (the
immediate save, the release, the retry), `crates/runtime/src/saves.rs` (the worker's answer), the commands in
`crates/systems/rewards/src/economy.rs` and `crates/runtime/src/commands/economy.rs`.

Sources are named per rule: **plan** (`docs/plan/phase-7.md`, the decision), **plan §9** (`docs/plan.md`: "upgrades
that can destroy items are durable before the client sees success"), **reference** (the reference server), **ours**
(a choice made here, with its reason).

## 1. The gold path (D140)

| Rule | Source |
|---|---|
| Gold changes only through `Progress::change_gold(delta, limit, at, source, detail)`: refused, changing nothing, when the gold would pass the limit or fall below 0; the caller decides what a refusal means. Systems call `Ctx::change_gold(player, delta, source, detail)`, which takes the limit from `world.toml` `[economy] max_gold` (1,000,000,000) and the step's time, and marks the progress for the next save only when the gold changed | plan D140; reference: the gold limit |
| `Earned` holds no gold: the gold is a private field of `Progress`, so no system writes it but through the path | ours: "no gold change outside it" checked by the compiler, not by review |
| A change logs a **gold event**: `at`, `delta` (never 0), `balance` after, `source`, `detail` (a JSON object's text or none). A delta of 0 changes and logs nothing | plan D140 |
| Gold events wait in the world (`Progress::gold_events`) until stored, exactly as item events ([`../world/saves.md`](../world/saves.md) §4): the first snapshot that carries one keys it `(save version, order)`; every later snapshot carries it again; they are dropped when the newest snapshot sent is stored; a takeover hands the older session's unstored ones over; the store keeps one per key | plan D140 |
| Sources name the action: `pickup`, `command player.gold by <character>` (or `by operator`), `command economy.attempt by …`, `npc shop <vnum> buy` (7.4), `upgrade equipment` (7.5). The item events of one action share its source and save version, so an audit joins them | plan D140 |
| The pickup of gold past the limit leaves the coins on the ground and says "Maximum amount of gold reached!" | reference (its message); ours: the reference clamps, the plan refuses |

## 2. Holding an answer (D141)

A **durable action** (every attempt of the upgrades system, D144; Phase 8's trades, bazaar, mail and warehouse) shows
its outcome only once it is stored:

1. **Check.** `Ctx::durable(player)` with the action's other checks, before anything is spent: refused (`Busy`) while
   an answer of an earlier one is held; the caller answers with its busy message. Write-behind actions of the economy
   (shops, crafting) refuse too while `Ctx::busy(player)`, and so does picking up **gold** (a yellow chat line, the
   coins left on the ground: the held answer's `gold` packet shows the balance before the pickup and would overwrite
   it). So do the item actions that change a slot the held answer's `ivn` lines name (`mvi`, `mve`, `wear`, `remove`,
   `wear_pc`, `b_i`, picking up an item, wearing a card or costume by `u_i`): the same yellow line, nothing moved.
   *Plan D141; ours: busy also covers a failed save that is being retried (step 4); the pickup, council P7A N4; the
   item actions, council P7B U3.*
2. **Apply and hold.** The action changes the world as any action and writes its answer (`eff`, `msg`, `say`, `ivn`,
   `gold`, …) through `Ctx::hold(player)` instead of the session: the packets are written in the player's codepage
   and packed into the player's held answer (`Player.interaction`, boxed: 8 bytes on the row). Held bytes are staged
   as output is: a handler that panics holds nothing. Packets the action sends before its first held packet (a
   refusal) go out at once. **From its first held packet to the end of the message**, every packet to that player
   goes into the held answer too: what the action and its events cause (another system's `ski`, `stat`, `sc`,
   `c_mode`, `slinfo`, `bf` after a tattoo or a card changed) never reaches the client before the save is stored, and
   comes after the answer. Other players get their copies of a broadcast at once. What a later message sends to the
   player, while the answer waits, **queues behind it** in order and is released with it (a turn-back `sl 0` after a
   held wings change, the map after a map change): it is not part of the outcome, so the save the answer waits for
   stays the same. Bounded as a session's output is (`OUTPUT_LIMIT`): past it the session is cut off as a flood is.
   Refusals go out at once (`Ctx::send_now`: a busy refusal, an upgrade's refusal), as does the engine's "saving is
   delayed". *Plan D141; ours (council P7B U2, PR #19 B4): the world routes the player's output into the hold
   (`World::hold`, ended by `World::take_holding` at the end of the settle, or by the flush) and queues it behind
   the hold after that, so no system has to know that another one's action is held.*
3. **The immediate save.** When the message that held it is settled (its events and requests ran: what the action
   caused is in the world), the engine sends a save for each player whose answer waits, **forced** (even if nothing
   else changed) and wherever the player stands (a base map's place, else the place of the last snapshot, as items),
   and keeps its version in the held answer. Holding more after that save was sent waits for a new one. *Plan D141;
   ours: the end of the settle rather than of the step, so the save follows the action at once, before the next line
   of the batch.*
4. **Release.** `SaveDone` names the session and tells *stored* (`Saved::Stored(under)`) from *superseded*
   (`Saved::Superseded`). A **stored** snapshot whose version is at or above the held one releases the bytes to the
   player's output (it holds the outcome and everything after it). A **superseded** one releases nothing: the newer
   snapshot holds the outcome too and is answered itself. An answer of another session (an older session of the
   same character on this shard) touches nothing. *Plan D141 (contract: shard inbox).*
5. **A failed save** (the worker's eight attempts over about 7 s, or *taken over*): if it covers the held answer, the
   player gets one red chat line once ("Saving is delayed; the result shows once it is stored."), stays busy and plays
   on; the engine sends the save again every `[economy] durable_retry_ms` (10,000) until a version at or above it is
   stored (a periodic or map-change save stored meanwhile releases it and ends the retries), the player leaves, or a
   takeover. The version that releases the answer stays the **first** save that held it: a retry never raises it, so
   a save sent between the first and a retry (a periodic or map-change one, still in flight) releases it when stored
   (council P7A N3: the retry used to raise it, and that save was ignored). *Plan D141; the text is ours (the content has no table of server texts: open question 1).*
6. **Leaving with a held answer:** the retry timer is cancelled and the bytes are dropped with the player; the final
   save carries the outcome. Stored, the next login shows it in the inventory and the gold; not stored, the store
   holds the state before the attempt: the attempt never happened and the client never saw it. A **takeover** enters
   with the newest state the worker knows (`saves.md` §4) and drops the old session's held bytes: the new session
   never receives them and saves the handed-over state itself. *Plan D141.*
7. **The save version rule** is the ordinary one: the durable save is a whole snapshot with the next version in one
   transaction; a later save carries a higher version and the same state; a late one is refused as stale. *Plan §9.*
8. **Idempotency:** the client sends no request IDs; a reconnect is a new session that reads the stored state, and a
   repeated attempt is a new attempt on it. *Plan D141.*

Not saved: held answers, forced outcomes (their state is in the snapshot, or there is none). A recording (format 13)
keeps them (`../toolkit/recorder.md`).

## 3. Forced outcomes (D143)

`upgrade.force <outcome> [<count>] [<player>]` (development only, D32) queues outcomes for the player's next attempts
in its interaction box: `success`, `fail`, `fixed`, `destroy`, `ruin`, `downgrade`, or a number (a draw's value); at
most 1000 per call; `clear` forgets them. An attempt takes one with `Ctx::take_forced(player)` (`None`: it draws from
the shard's generator) before it rolls. Recorded like any command, so a recording replays it. *Plan D143.* The
upgrades system (7.5) reads the queue; the command lives with the gold commands (rewards) until it moves there.

## 4. Commands

| Command | Does | Source |
|---|---|---|
| `player.gold` (`$gold`) `<amount>\|+<n>\|-<n> [<player>]` | sets, adds or takes gold through the path (logged; refused past the limit or below 0); `gold` to the player | plan, "GM commands" |
| `upgrade.force` (development only) | §3 | plan D143 |
| `economy.attempt <delta> [<player>]` (development only) | a durable action for the scenarios until 7.5's: busy check, the gold changed (`detail {"delta":…}`), `gold` and a green "The attempt is done." held | plan 7.2 ("a test system's durable action") |
| `item.transfer <player> <to> <pocket> <slot>` (`$give`) | §6: a whole item to another player of the same shard, in one joint save; both answers held | plan D155, D156 (the path of a trade) |
| `realm.probe <player> <key>` (development only) | `../realm/coordinator.md` §5: a realm operation reserved, saved with its player, made final | plan D156 |
| `saves.fail <count>` (host, development only) | the save worker answers the next `count` saves failed without writing (0 to 100; 0 stops): the failure path of §2.5 live; the scenarios' `world.fail_saves` | ours: the plan's `world.fail_saves` live |

Development-only commands of a system register with `Registrar::development_command` (contract, `game-api`): a server
in production leaves them out of every front end, as the host's development commands. *Ours (D32).*

## 5. Tests

`crates/world/tests/economy.rs` (the path, keys, the forced queue, held bytes and their staging),
`crates/shard/tests/durable.rs` (stored, busy, superseded, an older save, failure and retry, a later periodic save,
exit, another session's answer, a failed handler), `crates/shard/tests/record.rs` (format 13 round trip and replay),
`crates/testkit/tests/cases/world.rs` (held until stored, a takeover with a held answer, against both stores),
`scenarios/economy/` (hold, fail and retry, logout stored and not stored; both modes), the budget
`durable_answer_ms` (`../toolkit/budgets.md`). §6: `crates/persistence/tests/transfers.rs` (both stores),
`crates/runtime/tests/saves.rs` (barriers: written whole, parked and joined, the realm told, abandoned),
`crates/shard/tests/realm.rs`, `scenarios/realm/`.

## 6. Several entities in one write (D156)

An action whose outcome spans two characters (a trade, an item given) or a character and the realm's rows (a bazaar
listing, a parcel's claim, a family warehouse move) is stored **whole or not at all**: never one side without the
other. Two **barrier** saves carry them. Code: `Ctx::save_joint`, `Ctx::save_with` (`game-api`),
`Outbound::{SaveJoint, SaveWith}` (`shard`), `CharacterRepository::{save_characters, save_character_with}`
(`persistence`), the save worker's barriers (`runtime/src/saves.rs`), the simulator's (`testkit/src/sim/mod.rs`).

| Rule | Source |
|---|---|
| **Joint save.** `Ctx::save_joint(a, b)` after the action changed both players (and held both answers): when the message is settled, the shard takes a forced snapshot of each (the next version of each, as §2.3's immediate save) and sends them together as one `Outbound::SaveJoint` (the pair numbered by the shard, `JointId`). Both held answers wait for their own part's version. Two players of the same shard only: a cross-channel transfer is two steps through the realm's escrow (Phase 8's mail and bazaar) | plan D156 |
| `save_characters([(snapshot, version); 2])` writes both in **one transaction**: both rows locked in ascending id order (two joint saves of the same pair in opposite order cannot deadlock), each version checked against its row (stale: the part's index is named, nothing written), then **every item delete of both before any upsert** (an item that moves from one to the other is never in two rows, the unique id never collides), the item events, gold events, mates and the rest of each. Both stores (PostgreSQL, memory) keep the same rules: `crates/persistence/tests/transfers.rs` | plan D156 |
| **Save with realm rows.** `Ctx::save_with(player, op_id, write)` (after the realm answered `Reserved`, `../realm/coordinator.md` §5): one forced snapshot of the player, sent as `Outbound::SaveWith` with the operation's number and its `RealmWrite` (the relation rows today; listings, parcels and warehouse rows later). `save_character_with(snapshot, version, write)` writes the character and the rows in one transaction; a row that does not fit (a relation to oneself) refuses the whole as unstorable | plan D156 |
| **Barriers in the save worker.** A joint save or a save with rows is a barrier: written in the order submitted, one at a time per character, occupying the slot of each character in it. A snapshot of one of its characters that waited is superseded by it; a newer one **joins** it (replaces that character's part; the barrier is written whole). The other character's own saves wait behind it | plan D156; ours: joining |
| **A failed barrier is parked**, not dropped: each part is answered failed (each held answer tells the player once, §2.5) and the realm hears `Failed` (the reservation stays). It is written again only when a newer snapshot of one of its characters joins it (the shard's retry of a held answer, a periodic or map-change save, the final save of an exit) or joins a later barrier of the character, or a new barrier queues behind it: then every earlier parked barrier is written again, in order, so none blocks the later ones for good (review R1-2). One with a deleted character is dropped (its parts failed, the realm told `Abandoned`), and a deletion waits while the character's saves are unsettled (review R1-16). So neither side is ever stored alone, even when the other player left meanwhile (its final save joins the barrier) | plan D156 (joined until stored); ours: parked until a new snapshot, rather than retried in a loop |
| A stale part is renumbered above the stored version under the session's claim, as a single save (`../world/saves.md` §4); a barrier of a session that no longer holds its character (a takeover) is answered taken over for every part and `Abandoned` to the realm | ours: the single save's rules, per part |
| `saves.fail` / `world.fail_saves` count a barrier as one save | ours |
| The simulator keeps the same rules (`SimStore::save_joint`, `save_with`; parked barriers joined by later saves) | plan D153 |

Scenarios: `scenarios/realm/joint_transfer.luau` (a joint save failed, the retry writes both, `audit.check` and
`audit.realm` clean), `scenarios/realm/save_with.luau` (reserve, fail, retry, stored, final). The command
`item.transfer <player> <to> <pocket> <slot>` (game master; `$give`) moves a whole item between two players of one shard
in one joint save, with `sent` and `received` events (`audit.md` §3): the path a trade takes, before trades.

## 7. Open questions

1. **The delay line's text.** The plan calls it content text; the content has no table of server-written texts (the
   client's `_code` texts are the client's). Ours in code until such a table exists.
2. **Takeover in the simulator.** The simulator refuses a second entry of a character it holds; the takeover branch
   is tested against the host (`testkit` world cases), not in `scenarios/economy/`.
3. **The swarm's `--economy`** (every bot buying, selling and upgrading, with `audit.check` at the end) comes with
   the upgrades; `durable_answer_ms` is measured with one bot's attempts meanwhile.
4. **A parked barrier whose characters never save again.** Both players left and their final saves failed too: the
   barrier stays in the worker until the server stops (it is not written at the stop: the database was down). The
   store holds the state before the action for both, which is consistent; the realm's reservation stays until then
   (`../realm/coordinator.md` §10 Q1).
5. **A takeover during a parked joint save.** The new session claims the character and enters with the newest state
   (the barrier's part); its first save joins the barrier. The other part's session may be gone. Tested in the worker,
   not end to end.
