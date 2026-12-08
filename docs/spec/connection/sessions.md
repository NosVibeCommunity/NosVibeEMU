# Sessions

A session is an account between its login and the end of its channel connection. This spec covers the session
registry, the channel handshake, connection limits and timeouts, shutdown, the server's configuration and the live
check. Code: `crates/lobby` (registry, handshake, flows; decision 0004), `crates/net` (listeners, connections, output
queues, rate limits, shutdown), `crates/server` (configuration, composition). The login is in [`login.md`](login.md),
the character screen in [`../characters/selection.md`](../characters/selection.md).

Sources as in [`login.md`](login.md): "reference server" (its session service, channel session and entry-point
handler), "game" (the client's behaviour, client notes), "ours" (a choice with its reason).

## 1. States

```text
  login ok           handshake ok                game_start              connection ends         final save
──────────► Issued ──────────────► ChoosingCharacter ──────────► InWorld ─────────────────► Leaving ───────────► (gone)
              │ expires, or a new                                   │ channel move granted          │ moving
              ▼ login replaces it                                   ▼                               ▼
            (gone)                                        InWorld (moving) ──► Leaving ──► Moving ──► ChoosingCharacter
                                                                                             DAC on the target channel
```

Plan §3's *authenticating* is the login and the handshake (no entry yet, or `Issued`). The registry (`lobby::Sessions`)
keeps one entry per account and one per key; every transition runs under one lock, so two logins or two handshakes at
once settle on one winner (tests: `testkit` `cases::concurrency`).

**Leaving** (decision D22). When the connection of a session in the world ends, the world hears a `WorldExit` with an
`ExitCompletion`; the session leaves its channel at once (its place is free) and stays `Leaving` until the world
completes the exit after the character's final save.

| Rule | Source |
|---|---|
| A session not in the world (handshake, character screen) ends with its connection | reference server: channel close disconnects the session |
| A session in the world is `Leaving` from the end of its connection until the world completes its exit (`ExitCompletion::complete`: the final save is durable, had nothing to store, or a newer save superseded it) | reference server: the disconnect saves the character before it tells its session service (save on disconnect); D22 |
| A final save that failed for good is completed as unsaved (`ExitCompletion::complete_unsaved`); a completion the world drops (a panic in `leave` before the save, a bug) counts as unsaved, with an error in the log. Either way the session ends, and a channel move granted is cancelled, logged as an error: the target channel would load what the save did not store | D22 (the move waits for the final save); ours |
| The wait for the world is bounded: **30 s** after the connection ended (`timeouts.leave_seconds`), the session counts as gone, and is forgotten then with an error in the log by the lobby's watch over leaving sessions (`Sessions::expire_leaving`: one task per lobby, waiting for the next bound only; the bounds are queued in deadline order, whatever order two connections that end at once take the lock in), also when no completion and no login comes; a later completion changes nothing, whether a login came in between or not (it carries the issuance, `Ticket`, and finds the wait lapsed: the session is forgotten, never revived as `Moving`) | ours (D22: "or a bounded wait passes, logged as an error") |
| A login of a `Leaving` account waits until the exit completes or the wait lapses, within the login's own deadline (no answer when that passes first), then goes on as usual | D22 |
| A login of an account in the world, `Leaving` or `Moving` is refused with `failc 4` | reference server: session creation fails in every state but the server list and disconnected (cross-channel authentication included) |

The world's side (the save, its retries, what happens to a character still held when the wait lapses) is the runtime's
([`../world/saves.md`](../world/saves.md) §4–5).

## 2. One session per account

| Rule | Source |
|---|---|
| A login starts a session in `Issued` with a new key, valid for **240 s** (`timeouts.session_key_seconds`) | reference server: session service (a session lives 4 minutes unless refreshed) |
| A login while the account's session is `Issued` replaces it: the old key stops working | reference server: session creation succeeds from the server-list state (the client went back to the server list) |
| A login while the account is on a channel (`ChoosingCharacter`, `InWorld`) is refused with `failc 4` | reference server: session creation fails in every other state |
| Each login is a new issuance (`lobby::Ticket`: the key and a number no other login gets); a handshake claims, and a connection ends, its own issuance only, so a key that came free (expired, replaced) and was issued again is never taken by a handshake that read the old session; a login that replaces a waiting session never gets that session's key | ours (the reference server's keys are never reused) |
| Keys are 31 random bits from the operating system, `1` to `2147483647` (the client reads the key as a signed 32-bit number, [`protocol.md`](protocol.md) §3.2), never two alike at once | ours: the reference server counts keys up from 2 by 2, so the next key is guessable, and the key is the first secret the handshake checks |
| The end of the channel connection ends the session; the account may sign in again at once | reference server: channel close disconnects the session |
| An account can be **held** (`Sessions::hold_account`) only while it has no session that has not lapsed (`Issued` included); while held, a login of it is refused as on a channel (`failc 4`). The server holds an account while `fixture.apply` rewrites its characters ([`../toolkit/commands.md`](../toolkit/commands.md) §10) | ours: council G2, a client that read the character list must not enter the world with a row the fixture replaces |

## 3. Channel handshake

The client connects to the channel of its choice and sends three lines in one write, each starting with its packet
number ([`protocol.md`](protocol.md) §3.3–3.4). The whole handshake must finish within **30 s** of the accept
(`timeouts.handshake_seconds`), authentication included: a password check or a storage query still running at the
deadline ends the connection, and the session is claimed only before it (ours). Keep-alives before the session line are skipped; the two lines after it are the account
and password lines whatever they hold, so an account or password `0` is not taken for a keep-alive (reference server:
channel session, which queues the two lines after the session line without looking at them).

| # | Step | On failure | Source |
|---|---|---|---|
| 1 | Line 1: the session key is its first word up to a `\`; the decoder switches to the key | close | reference server: channel session |
| 2 | A session waits in `Issued` with this key and has not expired; the codepage becomes its region's | close | reference server: entry point (session looked up, state server list, key equal) |
| 3 | Line 2: its first word (up to a space or `^`) equals the session's login name exactly (the rest of the line is ignored) | close | reference server: entry point; channel session (replaces `^` by a space first) |
| 4 | Line 3: its first word is the account's password; `thisisgfmode` is accepted instead only after a launcher login | close | reference server: entry point (password as SHA-512, or the launcher's placeholder at any time); ours: the placeholder only after `NoS0577`, else anyone holding a key would skip the password |
| 4a | Checking a password counts as a login attempt of the address | close | ours (rate limit, §6) |
| 5 | No maintenance, or the account is trial game master or above | close | reference server: entry point |
| 6 | The account is active | close | ours (status could change after the login) |
| 7 | No ban in force | close | reference server: entry point |
| 8 | The channel has room (sessions < `capacity`), or the account is moderator or above; the session moves to `ChoosingCharacter` on this channel | close | reference server: entry point (account limit per channel, moderators exempt) |

A failure closes the connection without an answer; the session stays `Issued` until it expires or a new login replaces
it, so a client refused by a full channel can try another (ours; the reference server ends the session with the
connection). Then the character list is sent ([`selection.md`](../characters/selection.md) §1).

From the claim on, the session ends with the connection however it ends: its close, an error, a panic in the character
screen or in the world's entry or exit, or the shutdown cancelling it (§7). The world hears a `WorldExit` exactly when
it took the character (its `enter` returned a `WorldLink`), with the link and an `ExitCompletion`; the session is then
`Leaving` (§1) until the world completes it. A session the world never took ends at once. A panic in `leave` is
contained, also while the connection unwinds from a panic of its own, and ends the session (the completion it held is
dropped: an unsaved exit, so a granted move is cancelled, §1) (`lobby::SessionGuard`; ours: the registry must never keep an account online that no connection or world
holds, or every later login of it gets `failc 4`, and a second panic during unwinding would abort the process).

### 3.1 Channel move: the cross-channel handshake

The world moves a session to another channel (a game master's `channel.move`, later the client's channel menu) by
granting it a cross-channel ticket (`SessionHandle::grant_channel_move`), sending `mz` with the target's address and
closing the connection. A `SessionHandle` is bound to the entry into the world it was handed with (`WorldEntry`): the
session key survives a move, so the handle of an earlier entry grants nothing once the session entered again (ours: a
late call through it must not move the session's next entry). An exit completed unsaved, or dropped, cancels the move
and ends the session (§1). When the world completed the exit (the save before `mz` and the final one are durable), the
session waits as `Moving` until the client connects to the target channel and sends its session key line, then, in
place of the account and password lines, one line:

```text
DAC <account> <slot> <region>
```

| Field | Type | Meaning |
|---|---|---|
| `account` | word | the account's login name |
| `slot` | `u8` | the slot of the character to enter with (`mz` tells the client) |
| `region` | `u8`, `0..=9` | the client's region from its command line; ignored |

Sources: game (the client's `DAC` sender writes the three fields; the region is its second command-line argument,
clamped to `0..=9`, else `0`: [`../world/packets.md`](../world/packets.md) §5); reference server (channel session and
its cross-server authentication packet read the account and the slot and ignore the rest). A second line is this one
when its first word is `DAC` and at least two more words follow, `^` read as a space, whatever follows them (reference
server: channel session, which takes such a line as cross-server authentication instead of waiting for a password
line).

| # | Step | On failure | Source |
|---|---|---|---|
| 1 | The key line finds a session that waits for a handshake (§3) or moves (`Moving`, or `InWorld` or `Leaving` with a move granted: the client reconnects as soon as it reads `mz`, which can be before its old connection's task has ended the session there); the codepage becomes its region's. The handshake keeps the move it found (`lobby::ChannelMove`: the issuance and the entry into the world that was granted the move) and waits for and claims that move only (steps 5 and 10): the key survives every move, so a handshake stalled during one move must not take a later move of the same session | close | reference server: channel session; ours: by key, as §3; bound to the move as handles are bound to their entry |
| 2 | The slot is a number | close | reference server: the line does not decode, nothing happens |
| 3 | The session moves (a session fresh from the login cannot use `DAC`) | `failc 6`, close | reference server: cross-server authentication (state must be cross-channel authentication, else "can't connect") |
| 4 | The account name equals the session's login name | `failc 6`, close | reference server: cross-server authentication finds the session by account name; ours: by key and name together |
| 5 | A session still `InWorld` with the move (its old connection has not ended yet) or `Leaving` with it (the world's final save) is waited for, within the handshake's 30 s (`Sessions::move_settled`, woken when the old connection ends and when the world completes). This wait and the lookups of steps 6–9 read the connection meanwhile (`ChannelConnection::wait_for`): a client that leaves ends the handshake there and claims nothing, so the move waits for its next connection. A client that fills the receive buffer (the 8 KiB frame limit) before `OK` ends the handshake there too (`net::WhenFull::End`): nothing more would be read, so its leaving could no longer be noticed, and a client has no business sending that much before its answer | close | D22; ours: the old connection's end and the client's reconnect race, and a client that gives up during a slow save reconnects |
| 6 | The account is found | `failc 2`, close | reference server: cross-server authentication (account load fails: unhandled error) |
| 7 | No maintenance, or the account is trial game master or above | `failc 3`, close | reference server: cross-server authentication |
| 8 | The account is active | close | ours, as §3 step 6 |
| 9 | No ban in force (a failed lookup answers `failc 2`) | `failc 7`, close | reference server: cross-server authentication |
| 10 | The move found at step 1 still waits (not taken, not a later move), is to this channel and its ticket has not expired; the session moves to `ChoosingCharacter` here, once. The channel's capacity is not checked | close | reference server: cross-channel connect (allowed channel), no account limit on that path |
| 11 | The slot holds the character that moved; the lookup reads the connection meanwhile (`ChannelConnection::wait_for`, within the handshake's 30 s), so a client that leaves, or fills the receive buffer as at step 5, ends it and the session at once | close | reference server: character pre-load (the character in the slot); ours: only the one that moved |
| 12 | `OK` (the character is selected), and nothing else: no character list follows (its `clist_end` would send the client back to the character screen); the client answers with `game_start` and enters the world as after `select` | | reference server: character pre-load answers `OK` only and waits for `game_start` |

The ticket lasts **240 s** from the world's completion (`session_key_lifetime`, as a new session key), then the session
is gone and the account may sign in again (reference server: a session lives 4 minutes unless refreshed). A failure from
step 10 on ends the session with the connection, as after any claim (§3); before it, the move still waits.

## 4. Packet numbers and keep-alives

| Rule | Source |
|---|---|
| Every client packet must start with a decimal `u16` number; one that does not closes the connection | reference server: channel session |
| The sequence is **not enforced**: a gap is logged at debug level | ours, settling protocol open question 6: the reference server's check never fires (it only parses the number), the cipher has no nonce, so a replayed packet is not stopped by a counter an attacker can read off the wire, and TCP already orders the stream |
| `"<n> 0"` is a keep-alive and is skipped everywhere | game: the client sends it every 10 s; reference server: channel session |
| After the handshake, **60 s** without any packet closes the connection (`timeouts.idle_seconds`) | ours: six missed keep-alives; the reference server has no idle timeout |
| On the character screen every wait for storage or a password check (the first list, a creation, a deletion, a selection) lasts at most the idle timeout from its start, keep-alives or not, and the connection is still read meanwhile: a client that leaves, the shutdown, or the deadline ends the connection at once and with it the session, so its channel place is free and the account signs in again at once (no `failc 4`). What the client sends meanwhile is kept and handled after (`net::ChannelConnection::wait_for`); once it fills the 8 KiB frame limit, reading pauses until the wait ends (`net::WhenFull::Pause`), still within the idle timeout | ours: the session is claimed before the first list, so a query that never answers must not hold it ([`selection.md`](../characters/selection.md) §1) |

## 5. Output and input limits

| Limit | Value | On breach | Source |
|---|---|---|---|
| One client packet | 8 KiB (`ConnectionSettings::frame_limit`) | close | game: the client's send buffer (client notes) |
| Output queued plus the batch being written, per connection | 256 KiB (`output_limit`) | close at once, also while a write waits on the socket (a slow reader); no packet is read after it, not even one already received | ours |
| One write to the socket | 10 s (`write_timeout`) | close | ours |
| Packet lines queued for the world, per session in the world: each line's bytes (decoded, UTF-8) plus 4 | 32 KiB (`limits.inbound_bytes`) | close (a flood) | ours (D30) |

The output queue (`net::Outbox`) is shared with the world after `game_start`: the world pushes packets, the
connection's writer task writes them. The exact bound: the bytes queued plus the bytes of the batch the writer is
writing never exceed `output_limit`; every push states the most bytes it writes and is refused before anything is
written (or allocated) when they would not fit. Only encoders whose output is bounded write into the queue's buffer:
the public pushes take encoded bytes (`Outbox::push`) or one channel packet's text (`Outbox::push_channel_packet`), never
a callback with the raw buffer. The queue has two buffers (the one filled, the one being written), each
with a capacity of at most `output_limit`, so a connection holds at most twice `output_limit` of buffers during a
burst. Between batches each keeps up to 4 KiB (`net::OUTPUT_WARM`), so steady traffic reuses them; a buffer grown past
that is given back at the first idle moment, and after 1 s without output (`net::OUTPUT_IDLE_RECLAIM`) each shrinks to
1 KiB (`net::OUTPUT_KEEP`).

The inbound queue (`lobby::inbound`, decision D30) is its mirror: once the world took the character (`WorldGate::enter`
answered a `WorldLink`), the connection appends every packet line it reads (the text after the packet number,
keep-alives aside: they stay in the lobby, §4) to one buffer; the world swaps it for its own already processed buffer
and reads the batch without the lock. Rules (ours, tests: `lobby` `cases::inbound`, `testkit` `cases::handover`):

- The world is woken only when the queue goes from empty to non-empty: one wake per burst.
- A line costs its bytes plus 4 (its end offset); a line that would take the queue past `limits.inbound` closes the
  queue and the connection (the client sends faster than the world reads), and the lines queued are dropped.
- Each batch holds at most `limits.inbound` bytes of buffers, text and line ends together (`InboundBatch::held`): each
  grows by doubling within what the other leaves, and a buffer reused from a burst of another shape (many empty lines,
  then long ones) gives back its spare capacity first. A session in the world holds at most two batches: twice the
  limit.
- A warm session allocates nothing per line: both buffers keep their capacity; once a burst is over, the buffer
  handed back shrinks to 1 KiB in all (`lobby::INBOUND_KEEP`: 768 bytes of text, 64 line ends). Text and line ends
  decide apart, each by what the batch just drained used of it: the text shrinks when that batch held at most 384
  bytes of text, the line ends when it held at most 32 lines. So repeated bursts of many short lines (100 lines of
  one byte) keep their line ends, and repeated bursts allocate nothing after the first.
- The world may close the queue (it dropped the session): the connection ends at its next packet, a keep-alive
  included (else a client sending only keep-alives would stay in a world that dropped it, and every login of the
  account would get `failc 4`), and the lines queued are dropped. The world ends a connection after sending what it has with `Outbox::close` (the channel move does).
- When the connection ends (its close, an error, the shutdown), its end of the queue *seals* it before the world hears
  the `WorldExit`: no line follows, but the lines already accepted are still drained (`InboundReceiver::is_sealed`).
  The world drains a sealed queue before it handles the exit and saves after it, so a last `walk` before a disconnect
  counts (ours: the client's last packets were accepted by the server; dropping them would save the cell before).

## 6. Rate limits

| Limit | Default | Where | Source |
|---|---|---|---|
| Connections open at once per address, login and channels together | 16 | `limits.connections_per_address` | ours |
| New connections per address | 20 in a row, then 1 per 500 ms | `limits.connection_burst`, `connection_refill_ms` | ours: replaces the reference server's spam protector (150 ms between connections, then a blacklist), which also catches players who reconnect quickly |
| Password and launcher-code attempts per address | 10 in a row, then 1 per 6 s | `limits.login_attempt_burst`, `login_attempt_refill_ms` | ours |

Addresses are counted per IPv4 address and per IPv6 `/64`; at most 65,536 addresses are tracked at once
(`net::MAX_TRACKED`), new ones are refused while the table is full of active ones. A full table is swept for
addresses whose bucket is full again when a new address comes; after a sweep that frees nothing, new addresses are
refused without a sweep for one refill period (a flood of new addresses must not walk 65,536 entries under the lock each
time).

## 7. Shutdown

On Ctrl-C or SIGTERM the server stops accepting and ends every connection (a session in the world sends its
`WorldExit`), then stops the world, which saves everyone, then closes the database. The whole stop takes at most
**10 s** (`timeouts.shutdown_seconds`), split as follows (`server::commands::run` and the binary's `main`,
`RunningLobby::stop`, `net::Shutdown::cancel`, `runtime::Runtime::shutdown`); one deadline, taken when the stop starts,
bounds every step:

| Share | What |
|---|---|
| 9/20 | connections end on their own: reads end at once, queued output is flushed; each in-world session's exit reaches its shard, which saves the character |
| 3/20 | connections still running (waiting on a query, a password hash, a write) are cancelled where they wait; their clean-up ends their sessions and tells the world |
| 1/5 | the world stops: every shard saves and removes the characters still in it, the save worker writes every save it holds, the shard threads end ([`../world/saves.md`](../world/saves.md) §7) |
| 1/5 | the database pool closes; it is abandoned if it does not close in time |
| what is left | the runtime is torn down (`Runtime::shutdown_timeout`): work still on its blocking pool, such as a password hash of a cancelled connection, is abandoned at the deadline instead of keeping the process alive |

The world's share comes after the connections' because their exits carry most of the final saves: by then the saves
run while the lobby still drains.

The only step that may run past the shutdown time is a **recording** (`../toolkit/recorder.md` §5): when the world's
share ends and a shard still has one running or being written, the world waits for those shards up to 60 s more
(`runtime::RECORDING_BUDGET`, logging that it waits and for how many); the database's fifth and the runtime's teardown
then come after it (the stop's end is the later of its start plus the shutdown time and the world's end plus a fifth).
A recording not written by then is lost and logged as an error (`Stopped::recordings_unfinished`). *Here: a
recording is asked for to keep what happened; a stop must not drop it silently.* Source: ours (plan 2.5: stop accepting, end connections, save everyone, stop shards,
close the database).

## 7a. Kicks and bans

- **Kick** (`$kick <player>`, `session.kick`, decision D176): the player's shard asks for its disconnect
  (`DisconnectReason::Kicked`); its connection closes after the step's flush and the character leaves the world as
  on any disconnect, with its final save (§1). The game master's answer leaves with that flush. A player on any
  channel: the command runs on every shard and the one holding the player answers. Nobody kicks a player of its own
  role or higher (its role in the world, checked on the player's shard with the caller's role, which every shard is
  given); the operator (MCP, `server control`) kicks anyone. *ref: `kick` disconnects the session, on any channel,
  whatever the role; here: through the normal leave, so nothing is lost; the roles as the ban's (owner default,
  council R1-2).*
- **Ban** (`$ban <player> <duration> <reason>`, `account.ban`): the ban is written first ([`../characters/data.md`](../characters/data.md)
  "Ban"), then **every session of the account** ends, not only the character named (`lobby::Sessions::end_account`,
  council R1-1): a key waiting for its handshake stops working; a session on the character screen or in the world, with
  any of its characters and on any shard, has its connection closed (its output queue, which the lobby registers at the
  claim: `Sessions::watch`), so a character in the world leaves with its final save as on any disconnect; a channel
  move granted, leaving or waiting on its target channel, is cancelled; a session ended so enters the world no more.
  Its next login is refused (`failc 7`, [`login.md`](login.md)), and so is a channel entry (§3) and a selection on
  the character screen (`select` checks the ban before `OK`: a session claimed between the handshake's check and the
  ban). *Here: the reference's `ban` kicks the named character's session; an account playing another character, or on
  the character screen, would stay.* A game master bans for at most 7 days (any length above zero), an administrator
  any length or `perm`; nobody bans an account of its own role or higher; the operator (MCP, `server control`) may do
  all. `$unban` lifts every ban in force or to come, with the reason and the lifter's name; `$bans` lists the history.
  *ref: `ban` takes at most 168 hours (a game master) and sets no minimum (council R1-13), saves the penalty and kicks;
  owner question 3 of `docs/plan/commands.md` for the lengths and roles.*
- **Role** (`$setrank <player> <role>`, `account.role`, administrators): a role below the caller's own, on an account
  below it; it applies from the account's next login (a `$kick` applies it at once). *ref: `setrank`; D176.*

## 8. Configuration

`server run --config <file>` (default `server.toml`) reads TOML (decision 0004, point 5).
`crates/server/dev.toml` is the development example. Unknown keys are refused.

| Key | Default | Meaning |
|---|---|---|
| `server.name` | (required) | the name in the server list; no `:`, `^` or control character (a line end would split the server list's frame); with the channels it must keep the server list within 8 KiB ([`login.md`](login.md) §5) |
| `server.log` | `info` | `error`, `warn`, `info`, `debug` or `trace`; logs go to standard error. `debug` adds each login line (its password hash or launcher code hidden). `trace` adds the wire log (target `wire`): the size of each read (not its bytes: the ciphers are fixed or have 256 keys, so raw bytes would give the secrets away); each client line after the handshake (during it only its number and length: its lines are the session key, the account and the password; a line that may carry a secret, `Char_DEL` (a password) and every command line `$<command> ...` (its arguments may hold one: `fixture.apply`), only its header and length, `packets::carries_secret`, council G3); each line sent on a channel, and the header of the login answer (the server list carries the session key) |
| `server.maintenance` | `false` | start in maintenance |
| `server.client_version` | absent (any) | the pinned client build ([`login.md`](login.md) §4) |
| `server.workers` | `4` | worker threads of the network runtime |
| `login.bind` | (required) | the login's address and port |
| `channels[].id`, `bind`, `public_address`, `capacity` | capacity `500` | each channel |
| `database.url`, `max_connections` | pool `8` | PostgreSQL; the environment variable `NOSVIBE_DATABASE_URL` overrides the URL; the pool needs at least 1 connection |
| `timeouts.*_seconds` | 30, 30, 60, 240, 10 | login, handshake, idle, session key, shutdown; each 1 to 86400 (one day) |
| `limits.*` | §6 | connection and attempt limits |
| `timeouts.leave_seconds` | 30 | how long a leaving session waits for the world's final save (§1); 1 to 86400 like the other timeouts |
| `limits.inbound_bytes` | 32768 | packet lines waiting for the world per session (§5); at least one longest packet as the queue counts it, its decoded UTF-8 text: up to three bytes per byte of the 8 KiB frame (a Windows-125x upper-half character is three bytes in UTF-8), so 3 × 8192 + 4 = 24580; at most 1 MiB |
| `characters.creation_cooldown_seconds`, `forbidden_names` | 1200, none | [`selection.md`](../characters/selection.md) §2 |
| `world.content`, `shards`, `seed`, `clock` | `content`, one shard per channel up to 2, a new seed, `real` | [`../world/saves.md`](../world/saves.md) §1; the world's game values (map idle time, save interval, safe place) are content, not keys here |
| `content.watch`, `watch_ms`, `retain`, `log` | off, 1000, 8, `content-changes.jsonl` | the content's live reload: [`../world/saves.md`](../world/saves.md) §1, [`../content/reload.md`](../content/reload.md) §8 |
| `server.mode`, `control.mcp_bind`, `control.token`, `control.max_connections` | `production`, MCP off, none, 8 | the commands and MCP: [`../toolkit/commands.md`](../toolkit/commands.md) §4, §12; `NOSVIBE_CONTROL_TOKEN` overrides the token |

At start the server loads the content (refusing to start with the problems found), registers the systems
and the world's commands (`game::builder`), applies the migrations not applied yet, starts the world, then the lobby. Operator commands: `server account create <name>
[--role player|moderator|trial-gm|gm|admin]` (password from standard input: piped as one line, or typed on the terminal
of standard input, whose echo and signal keys are turned off and line mode turned on (also on a terminal a program left
in character mode), a carriage return read as a line end (a terminal left raw sends one for Enter), *before* the prompt `password: ` is printed on standard error, all restored however the read ends; Ctrl-C ends the line and the command; Ctrl-D ends the command too, after some input as well (the line is refused, never read on: a second read would wait with echo off); a line over 1024 bytes is refused and its rest discarded from the terminal's input, so no shell runs it; outside Unix a terminal is refused),
`server token issue <name>` (prints a
launcher code), `server control [<command> [<json>]]` (runs a command on the running server through MCP,
[`../toolkit/commands.md`](../toolkit/commands.md) §5). `help` is a command only as the first word (`server account create help` creates the account `help`);
options may come anywhere before `--`, and every argument after `--` is a word, so a name starting with `-` is given as
`server account create -- -name`.

What an account may be called and its password follow from the handshake, which carries both as the first word of a
channel line (§3): a login name is 1 to 32 printable ASCII characters without spaces or `^` (`persistence::LoginName`,
also a `CHECK` of `accounts.login`); a password is 1 to **128** printable ASCII characters without spaces or `^`
(`lobby::rules::password_allowed`, `MAX_PASSWORD_LEN`; outside ASCII the client's codepage bytes and our digest of
the UTF-8 text would differ). The length bound is ours: the client sends the password in clear in the handshake (its
three lines in one write into its 8 KiB send buffer) and in `Char_DEL` (one packet within the 8 KiB frame limit, §5),
and packed a character takes at most two bytes, so the longest password keeps either packet under 300 bytes. The
reference server stores only a digest and sets no limit. `server account create` refuses a longer password. Ours: the
reference server leaves account creation to its web front.

## 9. Live check

The ladder's live rung runs the real binary against PostgreSQL with the headless client:

```text
cargo nextest run -p server --run-ignored only
```

It creates a scratch database, an account (`server account create`) and a launcher code (`server token issue`),
starts `server run` on the synthetic content, checks that an old client version is refused, signs in with the code,
enters the channel with the launcher placeholder, creates a character, selects it, sends `game_start`, checks that the
world logged the entry (`character entered the world`), that the character arrives on a map (`at` on map 1, then
`c_map`) and that the connection stays open. With the client still in the world it then stops the server with SIGTERM
(the stop's exit must log a final save before `world stopped`, the connection must end, and the process exit
cleanly), starts it again, enters again and checks that `at` names the same map and cell (the
stop saved the position). The map join needs a system that fills the `at` and `c_map` slots (task 2.6).

Against a server already running (for example with `dev.toml`):

```text
cargo run -p server -- account create alice --config crates/server/dev.toml      # type the password
cargo run -p server -- run --config crates/server/dev.toml
HEADLESS_SECRET=<password> cargo run -p testkit --bin headless -- --login 127.0.0.1:4000 --account alice --password
```

The headless client takes `--password` or `--code` (a launcher code from `server token issue`) without a value: the
secret is read from the `HEADLESS_SECRET` environment variable, or, when it is unset, from the first line of standard
input when that is piped (a terminal would show it as typed, so it is refused), never from the command line, where
every user of the machine can read it in the process list. An argument it does not understand, or one that is not
valid UTF-8, is reported by its position only, never printed (it may be a secret given by mistake).

What only the real client can check: that it accepts the `NsTeST` and `clist` lines as sent (field meanings marked
unknown in [`packets.md`](packets.md)), the code page of non-ASCII names and texts, the version text of the pinned
build ([`login.md`](login.md) open question 1), the launcher login end to end (it needs a program that serves the
client's sign-in pipe, [`login.md`](login.md) §3.2 and §7), the region check of the server
list, and that the entry sequence draws the character and the map ([`../world/entry.md`](../world/entry.md), task 2.6).

## 10. Open questions

1. **Session line extras.** The key is read up to the first `\`; what the client sends after it (if anything) is
   unknown and ignored (protocol open question 9).
2. **Account line extras.** Ignored, as in the reference server (packets open question 6).
3. **A failed handshake keeps the session.** Ours, so a full channel does not cost a new login. Confirm the client
   goes back to the channel list rather than to the login screen after a closed handshake.
4. **Idle timeout.** 60 s is our choice; does any client screen stop sending keep-alives (loading, minimised)?
5. **Sessions across processes.** The registry is in memory: one process holds the login and every channel (plan §1).
   Several processes would need a shared registry.
6. **Password field length.** The longest password the client's login form takes is not known; ours allows 128
   characters (§8). If the client takes fewer, the accounts with longer passwords cannot sign in and the limit should
   follow it. Only the real client shows it.
7. *Settled:* **Leave bound.** 30 s for the world's final save (§1) is ours; it covers a save with its retries
   (about 7 s of waits, [`../world/saves.md`](../world/saves.md) §4) on a healthy database. A final save lost when the
   database is down for more than about 7 s is accepted until Phase 5 (*owner, 2026-12-04*). When the bound
   lapses: the new session takes the character over, the old session's later saves are dropped and the new session's
   versions start above them; while the old session is still in the world on another shard that runs and has not
   handled its exit, the entry is refused instead, since the final state exists only there ([`../world/saves.md`](../world/saves.md) §5).
8. **Inbound limit.** 32 KiB of lines per session (§5) is ours. What the real client sends in its largest burst (after
   entering a map, while walking fast) is not measured yet; the live rung should check it stays far below.
9. **`failc` on a channel connection.** The reference server answers refused cross-channel handshakes with `failc`
   before closing (§3.1); whether the client shows the dialog there or just goes back to the server list is unknown.
10. **Cross-channel capacity.** As the reference server, a channel move ignores the target's capacity (§3.1 step 10):
    whoever grants the move decides. If the client's own channel menu turns out to use this path
    ([`../world/channels.md`](../world/channels.md) §4), the grant must check the target's load first.
11. **Cross-channel slot.** The reference server enters with whatever character is in the `DAC` slot; ours only with
    the one that moved (§3.1 step 11). The real client sends the slot `mz` gave it, so this should never refuse it.
12. **An account named `DAC`.** An account line whose first word is `DAC`, followed by two more words, is taken as
    a cross-channel line (as in the reference server). Login names cannot hold spaces or `^`, so this needs a client
    that sends extra words after the account name (open question 2).
13. *Settled:* `DAC` is defined in `packets` and listed in [`packets.md`](packets.md) §2.
14. *Settled:* **Kicking a higher role.** The reference's `kick` checks no role; ours follows the ban's rule: nobody
    kicks a player of its own role or higher, on any shard; the operator kicks anyone (§7a; owner default of
    `docs/plan/commands.md` question 3, council R1-2).
