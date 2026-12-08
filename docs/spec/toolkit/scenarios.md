# Scenarios

Luau scripts that drive clients through the world, the main way agents test (plan §10.2.4). One script runs in two
modes: in the simulator (in process, virtual time, twice, against a golden transcript) and against a live dev server
(the headless client over TCP, the world's commands and the clock through MCP). Task 2.11. Code: `crates/scenario`
(the runner and its binary); scripts, fixtures and transcripts in `scenarios/`. The functions, one by one, are in
[`scenario-api.md`](scenario-api.md), generated from the runner's registration table.

Sources are named per rule: **plan** (the plan §10.2, plan phase 2, its decisions), **commands**
([`commands.md`](commands.md)), **here** (a choice made in this task, with its reason). The world's behaviour a
scenario checks has its own spec (`docs/spec/world/`); this one is about the tool.

## 1. Files

| Path | What |
|---|---|
| `scenarios/<system>/<name>.luau` | a scenario; its name is `<system>/<name>` |
| `scenarios/<system>/<name>.transcript` | its golden transcript (§4), written by `--bless` |
| `scenarios/fixtures/<name>.toml` | a fixture (§3) |
| `scenarios/api.d.luau` | the API's types, for an editor's Luau language server; generated |
| `docs/spec/toolkit/scenario-api.md` | the API's document; generated |

*Plan 2.11 and §10.2.4; here: the transcript beside its script, so a review sees both.* The generated files and the
transcripts are `linguist-generated` (`.gitattributes`): a review counts them as tool output.

`cargo run -p scenario -- api` writes both generated files from the registration table (`crates/scenario/src/api.rs`
and `shapes.rs`); a test of `scenario` fails when they are not current, so they cannot drift from what runs. *Plan
2.11: "generated type definitions and docs".*

## 2. The API, and what both modes share

Globals `setup`, `quick_login`, `login`, `find`, `assert_eq`; namespaces `world` (the world's commands), `content`
(live reload, §2.1) and `time`; a `Client` with `name`, `id`, `account`, `channel`, `join`, `send`, `expect`,
`expect_next`, `read_until`, `expect_none`, `expect_join`, `received`, `follow`, `leave`, `stats` and `items`.
Every function is written once over a backend per mode; the modes differ only where noted. *Plan §10.2.4.*

- **Entering.** `quick_login(fixture, { map, x, y, slot, channel })` applies the fixture (the place given replaces the
  played character's) and enters the world with it; `login(fixture, { slot, channel })` enters with the character as
  stored, without applying anything: how a script checks a save. Both return once the client read its **whole map
  join**, which is then in `client.join` (`find(client.join, "at")`), with nothing unread: what comes next is what the
  script's actions cause, so an `expect` never takes a packet of the join for an answer (the join's `cond` for a
  walk's). `follow` returns the same way. Several clients per script. *Plan §10.2.4 ("`quick_login(fixture, { map, x,
  y })`", "several clients in one script"); council B R7: a join read in part raced the rest live.*
- **Where a map join ends.** A join has no fixed last packet (its `gp`s and `in`s vary). A join ends with the output
  of the step that joined the map (the step whose output to the client holds its `c_info`), and a line of the
  runner's own, `JOIN_END` (`scenario_join_end`), marks that place in both modes. Live, before a client enters, the
  backend names its character to the server (`packets.mark_joins`, development only); the host then writes the line
  right after that step's output to it, read back from the flushed packets as a capture reads them (only named
  characters cost anything; never captured), and the backend lets the name go when the script ends. The simulator
  puts the same line at the same place (`Simulator::mark_join_ends`). Scripts never see it. A map change is read the
  same way with `client:expect_join()`: the next join, whole (everything before it read too); two joins queued before
  the client reads either come back one per call. *Council B S2: the backend once had the line written when it read
  the `c_info`, which put it after everything queued by then: a second join queued behind the first was read as part
  of it.* Two map changes in one step (two commands that moved the player before a flush) share one line; the reader
  then ends the first join where the second change starts (its `c_map … 0` and `mapout`, else its `c_info`), so it
  reads as two joins, as when they come in two steps. *PR #8 review (Greptile).*
- **Reading packets.** Each client keeps what it received and the script has not read. `expect(header)` takes the first
  unread packet with that header and reads everything before it too; when none comes it fails, naming the unread
  headers. `expect_next(header)` takes the next packet, which must have the header: a client's lines are handled in
  order, so after a `send` it proves that nothing came before the line's answer (a refused line said nothing).
  `read_until(header)` reads every unread packet up to the first with the header, it included, and returns them all:
  how a script that keeps a model of its client reads everything an action caused, ending at an answer it knows comes
  last (two `rest` entries: the player sits down and stands up, `scenarios/content/probe.luau`; *task 3.7*).
  `expect_none(header)` fails if an unread packet has the header and reads nothing. `received()` reads every packet
  that **has arrived**, without waiting: live, what an action causes may not have arrived yet, so a scenario waits for
  what it expects with `expect` or `expect_next` and for what it does not with `expect_none`, never with `received`
  (scenarios use it only after a wait, for what that wait proved arrived). *Here: one cursor per client keeps order
  checks possible (expect in arrival order) without ever reading a packet twice; council B R7.*
- **A packet** is a table: `header`, `line`, `words` (after the header) and, when its header has a shape, every word by
  the name its type in `packets` gives it (an entity `<kind> <id>` is `kind` and `id`; flags are booleans). The shape
  first decodes the line with that type, and its word count must be the shape's: a shape cannot drift from its packet,
  and a test reads every golden line through its shape. *Here.*
- **Time moves only when the script says**, `time.advance(ms)`, in both modes: the simulator's clock is virtual, and a
  live run freezes the server's clock (§5). It means the same in both: the clock **jumps** `ms` at once, and everything
  due by then runs once, at the new time, as `time.advance` does on a live server (commands §9): a recurring timer
  (the periodic save) runs once however many of its intervals passed and is scheduled again from the new time; ticks
  missed are skipped; maps whose idle time passed idle out. When it returns, what that caused is done: the simulator
  steps until the world is idle and nothing is due at the new time any more (saves stored and answered); live,
  `time.advance` answers once every shard ran what became due and flushed it (each shard takes the change from its
  inbox and drains the due work, `runtime.md`), then the runner waits (up to 15 s) until every save of the script's characters in the world is
  answered (`player.inspect`: `answered` reaches `sent`). A character no shard holds ("player not found") has left
  and has nothing to wait for; a shard too busy to answer ("a shard is busy") is asked again within the wait; any
  other failure (a shard gone) fails the call. *Council K10: a busy shard is not a character that left.* Work that
  is still due after the drain's batches (a timer that keeps scheduling itself at no delay, a bug) fails the call in
  both modes with the live command's error ("the clock changed, but a shard did not settle…", `runtime::UNSETTLED`):
  the clock moved all the same. *Council L5; here: the simulator's jump drains in the same 256 batches
  (`testkit::sim::DRAIN_BATCHES`).* A script that needs a timer to fire at its own time advances to it. *Plan §10.2.4 ("a 10-minute buff expires in milliseconds"); commands §9; here: a live server cannot step to
  deadlines it does not show, so both modes jump.*
- **Waiting.** In the simulator nothing is waited for: every call steps the simulator until the world has nothing
  left to do at this time, so what the world sends without time passing has arrived when the call returns, and an
  `expect` that finds nothing fails at once. Live, `expect` waits for its packet up to `within_ms` (default 5000) and
  `expect_none` watches for `within_ms` (default 1000). A connection that closed ends either wait at once: `expect`
  fails with "no `<header>` packet … (the connection is closed)" and `expect_none` passes (nothing more can come),
  also when the run's deadline would have cut the wait. *Here: virtual time cannot be spent waiting, and on the wire a
  packet takes a moment; council K8.*
- **Channel moves.** `follow()` follows the move the world sent the client (`channel.move`: `mz`, `it`, then the end
  of the connection; [`../world/channels.md`](../world/channels.md)): it reads what is left until the connection
  closes, enters the channel `mz` names with the same character and returns it as a new client (the old one stays
  closed). Live, the client connects to the address and port of `mz` with its session's key and `DAC <account>
  <slot> 0`, then `game_start`, as the game client does; the channel is the one the server list names at that whole
  address (IP and port: two channels may share a port on two addresses; council B R8), and an `mz` the list does not
  name is an error. The simulator carries the move out as the host does
  (`testkit::sim`): it waits for the save before the move, cancels the move when that save is refused or no shard
  owns the channel, then sends the client the host's own `mz` and `it` (`runtime::channel_move_packets`), closes it
  and hands its exit to the shard; `follow` enters the target channel with the account's slot. The simulator has no
  listeners, so its `mz` names a made-up address, `127.0.0.1` on port 4001 for channel 1, 4002 for channel 2, ...
  (`Simulator::channel_address`): a script reads `mz.slot`, not the address, which only a live run makes real. A
  move's ticket is taken once: a second `follow` of the same move fails in both modes, the lobby refusing the used
  `DAC` live and the simulator its used ticket (`Simulator::claim_move`), with the same error. *Plan 2.13; here: one
  script for both modes, as everywhere; council B S5: the simulator once let a used ticket in.*
- **Leaving.** `leave()` returns once the world let the character go, its final save done (live: until the server
  lists no session of its account, at most 15 s). *Here: a `login` right after it reads the saved place in both modes
  (plan D22).*
- **Commands.** `world.players`, `world.player`, `world.teleport`, `world.maps`, `world.invisible` and `world.command`
  (any command by name with a table of arguments) answer the command's JSON as Luau values. In the simulator the
  shards' commands exist (the systems' and the world's, registered as the server does) and the content commands
  (§2.1); the other host commands (`fixture.apply`, `time.*`, `wait.*`, `sessions.list`, ...) run live only, and
  their effect is the API's (`quick_login`, `time.*`, `expect`). *Commands §1, §3.* Task 4.7 adds
  `world.create_item(player, vnum, amount?, rarity?, upgrade?)` (`item.create`: the item made and where it went),
  `client:stats(stat?)` (`stats.get` for the client's character: the stats API's answer, `docs/spec/stats/api.md` §3)
  and `client:items()` (`player.items`); the stats scenarios (`scenarios/stats/`) compare the window the client was
  sent (`stat`, `cond`, `sc`) with `client:stats().window`.
- **`$` lines.** `client:send("$…")` is a command line in both modes, never a packet: the simulator takes it out of
  the session's lines as the host does (`runtime::command_line`: by the line's header, from its first word on) and runs it through the same front end
  (`control::Control::game_line`: the words placed on the parameters, the caller's role checked, the player's own
  shard running it as the player), and the answer comes back to the caller as the host writes it
  (`runtime::answer_packets`: `say` lines, green or red, nothing for a role too low). Only the shards' commands exist
  in the simulator, so a `$` line naming a host command answers "no such command" there. In the simulator a `$`
  line is answered (after the step that ran it flushed, as live) before `send` returns, so a session never has more
  than one line waiting and is never refused "too many commands at once" (commands §6: two lines waiting per session,
  one refusal per step); live, a script that sends a third `$` line before the first two are answered may be. Wait
  for a line's answer (`expect("say")`) before the next. *Commands §6; here: one script, the same behaviour in both
  modes (`scenarios/presence/invisible_by_command.luau`).*
- **`setup({ channels, seed })`** comes before anything else: the simulator's channels (1 to 8, round-robin over at
  most two shards as `world.shards`' default) and seed. A live server keeps its own seed; its channels must include
  the script's. *Here.*
- **Several channels** (task 8.2, D153): `quick_login(fixture, { channel = 2 })` and `login(fixture, { channel = 2 })`
  enter on that channel (its shard in the simulator); `client.channel` says which. The realm coordinator is part of
  the world in both modes: in the simulator it runs after each round of the shards, so what one channel sends another
  through it (a shout, a reserved operation's answer) has arrived when the call returns, as on one shard; live, the
  `expect` waits for it. `world.audit_realm()` audits the transfers (`audit.realm`, `../economy/audit.md` §3) on the
  simulator's store or the server's; `world.fail_saves` counts a joint save or a save with realm rows as one save
  (`../economy/durability.md` §6). `scenarios/realm/` uses them. *Plan D153.*
- **The VM** is Luau, sandboxed: the base functions but `require` (files relative to the working directory),
  `loadstring` (code compiled at run time), `collectgarbage` and `gcinfo` (the VM's memory, which differs between
  runs); the libraries `table`, `string`, `utf8`, `bit32`, `math`, `buffer`, `coroutine`; no `os` (the wall clock and
  the date) and no `debug`; globals read-only (a script's writes stay its own); `math.random` seeded with 1. A run is
  stopped after 120 s of wall clock or 256 MiB. The 120 s are one deadline for the whole run: the VM's interrupt stops
  a script that computes, and every wait the API makes (an `expect`'s `within_ms`, a login, a `leave`, a command, the
  saves after `time.advance`) is cut at it, failing with "the scenario ran past its wall-clock limit while it waited"
  (the interrupt cannot run inside such a wait). Live, every MCP request (each poll of a wait included) and every
  write to a connection ends by the earlier of its own limit and the run's deadline, and one the deadline cuts reports
  that error, not an I/O one. *Here: nothing a script can reach differs between two runs, and no run outlasts its
  limit; council K7.*
- **Native work is bounded too.** A script's tables are walked by native code (outside the VM's memory limit and its
  interrupt) when they become a command's arguments and in `assert_eq`. A table held in several places is walked at
  each, so a few tables that share children expand to millions of values: both walks stop at 100 000 values or 16 MiB
  of text with "more than 100000 values or … bytes of text", refuse a table that holds itself ("a table holds
  itself"), and look at the run's deadline as they go. `assert_eq` of a table with itself is true without a walk.
  *Here (council K6).*

### 2.1 Content (task 3.7)

`content.edit(files)`, `content.plan(files?)`, `content.rollback(version)`, `content.status()`, `content.check()` and
`content.reset()` change and look at the world's content as an operator does (`docs/spec/content/reload.md` §6, §8),
in both modes. *Plan (phase 3, "Scenario API").*

- **Files** are a table of path → the file's text, or `false` to remove the file: the content folder's paths, and a
  grid as a drawing (`grids/<n>.txt`), as `content.overlay` takes them. `content.edit` lays them over the content
  (`content.overlay`) and applies (`content.apply`), returning the report (`result`: `applied`, `unchanged` or
  `refused`, and then nothing changed); a path the overlay refuses fails the call, changing nothing. `content.plan`
  lays its files over too, then answers the dry run, staged as `plan` (committed by
  `world.command("content.apply", { plan = id })`). The files stay laid over until `content.reset`, which clears the
  overlay and applies: back to the folder's content (`unchanged` when nothing was laid over). *Plan; here: one way
  in, the overlay, in both modes.*
- **Live**, they are the server's own commands over MCP (the server must be in development mode for the overlay). A
  reload refused because another runs (`runtime::content_answers::CONTENT_BUSY`: a running server's watcher, or
  another operator; the scratch server does not watch) is asked again for up to 15 s. `setup` brings the folder's content back (the overlay cleared and the
  staged plan dropped, `content.overlay clear=yes drop_plan=yes`, then applied), and so does the end of a script that
  changed the content, the overlay or the staged plan (its teardown, as the clients' leaving): no script leaks its
  content or a plan into the next. A command named by an alias (`reload`) is sent by its name: MCP takes no aliases
  (`commands.md` §1). *Plan ("`setup` clears the overlay of a live server"); here:
  the end of the script too, since most scripts do not call `setup`.*
- **In the simulator**, the content commands are answered by the runner (`backend::sim_content`) as the host's
  service answers them (`runtime`'s `service::reload`): the same `content::Versions` store (the overlay, the staged
  plan, eight retained versions, rollbacks), the dry run through `Simulator::impact`, the commit through
  `Simulator::commit_content` until every shard settled, and the host's own JSON builders
  (`runtime::content_answers`), so a script reads one shape in both modes. An apply reads the content folder the
  run started from again (`content::read_folder_under`: the grids the maps with the overlay on top draw on, as the
  host's rescan reads them) and lays the overlay over it; a world built without a folder (a test) lays it over the
  files it started with, as a server without a folder does. The saved references of a removed
  map count the script's characters by the simulator's store. `content.status` has no folder, git commit, watcher or
  change log (`null`, `[]`); `at_ms` is the simulator's time. `world.command` reaches them too, by their names, tool
  names or alias (`reload`). The simulator's command front end registers them with the server's specs
  (`runtime::content_answers::content_specs`: names, the `reload` alias, parameters, roles, `content.overlay` in
  development only) and reads their arguments with its parser (`ContentCall::read`, one usage text per command): a
  script's call goes through it as MCP's does, and a player's `$reload plan=<id>` is parsed and its role checked as
  live. Each of the runner's two runs starts on a version object of its own (`Content::share`, the tables shared),
  so a run releases its start version past `retain` as a server does. *Plan ("in the simulator through the same
  `content::Versions` store and `Simulator::commit_content`"); council P3B r2 (W6, W8, W15).*
- **What differs between the modes**, so scripts do not assert it: version numbers grow per server, so a script
  compares with a version it read (`content.status().version + 1`), never with a number; a live server's `saved`
  counts every character of its database on a removed map, earlier scripts' too (a script checks its own is
  counted); `timings_us` exists live only. The shard count is the script's: `setup({ channels = 2 })` gives the
  simulator the scratch server's two shards. *Here.*
- **Transcripts** show what each content command answered, where it ran, before the packets it caused: one line
  `[<time>] <command> <answer as JSON>` (keys sorted; no times in it) for every content command but
  `content.status` (a look). *Plan ("the report goes into the transcript without timings").*

`scenarios/content/` covers each row of the reconcile table (`reload.md` §5): `grid_blocked` (a standing and a
walking player, the map told), `map_removed`, `client_map`, `portal_added`, `portal_changed`, `portal_moved`,
`portal_removed`, `base_speed`; a refused change set (`refused`), a dry run that changes nothing and its plan
committed once (`dry_run`), rollbacks (`rollback`), the release of a version past `retain` (`retention`), `$reload` in
game by an administrator, refused to a game master (`reload_in_game`, fixture `root`), and the live probe (`probe`, `reload.md` §7: every part changed
and rolled back, each checked by the reports, `content.check` and a client model per player). Fixtures `eve`, `fin`
and `gus` are the probe's players on channel 2.

Batch B's scenarios (`scenarios/world/`, task 2.13) send their packets with `client:send` (`walk`, `rest`, `dir`,
`preq`) and run `channel.move` through `world.command`; they added `client:follow` and the shapes of `rest`, `dir`,
`gp`, `cl`, `mz` and `it`. Every shape has golden lines that read through it (a test of `scenario`). *Plan 2.13.*

## 3. Fixtures

A fixture is `fixture.apply`'s argument written in TOML (plan D20: fixtures in TOML, not YAML): `account`, `password`,
`role`, and `[[characters]]` with `slot`, `name`, `class`, `gender`, `level`, `job_level`, `map`, `x`, `y`, `items`,
`tattoos` (commands §10). `naked_<class>.toml` hold a character of each class at levels 1, 50 and 99 (slots 0, 1,
2); `smith.toml` a level-10 game master who changes its own gear by command; `geared.toml` a character with every
kind of source. Unknown keys are refused; a fixture's name is a plain word (lowercase letters, digits, `_`), so it
cannot name a file outside the folder.

- **Live**, the fixture goes to `fixture.apply` as JSON, unchanged but for the place `quick_login` gives, and the
  client signs in with its password (`NoS0575`).
- **The simulator** applies it with the same rules, in the same order, with the same messages: the account's name, role
  and slots, a password for a new account (the client's rule, `lobby::rules`), an existing account's role, each
  character's slot, name, class, gender, levels and walkable place, the account not in the world, names unique without
  case; everything is checked before anything is written, so a refused fixture leaves no account and uses no
number. The character is made as `fixture.apply` makes it (`persistence::StartingValues` of its class, the first hair,
  saved once at version 1 so the world puts it where the fixture says). Accounts and characters are numbered from 1 in
  the order the script creates them; applying a fixture again replaces its characters with new ones, as the soft
  delete does live.

Scripts use `client.id` and `client.account`, never numbers: live, the database numbers them. *Commands §10; here.*

## 4. Transcripts and determinism

The simulator records every packet each client sent (`>`) and received (`<`) and every closed connection (`x`), with
the virtual time and the session (`testkit::sim::Transcript`): `[    0.000] #1 < at 1 1 12 6 2 0 1 -1`. *Plan
§10.2.3.*

- Every scenario runs **twice** in the simulator, each run on a new VM and a new simulator; the two transcripts must be
  equal line for line, else it fails at the first line that differs. *Plan §15.5.*
- The first transcript must equal the **golden file**, after its one comment line. A change fails with the first
  differing line; `scenario run --bless` rewrites the golden files, and the diff is what review reads. *Plan §10.2.3.*
- What keeps two runs equal: the simulator's virtual clock and seeded generators, its fixed-order collections and
  session numbers, accounts and characters numbered by the script, JSON objects with sorted keys, and the VM's sandbox
  (§2). Live runs are not compared: across sessions the server's order is the arrival order.

## 5. Live mode

`scenario run --live <login addr> --mcp <addr>` with the MCP token in `NOSVIBE_CONTROL_TOKEN`, against a server in
development mode (`fixture.apply` and `time.*` are development commands, commands §4) on the synthetic content: the
scenarios name its maps, items and NPCs (`crates/server/dev-synthetic.toml`; `dev.toml` loads the full `data/`).

- The run freezes the server's clock first: `time.advance 0`, refused on a running clock, tells whether it runs; if so
  `time.freeze` stops it and `time.freeze off` lets it run on when the run ends. Only that refusal (`CLOCK_RUNS`)
  says the clock runs: any other error of the probe (a shard gone or poisoned, a busy shard) ends the start before it
  sends any `time.freeze`, so the clock stays as it is. *Here: a play-tester's clock is left as it was (council B S3:
  a frozen server with a poisoned shard was once taken for a running one, and let run at the end).*
- Each scenario ends with every client closed and no session of its accounts left on the server (§2, leaving), so the
  next one applies its fixtures to accounts nobody plays.
- Every client signs in from one address: a server's login rate limit (`limits.login_attempt_burst`, 10 by default)
  must allow a run's logins (two attempts each: the login and the channel handshake).

`scenario run --scratch <server binary>` starts a scratch dev server and runs the scenarios against it: a throwaway
PostgreSQL database (`persistence::scratch`, as the tests), the synthetic content, two channels and MCP on free
loopback ports, a fresh token, the manual clock, generous login rates; stopped with SIGTERM, its database dropped.
*Plan 2.11 ("live against a scratch dev server, as Phase 1's live test starts one").*

- Its secrets are the runner's only: the MCP token is 32 bytes of the operating system's random generator in hex
  (`lobby::random::hex_token`), given to the server in its environment; the configuration (`server.toml`, whose
  database URL may carry a password) is written in a new folder of the temporary directory with a random part in its
  name, created with mode 0700, the file created with mode 0600 before anything is written. No message shows the
  administration URL with its credentials (`persistence::scratch::shown_admin_url`). *Here: another user of the
  machine could otherwise read the password or guess the token and drive the scratch server.*

- The server gets none of the runner's `NOSVIBE_*` variables: the scratch database's URL and the token are set
  explicitly. Every place that starts the binary does it through one helper (`testkit::server`): this runner, the
  server's live tests and the budget measurements (`xtask mem`, `xtask bench`). The scratch database's URL is the
  administration URL's parsed options with the database replaced (`persistence::scratch::database_url`), so a
  `dbname` parameter in `NOSVIBE_TEST_DATABASE_URL` cannot name another database. *Here: `NOSVIBE_DATABASE_URL`
  overrides the configuration's database, so a shell set up for a shared development database would otherwise let
  `fixture.apply` replace characters there.*
- The teardown is part of the run, and always runs, also after a run that failed: a server that does not stop within
  30 s of SIGTERM (it is killed), exits with a failure, or whose database is not dropped makes the run end with an
  `error teardown: …` line in the report (beside the run's own error, when it had one) and exit status 2, whatever the
  scenarios gave; so does a live run that cannot let the server's clock run again. A runner
  that panics still kills the server and drops its database. *Here: a scratch server or database left behind is a
  failure, not a footnote.*

## 6. The ladder

`AGENTS.md` §4. Rung 2: every scenario twice in the simulator against its golden file; a test of `scenario` runs it in
every `xtask check`. Rung 3: once live with `--scratch`. `xtask verify` runs both after `check` (it builds the
`server` binary for rung 3), reads the runner's report (`target/scenarios-<mode>.txt`: `pass <name>`, `fail <name>
<why>`, or `error <why>` when they could not run) and writes the counts and names into the evidence block; it fails
when a rung fails or could not run. A rung passes only when its report lists only passes **and** the runner exited 0;
an `error` line after passes (a teardown that failed) shows in the evidence with how many had passed. Exit status of
`scenario run`: 0 all passed and the run ended cleanly, 1 one failed, 2 they could not run or the run did not end
cleanly. A selection with no script in it (`scenario run scenarios/fixtures`) could not run: `error no scenario in
<paths>`, status 2, before any server starts. *Plan 2.11; here: the report and the exit status must agree, and 0 of
0 is not a pass.*

**Ctrl-C and SIGTERM** (`scenario::cancel`). `scenario run` turns the first SIGINT or SIGTERM into a cancellation
flag, looked at where the run's deadline is: the Luau interrupt, and every wait of live mode (packets, writes, the
sign-in, MCP calls, the waits for saves and for a leaving session), at least every 100 ms. An MCP call cut by the
flag ends at once, also in the middle of writing its request or reading its answer (`control::client`). The scenario
running then ends as `fail <name> interrupted by a signal`, no other one starts, and the teardown runs as after any
failure: a live run lets the server's clock run again (`time.freeze off`), a scratch run stops the server and drops
its database and folder. The report ends with `error interrupted by a signal` and the exit status is 130.

The start is cut the same way, and undoes what it may have done by then. A live start's two calls (the probe
`time.advance 0` and `time.freeze`) observe the flag; a freeze that may have changed something on the server (cut by
the signal, its answer lost, or an error the command reports after the clock changed on some shards: one gone,
poisoned or not settled) is followed by `time.freeze off`, which the first signal does not cut. Only an error the
command reports before it acts leaves the clock alone (`live::refused_before_change`: no such command, as on a
production server, not allowed, arguments that do not read, a shard without room for the change; council B R4). A scratch start makes its
database's name before anything else (`persistence::scratch::ScratchSlot`) and notes when `CREATE DATABASE` is
sent; the creation and the migrations observe the flag (every 100 ms), the connection to the administration database
gives up after 10 s, and a start cut after the creation was sent drops the database by name (within 30 s). The
server may still run that `CREATE DATABASE` (it notices the closed connection only when the statement ends) and would
commit it after the drop: the drop first cancels it and waits until its process runs no statement (at most 10 s,
`ScratchSlot::discard`; council B R5). After the
creation, the flag is looked at again before the server process starts and while the runner waits for it to listen.

The teardown's own waits are not cut by the flag; they are bounded: 15 s per leaving session, 75 s for the clock's
release (MCP's timeout), 30 s for the scratch server's stop, 10 s to reach the administration database for a drop,
10 s for the process that was sent the database's creation to end once terminated (it may still run the creation, or
not have read it yet: either would commit after the drop; council B S4), and 10 s of drops until PostgreSQL no longer
lists the database, tried again while it refuses to end a process on it (an autovacuum worker visiting it:
`persistence::scratch::refused_to_end`); a database still listed then is reported as left behind, all within the
teardown's 30 s for the discard.
A second signal exits at once with 130, without the teardown. *Here: a run stopped by hand must not leave a
development server's clock frozen, or a scratch database and its folder behind; a stalled server must not hold it
until a timeout.*

## 7. Not built

- **Swarm mode** (many bots for load and memory) is task 2.12's, in `testkit` (`testkit::swarm`), not a scenario mode.

`scenario replay <recording> [--content <folder>]` replays a shard's recording (`recorder.md`); it is the recorder's
front end, described there.

## 8. Open questions

1. **`expect_none` live is a window, not a proof**: it watches for 1 s by default. A barrier (a command answered after
   the shard handled everything before it, then the client reading up to a marker) would make it exact; the world has
   no packet a client could use as that marker yet.
2. **Type definitions unchecked by a type checker.** `scenarios/api.d.luau` follows the Luau language server's
   definition-file syntax (`declare class`, `declare function`); no Luau analyzer runs in CI, so a syntax slip there
   would only show in an editor.
3. **Live seed.** A live server keeps its own seed, so a scenario that depends on a random cell (a teleport without
   a cell, a new character's start) can differ between the modes; scenarios name their cells. Whether `setup` should
   be able to set a dev server's seed (a command) is open.
4. **Production servers.** Live mode needs `fixture.apply` and `time.*`, which a production server does not register
   (commands §4, decision D32), so a run against one stops at the start. A mode for production (scripts that only
   enter with existing accounts and watch, the clock left running) is not built.
