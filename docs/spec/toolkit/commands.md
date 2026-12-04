# Commands and MCP

The operator's and the agents' commands, and their three front ends: MCP over HTTP, `server control`, and the `$` line
in game. Task 2.10. Code: `crates/control` (the command set, the front ends, the dispatch trait), `crates/game-api`
(what a shard command declares), `crates/runtime/src/commands` (the world's and the host's commands, the dispatch),
`crates/server/src/admin.rs` and `logs.rs` (the server's commands, the start).

Sources are named per rule: **plan** (`docs/plan/phase-2.md`, task 2.10 and decision number), **reference server** (the
working server the owner provides; handler named in prose), **MCP** (the Model Context Protocol specification,
revision 2025-11-25: base protocol, lifecycle, transports, tools), **here** (a choice made in this task, with its
reason).

## 1. Who owns a command

| Owner | Commands | Runs on | Source |
|---|---|---|---|
| a system, or `runtime` for the world's | registered in `game-api`'s registry with `Registrar::command` | the shard threads (`Reach`, §3) | plan 2.10: each command in the crate that owns its state |
| `runtime` (host commands) | `sessions.list`, `map.inspect`, `packets.capture`, `packets.inject`, `wait.packet`, `time.freeze`, `time.advance` | the network runtime, with tasks on the shard threads | plan 2.10; here: their state (sessions, captures, the clock) is the host's, outside the shards' worlds |
| `server` | `content.status`, `fixture.apply`, `wait.log` | the network runtime | plan 2.10; here: the content, the accounts and the log are the server's |

The world's commands (`players.list`, `player.inspect`, `player.teleport`, `maps.list`) are shard commands written
in `runtime` (`register_world_commands`, registered as `world-commands`); the server adds them to `game`'s systems
(`game::builder`). *Here: they read every system's players and instances, which no single system owns; `game` may not
depend on `runtime`.*

`control` gathers them into one set ([`Commands`]) built at start: the shard commands from the registry, then each
owner's host commands. A name or alias given twice is a start error. *Here.*

`runtime` also registers `metrics`, `metrics.reset`, `memory` (`budgets.md` §6, §7) and `record.start`, `record.stop`
(`recorder.md` §5): their state is the host's (the shard threads' step times, the allocator, the recorders). *Task
2.12.*

Not built yet, and not stubbed: `chat.shout`, `channel.move` (tasks 2.8, 2.9). Each registers in the crate that owns
its state, like the others. *Plan 2.10.*

## 2. A command's declaration

- **Name**: dotted, lowercase: a letter first, then letters, digits, `.` and `_` (`game_api::is_command_name`).
  **Aliases**: names the `$` line also takes (`tp`, `players`). MCP and `server control` take the name or the **tool
  name**, the name with `.` replaced by `_` (`players_list`), not the aliases. *Plan D23: some MCP clients refuse
  dots in tool names. Here: one name per command over MCP keeps tool lists unambiguous.*
- **Parameters**, in order, each with a name, a kind and whether it is required: `Integer`, `Word` (one word without
  `^` or `=`), `Choice` (one of listed words), `Player` (a character's name), `Text` and `Json` (the rest of the line;
  only last). A required parameter after an optional one is refused at registration. *Here: the `$` line places words
  by position; these two rules keep that unambiguous.*
- **Access**: the least role (`player`, `moderator`, `trial-gm`, `gm`, `admin`) and whether the command
  changes state. **Availability** (host commands): always, or development only (§4).
- **Reach** (shard commands): `Every` (every shard answers a JSON list; the lists are joined in shard order; any
  shard's error is the answer) or `Find` (the first shard that answers `Ok` wins; else the first error that is not
  `NotFound`; else `NotFound`). *Here: a player is on one shard; a list is the sum of the shards'.*

Arguments reach a handler in one keyed form, whatever the front end: `name=value` words separated by one space, then,
for a `Text` or `Json` parameter, a line break and `name=value` with the rest (`game_api::Args`). Every answer is one
JSON value as text; an error is a `CommandError` (`Usage`, `NotFound`, `Refused`, `Failed`). *Here: one parser per
command, and answers an agent reads without guessing a format (`runtime.md` open question 2, settled).*

## 3. Dispatch

`control::Dispatch` is the trait `runtime` implements: `every_shard(name, args, caller)` sends the command to every
shard at once and gathers the answers in shard order; `control::join` merges them by the command's reach (§2). A
shard whose inbox is full answers `Busy` ("try again"); a stopped one `Gone`. For a player's `$` line, the player's
own shard runs the command as the player (`CommandCaller::Session`), the others as the operator: the front end already
checked the role. *Plan 2.10: "to the shard that owns the target, or realm-wide"; here: `Find` sends to every shard
because only the shards know where a player is, and a shard answers `NotFound` in microseconds.*

Host commands run on the network runtime and reach shard threads with tasks (`Hub::ask`) that run between two inbox
messages, with the host (`runtime`'s sessions, queues and captures). *Here.*

## 4. Modes, and MCP in production

`server.mode` is `production` (the default) or `development`.

| | development | production |
|---|---|---|
| development-only commands (`fixture.apply`, `packets.inject`, `time.freeze`, `time.advance`) | registered | not registered: no front end knows them |
| MCP, `server control` | every command | every command but the development-only ones (decision D32) |
| `$` line | every command the caller's role allows | the same, without the development-only ones |

MCP is off unless `control.mcp_bind` is set; a non-loopback address is refused when the configuration is read, and
again when MCP starts (`control::http::start`); a server asked to serve MCP without a token does not start. *Plan
2.10; owner decision D32 (2026-12-04): MCP may run in production. The development-only commands stay out of
production: they are test tools (fixtures, injected packets, a frozen clock) that would bend a live world.*

## 5. MCP

JSON-RPC 2.0 over the Streamable HTTP transport, JSON answers only (no event streams). *Plan D23; MCP, transports.*

- One endpoint, `POST /mcp`. Another path: 404. Another method (`GET` opens an event stream in MCP): 405 with
  `Allow: POST`. *MCP, transports: a server without a stream answers GET with 405.*
- `Authorization: Bearer <token>`, compared in constant time; missing or wrong: 401 with `WWW-Authenticate: Bearer`.
  The token is 32 to 256 printable ASCII characters, from `control.token` or `NOSVIBE_CONTROL_TOKEN`. *Plan 2.10; here:
  a local guess costs nothing, so the token must be long; the head is bounded.*
- An `Origin` that is not this machine (`localhost`, `127.0.0.1`, `[::1]`, any port): 403. *MCP, transports: servers
  must validate `Origin` against DNS rebinding.*
- `MCP-Protocol-Version`, when sent, must be one this server speaks (`2025-11-25`, `2025-06-18`, `2025-03-26`): else
  400. `initialize` answers the version the client asked for when known, else the newest. *MCP, lifecycle and
  transports.*
- The body: `Content-Type: application/json` (else 415), a `Content-Length` (else 411; `Transfer-Encoding`: 501) of at
  most 256 KiB (else 413). The head: at most 8 KiB and 32 headers (else 431). `Expect: 100-continue` is answered.
  Connections are kept alive. *Here: the requests are small; refusing chunked bodies keeps the reader simple.*
- At most `control.max_connections` connections (default 8, 1 to 64); one more is closed at once. A request must
  arrive within 10 s; an idle connection closes after 60 s. *Here: a few operators and agents on the machine.*
- Methods: `initialize`, `ping`, `tools/list`, `tools/call`. A notification or a client's response: 202, no body.
  A batch (an array): -32600 (batches left the protocol in 2025-06-18). Not JSON: -32700. Unknown method: -32601. An
  unknown tool or arguments that do not fit: -32602. A command's error: a result with `isError: true` and the message
  as text. *MCP, base protocol and tools.*
- `tools/list`: per command its tool name, its dotted name as `title`, its summary as `description`, an `inputSchema`
  (JSON Schema, an object with the parameters, `additionalProperties: false`) and `annotations.readOnlyHint`. One
  page; no `listChanged`. *MCP, tools.*

`server control [<command> [<json>]] [--config <file>]` is an MCP client of the running server: it reads the endpoint
and the token from the configuration (the token variable overrides), calls the command with the JSON object as its
arguments and prints the answer; a command error goes to standard error and the exit status is 1. Without a command it
lists the commands. It waits up to 75 s (the longest `wait.*` wait and some). *Plan 2.10.*

## 6. The `$` line

- A line from the client whose first word starts with `$` (and is longer than it) is a command, never a packet:
  `runtime` takes it out of the session's inbound queue before the shard reads the batch and hands it to `control`.
  *Reference server: the channel session routes such lines to its command handler.*
- Words are placed on the parameters by position: each word goes to the next parameter whose kind takes it, skipping
  optional parameters that do not (`$tp 1 3 1` is map 1, x 3, y 1); `name=value` names one. A `Player` parameter left
  out is the caller (`$tp 1 3 1` moves the caller). `^` stands for a space in `Text`. *Reference server: its teleport
  module's `$tp <map> [<x> <y>]` moves the caller; here: positional placement for the same lines.*
- A player below the command's role gets **nothing**; an unknown command gets a red line. *Reference server: the
  command handler's failed role check sends nothing, so a player does not learn which commands exist.*
- The answer comes back as `say 1 <character> <colour> <text>` lines to the caller only: colour 12 (green) for an
  answer, 11 (red) for an error, `<command>: ` before the error. Long answers are cut into lines of 120 characters, at
  most 20 lines, the last saying how much was left out. *Reference server: the command handler answers in the chat,
  green for success, red for failure; here: the line width and count.*
- At most 64 `$` lines wait for the front end and 16 run at once; beyond, "try again". *Here.*
- `%` (the reference server's second prefix) is not taken yet: open question 2.

## 7. The commands

Role: least role. **W**: changes state. **Dev**: development only.

| Command (aliases) | Parameters | Role | W | Dev | Answer |
|---|---|---|---|---|---|
| `sessions.list` (`sessions`) | | gm | | | the sessions the world holds, by shard: session, shard, account, character, name, channel, role, `in_world` or `leaving` (with the final save it waits for), the save state, bytes queued for the client, whether captured |
| `players.list` (`players`) | | gm | | | every player: character, name, account, session, channel, map, x, y, level, class, role |
| `player.inspect` (`inspect`) | `player` | gm | | | one player: the above, points, speed, direction, flags, the last walk, when it changed map, the save state |
| `player.teleport` (`teleport`, `tp`) | `map` [`x` `y`] [`player`] | gm | W | | where it went. On its map: it stands on the cell at once, its last walk forgotten, and the map sees `tp` (*reference server: teleport on a map broadcasts `tp`*). Another map: the engine's map change (`entry.md`), which picks a random walkable cell when none is given. The cell must be walkable; `x` without `y` is a usage error |
| `player.invisible` (`invisible`) | [`state`: `on`, `off`] [`player`] | gm | W | | the game master and whether it is invisible now (`visibility.md` §4); without `state`, the other; a player who is not a game master is refused. Registered by `presence` |
| `maps.list` (`maps`) | [`map`] | gm | | | the open map instances: map, channel, instance, players, active or warm (and since when) |
| `map.inspect` | `map` | gm | | | the content's map (client map, name ID, music, base flag, size, walkable cells, portals with destination and type code) and its open instances |
| `packets.capture` (`capture`) | `player` [`action`: `start`, `read`, `stop`] [`after`] | admin | | | §8 |
| `packets.inject` (`inject`) | `player` `direction` (`in`, `out`) `line` | admin | W | Dev | `in`: handled as if the client sent it, after its queued lines (a `$` line included); `out`: sent to the client as is |
| `wait.packet` | `player` `header` [`timeout_ms`] [`after`] | admin | | | §8 |
| `time.freeze` | [`state`: `on`, `off`] | admin | W | Dev | §9 |
| `time.advance` | `ms` | admin | W | Dev | §9 |
| `metrics` | | gm | | | each shard thread since its start or the last reset: step times (count, min, p50, p90, p99, p99.9, max, mean, ns), inbox messages, the busiest step, the shard's counters (all as of the end of the last completed step), players, instances, pending timers (`budgets.md` §7) |
| `metrics.reset` | | admin | W | | starts the step times and message counts again |
| `memory` | | gm | | | resident size, the allocator's bytes per thread role, the content's grid bytes, each shard's world estimators (`budgets.md` §6, §7) |
| `record.start` | [`channel`] | admin | W | | starts the recorder of every shard, or of the channel's (`recorder.md` §5) |
| `record.stop` | [`channel`] | admin | W | | stops them and writes each recording to a file; answers per shard its file, or the error (the recording is then kept for the next `record.stop`) |
| `content.status` | | gm | | | the content's version, folder, maps, portals and grid bytes; `reload: none` until live reload (Phase 3) |
| `fixture.apply` | `fixture` (JSON) | admin | W | Dev | §10 |
| `wait.log` | `text` [`timeout_ms`] [`after`] | admin | | | §11 |

Names are found without regard to case (*`persistence`: names are unique without case*). *Roles: here; reading the
world is a game master's work, packets, the log and fixtures an administrator's.*

## 8. Packet captures

- `packets.capture start` keeps a capture of the player's session on its shard thread: every line it sends (as read,
  before the `$` diversion) and is sent, as text, each with a number from 1 and its direction. *Here.*
- A capture keeps the last 1024 lines and at most 256 KiB of text; older lines are dropped. `read` answers the lines
  above `after` (default 0) and the last number, so a reader misses nothing between two reads unless more than the
  buffer came. `stop` drops it. It ends with the session. *Here: bounded buffers (`AGENTS.md`).*
- Output is read back from the bytes flushed to the connection, so it is exactly what the client gets, in order; a
  session without a capture costs nothing. *Here.*
- `wait.packet` answers the first line **sent to** the player with this header above `after`; without `after`, above
  the last line captured when the wait starts (only packets from now on). It starts a capture when none runs. Timeout
  default 5000 ms, at most 60000; at most 16 waits per capture. *Here: a test step waits for a known answer without
  polling.*

## 9. The clock

The world's clock is `real` or `manual` (`world.clock`, `saves.md` §1). `time.freeze` stops a running clock at the
time it shows (it becomes manual); `time.freeze off` lets it run on from there. `time.advance <ms>` moves a frozen
clock (0 to 86 400 000 ms) and answers once every shard has run what became due (timers, saves, map wind-downs): every
shard is woken and the answer waits for an empty task on each. A running clock is refused ("freeze it first"). The
clock never goes back. *Plan 2.10 ("time.freeze, time.advance (dev clock)"); here: the barrier makes the next command
see the advanced world.*

## 10. Fixtures

`fixture.apply` puts an account and its characters in a known state, for tests and agents:

```json
{"account": "tester", "password": "secret", "role": "gm",
 "characters": [{"slot": 0, "name": "Tester", "class": "adventurer", "gender": 0,
                 "level": 1, "job_level": 1, "map": 1, "x": 12, "y": 6}]}
```

- The account is created when absent, with the password (required then; the client's password rules,
  `sessions.md` §8) and the role (default `player`). An existing account keeps its password; a role given that differs
  from its role is refused. *Here: there is no repository call to change either.*
- Each listed slot is emptied (the soft delete of the character screen) and a new character created: `adventurer`
  (default) or `martial_artist` with their starting values (`persistence::StartingValues`), then the given level and
  job level (at least 1), on the given walkable cell, or the content's start without one. It is saved once (version 1)
  so the world puts it where the fixture says, not on the start of a new character. *Here.*
- Refused while a character of the account is in the world, before anything is written; checked: the account name,
  slots (distinct, below the slot count), names, class, gender, map and cell. Unknown keys are refused. At most 16 KiB.
- The fixture is never logged (it carries a password): the front ends log the command's name and caller, never its
  arguments. *Here.*

## 11. The log

`server run` keeps the log's last 1024 lines (at most 256 KiB, each cut at 4 KiB) with numbers, as printed: level,
target, the message, then the fields as `name=value`. `wait.log <text>` answers the first line above `after` that holds
`text` (one word); without `after`, only a line printed from now on. Timeout default 5000 ms, at most 60000; at most
16 waits at once. *Here: an agent waits for the server to log an event without reading its standard error.*

## 12. Configuration

| Key | Default | Meaning |
|---|---|---|
| `server.mode` | `production` | §4 |
| `control.mcp_bind` | absent: MCP off | MCP's address; loopback only |
| `control.token` | absent | MCP's token; `NOSVIBE_CONTROL_TOKEN` overrides it; required when MCP is on |
| `control.max_connections` | 8 | 1 to 64 |

## 13. Open questions

1. *Settled (owner, D32, 2026-12-04):* **MCP may run in production**, with every command but the development-only
   ones; off unless configured, loopback only, with a token (§4).
2. The reference server also routes lines starting with `%` to its command handler. What the client sends with `%`,
   and whether players' lines with it must stay chat, is not settled; only `$` is taken.
3. The roles of each command (§7) are ours; the reference server's command modules carry their own role per command,
   to be compared when its game master commands are ported.
4. The `$` answer's colours are the reference server's; the chat line width (120) and count (20) are ours, to be
   checked with the real client.

[`Commands`]: ../../../crates/control/src/command.rs
