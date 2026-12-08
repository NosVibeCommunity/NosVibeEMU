# Commands and MCP

The operator's and the agents' commands, and their three front ends: MCP over HTTP, `server control`, and the `$` line
in game. Task 2.10. Code: `crates/control` (the command set, the front ends, the dispatch trait), `crates/game-api`
(what a shard command declares), `crates/runtime/src/commands` (the world's and the host's commands, the dispatch),
`crates/runtime/src/content` (the content commands, task 3.5), `crates/server/src/admin.rs` and `logs.rs` (the server's commands, the start).

Sources are named per rule: **plan** (`docs/plan/phase-2.md`, task 2.10 and decision number), **reference server** (the
working server the owner provides; handler named in prose), **MCP** (the Model Context Protocol specification,
revision 2025-11-25: base protocol, lifecycle, transports, tools), **here** (a choice made in this task, with its
reason).

## 1. Who owns a command

| Owner | Commands | Runs on | Source |
|---|---|---|---|
| a system, or `runtime` for the world's | registered in `game-api`'s registry with `Registrar::command` | the shard threads (`Reach`, §3) | plan 2.10: each command in the crate that owns its state |
| `runtime` (host commands) | `sessions.list`, `map.inspect`, `packets.capture`, `packets.inject`, `packets.mark_joins`, `wait.packet`, `time.freeze`, `time.advance`; `metrics`, `metrics.reset`, `memory`, `record.start`, `record.stop` (below); `realm.status`, `realm.record.start`, `realm.record.stop`; `audit.check`, `audit.realm`, `saves.fail` | the network runtime, with tasks on the shard threads | plan 2.10; here: their state (sessions, captures, the clock) is the host's, outside the shards' worlds |
| `runtime` (the content service) | `content.status`, `content.plan`, `content.apply`, `content.rollback`, `content.check`, `content.overlay` | the network runtime, with tasks and commits on the shard threads | plan (phase 3, D54): the runtime owns the content service ([`../content/reload.md`](../content/reload.md) §6) |
| `server` | `fixture.apply`, `wait.log`, `account.ban`, `account.unban`, `account.bans`, `account.role` | the network runtime | plan 2.10; here: the accounts and the log are the server's; D176: the server owns the repository (`docs/plan/commands.md`) |
| `control` | `help` (§6a) | the front end itself | D172: it knows the whole set and the caller's role |

The world's commands (`players.list`, `player.inspect`, `player.teleport`, `maps.list`, `item.transfer`,
`player.position`, `player.goto`, `player.summon`, `player.unstuck`, `session.kick`, `realm.probe`) are shard commands
written in `runtime` (`register_world_commands`, registered as `world-commands`); the server adds them to `game`'s systems
(`game::builder`). *Here: they read every system's players and instances, which no single system owns; `game` may not
depend on `runtime`.*

`control` gathers them into one set ([`Commands`]) built at start: the shard commands from the registry, then each
owner's host commands. A name or alias given twice is a start error. *Here.* The whole set has none: `kill` is
`player.kill`'s and `butcher` `monster.kill`'s (owner question 1 of `docs/plan/commands.md`), `kick` `session.kick`'s;
`server`'s tests build the set in both modes.

`runtime` also registers `metrics`, `metrics.reset`, `memory` (`budgets.md` §6, §7) and `record.start`, `record.stop`
(`recorder.md` §5): their state is the host's (the shard threads' step times, the allocator, the recorders). *Task
2.12.*

`channel.move` is `portals`' (task 2.8): the system of moves between maps and channels asks the engine for the move
(`Request::MoveChannel`); the host carries it out ([`channels.md`](../world/channels.md)). `player.teleport` has one
owner, the world's commands: portals keep their own move on a map for same-map portals, not a second command. *Here
(batch B's merge): one command per name.*

`session.kick` is a world command, not the plan's host command (D176): the shard ends the session through the normal
leave (`Request::Disconnect`, `DisconnectReason::Kicked`), the same way, wherever the player plays. *Here (task C.1).*

## 2. A command's declaration

- **Name**: dotted, lowercase: a letter first, then letters, digits, `.` and `_` (`game_api::is_command_name`).
  **Aliases**: names the `$` line also takes (`tp`, `players`). MCP and `server control` take the name or the **tool
  name**, the name with `.` replaced by `_` (`players_list`), not the aliases. *Plan D23: some MCP clients refuse
  dots in tool names. Here: one name per command over MCP keeps tool lists unambiguous.*
- **Parameters**, in order, each with a name, a kind and whether it is required: `Integer`, `Word` (one word without
  `^` or `=`), `Choice` (one of listed words), `NumberOr` (a whole number or one of listed words: `$speed`'s `off`),
  `Pairs` (`name:value` pairs joined by `,`: `$shell`'s lines), `Player` (a character's name), `Text` and `Json` (the
  rest of the line; only last). A required parameter after an optional one is refused at registration. *Here: the `$`
  line places words by position; these two rules keep that unambiguous.* An optional parameter before a player takes
  a kind narrower than `Word`, so a name passes on to the player (`$speed Alice` resets Alice's speed, `$xp 100 Alice`
  gives Alice level XP); over MCP `NumberOr` is `anyOf` an integer, a string of digits or the words, `Pairs` a string with its pattern.
  *Here: PR #23 review (`$speed Alice` read `Alice` as the speed).*
- **Access**: the least role (`player`, `moderator`, `trial-gm`, `gm`, `admin`) and whether the command
  changes state. **Availability** (host commands): always, or development only (§4).
- **Reach** (shard commands): `Every` (every shard answers a JSON list; the lists are joined in shard order; any
  shard's error is the answer) or `Find` (the first shard that answers `Ok` wins; else the first error that is not
  `NotFound`; else `NotFound`). A `Find` command answers `NotFound` only for its target's absence (the player), checked
  first; anything else it cannot find (a map) is another error, so the target's shard's answer is not taken for the
  other shards' "player not found". *Here: a player is on one shard; a list is the sum of the shards'; council G19.*
- A player's `$` command runs on its own shard for the player and on every other shard for the operator **on its
  behalf**: the handler's `CommandCall::role` is the player's role on every shard (`None` for the operator), so a command
  that acts only below the caller's role (`session.kick`) checks it wherever the target plays. *Here (council R1-2): a
  game master's kick of an administrator on another shard read as the operator's.*
- **Chat form** (`chat`, decision D171): how the answer reads in the chat of the `$` line, plain data in `game-api`
  (`ChatForm`): `Generic` (any JSON, for tools), `Template` (a sentence from the answer's fields), `List` (a head, a
  line per element, an empty line, a foot: `ChatList`), `Field` (a field the handler wrote for answers with several
  outcomes) or `Lines` (an array of strings, `stats.show`). Host commands declare it the same way
  (`control::HostSpec::chat`). Only the `$` line renders it (§6); MCP and `server control` answer the JSON. The
  template syntax (`{path}`, `{path:n}`, `:+n`, `:len`, `:list`, `:onoff`, `:yesno`, `:utc`, `{count}` and
  `{sum.<field>}` over an array, `[optional segments]`, doubled brackets for literal ones) is documented on
  `game_api::ChatForm`. *Plan `docs/plan/commands.md`, D171; here (task C.0): `ChatList` adds `of` (the array's field
  in an object answer, for the searches' `{"matches": [...]}`) and `foot` (a line after the elements, for "the next
  page"), and literal brackets are doubled because the searches' item `[<vnum>] <name>` writes them.* Each command's
  form has a unit test rendering a recorded answer with `control::chat::lines`, the strict rendering (a form that
  does not fit is the test's failure; in game it falls back, §6). A system's form is tested where `control` is
  reachable (`server`'s or `testkit`'s tests: a system may not depend on `control`): `server`'s `chat_forms` renders
  an answer of every command (recorded from the scenarios) and lists the tools, the only commands left `Generic`.
  *Here (tasks C.1, C.4).*
- **Names and aliases** are lowercase in declarations; the `$` line finds them without regard to case (`$Speed`,
  `$TP`; decision D173, reference server: its command names are matched without case). A reference name worth
  keeping is an alias of our dotted command (`go`, `online`, `kick`); `-` is not taken. MCP and `server control` keep
  exact tool names. *Plan D173.*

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

A shard sends its answer after the flush of the step the command ran in, so the answer (in the chat or over MCP)
never overtakes the command's effect on that shard's players, a channel move's `mz` and `it` included (they go out
with that flush). No answer is held longer: a front-end call waits for every shard's answer, so a shard that held
one for its own work could wait on another shard doing the same (council B S1). The one exception runs the other way:
a move asked for by the player's own `$` line waits for that line's chat answer, which follows the shards' answers,
and goes after it ([`../world/channels.md`](../world/channels.md) §1 step 6); for this, the player's shard runs the
line's command with the line's number (`PlayerCaller::line`). The step's chat answers to `$` lines (a "too many
commands" refusal) join the connections' queues with that flush, before any answer of the step is released. *Here
(council G8, L7): a `tp` of a player on another shard than the caller's; an injected `$` line refused at once.*

Host commands run on the network runtime and reach shard threads with tasks (`Hub::ask`) that run between two inbox
messages, with the host (`runtime`'s sessions, queues and captures). A task with an effect on the world
(`packets.inject`) answers after the flush of its step, like a shard command; an injected `$` line, once that command
was answered in the chat (§7), with `answered: false` when nothing reached the chat (a command above the player's role
is refused in silence; an output queue that refused the answer). *Here; council J12, L4; PR #6 review.*

## 4. Modes, and MCP in production

`server.mode` is `production` (the default) or `development`.

| | development | production |
|---|---|---|
| development-only commands (`fixture.apply`, `packets.inject`, `packets.mark_joins`, `time.freeze`, `time.advance`, `saves.fail`; a system's registered with `Registrar::development_command`: `upgrade.force`, `economy.attempt`) | registered | not registered: no front end knows them (a call is an unknown command) |
| `world.clock = "manual"` | taken | refused when the configuration is read (*owner, 2026-12-04*: the manual clock is refused in production) |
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
- An `Origin` that is not this machine: 403. The whole value is read as a serialized origin, `http` or `https`, `://`,
  `localhost`, `127.0.0.1` or `[::1]`, then at most `:` and a port, nothing else (`http://localhost:80@evil.example`
  and `http://[::1].evil.example` are refused); two `Origin` headers: 403. *MCP, transports: servers must validate
  `Origin` against DNS rebinding; here (council G12): a prefix check let other hosts through.*
- `MCP-Protocol-Version`, when sent, must be one this server speaks (`2025-11-25`, `2025-06-18`, `2025-03-26`): else
  400. `initialize` answers the version the client asked for when known, else the newest. *MCP, lifecycle and
  transports.*
- The body: `Content-Type: application/json` (else 415), a `Content-Length` (else 411; `Transfer-Encoding`: 501) of at
  most 256 KiB (else 413). The head: at most 8 KiB and 32 headers (else 431). `Expect: 100-continue` is answered.
  Connections are kept alive. A refused request's body is not read, so the connection closes after the refusal when
  the request may have a body (a `Content-Length` above 0, a `Transfer-Encoding`, a bad length) or asked to close
  (`Connection: close`, HTTP/1.0). The options of every `Connection` field are read together and `close` wins over
  `keep-alive` in any order; HTTP/1.0 keeps the connection only when asked to. *Here: the requests are small; refusing
  chunked bodies keeps the reader simple; council G11: an unread body must never be read as the next request; RFC 9110
  §7.6.1 and council J9 for the fields.*
- At most `control.max_connections` connections (default 8, 1 to 64); one more is closed at once. A request must
  arrive within 10 s; an idle connection closes after 60 s; a client must take each answer within 10 s, else the
  connection closes. *Here: a few operators and agents on the machine; council G10: a client that stops reading must
  not hold a place for ever.*
- Methods: `initialize`, `ping`, `tools/list`, `tools/call`. A notification (a `method`, no `id`) or a client's
  response (no `method`, an `id` that is a string, a number or null, and exactly one of `result` and `error`): 202,
  no body. Any other object (no `method` and not such a response; a `method` that is not a string): -32600. A batch
  (an array): -32600 (batches left the protocol in 2025-06-18). Not JSON: -32700. Unknown method: -32601. An unknown
  tool or arguments that do not fit: -32602, the message saying why with the command's usage. A command's error: a
  result with `isError: true` and the message as text. *MCP, base protocol and tools; JSON-RPC 2.0 §5 for a
  response; council G13, G21, J10.*
- `tools/list`: per command its tool name, its dotted name as `title`, its summary as `description`, an `inputSchema`
  (JSON Schema, an object with the parameters, `additionalProperties: false`) and `annotations.readOnlyHint`. One
  page; no `listChanged`. An optional player parameter (a `$` line leaving it out means the caller) is required
  here and from `server control`: off the game there is no caller to stand for it. *MCP, tools; here, PR #6 review.*

`server control [<command> [<json>]] [--config <file>]` is an MCP client of the running server: it reads the endpoint
and the token from the configuration (the token variable overrides), calls the command with the JSON object as its
arguments and prints the answer; a command error goes to standard error and the exit status is 1. Without a command it
lists the commands. It waits up to 75 s (the longest `wait.*` wait and some). *Plan 2.10.* Its usage errors name
arguments by position and count, never by value (an extra word after a fixture's JSON must not print the fixture's
password); so does a `$` line's "too many arguments" (the word's position). Its other errors start with a fixed
"running the command", never the word in the command position: run without the command's name, that word is the
JSON (a fixture with its password). *Here (council J5, L2).*

## 6. The `$` line

- A line from the client whose first word starts with `$` (and is longer than it) is a command, never a packet:
  `runtime` takes it out of the session's inbound queue before the shard reads the batch and hands it to `control`,
  from its first word on. The first word is the header the handlers and the wire log read (separators, ` ` and `^`,
  before it skipped): the line is read once, and that one reading decides where it goes, what the wire log shows and
  what a capture keeps (§8). *Reference server: the channel session routes such lines to its command handler; here
  (council J4): a reading for the routing and another for the log let ` $fixture.apply ...` past both.*
- Words are placed on the parameters by position: each word goes to the next parameter whose kind takes it, skipping
  optional parameters that do not (`$tp 1 3 1` is map 1, x 3, y 1); `name=value` names one. An optional `Player`
  parameter left out is the caller (`$tp 1 3 1` moves the caller); a required one (`$kick <player>`, `$ban`) names
  someone else and, left out, is a usage error, never the caller (council R1-7: `$kick` alone kicked the game master). `^` stands for a space in `Text`. *Reference server: its teleport
  module's `$tp <map>`, `$tp <x> <y>` and `$tp <map> <x> <y>` move the caller; here: positional placement for the same
  lines (`$tp 3 1` places 3 on `map` and 1 on `x`, which the teleport reads as `<x> <y>`, §7).*
- The command's name is found without regard to case (§2, D173).
- A player below the command's role gets **nothing**, whatever it typed (decision D180). *Reference server: the
  command handler's failed role check sends nothing, so a player does not learn which commands exist.*
- The answer comes back as `say 1 <character> <colour> <text>` lines to the caller only: colour 12 (green) for an
  answer, 11 (red) for an error. No `[COMMAND] ` prefix (the reference server writes one): the colour marks an answer
  and the line is short (*owner question 4, `docs/plan/commands.md`*). `control` writes the lines (`GameAnswer::Done`
  and `Failed` carry them) and `runtime` wraps each in a `say`. MCP and `server control` answer the command's JSON,
  unchanged; the `$` line reads it in the command's **chat form** (§2, decision D171), rendered by
  `control::chat::render` once the shards' answers are joined:
  - `Generic` (tools): an object as `key: value` pairs joined by `, ` (nested objects flattened as `a.b`, `null` left
    out, an array of scalars comma-joined, an empty one `none`), packed into lines of 120 characters between two
    pairs; an array of objects or arrays inside it as a line `<path> (<n>):` and one `- ` line per element; an
    answer that is an array, one line per element (`None.` when empty); a string, its lines. Never raw JSON. An
    answer with nothing to show (`{}`, `null`) reads `Done.`.
  - `Template`, `List`, `Field`, `Lines` as `game_api::ChatForm` documents them; a list's foot stays its last line
    when the list is cut. `Field` over an answer that is itself an array of strings reads as `Lines` (a command that
    answers either, `combat.trace`). A `Field` that is empty (`""`, `[]`) shows no line: the system's own packets
    answered (`$fl`, `$bl`, `$pinv`: a dialog, `info`, `msg`), and a `Done.` under them would say nothing (*here, task
    C.4*); any other answer with nothing to show reads `Done.`.
  - A form that does not fit its answer (a field missing outside an optional segment, a template that does not parse,
    a value its format does not take) renders the generic form, and the command is logged once (a warning): a bug,
    not a crash.
  - The cut: a line longer than 120 characters wraps at its last space within the width (cut there when it has
    none); at most 20 lines, the last saying `... (<n> more lines)`. `Lines` keeps its own rule: each line cut at 120
    characters, 20 lines counted after the cut, the last the array's own notice when it ends with one (`...`), else
    `... (<n> more lines)` (council P4B, Y16; *task 4.7, `docs/spec/stats/api.md` §4*). *Reference server: the
    command handler answers in the chat, green for success, red for failure; here: the line width and count, to be
    checked in the client (open question 4).*
- **Errors** (decision D180), red, `<typed>` being the name as the player typed it:
  - an unknown command (a development command in production too, §4): `Unknown command $<typed>. $help lists
    yours.`;
  - arguments that do not fit: `<typed>: <reason>`, then `Usage: $<typed> <parameters>` (`<required> [optional]`);
    a handler's own usage error: `<typed>: wrong arguments`, then its usage with `$<typed>` for the command's name;
  - the command's error: `<typed>: <message>` (`tp: player not found`);
  - a shard busy or gone: `<typed>: busy, try again`.
  *Reference server: a parse failure answers red and then the command's help; here: one usage line, the brackets
  the common way round (`<required> [optional]`; the reference's are reversed).*
- At most 64 `$` lines wait for the front end and 16 run at once; beyond, "try again". One session has at most 2
  lines with the front end (waiting or running) until their answers come back; its further lines are not run, and are
  answered "too many commands at once" at once, once per session and shard step (the rest of a burst is dropped
  without a refusal of its own, so one burst stages one refusal, not thousands), so one player's burst cannot take the
  shared queue's places from a game master. A line the front end drops unanswered gives its place back all the same.
  *Here (council J2, L6).*
- The runtime's stop lets the queue go, so the front end's task ends, and so does a runtime dropped without its stop
  (an embedder whose tokio runtime stays up); a server whose start fails after the task began (MCP or the lobby
  cannot start) ends it too. *Here (council G22, J8): the task holds the commands, which hold the runtime.*
- `%` (the reference server's second prefix) is not a command prefix: `%` lines are the families' (Phase 8, D159;
  open question 2, settled by D173).

## 6a. `$help`

`help` is built into `control` (decision D172): it knows the whole set and the caller's role. Role `player`;
`[topic]` optional (a topic or a command), `[page]` optional (a topic's page, from 1); read-only. *Reference server: `$help` lists the commands the caller passes
the checks of; here: by topic, and every command, grouped ones included (its `$help` hides them).*

- **Topics** come from the name's first segment, fixed in `control::help::topic`: *World* (`player.teleport`,
  `player.goto`, `player.summon`, `player.position`, `player.unstuck`; `channel`, `map`, `maps`, `session`,
  `sessions`, `players`), *Character* (the other `player.*`), *Items* (`item`, `ground`), *Combat* (`combat`,
  `skill`, `buff`, `monster`, `effect`), *Companions* (`mate`, `sp`), *Social* (`chat`, `mail`, `group`, `friend`,
  `family`, `bazaar`, `npc`), *Accounts* (`account`, `audit`), *Server* (everything else). A test lists every command
  in *Server* (`server`'s `help_lists_each_roles_commands_by_topic_within_the_chat`), so a new prefix is placed on
  purpose.
- `$help`: `Your commands (<n>); $help <command> or <topic> for more:`, then a line per topic holding one of the
  caller's commands: `World: changechannel, goto, kick, ...`, each command by its first alias (else its name),
  sorted; a topic longer than 120 characters goes on over the next line. Past 20 lines, the last says `... $help
  <topic> for the rest`.
- `$help <topic> [page]` (without case; a topic wins over a command of the same name, `$help items`): `<Topic> (<n>):`,
  then one line per command of the topic the caller may run, `$<alias> <usage> - <summary's first sentence>`, cut at
  120 characters with `...`. 18 commands a page (`control::help::PER_PAGE`: the head, those and a foot fill the 20
  lines): a topic with more heads each page `<Topic> (<n>, page <p> of <pages>):` and ends every page but the last
  with `... <m> more: $help <topic> <p+1>`; a page past the last shows the last. Every command of every topic is
  reachable so (`server`'s `help_pages_every_topic_so_every_command_is_reachable`, `scenarios/commands/help.luau`).
  *Here: PR #23 review (`$help character` hid `$speed`, `$tattoo`, `$xp`, `$zoom` past the chat's cut).* The page
  reads only for a topic.
- `$help <command>` (its name or any alias, without case): `$<typed> <usage>`, the summary, `Also: <the other
  aliases and the dotted name>. Role: <role>.`, then a line per parameter `<name>: <summary>` (a choice's words in
  brackets).
- A command above the caller's role, a development command in production, a word that is neither, and a topic without
  one of the caller's commands all answer the same red `help: no command <word>`: a player learns nothing of the
  higher commands.
- Over MCP and `server control`: JSON for the operator, every command of the mode (or one topic's, or one command):
  `{"commands": [{"name", "aliases", "role", "usage", "summary", "topic"}]}`; with a topic and a `page`, that page of
  18 with `"page"` and `"pages"` (without a page, the whole topic); a word that names nothing: the command's error
  `command not found`.

## 7. The commands

Role: least role. **W**: changes state. **Dev**: development only.

| Command (aliases) | Parameters | Role | W | Dev | Answer |
|---|---|---|---|---|---|
| `sessions.list` (`sessions`) | | gm | | | the sessions the world holds, by shard: session, shard, account, character, name, channel, role, `in_world` or `leaving` (with the final save it waits for), the save state, bytes queued for the client, whether captured. A leaving session's player is out of the world: its name and save state (the highest version sent and confirmed; nothing dirty) are the host's record of the session, kept until the final save is answered (*here, council G14*). Chat: `#{session} {name} (account {account}) ch {channel}, {state}, save v{save.version}[ (confirmed v{save.confirmed})][, dirty: {save.dirty:yesno}]` per session (`No session.`) |
| `players.list` (`players`, `online`) | | gm | | | every player: character, name, account, session, channel, map, x, y, level, class (its code, and `class_name`), role. Chat: `<n> online:`, then `{name} lv {level} {class_name}, ch {channel}, map {map} ({x}, {y})` per player (`Nobody online.`) |
| `player.inspect` (`inspect`, `info`, `charinfo`) | `player` | gm | | | one player: the above, points, experience and gold (`level_xp`, `job_xp`, `hero_xp`, `gold`), speed, direction, flags, the last walk, when it changed map, the save state. Chat: generic (a dump) |
| `player.teleport` (`teleport`, `tp`, `go`) | [`map`] [`x` `y`] [`player`] | gm | W | | where it ends up: map, x, y, whether it changed map. Three forms, after the reference server's teleport module: `<map>`: the map change (`entry.md`) to a random open cell of the map; `<map> <x> <y>`: the map change to that cell, **even on its own map** (*reference server: `tp` with a map and a cell changes map*); `<x> <y>`: on its own map, it stands on the cell at once, its last walk forgotten, and the map sees `tp` (*reference server: teleport on a map broadcasts `tp`*), or only the player when it is an invisible game master (`visibility.md` §4, council G20); its living team mates on the map stand on the cell too, a `tp` each, after the player's, seen on the player's instance only (a mate's number is its instance's: the linked map's players never get it, `visibility.md` §1, council R1-3) (a fallen one waiting for its saver stays) (*reference server: a teleport on a map takes the team mates along; `docs/plan/commands.md` mismatch 6*). `map` and `x` without `y` are the `<x> <y>` form (the `$` line places `$tp 3 1` so). The destination is settled before the map change is asked for (a random cell drawn by the command, council G7), and the answer is written once the change ran in that step (`Ctx::answer_when_settled`, `runtime.md` §4): where the player stands then. A player that is not where it was sent (a fault while it joins the map moved it to the safe place, `runtime.md` §6; the change did not happen) makes the answer an error (*here, council J7*): map, cell **and instance**, the map's base instance on the player's channel, since recovery puts it on a staging instance of the safe map at the safe cell, which is where a teleport to the safe place asks to go (*council L3*). The cell must be walkable (else refused); a map that does not exist is refused (`no such map`); any other mix of arguments is a usage error. Chat: `Teleported {player} to map {map} ({x}, {y}).` |
| `player.invisible` (`invisible`) | [`state`: `on`, `off`] [`player`] | gm | W | | the game master and whether it is invisible now (`visibility.md` §4); without `state`, the other; a player who is not a game master is refused. Registered by `presence` Chat: Field `text` (`Keeper is now invisible.`, `Keeper is visible again.`; the answer gains `text`). |
| `player.class` (`class`, `changeclass`) | `class` [`player`] | gm | W | | `$class <0\|1\|2\|3\|4> [<player>]`: the game's class codes, **the number is the main form** (*owner, 2026-12-06*): 0 adventurer, 1 swordsman, 2 archer, 3 mage, 4 martial artist; the name (`swordsman`, `martial_artist`, …) is accepted too. Answers the player, `class` (its name), `code`, `from` (the class before) and `job`. After the reference server's game master class command and the class change it runs (no starting items, no faction, the job level kept; *reference server*): the job experience 0; to adventurer, a job level above 20 becomes 20 and a hair style above 1 becomes 0; `ClassChanged`: the sheet rebuilt (`stat`), `lev`, the learned skills reset (`../combat/skills.md` §1: `ski`, the quick bar of its own form emptied, `qslot`); full HP and MP after the new maxima; `eq` to the player, effect 8 (job level up) to its map, `msg 0 Your class has been changed.`, effect 196 (transform), `c_mode` to the map, its `in` to the others of its map, effects 6 and 198 (level up) to the map (to the player alone when an invisible game master), then the other systems' `stat`, `lev`, `ski`, `qslot` (they answer `ClassChanged` after the command: the reference sends `stat` and `lev` before `eq`, the skills last); **never `c_info`**: the client reads it as a map entry, puts its view at cell 1×1 and drops the map's portals and monsters (*owner's play test 6, 2026-12-06*; the reference's class change sends none); the class and hair style saved (`../world/saves.md` §4). A martial artist follows the same rules (its own three skills; *reference server: the command allows it*). Refused while transformed (`turn back first`; *here*: the reference server refuses nothing, but the card's skills and form are the card's, D111). Items its new class cannot wear stay worn (*reference server: its command checks none*). Not sent: `cond`, the title broadcast (`tit`), the mate window refresh (`npinfo 0`, `p_clear`: the companions system's), the cooldowns reset (open question 5). Registered by `presence` Chat: `{player}'s class: {class} (was {from}).` |
| `chat.shout` (`shout`) | `message` | gm | | | `[{"reached": n}]` per shard: every player on every channel gets `msg 2 <message>` and `say 1 <own id> 10 (Administrator): <message>` once (the command runs on every shard, each shows its own players: [`../chat/chat.md`](../chat/chat.md) §6). Registered by `chat` Chat: `Shout sent to {sum.reached:n} players.` |
| `chat.mute` (`mute`) | `player` `minutes` [`reason`] | moderator | W | | the player and `muted_until` (microseconds since the Unix epoch): no player-authored line until then, saved with the character ([`../chat/chat.md`](../chat/chat.md) §7). Registered by `chat` `reason`, when given, is repeated in the answer, not stored (`../chat/chat.md` §7); a new mute replaces a running one. Moderators (owner question 2 of `docs/plan/commands.md`). Chat: `{player} is muted until {muted_until:utc}[ ({reason})].` |
| `chat.unmute` (`unmute`) | `player` [`reason`] | moderator | W | | the player and `muted_until: null`. Registered by `chat` Chat: `{player} may chat again[ ({reason})].` |
| `mail.parcel` (`parcel`, `gift`) | `player` `vnum` [`amount`] | gm | W | | `{"requested": {"to", "vnum", "amount"}}`: in game only (`$parcel <player> <vnum> [<amount>]`; the item's `created` and `sent` events are the game master's, so an operator's call answers "game master in game not found"). The item must exist and the amount fit its stack (1 for wearables). The realm finds the receiver by name without case, online on any channel or in the store; nobody: `info User not found!`. The new item (rarity 0, its definition's upgrade) is written in escrow with the game master's save (`MailParcelCreate`, one transaction); the game master's "Parcel has been sent to <name>." is held until stored; the receiver, when online, gets `parcel 1` and "You got a parcel." once stored ([`../mail/parcels.md`](../mail/parcels.md) §4). Registered by `mail` The request gains the item's `name`. Chat: `Parcel of {requested.amount} × {requested.name} ({requested.vnum}) on its way to {requested.to}.` |
| `channel.move` (`changechannel`) | `channel` [`player`] | gm | W | | the player, its character and the target channel, once the move is asked for: the engine saves the player, then the host grants the cross-channel ticket, sends `mz` and `it` and ends the connection ([`channels.md`](../world/channels.md) §3). Registered by `portals`. Game masters (*owner, 2026-12-04*). Chat: `Moving {player} to channel {channel}.` |
| `maps.list` (`maps`) | [`map`] | gm | | | the open map instances: map, channel, instance, players, active or warm (and since when). Chat: `map {map} ch {channel}, {instance}: {players} players, {state}` per instance (`No open map.`) |
| `map.inspect` (`mapinfo`) | `map` | gm | | | the content's map (client map, name ID, music, base flag, size, walkable cells, portals with destination and type code) and its open instances. Chat: generic |
| `packets.capture` (`capture`) | `player` [`action`: `start`, `read`, `stop`] [`after`] | admin | | | §8 |
| `packets.inject` (`inject`) | `player` `direction` (`in`, `out`) `line` | admin | W | Dev | `in`: handled as if the client sent it, after its queued lines (a `$` line included); `out`: sent to the client as is. Answered after the flush of the step it ran in, so its effect is in the client's queue and in a capture before the answer (*here, council J12*). An `in` `$` line (read as the session's queue reads it, §6) runs later on the command front end: the answer then waits until that command was answered, after the flush of the step that wrote its answer (or its refusal) in the chat, so its effect and its chat answer are in the client's queue and in a capture before it; `answered` says so, `false` when it never was (the player left, the line was dropped, or more than 65 s went by) (*here, council L4*) |
| `packets.mark_joins` | `player` [`state`: `on`, `off`] | admin | W | Dev | for the scenario runner: from the character's next entry into the world on (it need not be in the world), the host writes `scenario_join_end` right after the output of each step that joined it to a map, read back from that output (`c_info`), never captured; `off` stops it at once ([`scenarios.md`](scenarios.md) §2, *here, council B S2*) |
| `wait.packet` | `player` `header` [`timeout_ms`] [`after`] | admin | | | §8 |
| `time.freeze` | [`state`: `on`, `off`] | admin | W | Dev | §9 |
| `time.advance` | `ms` | admin | W | Dev | §9 |
| `metrics` | | gm | | | each shard thread since its start or the last reset: step times (count, min, p50, p90, p99, p99.9, max, mean, ns), inbox messages, the busiest step, the shard's counters (all as of the end of the last completed step), players, instances, pending timers (`budgets.md` §7) |
| `metrics.reset` | | admin | W | | starts the step times and message counts again |
| `memory` | | gm | | | resident size, the allocator's bytes per thread role, the content's grid bytes, each shard's world estimators (`budgets.md` §6, §7) |
| `record.start` | [`channel`] | admin | W | | starts the recorder of every shard, or of the channel's (`recorder.md` §5) |
| `record.stop` | [`channel`] | admin | W | | stops them and writes each recording to a file; answers per shard its file, or the error (the recording is then kept for the next `record.stop`) |
| `content.status` | | gm | | | the content's version, digest, folder and its git commit, maps, portals, grid bytes; the versions kept with their pins, the staged plan, the overlay laid and the one applied, the watcher, the last changes and the lines the log's file did not get ([`../content/reload.md`](../content/reload.md) §6) |
| `content.plan` | [`full`: `yes`, `no`] | admin | | | the dry run of the folder and the overlay against the current version: the diff, the impact per shard, the readers and reconcilers, the characters saved on removed maps, and the staged `plan` ID; changes nothing (`reload.md` §6) |
| `content.apply` (`reload`) | [`plan`] [`full`: `yes`, `no`] | admin | W | | the folder and the overlay (or the staged `plan`) prepared, planned and committed to every shard: the report, or the refusal (then nothing changed). One reload at a time: another running is refused (`reload.md` §4, §6) |
| `content.rollback` | `version` | admin | W | | the report of the commit back to a retained version, a new version with its digest, or the refusal |
| `content.check` | | gm | | | every server-side checker on every shard, all at once within 5 s: the violations, and the shards that could not be checked (busy, gone, late, on another version, or reconciling) |
| `content.overlay` | [`clear`: `yes`, `no`] [`drop_plan`: `yes`, `no` (drop the staged plan too)] [`files` (JSON: path → text, or `null` to remove; `grids/<n>.txt` is a grid drawing)] | admin | W | Dev | the overlay's paths (each with its bytes, or removed), or every path refused (then nothing changed); applies nothing ([`../content/reload.md`](../content/reload.md) §8). Registered by `runtime` |
| `fixture.apply` | `fixture` (JSON) | admin | W | Dev | §10 |
| `wait.log` | `text` [`timeout_ms`] [`after`] | admin | | | §11 |
| `stats.get` | [`player`] [`stat`] [`mate`: `pet`, `partner`] [`lang`] [`raw`: `yes`, `no`] | gm | | | the player's stat sheet, or with `mate` its team companion's standing on its map: the window, every total with its sources and texts, conditional bonuses apart (`../stats/api.md` §3). Registered by `stats` |
| `stats.show` (`stats`) | [`player`] [`stat`] [`mate`: `pet`, `partner`] [`lang`] | gm | | | the same as short chat lines, a JSON array of strings (`../stats/api.md` §4) Chat: Lines. |
| `stats.schema` | | gm | | | every stat, bucket and profile name with its group, unit and description, versioned (`../stats/api.md` §5) |
| `monster.inspect` | `vnum` | gm | | | a monster's data and its decoded effects (`../stats/api.md` §6) |
| `monster.spawn` (`mob`) | `vnum` [`amount`: 1 to 50] [`moves`: `yes`, `no`] [`player`] | gm | W | | the monsters put on walkable cells drawn within 3 of the player (client ID and cell each), the vnum and the map; they stand for no placement and never respawn ([`../monsters/entities.md`](../monsters/entities.md) §8) The answer gains the monster's `name` and the `player`. Chat: `Spawned {monsters:len} × {name} ({vnum}) around {player}.` |
| `monster.kill` (`butcher`) | [`radius`: 1 to 30, default 1] [`player`] | gm | W | | the client IDs of the monsters killed around the player through the damage path, the player as the dealer ([`../combat/death.md`](../combat/death.md) §1). Registered by `combat`, as the rest `$kill` is `player.kill`'s (owner question 1 of `docs/plan/commands.md`); the reference's `butcher` kills the whole map by default, ours within the radius. The answer gains `player`. Chat: `Killed {killed:len} monsters around {player}.` |
| `player.heal` (`heal`) | [`player`] | gm | W | | full HP and MP through the heal path; refused for the dead (`../combat/hits.md` §3) The answer gains `player`. Chat: `{player} is healed: HP {hp:n}, MP {mp:n}.` |
| `player.kill` (`kill`, `die`) | [`player`] | gm | W | | the player dies through the damage path, without a dealer, and its revival starts (`../combat/death.md` §2) Refused for a player in god mode. The answer gains `player`. Chat: `{player} died.` |
| `skill.learn` (`skill`, `addskill`) | `skill` (a number, `all`, `forget`) [`vnum`] [`player`] | gm | W | | the skills learned, or the one forgotten; `ski` again (`../combat/skills.md` §1) The answer gains `player` and `text` (the skill's name). Chat: Field `text` (`Brawler learned Plain Strike (204).`, `… learned 5 skills.`, `Forgot …`, `… knows … already.`) |
| `combat.trace` (`trace`) | `mode` (`on`, `off`, a hit's number) [`player`] | gm | W | | tracing on or off, or that hit's breakdown as a JSON array of lines (`../combat/trace.md` §1) On and off answer `player` and `text`. Chat: Field `text` (a hit's breakdown is an array of lines, unchanged for MCP, one line each) |
| `combat.explain` | `attacker` `target` `skill` [`rolls`: `expected`, `min`, `max`, `crit`, `seeded`] [`mate`: `pet`, `partner`] | gm | | | one hit on the live world, nothing changed, as JSON (`"schema": 1`; `../combat/trace.md` §2); with `mate`, the hit of the attacker's team companion of that kind on the target (`skill` 0: its basic attack; `../companions/combat.md` §9) Chat: Generic (a tool) |
| `buff.apply` (`buff`) | `card` (a number, or `clear`) [`level`] [`monster` (a client ID on the player's map)] [`mate` (`pet` or `partner`: its team member on its map)] [`player`] | gm | W | | the card put on the player (cast by itself, at its level or `level`) or on the monster or the mate (cast by the player), and what became of it (`landed`, `renewed`, `replaced`, `outranked`, `resisted`, `refused`); `clear`: how many buffs ended (`../combat/buffs.md` §7). Registered by `buffs` The answer gains the card's `name` and `text`. Chat: Field `text` (`Strong Arm (4) on Brawler: landed.`, `Cleared 2 buffs of Brawler.`) |
| `player.gold` (`gold`) | `amount` (`<n>`, `+<n>`, `-<n>`) [`player`] | gm | W | | the gold after and the delta: set, added or taken through the gold path (logged; refused past `[economy] max_gold` or below 0); `gold` to the player ([`../economy/durability.md`](../economy/durability.md) §1). Registered by `rewards`, as the next two Chat: `{player}'s gold: {gold:n} ({delta:+n}).` (the answer gains `player`). |
| `upgrade.force` | `outcome` (`success`, `fail`, `fixed`, `destroy`, `ruin`, `downgrade`, a value, `clear`) [`count`: 1 to 1000] [`player`] | admin | W | Dev | the player's queue of forced outcomes for its next attempts (§3 there) |
| `economy.attempt` | `delta` [`player`] | admin | W | Dev | the gold after it, `held: true`: a durable test action (§4 there); refused while an answer is held (busy) |
| `npc.inspect` | `npc` | gm | | | what an NPC placement offers, from the shard where one of its NPCs stands: its instance, client ID, cell, dialog and its buttons, shop, recipes ([`../npcs/dialogs.md`](../npcs/dialogs.md) §5). Registered by `npcs` Chat: Generic (a dump) |
| `player.reputation` (`rep`, `reput`) | `value` [`player`] | gm | W | | the reputation set; `fd` to the player ([`../shops/shops.md`](../shops/shops.md) §7). Registered by `shops`, as the next Chat: `{player}'s reputation: {reputation:n}.` (the answer gains `player`). |
| `player.dignity` (`dignity`) | `value` (−1000 to 200) [`player`] | gm | W | | the dignity set and its icon; `fd` to the player; the shop tax follows it ([`../shops/shops.md`](../shops/shops.md) §7) Chat: `{player}'s dignity: {dignity:n} (icon {icon}).` (the answer gains `player`). |
| `audit.check` (`audit`) | [`player`] | gm | | | the audit of the stored character ([`../economy/audit.md`](../economy/audit.md) §2). Registered by `runtime` (a store query). Chat: `Audit of {name}: clean {clean:yesno}; {gold:n} gold, {items} items, {gold_events} gold events, {item_events} item events[; first mismatch: {mismatch.kind}][, item …][, event …][, expected …][, balance …][, gold …].` |
| `saves.fail` | `count` (0 to 100) | admin | W | Dev | the save worker answers the next `count` saves failed without writing (`durability.md` §4). Registered by `runtime` |
| `audit.realm` (`audit_realm`) | | gm | | | every item transfer between characters paired (`sent` with `received` or an escrow row), the counts and the first mismatch ([`../economy/audit.md`](../economy/audit.md) §3). Registered by `runtime`. Chat: generic (a tool) |
| `realm.status` (`realm`) | | gm | | | the realm coordinator: directory size, reservations, operations made final, counters, recording ([`../realm/coordinator.md`](../realm/coordinator.md)). Registered by `runtime`. Chat: generic (a tool) |
| `realm.record.start` | | admin | W | | starts recording the realm coordinator (coordinator.md §8). Chat: generic (a tool) |
| `realm.record.stop` | | admin | W | | stops it and writes `realm-<ms>.nvrealm` (coordinator.md §8). Chat: generic (a tool) |
| `realm.probe` | `player` `key` | admin | W | Dev | a probe operation reserved with the realm and saved with the player (D156; coordinator.md). Registered by `runtime`. Chat: generic (a tool) |
| `player.level` (`level`, `lvl`) | `level` [`job`] [`player`] | gm | W | | the levels set (each from 1 to its highest), the experience towards the next 0; `LevelChanged`, full HP and MP, `lev` ([`../rewards/experience.md`](../rewards/experience.md) §5). Registered by `rewards`, as the next Chat: `{player} is level {level}, job {job}.` (the answer gains `player`). |
| `player.xp` (`xp`, `addxp`) | `amount` [`kind`: `level`, `job`, `hero`, `card`; a `Choice`, so `$xp 5 Alice` gives Alice level XP] [`player`] | gm | W | | experience of one kind given without rate, penalty or multiplier, levelling up as a kill does; the levels and experience after (§5 there) Chat: `{player} got {amount:n} {kind} XP: level {level}, job {job}, hero {hero}.` (the answer gains `player`, `amount`, `kind`). |
| `player.hero_level` (`hlvl`, `hlevel`, `herolevel`) | `level` [`player`] | gm | W | | the player and `hero`: 0 to the content's highest, its experience 0, full HP and MP, `lev` ([`../rewards/experience.md`](../rewards/experience.md) §5). Registered by `rewards`. Chat: `{player} is hero level {hero}.` |
| `player.job_level` (`jlvl`, `jlevel`, `joblvl`, `joblevel`) | `level` [`player`] | gm | W | | the player and `job`: 1 to the content's highest (an adventurer's own), its experience 0, `lev`, effect 8 to the map; the learned skills kept (§5 there). Registered by `rewards`. Chat: `{player} is job level {job}.` |
| `player.speed` (`speed`) | [`speed`: 1 to 59, `off`; `NumberOr`, so `$speed Alice` resets Alice's (§2)] [`player`] | trial-gm | W | | the player, `speed` and `own` (the sheet's while overridden, else `null`): a game master override (D175), `cond` at once ([`../stats/api.md`](../stats/api.md) §7a). Registered by `stats`. Chat: `{player}'s speed: {speed}[ (own {own})].` |
| `player.gender` (`sex`, `gender`) | [`gender`: `male`, `female`] [`player`] | gm | W | | the player and `gender`: toggled without a value; `msg`, `eq`, `p_sex`, `in`, `c_mode`, effect 196 ([`../world/visibility.md`](../world/visibility.md) §5); saved with the character. Registered by `presence`. Chat: `{player} is now {gender}.` |
| `player.hair_color` (`haircolor`) | `color` (0 to 127) [`player`] | gm | W | | the player and `color`; `eq` to the map (§5 there); saved with the character. Registered by `presence`. Chat: `{player}'s hair colour: {color}.` |
| `player.hair_style` (`hairstyle`) | `style` (0 to 4, 10 to 15) [`player`] | gm | W | | the player and `style` (an adventurer's 0 or 1); `eq` to the map; saved (§5 there). Registered by `presence`. Chat: `{player}'s hair style: {style}.` |
| `player.size` (`size`) | `size` (1 to 255, `off`; `NumberOr`: `$size Alice` is refused with the usage) [`player`] | gm | W | | the player and `size` (100 normal): a game master override (D175), `char_sc` to the map, in `in` and `c_mode` (§5 there). Registered by `presence`. Chat: `{player}'s size: {size}.` |
| `player.zoom` (`zoom`) | `zoom` (1 to 255, `off`; `NumberOr`) [`player`] | gm | W | | the player and `zoom` (0 when cleared): a game master override (D175), `guri 15 <zoom> 0 0` to the player, again at each join (§5 there). Registered by `presence`. Chat: `{player}'s zoom: {zoom}.` |
| `effect.play` (`eff`) | `effect` (0 to 32767) [`player`] | gm | W | | the player and `effect`: `eff 1 <id> <effect>` to the map (§5 there). Registered by `presence`. Chat: `Effect {effect} on {player}.` |
| `sp.set` (`sp`) | `what` `value` [`defence`] [`element`] [`hp`] [`player`] [`mate`] | gm | W | | the player and the worn card's progress ([`../specialists/cards.md`](../specialists/cards.md) §3). Registered by `specialists`. `agility <n> [mate=<slot>]` answers the player and the partner card's `agility` (task 6.5). Chat: `{player}'s card[: level {level}, XP {xp:n}, points {points:list}, wings {wings}][: agility {agility}].` |
| `sp.points` (`sppoints`, `setsp`) | `normal` [`additional`] [`player`] | gm | W | | the player and its pools (§3 there). Chat: `{player}'s SP points: {normal:n} + {additional:n}.` |
| `sp.level` (`splvl`, `splevel`) | `level` (1 to 99) [`player`] | gm | W | | the player, the card's `vnum` and `level`: its experience 0, effect 8 to the map (§3 there). Chat: `{player}'s card {vnum} is level {level}.` |
| `sp.perfection` (`perf`, `perfection`) | `count` (0 to 100) `attack` `defence` `element` `hp_mp` `fire` `water` `light` `shadow` (0 to 50 each) [`player`] | gm | W | | the player, `vnum`, `count` and `values` (§3 there). Chat: `{player}'s card {vnum} perfection: {count} done, values {values:list}.` |
| `sp.cooldown` (`spcd`) | [`player`] | gm | W | | the player and `was_cooling`: the cooldown ended, `sd 0` (§3 there). Chat: `{player} may transform again.` |
| `item.create` (`item`) | `vnum` [`amount`] [`rarity`] [`upgrade`] [`player`] | gm | W | | the item made, where it went and its rolled rarity bonus ([`../items/commands.md`](../items/commands.md) §2). Registered by `inventory`, as the rest The answer gains `added`, the item's `name`, and `upgrade` and `rarity` (`null` when 0). Chat: `Created {added} × {name} ({vnum})[ +{upgrade}][ r{rarity}] for {player}: {pocket} slot {slot}.` |
| `item.shell` (`shell`) | `slot` `action` (`random`, `clear`, `set`) [`grade`] [`level`] [`lines`: `Pairs`, so `$shell main random Alice` acts on Alice] [`player`] | gm | W | | the item's shell (`../items/commands.md` §3) Chat: Field `text` (the item's shell, a line per shell line; the answer gains `text`) |
| `item.runes` (`runes`) | `slot` `level` (a level, `random`, `clear`) [`player`] | gm | W | | the carved runes (§4 there) Chat: Field `text` (a line per rune line) |
| `item.cellon` (`cellon`) | `slot` `option` (or `clear`) [`value`] [`player`] | gm | W | | the jewel's cellon lines (§5 there) Chat: Field `text` (a line per cellon line) |
| `player.tattoo` (`tattoo`, `addtattoo`) | `skill` (or `clear`) [`level`] [`player`] | gm | W | | the player's two tattoos (§6 there) Chat: Field `text` (`<player>'s tattoos: <skill name> (<skill>) lv <level>, none.`) |
| `player.items` (`items`) | [`player`] | gm | | | every item with its values and lines, and the tattoos (§7 there) Chat: Field `text` (a head, then `<place>: <amount> × <name> (<vnum>)[ +u][ rN]` per item) |
| `mate.add` (`mate`, `addmate`) | `vnum` [`level`] [`kind`: `pet`, `partner`] [`where`: `team`, `kennel`] [`player`] | gm | W | | the companion given (kind, slot, monster, level, experience, loyalty, HP, MP, team mark, its mate's client ID or `null`); refused past the character's limit of its kind, for a monster the version does not define, or with `team` when another of its kind is in the team or its level is above its owner's ([`../companions/entities.md`](../companions/entities.md) §7). Registered by `companions`, as the rest Chat: `{player} got {kind} {vnum} lv {level} (slot {slot}).` (every companion answer gains `player`). |
| `group.list` (`groups`) | — | gm | | | every group of every shard: number, share mode, members in join order ([`../social/groups.md`](../social/groups.md) §8). Registered by `groups`, as the next Chat: List: head `{count} groups:`, item `#{id} {sharing}: {members:list}`, empty `No group.` |
| `group.sharing` (`sharing`) | `mode` (`by_order`, `everyone`) [`player`] | gm | W | | what the player's `gop 8` asks: the leader's share mode set and its members told, or `not the group leader` (§7 there) The answer gains `mode` and `player`. Chat: `Asked share mode {mode} for {player}'s group.` |
| `family.xp` (`fxp`) | `player` `amount` (1 to 200,000,000) | gm | W | | the family's name and the amount, once asked: the realm adds the experience to the player's family (its level from `families.toml` `[experience] levels`), written in its history (`FamilyXP`) under the game master's name, the player's when an operator gives it; refused outside a family ([`../families/families.md`](../families/families.md) §8). Registered by `families`, as the next Chat: `{amount:n} FXP for family {family}.` |
| `family.inspect` (`family`) | `player` | gm | | | the player's family as its shard caches it: number, name, level, the player's rank and warehouse right, faction, the upgrades bought, and what the content makes of them (`attack_defence`, `potion`, `capacity`, `stash`); `null` outside a family Chat: Generic |
| `bazaar.medal` (`medal`) | `player` `days` (0 to 3650) | gm | W | | a gold NosMerchant Medal for `days` from now (0 clears it), saved at once; `{ player, medal_until }` (microseconds since the epoch, `null` cleared) ([`../bazaar/bazaar.md`](../bazaar/bazaar.md) §8). Registered by `bazaar` The answer gains `state` (`gold`, `none`). Chat: `{player}'s NosMerchant Medal: {state}[ until {medal_until:utc}].` |
| `mate.remove` | `kind` `slot` [`player`] | gm | W | | the companion taken away (off the map first, `out 2`); refused while a partner wears equipment Chat: `Removed {player}'s {kind} {slot}.` |
| `mate.level` | `kind` `slot` `level` [`player`] | gm | W | | the companion with its level set (experience 0); its window and the party list again Chat: `{player}'s {kind} {slot} is level {level}.` |
| `mate.list` | [`player`] | gm | | | every companion of the player, by kind then slot, as `mate.add` answers it (the scenarios' `p:mate(kind)`) Chat: List: item `{kind} {slot}: monster {vnum} lv {level}, team {in_team:yesno}`, empty `No companion.` |
| `mate.kill` | `kind` (`pet`, `partner`) [`player`] | gm | W | | the player's living team companion of that kind loses all its HP through the damage path, without a dealer: it dies and its fate follows (a saver or the kennel; [`../companions/combat.md`](../companions/combat.md) §7). Registered by `combat` The answer gains `player` and `kind`. Chat: `{player}'s {kind} died.` |
| `player.godmode` (`godmode`) | [`state`: `on`, `off`] [`player`] | gm | W | | the player and `god_mode`: without a state, the other; a game master override (D175: not saved, kept across maps, gone when it leaves the world): the damage path takes nothing from it, a hit shown with damage 0 ([`../combat/hits.md`](../combat/hits.md) §2). Registered by `combat`, as the next four. Chat: `God mode {god_mode:onoff} for {player}.` |
| `player.hp` (`sethp`) | `hp` (1 to the maximum) [`player`] | gm | W | | the player, `hp`, `hp_max`; `stat`; refused for the dead (§3 there). Chat: `{player}'s HP: {hp:n}/{hp_max:n}.` |
| `player.mp` (`setmp`) | `mp` (0 to the maximum) [`player`] | gm | W | | the player, `mp`, `mp_max`; `stat`. Chat: `{player}'s MP: {mp:n}/{mp_max:n}.` |
| `skill.reset_cooldowns` (`sr`, `resetcd`, `resetcooldown`, `skillreset`) | [`player`] | gm | W | | the player and `skills`, the cooldowns ended, each with its `sr` ([`../combat/skills.md`](../combat/skills.md) §5). Chat: `{player}'s cooldowns reset ({skills} skills).` |
| `skill.search` (`searchskill`, `findskill`) | [`page`] [`limit`: 1 to 100, default 18] `text` | gm | | | the skills whose English name holds the text without case (or `text=<n>`, the number): `{text, count, page, pages, next_page, more, matches: [{vnum, name}]}` by number (D177; `game_api::search`; a trailing ` page=<n>` in the text is the page; in game it wins over a page given before the text, so the foot's `add page=<n>` works after `$searchitem 1 1 tattoo` too, `scenarios/items/search.luau`). A page past the last shows the last (`page` says which). A `$` line pages by what the chat shows whole, so its next page never skips a match the chat cut: at most 18 matches whatever `limit` asks, a text of at most 60 characters (refused beyond), names cut to 100 characters with `…`; MCP pages by `limit` with the names whole (every search; council R1-6). *Reference server: `searchSkill`.* Chat: List: head `{count} matches for "{text}" (page {page} of {pages}):`, item `[{vnum}] {name}`, empty `No match.`, foot `[... {more} more: add page={next_page}]` (every search) |
| `buff.search` (`searchbuff`, `findbuff`) | as `skill.search` | gm | | | buff cards, as `skill.search`. Registered by `buffs`. Chat: as `skill.search` |
| `monster.search` (`searchmonster`, `findmonster`, `searchmob`) | as `skill.search` | gm | | | monsters and NPCs, as `skill.search`. Registered by `monsters`. Chat: as `skill.search` |
| `item.search` (`searchitem`, `finditem`) | as `skill.search` | gm | | | items, as `skill.search`. Registered by `inventory`, as the next three. Chat: as `skill.search` |
| `item.clear` (`clearinv`) | [`pocket`: `equipment`, `main`, `etc`, `miniland`, `specialist`, `costume`, `all`] [`worn`: `yes`, `no`] [`player`] | admin | W | | the player and `items` destroyed (`destroyed` item events), worn too unless `worn=no`; saved ([`../items/commands.md`](../items/commands.md) §8). Chat: `Cleared {items} items from {player}.` |
| `item.remove` (`removeitem`) | `pocket` (or `worn`) `slot` [`amount`] [`player`] | admin | W | | the player, `place`, `vnum`, `name`, `removed`, `left` (§8 there). Chat: `Removed {removed} × {name} ({vnum}) from {player}'s {place}.` |
| `item.fairy` (`fairylevel`, `flvl`, `flevel`) | `rate` [`player`] | gm | W | | the player, `vnum`, `name`, `rate`, `extra`: the worn fairy's rate within its definition's range, `pairy` to the map (§9 there). Chat: `{player}'s fairy {name}: {rate}%.` |
| `item.drop` (`drop`) | `vnum` [`amount`] [`player`] | gm | W | | the player, `vnum`, `name`, `amount`, `x`, `y`: laid at its feet, owner-free ([`../rewards/drops.md`](../rewards/drops.md) §5a). Registered by `rewards`, as the next. Chat: `Dropped {amount} × {name} ({vnum}) at {player}'s feet.` |
| `ground.clear` (`cleardrops`) | [`radius`: 1 to 30; default the whole map] [`player`] | gm | W | | the player and `removed`, each with `out 9` (§5a there). Chat: `Removed {removed} items from the ground around {player}.` |
| `friend.add` (`fl`) | `name` | player | W | | in game only, the name looked for on the caller's channel (*reference*: the session of that name on the channel; council R1-8): `found` (and an empty `text`); the same path as `fins 1`; nobody: `msg 0 User not found!` ([`../social/friends.md`](../social/friends.md) §5a). Registered by `friends`, as the next. Chat: Field `text` (empty: the system's own lines answer) |
| `friend.block` (`bl`) | `name` | player | W | | in game only, as `friend.add`, through `blins`'s path. Chat: Field `text` |
| `group.invite` (`pinv`) | `name` | player | W | | in game only, as `friend.add`, through `pjoin 0`'s path ([`../social/groups.md`](../social/groups.md) §8). Registered by `groups`. Chat: Field `text` |
| `family.cooldown` (`familycooldown`) | `player` | admin | W | | the player and `had_cooldown`: the rejoin cooldown ended, in the save and the realm ([`../families/families.md`](../families/families.md) §8). Registered by `families`. Chat: `{player} may join a family now.` |
| `item.transfer` (`give`) | `player` `to` `pocket` `slot` | gm | W | | the item moved, its transfer number, the taker's slot, its `vnum`, `amount` and the taker's name `to` (*here, task C.1: the last three added for the chat*). Registered by `runtime`. Chat: `Gave {amount} × item {vnum} to {to}.` |
| `player.position` (`pos`, `position`) | [`player`] | gm | | | where the player stands: `player`, `map`, `x`, `y`, `direction` (0 to 7), `channel`, `instance`. *Reference server: `position`, "MapId \| X \| Y \| Dir".* Chat: `{player}: map {map} ({x}, {y}), facing {direction}, channel {channel}.` |
| `player.goto` (`goto`) | `player` | trial-gm | W | | the caller to the player's map and cell: a `tp` (with its team mates) on the same instance, else the map change, answered once it ran as `player.teleport`'s. The caller must be in game on the player's channel: another channel, or an operator's call, is refused ("on another channel than yours: $changechannel first"). *Reference server: `goto` (a controlled game master's, D174).* Chat: `Went to {player} on map {map} ({x}, {y}).` |
| `player.summon` (`summon`) | `player` | gm | W | | the player to the caller's map and cell, the same way; same channel only. *Reference server: `summon`.* Chat: `Summoned {player} to map {map} ({x}, {y}).` |
| `player.unstuck` (`unstuck`) | | player | W | | the caller joins its map again (the map change to its own map), on its cell or the nearest walkable one (`world::landing_cell`); the client loads the map again. Refused within 30 s of its last map change (an unstuck is one, so 30 s between two), while trading, while dead, and for an operator (nobody to move). *Reference server: `unstuck` changes map to the player's own map and cell; owner question 5 for the cooldown and the trade; here: the base instance of the map on the player's channel (the reference re-joins the same instance; ours differ only for a staging instance after a fault), dead players refused.* Chat: `Map reloaded.` |
| `session.kick` (`kick`) | `player` | gm | W | | the player's connection ends and it leaves the world with its final save ([`../connection/sessions.md`](../connection/sessions.md) §7a); `player`, `character`, `channel`; answered once the connection is closing. A shard command (`Request::Disconnect`, `DisconnectReason::Kicked`). Nobody kicks a player whose role (in the world) is its own or higher, on any shard ("you may not kick a player of your role or higher"); the operator may kick anyone, as it may ban anyone. *Reference server: `kick`; owner question 3 of `docs/plan/commands.md` for the roles (council R1-2); here: a shard command rather than the plan's host command: the shard ends the session through the normal leave, the same way.* Chat: `Kicked {player} (channel {channel}).` |
| `account.ban` (`ban`) | `player` `duration` (`30m`, `12h`, `7d`, `perm`) `reason` (text) | gm | W | | the ban written on the player's account (`issued_by`: the game master's character, or `operator`), then the player kicked when online: `player`, `account`, `length` (`for 7 days`, `for good`), `until` (microseconds, `null` for good), `reason`, `kicked` (§7a there). A game master bans for at most 7 days, an administrator any length; nobody bans an account of its own role or higher; at most 3650 days timed. Registered by `server` (D176). *Reference server: `ban <name> <hours ≤ 168> <reason>`; owner question 3.* Chat: `{player}'s account is banned {length}[ (until {until:utc})]: {reason}.` |
| `account.unban` (`unban`) | `player` `reason` (text) | gm | W | | every ban of the account in force or to come lifted, the reason recorded with the lifter's name (`<reason> (by <name>)`): `player`, `account`, `lifted` (how many). Not on an account of the caller's role or higher (*here: the ban's rule*). *Reference server: `unban`.* Chat: `{player}'s account is unbanned ({lifted} bans lifted).` |
| `account.bans` (`bans`, `penaltyinfo`) | `player` | gm | | | the account's bans, newest first, at most 20 ([`../characters/data.md`](../characters/data.md) "Ban"): `starts`, `ends` (microseconds; `null`), `permanent` (`"for good"` or `null`), `reason`, `issued_by`, `lifted_at`, `lift_reason`. *Reference server: `penaltyinfo`.* Chat: `{player}'s bans:`, then `{starts:utc}[ to {ends:utc}][ {permanent}]: {reason} (by {issued_by})[, lifted {lifted_at:utc}: {lift_reason}]` per ban (`No bans.`) |
| `account.role` (`setrank`) | `player` `role` (`player`, `moderator`, `trial-gm`, `gm`, `admin`) | admin | W | | the account's role set, from its next login: `player`, `account`, `role`. Only a role below the caller's own, on an account below it (the operator: any). *Reference server: `setrank`.* Chat: `{player}'s account is now {role} (from the next login).` |
| `help` | [`topic`] [`page`] | player | | | §6a. Built into `control` |

**Content.** The world's commands declare what they read like any system (`runtime::WorldCommandReads`:
`player.teleport` reads `MapGrid`, under its own policy, `ReadAtUse`) and read through `ctx.view`. The host's commands
that read content (`map.inspect`: grids, map attributes, portals; `content.status`: the version and its counts) keep
nothing: each call reads the content the world runs at that moment (`Runtime::content`), through
`runtime::HostReads` (every part, `ReadAtUse`: plan §7.1), so a commit replaces what they read
([`../content/reload.md`](../content/reload.md) §3). *Here (council G18).*

Names are found without regard to case (*`persistence`: names are unique without case*). *Roles: here; reading the
world is a game master's work, packets, the log and fixtures an administrator's (owner, 2026-12-04: kept as they are,
adjusted later).*

## 8. Packet captures

- `packets.capture start` keeps a capture of the player's session on its shard thread: every line it sends (as read,
  before the `$` diversion) and is sent, as text, each with a number from 1 and its direction. A line the wire log
  hides (`packets::carries_secret`: a command line, `Char_DEL`) is kept as its header only (`$fixture.apply`): its
  arguments may carry a secret. *Here; council G3, J4.*
- A capture keeps the last 1024 lines and at most 256 KiB of text; older lines are dropped. `read` answers the lines
  above `after` (default 0) and the last number, so a reader misses nothing between two reads unless more than the
  buffer came. `stop` drops it. It ends with the session. *Here: bounded buffers (`AGENTS.md`).*
- Output is read back from the bytes the connection's queue took, so it is exactly what the client gets, in order;
  output the queue refused (it overflowed or closed: the connection is ending) is neither captured nor answers a
  `wait.packet`. A session without a capture costs nothing. *Here; council G9, J1.*
- `wait.packet` answers the first line **sent to** the player with this header above `after`; without `after`, above
  the last line captured when the wait starts (only packets from now on). It starts a capture when none runs. Timeout
  default 5000 ms, at most 60000; at most 16 waits per capture. *Here: a test step waits for a known answer without
  polling.*

## 9. The clock

The world's clock is `real` or `manual` (`world.clock`, `saves.md` §1). `time.freeze` stops a running clock at the
time it shows (it becomes manual); `time.freeze off` lets it run on from there. `time.advance <ms>` moves a frozen
clock (0 to 86 400 000 ms). A running clock is refused ("freeze it first"). The clock never goes back, on any shard.
*Plan 2.10 ("time.freeze, time.advance (dev clock)").*

- Each change reaches every shard as a message in its inbox and takes effect there in inbox order: what was queued
  before it runs at the time before, what was queued after it at the time after (`saves.md` §2). *Here (council G5):
  a shard must not run queued packets or commands at a time the clock no longer shows, nor before an advance queued
  ahead of them.*
- Both commands answer once every shard took the change, ran what became due (timers, saves, map wind-downs) and
  flushed its output; a shard gone or poisoned before it ran the change makes the answer an error (the clock changed
  all the same), and so does a shard that did not settle: work still due after 256 batches of the change (a timer
  that keeps scheduling itself at no delay) ends the batches, and the change is answered at once ("did not settle")
  rather than never (`saves.md` §2). *Here (council G4, L5): the next command sees the changed world.*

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
  (default), `swordsman`, `archer`, `mage` (the adventurer's starting values with that class: *ours, for the stats
  scenarios; the game makes them by a class change*) or `martial_artist` with their starting values (`persistence::StartingValues`), then the given level and
  job level (at least 1), on the given walkable cell, or the content's start without one. It is saved once (version 1)
  so the world puts it where the fixture says, not on the start of a new character. *Here.*
- A character may list `items` and `tattoos` (task 4.4): it then carries and wears exactly those (none when it lists
  none, not the starting items of a new character). An item is `{"vnum", "amount", "rarity", "upgrade", "worn" (a
  slot name) or "slot" (a pocket slot), "shell": {"grade", "level", "lines": [[option, value], …]}, "runes":
  {"level", "lines": [[rune, tier], …]}, "cellons": [[option, value], …], "fairy"}`; a tattoo is `{"skill",
  "level"}`. They are checked against the content and stored with a `created` event (`source` `fixture`); the rules
  and refusals are [`../items/instances.md`](../items/instances.md) §7, shared with the scenario runner
  (`runtime::fixture`). `scenarios/fixtures/geared.toml` is an example.
- The whole fixture is checked before anything is written: the account name, role and password, slots (distinct,
  below the slot count), names (valid, distinct without case), classes, genders, levels, maps and cells, items and
  tattoos. Unknown keys are refused. At most 16 KiB.
- Refused while the account has a session in the lobby (signed in, on the character screen, in the world, leaving,
  moving) or the world holds one of its sessions on any shard (`Runtime::sessions`, the host's records): in the world,
  or leaving with its final save not answered yet after the lobby let it go, which `players.list` does not show;
  while it applies, the account is **held**: a login of it is refused (`sessions.md` §2). *Here (council G2): a client
  that read the character list must not enter the world with a row the fixture replaces; council J3: a late final
  save must not land on a row the fixture soft-deleted.*
- Then the account (when new), the soft deletion of every listed slot and the new characters are written in one step
  (`CharacterRepository::replace_characters`, `data.md`): a name another character keeps, or an account created in
  the meantime, refuses the whole fixture and nothing changes. *Here (council G1).*
- The fixture is never logged (it carries a password): the front ends log the command's name and caller, never its
  arguments; a `$` line's arguments are in neither the wire log (`sessions.md` §8, `server.log = "trace"`) nor a
  packet capture (§8). *Here; council G3.*

## 11. The log

`server run` keeps the log's last 1024 lines (at most 256 KiB, each cut at 4 KiB) with numbers, as printed: level,
target, the message, then the fields as `name=value`. `wait.log <text>` answers the first line above `after` that holds
`text` (one word) in its level (`WARN`), its target or its message and fields; without `after`, only a line printed from now on. Timeout default 5000 ms, at most 60000; at most
16 waits at once. *Here: an agent waits for the server to log an event without reading its standard error.*

## 12. Configuration

| Key | Default | Meaning |
|---|---|---|
| `server.mode` | `production` | §4 |
| `control.mcp_bind` | absent: MCP off | MCP's address; loopback only |
| `control.token` | absent | MCP's token; `NOSVIBE_CONTROL_TOKEN` overrides it; required when MCP is on |
| `control.max_connections` | 8 | 1 to 64 |

A file that does not parse is reported by its line and column and the parser's reason cut at its first quote, never by
its text: the parser's own rendering quotes the line, and its reason may quote the value (an unquoted or mistyped
token); `server run` and `server control` print the error to standard error. The configuration's `Debug` form hides
`control.token` and `database.url`. *Here (council L1).*

## 13. Open questions

1. *Settled (owner, D32, 2026-12-04):* **MCP may run in production**, with every command but the development-only
   ones; off unless configured, loopback only, with a token (§4).
2. *Settled (D173, `docs/plan/commands.md`):* `%` is not a command prefix: `%` lines are the families' (Phase 8, D159),
   though the reference server also routes them to its command handler (§6).
3. *Settled (owner, 2026-12-04):* **the roles of each command** (§7) stay as they are; the owner adjusts them later.
4. *Settled in part (D171, D180, owner question 4 of `docs/plan/commands.md`):* the `$` answer's colours are the
   reference server's, without its `[COMMAND] ` prefix; answers read as text in each command's chat form (§6). The
   chat line width (120) and count (20) are ours and stay to be checked with the real client.
5. `player.class` leaves out what the reference server's class change also sends: `cond`, the title broadcast, the
   mate window refresh (`npinfo 0`, `p_clear`) and the reset of every skill cooldown (`sr` per skill). The new class's
   skills are other skills (their own cooldowns), so nothing waits on an old one; whether the client needs the rest
   after a class change is to be checked in play.
6. `$kick` takes a player of any role (the reference's `kick` checks none): whether a game master may kick an
   administrator is open ([`../connection/sessions.md`](../connection/sessions.md) open question 14).

[`Commands`]: ../../../crates/control/src/command.rs
