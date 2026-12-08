# The world's host: shard threads, saves and the stop

How the deterministic core of [`runtime.md`](runtime.md) runs in the server, as built in task 2.5: the shard threads
and their clock, the way packets come in and output goes out, write-behind saves, leaving the world, and the stop.
Code: `crates/runtime` (the host), `crates/server` (configuration, composition), `crates/testkit` (`harness::WorldServer`,
the headless client in the world). What the shard decides (when to save, what a snapshot holds, entering and leaving)
is in [`runtime.md`](runtime.md) §6; the lobby's side of leaving is [`../connection/sessions.md`](../connection/sessions.md) §1.

Sources are named per rule: **plan** (plan phase 2, decision number), **reference server** (the working
server the owner provides; its code named in prose), **ours** (a choice made here, with its reason).

## 1. Configuration and content

The plan names the map idle time, the save interval and the safe place both in the `world` content kind (task 2.1) and
in the server's `[world]` section (task 2.5). **Content wins; the configuration has no key for them.** *Plan, "Map data
and content" and the principle of plan §7: tunable game values are content (reloadable, `ReadAtUse`), operational
values are configuration.* The three are game values: how long a map stays warm and where a player lands after a fault
are game behaviour, and the save interval trades durability against database load like any tuning value. The shards
read them from `world.toml` at use (`content::WorldSettings`); a test that wants other values uses other content. This
settles open questions 1 and 2 of [`../content/format.md`](../content/format.md).

`[world]` (all optional; unknown keys are refused):

| Key | Default | Meaning | Source |
|---|---|---|---|
| `content` | `content` | the content folder; a relative path is read from the configuration file's folder | plan 2.5 |
| `shards` | one per channel, at most 2 | shard threads; 1 to the number of channels (a shard owns whole channels) | plan D18 |
| `seed` | a new one per start (from the clock, logged at `info`) | the seed of every shard's generator | plan, "Determinism" |
| `clock` | `real` | `real`: game time follows the machine's monotonic clock from the start; `manual`: it stands still until told to move (development, agents). `manual` is refused when the configuration is read unless `server.mode` is `development`, and the clock commands (`time.freeze`, `time.advance`) exist in development only ([`../toolkit/commands.md`](../toolkit/commands.md) §4) | plan 2.5; owner, 2026-12-04: the manual clock is refused in production |
| `day_starts_at` | `00:01` | when a game day begins (`HH:MM`, the zone below): each shard gets `DayChanged` then, and the specialist points refill once per day ([`../specialists/points.md`](../specialists/points.md) §3) | reference server (its refill at 00:01); plan D109 |
| `utc_offset_minutes` | 0 | the server's time zone, minutes east of UTC, −720 to 840; fixed (summer time is not followed: points question 2) | ours (the standard library has no time zones) |

`[content]` (all optional; unknown keys are refused): the content's live reload,
[`../content/reload.md`](../content/reload.md) §8. The folder stays `world.content`.

| Key | Default | Meaning | Source |
|---|---|---|---|
| `watch` | `false` | the development watcher applies the folder's changes once it is quiet for 300 ms; refused when the configuration is read unless `server.mode` is `development` | plan D45 (production applies a release by command) |
| `watch_ms` | 1000 | how often the watcher looks at the folder; 100 to 60000 | plan 3.6; ours for the range: a look is a `stat` per file |
| `retain` | 8 | versions kept, the current one included (what `content.rollback` can go back to); 1 to 64 | plan D43 |
| `log` | `content-changes.jsonl` | the change log's file (JSON lines); a relative path is read from the configuration file's folder | plan D44 |

`crates/server/dev.toml` points `content` at the repository's game data (`data/`) and sets `seed = 1`
(`dev-synthetic.toml`: the same on `synthetic-content/`, for the scenarios' live mode); it watches the
folder and writes the change log to `target/content-changes.jsonl`. The scratch server of the live rung does not watch:
its scenarios change the content by command, and a watcher's reload would run between their steps (council P3B). The two lobby
settings of task 2.2 got their keys too: `timeouts.leave_seconds` (30) and `limits.inbound_bytes` (32768),
[`sessions.md`](../connection/sessions.md) §8.

## 2. Shard threads

| Rule | Source |
|---|---|
| One OS thread per shard (`shard-<n>`), channels dealt round-robin in configuration order; every map instance of a channel lives on its shard | plan D18 |
| Each thread waits on its inbox (`std::sync::mpsc`) at most until the shard's next deadline (timer or tick), with no polling floor; with nothing due it sleeps until a message comes | plan, "The shard loop" |
| A step: handle the first message and up to **1024** more already waiting (each followed by what it asked of the host), then due timers, ticks, the flush of the output, and what those asked | plan, "The shard loop"; ours for the budget: a flood of messages must not starve timers or hold output back |
| One `now` per step, read from the clock after the wait; a shard's time never goes back | plan, "The shard loop" |
| **Clock changes reach a shard through its inbox.** Each shard keeps its own reading of the clock (running with an offset, or standing at a time) and its own time; a freeze, a resume or an advance changes the shared clock and queues a *clock change* with the new reading on every shard (changes from several threads are serialized with their queueing, so every shard gets them in the same order). The shard switches when it takes the change: the messages queued ahead of it run at the time before, those after it at the time after, however late the thread reads them. A change runs what became due by its time at once, before the messages queued after it (so a command after an advance sees its effect): the shard takes no other message until it ran all of it, in batches of a step's budgets (4096 timers, the ticks, the flush), so a later change cannot move the time on before it either. Only the stop (the runtime stops or is dropped) ends the batches early, and so does work still due after 256 of them (a timer that keeps scheduling itself at no delay, a bug, logged at `error`): the rest runs in the next steps, between messages, and the change is completed at once as **not settled** (council L5: a completion that waited for work that never ends would never come, and every later change's would pile up behind it). A shard frozen while it ran ahead of the shared clock (it read the running time after the freeze, before it took the change) stands at its own time, never earlier | ours: council G5, J6; agents and tests decide when a periodic save or a wind-down happens |
| **Manual clock:** time moves only by an advance (`Runtime::advance_clock(ms)`, `time.advance`). Timers never fire on their own | ours |
| A clock change carries a completion, answered once the shard took it, ran everything due by its time (a step's budget may leave work for the next steps, which run at once) and flushed its output. `time.freeze` and `time.advance` answer after every shard's completion; a shard that ended or was poisoned before it ran the change, or did not settle (above), is reported (the clock changed all the same) | ours: council G4; the next command sees the changed world |
| A shard command's answer is sent after the flush of the step it ran in, and after the step's chat answers to `$` lines are in their connections' queues (council L7): its effect on the shard's connections (a `tp`, a map change, a refusal) is in their queues before the answer leaves | ours: council G8; an answer must not overtake its effect on another shard than the caller's |
| The lobby's `WorldGate::enter` numbers the session (`SessionId`, also the `LinkId`), makes the link with a waker that sends `Packets { session }` to the shard, and queues `Enter`. A channel no shard owns, or a shard that failed (§6) or stopped, refuses the character (`WorldRefused`) | plan, "Into the world" |
| An `Enter` the shard thread reads after the stop (the gate saw the shard running, the stop overtook the entry) is refused there, before it took anything over (§5): its output and inbound queues close, nothing is kept, so its connection ends and its exit completes at once | ours: a stopped shard never saves or removes anyone again |
| **Item numbers** (task 4.4, D66): at the start the host reserves a block of 1,024 item numbers for each shard from the database's sequence (`ItemRepository::reserve_item_ids`) and sends it to the shard's inbox (`Inbound::ItemIds`); a shard with fewer than 512 left asks for another (`Outbound::ItemIds`, one request at a time), which the host reserves on the network runtime, trying a failing database again after 0.1 s doubling to 5 s until the shard stops. A grant is never refused by admission (one per shard at a time) | plan D66; [`../items/instances.md`](../items/instances.md) §5 |
| **Admission.** Each shard's inbox admits at most `inbox_limit` (4096) messages from the outside at once: entries, commands, inspections and clock changes, counted until the thread takes them. Beyond it an entry is refused (`WorldRefused`), a command or inspection fails with `Busy`, and a clock change fails with `Busy` before the clock changes (a stalled shard would otherwise collect one change per advance). A refused entry has not superseded an older session of the character nor claimed it (the takeover is the shard thread's, §5), so that session's final save is still written. Exits, save answers, packet wakes (one per session at most, D30) and the stop are never refused: each is bounded by the sessions and saves that exist, and refusing one would strand a session or a save | ours: a flood of logins or admin calls must not grow a shard's inbox without bound |

## 3. Packets in, output out

| Rule | Source |
|---|---|
| Lines go into the lobby's per-session inbound queue; the shard is woken only when it goes from empty to non-empty, and takes the whole batch | plan D30, sessions.md §5 |
| The host swaps the lobby's batch with its own warm buffer and copies the lines into the shard's warm `PacketBatch`: one copy of the text, no allocation once warm (the two batch types are in crates that may not depend on each other) | ours |
| After each step, each session's bytes go to its connection's queue (`Outbox::push`) in one call. A closed or overflowing queue is a connection that is ending; its exit follows | plan, "Out of the world" |
| `Disconnect` stops the reading of the session's inbound queue at once (lines arriving after it are dropped with the queue) and closes both its queues after the step's flush, so what the step wrote (a last notice) is in the output queue before the lobby can see the world's end (a keep-alive meets a closed inbound queue and ends the connection, sessions.md §5); the lobby then reports the exit | runtime.md §6; ours for the order |
| `Refused` closes the output queue; the exit the lobby then reports completes at once (nothing to save) | runtime.md §6 |
| `ChannelMove` waits for the save the shard sent with it; a save answered *taken over* or *failed*, a target no shard owns, with no published address, or that stopped taking characters, cancels it (the player stays). Then the lobby grants the cross-channel ticket and, after the step's flush, the host sends `mz` and `it` and closes both queues as for `Disconnect` ([`channels.md`](channels.md) §2) | plan 2.8; ours for the order |
| `Fault` reports are logged at `error` with the system, what it was doing, the map instance and the players moved (answers runtime.md open question 1 for the host) | plan, "Faults" |

## 4. Saves

When the shard saves and what a snapshot holds is [`runtime.md`](runtime.md) §6 (on map change, periodically, on exit,
before a channel move, at the stop; the position on a base map). The host writes them:

| Rule | Source |
|---|---|
| A save writes the character as it entered (levels, experience, gold, `extra`, …) with what the world changed: its map and cell, (task 4.4) its tattoos, every item it owns and its item events waiting to be stored, and (task 5.6) its HP and MP, learned skills, quick bar and saved buffs (each with the time it has left), and (task 5.8) its levels, experience and gold, through `CharacterRepository::save_character(snapshot, version)`; the rows, the events and the core columns are one transaction under the version check, so a stale save writes none of them ([`../characters/data.md`](../characters/data.md), "Saving") | plan, "Persistence"; plan phase 4, D67 |
| The save worker runs on the network runtime (tokio). **One save in flight per character**; a snapshot arriving meanwhile waits, and a newer one replaces a waiting one (the older is answered *superseded*) | plan, "Persistence" (D28) |
| A failure of the database is retried after 0.1, 0.2, 0.4, 0.8, 1.6, 2, 2 s (**8 attempts**, about 7 s of waits); after each wait the snapshot is judged again by the rule below. A value that does not fit its column or a corrupt row is not retried. When every attempt of a final save fails (the database down for more than about 7 s), the exit completes and the last changes are lost (at most one save interval of position) | ours: well inside the 30 s leave bound; reference server: its channel's save loop tries a character 4 times, then leaves it for the next loop; owner, 2026-12-04: the loss is accepted until Phase 5, when economic data is saved transactionally |
| Each snapshot is answered: *durable* (with the version it is stored under), *superseded* (a newer snapshot of the same session waits and is written instead), *taken over* (not written: a later session claimed the character) or *failed* (every attempt failed, or the character is gone). The shard hears `SaveDone` with the session and `Saved::Stored(version)` for the first, `Saved::Superseded` for the second (only a stored version releases a held answer: [`../economy/durability.md`](../economy/durability.md) §2), and an error for the last two, which marks the player dirty again. An answer whose session is not the one holding the character on the shard touches nothing | plan, "Persistence"; runtime.md §6; plan phase 7, D141 (task 7.2) |
| **A save that is not written never completes an exit as saved.** A final save answered *taken over* or *failed* completes the exit as unsaved (a granted channel move is cancelled, §5) | ours |
| The answer goes to the shard only while the same session holds the character there | ours: an answer about another session's save must not touch the player |

**HP, MP and progress in saves** (task 5.6). A snapshot is sent when the HP or MP differ from the ones the last
snapshot held (the stored ones at entry), or the progress (skills, quick bar, saved buffs) changed since it (a system
changed it through `Player::progress_mut`), or a saved buff runs (its time left shrinks: council P5B), as for items:
wherever the player stands, a base map or not; a failed save marks the progress changed again. A saved buff is kept in the world with the time it ends and saved with the time it
has left at the snapshot; an entry starts it again from that time. *Ours; plan phase 5, D97.*

**Gold and held answers in saves** (task 7.2, [`../economy/durability.md`](../economy/durability.md)). Gold changes only
through the gold path, each change a gold event that waits in the progress and is carried, keyed and dropped exactly
as item events (below); a takeover hands the older session's unstored ones over and they make the first save write. A
durable action's held answer gets a save of its own at once (forced, wherever the player stands) when the message that
held it is settled; it is released when a version at or above it is stored; a failure is told once and the save is
sent again every `[economy] durable_retry_ms` until stored. *Plan phase 7, D140, D141.*

**Companions in saves** (task 6.4, [`../companions/entities.md`](../companions/entities.md) §2). The records are
progress: a change through `Player::companions_mut` marks the progress changed, and every snapshot sent carries them
all (`CharacterSnapshot::mates`), written in the versioned save like the items (every row replaced; a stale save
writes none). The mates' cells are not saved. *Plan D117.*

**Levels, experience and gold** (task 5.8). The levels (`SaveSnapshot::levels`), the experience towards each next
level and the gold (`Earned` on the player's progress) are written to their columns (`level`, `job_level`,
`hero_level`, `level_xp`, `job_level_xp`, `hero_xp`, `gold`). The rewards system and the pickup change them through
`Player::progress_mut` (a level change goes with an experience change), so they are saved like the rest of the
progress. *Plan D97 ("experience and gold columns written").*

**Looks in saves** (`player.class`, `player.gender`, `player.hair_style`, `player.hair_color`). Every snapshot
carries the player's class, gender, hair style and hair colour (`SaveSnapshot::class`, `gender`, `hair_style`,
`hair_color`; `persistence::SavedLooks`), written with the core columns; a takeover enters with the handed-over
snapshot's. Each of these commands marks the progress changed, so it is saved as progress is (the class change also
resets the skills). *Ours; the commands plan "Saved changes" for the gender and hair.*

**Items in saves** (task 4.4, [`../items/instances.md`](../items/instances.md) §6). *Ours.*

- The shard saves a player when its position, items, tattoos or item events changed. **Only the position is gated
  by the map**: off a base map (or on no map) a snapshot holds the place of the last snapshot sent (the stored one
  at entry), and is still sent when the items, tattoos or events changed, so the periodic, channel-move and exit
  saves never drop what changed on a dungeon map; a save failure marks the items changed again so it is retried
  there too. *Council P4B, Y5; the reference server saves the inventory on leave wherever the player stands.*
  **Every snapshot holds every
  item**, never only the changed ones: the worker may write a newer snapshot instead of an older one (*superseded*),
  write a snapshot above a stale refusal, or hand a dropped one to a new session (§5), and whichever it writes must be
  the whole state.
- **Item events wait in the world until stored.** The first snapshot that carries an event gives it its key (that
  snapshot's version and its order there); every later snapshot carries it again under the same key. The shard drops
  the carried events only when it hears that the **newest snapshot it sent** is stored (`SaveDone` Ok for that
  version): any older one may have been superseded or failed. The store keeps one event per key (`item_events_key`),
  so an event written by two snapshots is stored once. A failed save leaves the events waiting and the player dirty;
  the next save carries them.
- A **takeover** hands the new session the older session's unstored items and events (below, "Entering with what was
  written"): the record carries the snapshot's items and its events with their keys, the events' times converted back
  to game time; with events handed over the new session saves at its first save even where it stands where the state
  put it.
- A character whose stored items do not restore (a place or a number twice, a place that does not exist) is refused
  at entry (a fault), never entered with fewer items.

**Which snapshot is written: the latest claim decides.** Every session that takes a character in the world *claims*
it with the worker (§5). The worker keeps the **latest claim** on the character after that session lets go (it left,
or its entry was refused), and remembers the last state it wrote (version and snapshot). Whether a snapshot is still
the newest state is decided from these, never from who holds the character at that moment: a claim ends (`release`) in
the same step that submits the final save, so "who holds it now" is no one exactly when the final save is decided.
The rule, applied when a snapshot is submitted, after each retry wait, when the store refuses it as stale, and again
after the stored version is read:

| Case | Verdict | Answer |
|---|---|---|
| A later session claimed the character since the snapshot's session did (whether it still holds it or let go again) | not written: it is older than the later session's state | *taken over*; no read of the row |
| The snapshot's session is the latest claim and a newer snapshot of it waits | not written: the newer one is written next | *superseded* |
| The snapshot's session is the latest claim (holding the character or let go: an ordinary leave) and nothing newer of it waits | the newest state there is: written | *durable* |
| …and the store refuses it as stale | a session that claimed the character before wrote a later version after this session's row was read: the worker reads the stored version again (`character_in_slot`), judges again, and writes the snapshot above it | *durable*, stored under the version above; the shard numbers its next saves above it |
| A submit of a session that is not the latest claim, or let go | not taken | *taken over* |

*Ours.* The races it settles: a session's final save refused as stale after its claim ended (it is written above,
not answered as stored); a takeover whose new session let go again before the old session's retry wait ended (the
old snapshot is still dropped); a takeover during the refresh read (dropped).

**Entering with what was written.** The lobby reads the character's row at `select`; an older session's save can land
between that read and `game_start`. The claim returns, besides the highest version the worker took (the new
session's save floor, §5), the newest state the worker knows when it is newer than the row the session read: the
older session's waiting snapshot the claim drops (§5), else the one it is writing (the store may hold it already: a
claim can fall between the store's commit and the worker's record of it), else the last state it wrote when its
version is above the row's. The first two are taken by order, not by version (a write renumbered above a refusal
carries a version unrelated to the session's own numbering), and are always newer than the row: every write of the
character goes through the worker, and the row holds at most the one being written. The character
enters with that state instead of the row (its placement and the stored progress a save writes back follow from it).
A written state also gives its version, so the character is clean when it stands where that state put it; a state
still being written or dropped keeps the version the session read and puts the save floor above it (the row is
behind), so the character is dirty and its session writes that state itself (the write in flight may fail, a dropped one never happens). *Ours; council round 3.* The worker remembers a character for **10 minutes**
(`SavePolicy::remember`) after its last session let go and its saves were answered, then forgets it: its memory is
bounded by the characters online and those that left within that time. *Ours.* A selection that waits longer than
that before `game_start` enters with the row it read; the store still holds the newer state, and the session's first
save is refused as stale and written above it (the rule above), so nothing newer is overwritten by an older version,
though the session plays from the older position.

The reference server saves differently but to the same effect: its channel hands every online character to its
database server every 15 s, which writes them every 60 s; a logout leaves groups, activities and the map, then saves
(reference server: character save system, character manager, character save on disconnect handler). Ours writes
directly, every `saves.interval_seconds` (content, 300 in the synthetic set), spread per player (runtime.md §6).

**Barriers** (task 8.2, D156; the rules in [`../economy/durability.md`](../economy/durability.md) §6). A joint save
of two characters (`SaveWorker::submit_joint`, from `Outbound::SaveJoint`) and a save with realm rows
(`SaveWorker::submit_with`, from `Outbound::SaveWith`) are barriers: one transaction for all their parts, written in the
order submitted, each occupying the slot of every character in it (a character's single saves wait behind its
barriers; a waiting older snapshot of the same session is superseded by its part, a newer one joins it). A barrier
whose write failed after the attempts is **parked**, each part answered failed: the next snapshot of one of its
characters joins it and writes it again, whole. A snapshot joins the character's *last* barrier, so every earlier
parked barrier of the character is unparked then too, as it is when a new barrier queues behind it: it is written
again first, with its own parts, and never blocks the ones behind it for good (review R1-2). A barrier with a character
the store no longer has (deleted) can never be written: it is dropped, its parts answered failed (the surviving
character saves alone from then on) and the realm told `Abandoned` (review R1-16). A claim never drops a barrier: its part is the newest state the claim
hands over. A barrier with realm rows tells the realm what became of it (`RealmSink`: `Stored`, `Failed`, or
`Abandoned` when its session no longer held the character). *Plan D156; ours: parked until a newer snapshot.*

## 5. Leaving the world, and a character taken over

| Rule | Source |
|---|---|
| When the connection of a session in the world ends, the lobby's `leave` reaches the shard (`Exit`); the shard saves, takes the player off its map and removes it (`Left { final_save }`). The lobby's `ExitCompletion` is completed once the final save is answered (durable or superseded: `complete`; taken over or failed: `complete_unsaved`, logged, the last changes are lost, §4), or at once when there was nothing to save. The lines the connection sent before it ended are handled before the exit (the shard drains the sealed inbound queue first), so the final save holds them. An exit completed as unsaved (a failed final save, a poisoned or gone shard, the stop's deadline) cancels a granted channel move: the target channel would load what was not stored (sessions.md §3.1) | plan D22 |
| The lobby bounds its wait (`timeouts.leave_seconds`, 30 s); a later completion changes nothing there | sessions.md §1 |
| **Takeover** (sessions open question 7). The session that holds a character *claims* it with the save worker. When a new session enters with a character an older session still holds after the lobby's wait lapsed (the account signed in again), the shard thread that takes the entry decides, when it takes it: **the older session is still in the world on another shard that runs** (that shard is busy, the older session's exit still in its inbox): its final state exists only there, so the entry is refused and takes nothing (the connection ends; the client signs in again once that shard handled the exit, and its final save is then handed over as below). **Otherwise** (the older session is on this shard, where its exit or a supersede is handled before the entry; its shard let go and its final save still waits or retries; or its shard no longer runs, poisoned, its state lost with the panic) the older session is superseded: if it still stands in the world on this shard it is removed at once (its output aborted, its inbound queue closed, its final save handed to the worker first), its waiting and later snapshots are dropped (*taken over*, §4: its exit completes as unsaved), the new session enters with the newest of those states and saves it itself (§4, "Entering with what was written": the dropped snapshot, else the one being written, ordered by when they were taken, since a write renumbered above a refusal carries a version unrelated to the session's numbering), and the new session's save versions start above the highest version the worker took for the character. A write of the old session already in flight may still land; it carries a lower version, so whichever order the two land in, the store's version rule keeps the newer state (plan §9). The takeover (the new presence, the supersede, the claim and with it the drop of the older session's waiting snapshot) is done by the shard thread when it takes the entry, not by the lobby's gate: an entry refused before that (a full inbox, the stop, a shard that a message ahead of it poisoned, §2, §6) takes nothing from the older session, whose final save is still written | ours: answers sessions open question 7 and open question 3 below; review of PR #5 (a busy shard) |
| The character enters with its stored version (0 still means never saved, so a new character whose first save is still in flight is placed as new) and, separately, the highest version the worker took as its save floor; the shard numbers its saves above both | ours |
| A character whose session let go and whose saves are all answered is forgotten by the worker after `SavePolicy::remember` (10 minutes, §4) | ours |

## 6. Faults outside system code

The shard contains panics of system code itself (runtime.md §6). A panic that escapes the shard core (the engine's own
code, the flush) **poisons that shard**: every connection of the shard ends at once (output aborted), every exit
completes without a save (the characters' unsaved changes are lost, logged at `error`), its channels refuse new
entries, and the thread waits only for the stop. The other shards and the lobby keep running. *Ours: answers runtime.md
open question 4; after an engine panic the shard's state cannot be trusted, and saving it could write a broken
state.* A poisoned shard is not restarted: its channels stay closed until the server restarts (*owner, 2026-12-04: no
automatic restart of a crashed shard for now*).

## 7. The stop

Order (plan 2.5): stop accepting, end the connections (each in-world session's exit reaches its shard), then `Shutdown`
to every shard (every character left is saved and removed), wait until every shard confirms it handed over its final
saves, wait until the save worker has written everything, end the shard threads, then close the database. One deadline,
taken when the stop starts, bounds every step; the shares are in [`sessions.md`](../connection/sessions.md) §7. Exits
still waiting for a save when a thread ends are completed with a warning (the deadline passed). `Runtime::shutdown`
reports shards late, whether the saves drained, and threads stuck; a thread that did not end is left (the process
exits anyway).

## 8. Tests

- `crates/runtime/tests`: the save worker (one write at a time, the newest waiting snapshot wins, retries, the permanent
  errors, a newer snapshot replacing one being retried, an owner's save refused as stale written over the older
  session's, a final save refused as stale after its session let go written above, a stale save after a later claim
  taken over without a read, a takeover during the refresh, the takeover in both landing orders and during a retry
  wait (also when the new session let go again), retries after an ordinary leave, a claim handed the state written
  after the row was read, a character forgotten once written); the clocks; the backoff. `crates/shard/tests/items.rs`
  (task 4.4): every save carries every item and the events until the newest is stored, a failed save carries them
  again; entry with stored items and handed-over events; an entry whose items do not restore is refused; item number
  blocks asked for below half, once. Barriers (task 8.2): a joint save written whole and answered per part, a failed
  one parked and written whole by a later snapshot of either character, a save with realm rows telling the realm
  (failed, then stored by the next snapshot), a barrier of a session that does not hold its character abandoned.
- `crates/testkit/tests/cases/world.rs`, over TCP on the memory backend and PostgreSQL, with a probe system for `at`
  and `c_map`: entering a map, packet lines in order (unknown and malformed lines counted), a periodic save on the
  manual clock, the final save before a new login of the account, a map winding down on the manual clock, a takeover
  while the final save hangs past the leave bound (no duplicate, the newer state stored, still placed as new), the stop
  saving everyone and a restart putting the character back, a leave waiting for a periodic save still in flight, an
  entry overtaken by the stop, a poisoned shard (sessions end, exits complete, entries refused, the stop not late), a
  save landing between `select` and `game_start` (the character enters where it put it), a takeover refused by a shard
  that a message ahead of the entry poisons (the older session's waiting final save is still written); and on the
  memory backend only, a last notice before a disconnect, the notice still sent when a keep-alive comes before the
  flush, wakes in inbox order, clock changes (freeze, advance, resume) in inbox order with the time never going back, a
  clock change answered only once a stalled shard ran it and a poisoned shard reported, a command answer held until its
  step's flush, a full inbox, an entry refused by a full inbox that leaves the older session's final save alone.
- `crates/server/tests/cases/live.rs` (live rung, [`sessions.md`](../connection/sessions.md) §9): the binary takes the
  headless client onto a map (`at`, `c_map`), stops on SIGTERM while the client is still in the world, so the save
  is the stop's (the log shows the stop's exit with a final save; the stop ends the connection; the database holds the
  place the client was shown, under a save version above 0: with the same seed a restart alone would place a new
  character on the same cell), and after a restart the character stands where it stood. It needs a system that fills the `at` and `c_map` slots (task 2.6's `presence`).

## 9. Open questions

1. **Commands on the shard.** `Runtime::command` and `Runtime::inspect` exist for task 2.10's front ends and the tests;
   their final shape (structured answers, realm-wide commands) is that task's.
2. **Messages per step.** 1024 is not measured; task 2.12's step histogram should check it against the 2 ms step
   budget.
3. *Settled (task 2.8):* **a takeover refused by a shard that poisons.** The takeover moved from the lobby's gate to
   the shard thread that takes the entry (§5), so an entry refused by a shard that a message ahead of it poisons
   takes nothing over, and the older session's waiting final save is still written (`cases/world.rs`,
   `a_takeover_refused_by_a_shard_that_poisons_leaves_the_older_save_alone`). The cost is one presence lock and one
   save worker lock on the shard thread per entry, which the gate took before.
4. **A barrier parked at the stop.** The stop waits for the worker to drain; a parked barrier is not being written, so
   the drain does not wait for it, and the final saves of the stop join it and write it (or fail with it, the database
   being down). Whether the stop should try a parked barrier once more on its own is open
   ([`../economy/durability.md`](../economy/durability.md) §7 Q4).
