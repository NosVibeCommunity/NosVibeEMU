# Durable answers and the gold path

Task 7.2 (`docs/plan/phase-7.md`, D140, D141, D143): one way gold changes, and actions whose answer the client sees
only once the save that holds their outcome is stored. Code: `crates/world/src/progress.rs` (`Progress::change_gold`,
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
| `saves.fail <count>` (host, development only) | the save worker answers the next `count` saves failed without writing (0 to 100; 0 stops): the failure path of §2.5 live; the scenarios' `world.fail_saves` | ours: the plan's `world.fail_saves` live |

Development-only commands of a system register with `Registrar::development_command` (contract, `game-api`): a server
in production leaves them out of every front end, as the host's development commands. *Ours (D32).*

## 5. Tests

`crates/world/tests/economy.rs` (the path, keys, the forced queue, held bytes and their staging),
`crates/shard/tests/durable.rs` (stored, busy, superseded, an older save, failure and retry, a later periodic save,
exit, another session's answer, a failed handler), `crates/shard/tests/record.rs` (format 13 round trip and replay),
`crates/testkit/tests/cases/world.rs` (held until stored, a takeover with a held answer, against both stores),
`scenarios/economy/` (hold, fail and retry, logout stored and not stored; both modes), the budget
`durable_answer_ms` (`../toolkit/budgets.md`).

## 6. Open questions

1. **The delay line's text.** The plan calls it content text; the content has no table of server-written texts (the
   client's `_code` texts are the client's). Ours in code until such a table exists.
2. **Takeover in the simulator.** The simulator refuses a second entry of a character it holds; the takeover branch
   is tested against the host (`testkit` world cases), not in `scenarios/economy/`.
3. **The swarm's `--economy`** (every bot buying, selling and upgrading, with `audit.check` at the end) comes with
   the upgrades; `durable_answer_ms` is measured with one bot's attempts meanwhile.
