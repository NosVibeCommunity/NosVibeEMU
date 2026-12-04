# Channels: moving a player to another channel

How the world moves a player from its channel to another of the same realm, and what the client then does. Code:
`crates/systems/portals` (`commands`: `channel.move`), `crates/shard` (`Request::MoveChannel`, the save before it),
`crates/runtime` (`host`: carrying the move out; `Runtime::publish_channels`), `crates/lobby` (the cross-channel
ticket and `DAC`). The handshake on the target channel is [`../connection/sessions.md`](../connection/sessions.md)
§3.1; `mz`, `it` and `DAC` are in [`packets.md`](packets.md) §5; saves are [`saves.md`](saves.md).

Sources are named per rule: **reference server** (the working server the owner provides; handler named in prose),
**game** (the client), **plan** (`docs/plan/phase-2.md`), **ours** (a choice made in this task, with its reason).

## 1. The flow

1. Something in the world asks for the move: `ctx.request(Request::MoveChannel { player, channel })`. In this phase
   only the `channel.move` command does (§3).
2. The engine saves the player at once if it changed since its last save; otherwise the move waits for the newest of
   its saves still unanswered, if any (`Outbound::ChannelMove { after_save }`). *Plan D22: the target channel must
   load what the world stored.*
3. The host waits until a save at or above that version is **durable**: then the move goes on. *Superseded* (a newer
   save of the same session replaced it before it was written; the worker answers that at once, before the newer one
   is written) is no answer for the move: it waits on, for the newest save sent then, which holds the state too and
   may still fail. *Taken over* or *failed*: the move is cancelled, the player stays (logged). *Ours:
   [`saves.md`](saves.md) §4, a save that is not written never lets a move go on (council B R1: a move granted on a
   superseded save whose newer save then failed sent the client away with a ticket for a state never stored).*
4. The host checks the target: a shard of this runtime owns it and still takes characters, and its address is
   published (§2). Otherwise the move is cancelled, the player stays (logged). *Ours.*
5. The lobby grants the session a **cross-channel ticket** for the target (`SessionHandle::grant_channel_move`); a
   session no longer in the world in that entry, already moving, or on that channel already refuses it, and the move
   is cancelled. *Reference server: channel change event (activates cross-channel authentication first and stops when
   it fails).*
6. After the step's output (what the step wrote to the player reaches it first), the host sends
   `mz <address> <port> <slot>` (the target's address, the character's slot) and `it 3`, then closes the connection
   both ways, as for a disconnect ([`saves.md`](saves.md) §3). `mz` and `it` go through the same path as the host's
   other packets, so a packet capture and `wait.packet` see them ([`../toolkit/commands.md`](../toolkit/commands.md)
   §8). A command's answer (MCP, `server control`) is released only after them (`commands.md` §3). A move asked for
   by the player's own `$` line (`$channel.move 2`, or with its own name) waits for that one line's chat answer: the
   shard numbers each `$` line it hands to the command front end, the command runs on the player's shard with that
   number, and the move goes after the flush that writes that line's answer, so the game master reads it before `mz`
   (inbound lines are no longer read meanwhile). Nothing else waits for the move, and the move waits for nothing else:
   the shards' command answers are never held for it (the line's answer needs every shard's answer: holding one
   could make two moves wait for each other, council B S1), and the player's other `$` lines are not waited for (one
   may wait for a front-end slot, or for a packet, for up to a minute); their answers, coming after the connection
   closed, are dropped (an injected line's completion says unanswered). A move asked for by anyone else (an operator,
   another player's line) waits for no line. *Reference server: channel change event (`mz`, then `it`, then a forced
   disconnect); its command handler answers before the event runs. Ours for the order of the answers (council B R6,
   S1).*
7. The connection's end reaches the shard as an exit: the player leaves its map (`out` to the others), its final save
   (nothing new, unless it changed after step 2) is written, and the exit completes. An exit completed *unsaved*
   cancels the ticket and ends the session ([`sessions.md`](../connection/sessions.md) §1).
8. The client connects to the target channel and sends its session key, then `DAC <account> <slot> <region>`; the
   target takes the session there (`OK`), and `game_start` enters the world on the target channel's shard, where the
   save put the character. *Game: the client's `mz`, `it` and reconnect; reference server: cross-channel
   authentication; [`sessions.md`](../connection/sessions.md) §3.1.*

The reference server saves on the disconnect, after `mz`; ours saves before it and waits (step 2–3), so the target
never loads an older state. The move answers its caller before it is carried out: the command's answer says the move
was asked for, not that it happened (open question 2).

## 2. What the host checks

| Rule | Source |
|---|---|
| The address in `mz` is the one the lobby lists for the channel (its public IPv4 address) with the port it bound. `Runtime::publish_channels` records them once the lobby listens (the server does it at start, the test harness too); a channel with no published address, or an IPv6 one, takes no move | ours: the world does not know the listeners otherwise |
| A port above `32767` is published with a warning at start: the client keeps the port as a signed 16-bit number and could not follow the move. Configure channel ports at or below `32767` ([`packets.md`](packets.md) open question 13) | game: the `mz` handler; ours for the warning |
| The target's shard must be running (not stopped, not poisoned) when the save is answered | ours |
| A second move asked for while one waits for its save, or for a session that is leaving, is dropped (logged) | ours |
| The target's capacity is not checked: a move ignores the target's load, as the reference server does ([`sessions.md`](../connection/sessions.md) open question 10) | reference server: cross-channel connect |
| `it` is always `3` (to Port Alveus), as the reference server sends for every channel change; the client's own default is `2` ([`packets.md`](packets.md) open question 8) | reference server: channel change command |

## 3. `channel.move`

`channel.move <channel> [<player>]`: declared parameters, so MCP, `server control` and the `$` line all take it
([`../toolkit/commands.md`](../toolkit/commands.md) §2, §7); reach `Find`. Answered with one JSON object:
`{"player":"<name>","character":<id>,"channel":<id>}`.

| Rule | Source |
|---|---|
| Game masters and above; it changes state. In game, `player` left out is the caller (`$channel.move 2`); over MCP and `server control` it is required | owner, 2026-12-04 (plan 2.8); the reference server's channel change command is an administrator's |
| `player` is a character's name, matched without case; checked first, so a shard without the player answers `NotFound` whatever the other arguments (`Reach::Find`) | ours, as `player.teleport` |
| Refused: the player's own channel (`Refused("the player is on that channel already")`), a player on no map (`Refused("the player stands on no map")`). `NotFound("player")`; `Usage("channel.move <channel> [<player>]")` for a missing or unreadable channel (above 255 included) | ours |
| Whether the channel exists and takes players is the host's (§2): the system does not know the realm. A move to a channel the host refuses is answered, then cancelled with a warning in the log | ours (open question 2) |

## 4. The client's own channel menu

The client has a channel menu in game. What it sends is **not known here**: the reference server has no handler for
a client-initiated channel change (its client-side `mz` packet class exists, with no handler; its channel change
event is raised only by an administrator command and by its Act 4 travel: going there, coming back, and a character
loaded on an Act 4 map), so it expects nothing from that menu. The live check is
the owner's (open question 1): with the real client on a dev server, open the menu, pick another channel and record
the line it sends (the wire log at `trace`, target `wire`). If the menu sends a packet, a handler for it raises
`Request::MoveChannel` like `channel.move` and must then check the target's capacity
([`sessions.md`](../connection/sessions.md) open question 10). If the menu goes back to the server list instead, no
handler is needed.

## 5. Tests

- `crates/systems/portals/tests` (simulator): `channel.move` sends the walk's save and asks the host for the move;
  its refusals.
- `crates/testkit/tests/cases/channel_move.rs` (over TCP, the game's systems and the real runtime, memory and
  PostgreSQL): a move saves the player (stored at the place a teleport put it), the client gets `mz` with channel 2's
  address and slot `0`, then `it 3`, then the end of the connection; it enters channel 2 with `DAC` and stands where
  the save put it; a move to a channel no shard owns is refused and the player stays; a save that is refused cancels
  the move (no `mz`, the player stays, dirty again); a save replaced by a newer one before it was written makes the
  move wait for the newer one, which granted sends `mz` (the target loads its state) and refused cancels the move.
- `crates/testkit/tests/cases/commands.rs`: a move with no save to wait for is seen by `wait.packet` (`it`) before
  `channel.move` answers; a game master's own `$channel.move 2` reads its chat answer, then `mz` and `it`, then the
  connection ends; game masters on two shards moving each to the other's channel at once both move; a move goes
  while its player's next line waits for a front-end slot behind other waits, and while its player's own
  `$wait.packet` runs, which holds no other command's answer either (council B S1).
- `crates/testkit/tests/cases/handover.rs`: the lobby's side (ticket, `DAC`, the races).
- `crates/testkit/tests/cases/replay.rs`: a recording with a channel move (and walks, a portal) replays
  ([`../toolkit/recorder.md`](../toolkit/recorder.md)).
- `crates/testkit/tests/cases/sim.rs`: the simulator carries a move out as the host does (`mz`, `it`, the end of the
  connection after the save), and cancels it when the save is refused or no shard owns the channel.
- Scenarios, in both modes (`scenarios/world/`): `channel_move` (the save, `mz` and `it`, the old channel's `out`,
  the client following with `DAC` and standing where the save put it), `channel_move_in_game` (`$channel.move 2`
  for a game master, nothing for a player), `channel_move_refused` (the own channel; a channel no shard owns).

## 6. Open questions

1. *Settled (owner's play test, 2026-12-04):* **The client's channel menu** (§4). Changing channel from the client's
   menu goes back to the login screen's channel list; the player picks a channel and enters it as at login. It works
   as it is; nothing to add.
2. **The answer before the outcome.** `channel.move` answers when the move is asked for; a cancelled move (a save not
   written, a target refused) is only in the log. A command that waits for the outcome needs the host to answer it
   later (task 2.10's front ends could poll the session).
3. **Moves between realms or to Act 4.** Out of scope: every channel of this server is one realm. The reference
   server's Act 4 travel (`it 1`/`it 2`, its own channel type) is custom to its Act 4 and not copied (D31).
