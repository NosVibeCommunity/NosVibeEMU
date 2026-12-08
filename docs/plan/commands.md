# Commands: readable answers, `$help`, and the reference server's command set

Detailed plan for polishing the game master command system before the project goes open source. It is not a phase of
the roadmap: it cuts across systems built in Phases 2–8. Status: **built** (tasks C.1–C.3 and their merge, C.4; the
deviations are noted in the decisions below). The owner reviews the finished batch (spec
and code together) in the `dev → main` review (D13). Decisions D171–D180 are at the end; the ones marked *brain* are
proposals for that review. When the owner is away, each owner question takes the brain's recommendation until the owner
says otherwise.

## Goal

At the end of this batch:

- a `$` line in game answers **readable text**: short sentences ("Gold set to 1,000 (+500).", "Teleported Tester to
  map 1 (12, 6).") and lists of one short line per entry. MCP and `server control` keep answering the **same JSON** as
  today, byte for byte, so agents and the scenario runner are unaffected;
- **`$help`** lists the commands the caller's role may run (and only those), grouped by topic, within the chat limits;
  `$help <command>` shows its usage, aliases, role and summary; `$help <topic>` lists one topic with summaries;
- the command set covers **every reference-server command worth having for the systems we have**, under our dotted
  names, with the reference names as `$` aliases, the reference's argument order where it makes sense, and its
  behaviour and packets where they are right;
- `docs/spec/toolkit/commands.md` §7 is the one table of every command, with its chat text.

Out of scope: commands for systems not built (raids, time-spaces, Act 4/Act 6, quests, minigames and miniland, titles,
events, battle pass, compliments, maintenance scheduling): listed under "Later" in the table so the next phases pick
them up.

## Sources

- The code as it is (`dev` `09eefe38`):
  - `crates/control/src/{service,game,command,args}.rs`: `Control::game_line` (lookup by exact name, silent on a role
    too low, `<command>: <error>` in red), `GameAnswer::{Silent, Done(String), Failed(String)}`, `game::chat_lines`
    (the answer's JSON cut into 120-character lines, at most 20; an array of strings one per line), `args::usage`;
  - `crates/runtime/src/host.rs` `answer_packets` (`say 1 <character> 12|11 <line>` per chat line);
  - `crates/game-api/src/command.rs`: `CommandSpec { name, aliases, summary, params, access, reach, handler }`,
    `CommandHandler` returning `Result<String, CommandError>` (one JSON value as text, written with `format!` in the
    systems: no system depends on `serde_json`), `CommandError::{Usage, NotFound, Refused}` with `&'static str`,
    `is_command_name` (lowercase letters, digits, `.`, `_`);
  - every `Registrar::command` / `development_command` (`grep -rn "\.command(" crates`): 60 shard commands in
    `systems/*` and `runtime/src/commands`, 30 host commands in `runtime/src/{commands,content}` and `server/src/admin.rs`;
  - `crates/persistence`: `account_bans` (migration 0001) with `add_ban`, `active_ban`, `lift_bans`; the lobby refuses a
    banned account (`lobby/src/channel.rs`); `character_by_name`; accounts' `role` column;
  - `crates/world/src/player.rs` (`Player` at its 640-byte budget; `Levels { level, job, hero }`; `Appearance` with
    gender, hair style and colour; `speed` derived from the stat sheet, D70, and checked by the stats reconciler);
  - 16 golden transcripts carry a `$` answer as JSON in a `say` line (`grep -c 'say 1 [0-9]* 1[12] [{\[]'`).
- The spec: `docs/spec/toolkit/commands.md` (read in full; §6 and §7 change, open questions 2 and 4 are settled here).
- **Reference behaviour** (`AGENTS.md` §1.1; never named here): its command framework and help module, and all 310
  `[Command]` methods of its plugins (essentials: account, help, game master, super game master, controlled game
  master, administrator, teleport, punishment, search, specialist, skills, NPC; and the activity plugins). Its
  authority order: User 0 < Vip… < Moderator 25 < BetaGameTester 30 < ControlledGameMaster 39 < GameMaster 40 <
  SuperGameMaster 500 < CommunityManager 900 < GameAdmin 1000 < Owner 1337 < Root 30000. What it does:
  - command names are matched **without case**; `$` and `%` both route to the command handler;
  - an answer is `say 1 <id> 12 [COMMAND] <message>` (green) or colour 11 (red); a command above the caller's
    authority answers **nothing**; a parse failure answers red and then runs `help <command>`;
  - `$help` (no authority) lists the commands the caller passes the checks of, primary names only, six per line
    (`" -> a, b, c, d, e, f"`), sorted by first letter only; grouped commands are never listed. `$help <command>`
    shows `$name [required] <optional>` (brackets the other way round from ours), a line per parameter, the
    description.
- **Reference defects not to copy** (written into the spec so nobody "fixes" ours back): `$help` hides every grouped
  command and sends an empty `" -> "` line when the count is a multiple of six; a failed command's message probably
  shows twice; `c_mode` always sends morph 200 (so its `morph`, `wings`, `sex` show the wrong form); `level` refuses
  exactly 150 but takes 151–255; `hlvl`, `size`, `fairylevel`, `sp perf` validate nothing; `jlvl` removes every learned
  skill and re-adds the base ones; `sr` also removes negative buffs; `kill <name>` throws when the player is not on the
  map; `charInfo` sends its dump to the target instead of the game master; `item <vnum>` alone needs a higher
  authority than `item <vnum> <amount>`, so a game master's one-word `$item` answers nothing; `ban` takes negative
  hours; two `ban` overloads (name, number) are ambiguous for a numeric name; the rune commands are empty stubs.

## Architecture

### Chat answers (D171)

**One JSON answer, two renderings.** Handlers stay as they are: one JSON value as text, which MCP and `server control`
answer unchanged. Each command **declares** how its answer reads in the chat; `control` renders it, after the shards'
answers are joined, for the `$` line only.

- `game-api` (contract): `CommandSpec` gains `chat: ChatForm`; `control` (contract): `HostSpec` and `Command` gain the
  same field. `ChatForm` is plain data in `game-api` (no dependency added):

  ```rust
  pub enum ChatForm {
      /// The generic rendering of any JSON (the default for tools: metrics, content, packets, fixtures).
      Generic,
      /// One sentence from the answer's fields (an object; for an array, its `count` and `sum.<field>`).
      Template(&'static str),
      /// An array answer: an optional head line, then one line per element, or `empty` when there is none.
      List { head: Option<&'static str>, item: &'static str, empty: &'static str },
      /// The answer's field of that name, a string or an array of strings, written by the handler
      /// (answers with several outcomes: `skill.learn`, `buff.apply`, `item.shell`, `audit.check`).
      Field(&'static str),
      /// The answer is a JSON array of strings, one line each (`stats.show`; today's special case).
      Lines,
  }
  ```

- **Templates** (`control::chat`, new module): `{path}` reads a field (`{requested.to}` nested; `{monsters:len}` an
  array's length); formats: `:n` thousands with commas (`1,000`), `:+n` signed (`+500`, `-20`), `:onoff`,
  `:yesno`, `:list` (an array comma-joined), `:utc` (microseconds since the epoch as `2026-12-08 14:00 UTC`); a
  segment in `[...]` is dropped when a field in it is `null` or missing (`"Teleported {player} to map {map} ({x},
  {y})[ on channel {channel}]."`). A template that names a field the answer lacks renders the generic form instead
  and logs a warning once per command (a bug, not a crash); a unit test per command renders a recorded answer.
- **Generic renderer** (the fallback): an object is `key: value` pairs joined by `, ` and wrapped at 120 characters
  between pairs (nested objects flattened as `a.b`; `null` left out; arrays of scalars comma-joined); an array is one
  line per element (each element rendered the same way); a string is itself. Then the existing cut: 20 lines, the last
  saying how much was left out.
- **Where content is named**, the JSON gains the definition's name next to its number (`"vnum": 1, "name": "Practice
  Sword"`; monsters, skills, cards too). Additive fields: MCP readers ignore them; it is what makes "Created 1 × Practice
  Sword." possible.
- **Allocation:** the handler writes its JSON once, as today; `control` parses it once with `serde_json` (already a
  dependency of `control`) and writes the lines. Commands are not on a hot path; nothing changes for packets.
- **`GameAnswer`** (contract, `control`): `Done(Vec<String>)` and `Failed(Vec<String>)`: the chat lines, rendered and
  cut by `control`; `runtime::answer_packets` only wraps each line in a `say`. `control::game::chat_lines` stays for
  the cut.
- **Errors** (D180), red as today:
  - a command's error: `<typed>: <message>` where `<typed>` is the name the player typed (`tp: player not found`), the
    message being the `CommandError` text, which is already plain English;
  - arguments that do not fit: `<typed>: <reason>` and a second line `Usage: $<typed> <map> [x] [y] [player]` (the
    alias typed, with `$`), as the reference shows the usage after a parse failure;
  - an unknown command: `Unknown command $<typed>. $help lists yours.`;
  - a role too low: nothing (unchanged); a shard busy or gone: `<typed>: busy, try again`.
- **Front ends:** MCP `tools/call` and `server control`: the JSON, unchanged (an error: the message as today, never the
  chat form). `$` line: the chat form. `packets.inject in` of a `$` line: the chat form, as a player sees it.
- **No `[COMMAND] ` prefix** on our lines (owner question 4): the colour already marks an answer, and the line width is
  short.

### `$help` (D172)

- Owned by `control` (it knows the whole set and the caller's role): a built-in command `help` (`Run::Help`, no
  handler outside `control`), role `player`, `[topic or command]` optional, read-only. Over MCP it answers JSON:
  `{"commands": [{"name", "aliases", "role", "usage", "summary", "topic"}]}` for the operator (every command of the
  mode), so agents get one listing with usages; the chat form is the text below.
- **Topics** are fixed in `control` by the name's first segment (no new declaration): *World* (`player.teleport`,
  `player.goto`, `player.summon`, `player.position`, `channel`, `map`, `maps`, `session`, `players`), *Character*
  (`player.*` the rest: level, class, gender, hair, speed, size, gold, reputation…), *Items* (`item`, `ground`),
  *Combat* (`combat`, `skill`, `buff`, `monster`, `effect`), *Companions* (`mate`, `sp`), *Social* (`chat`, `mail`,
  `group`, `friend`, `family`, `bazaar`, `npc`), *Accounts* (`account`, `audit`), *Server* (everything else: content,
  metrics, memory, packets, record, realm, saves, stats, time, wait, fixture, upgrade, economy). A new prefix without a
  topic falls in *Server*; a unit test lists every registered command's topic, so a new one is placed on purpose.
- `$help`: `Your commands (<n>); $help <command> or <topic> for more:` then one line per topic that has a command the
  caller may run: `World: tp, goto, summon, pos, maps, kick` (each command by its **first alias**, else its name,
  comma-joined; a topic longer than 120 characters continues on the next line). A game master's list is about 8–10
  lines, an administrator's about 12–14: inside 20. If a list ever passes 19 lines, the last says `... $help <topic> for
  the rest`.
- `$help <topic>`: one line per command of the topic the caller may run, `$<alias> <usage> - <summary>` cut at 120.
- `$help <command>` (name or any alias, without case): `$<alias> <usage>`, the summary, `Also: <other aliases and the
  dotted name>. Role: <role>.`, then one line per parameter `<name>: <summary>`. Usage brackets stay ours: `<required>
  [optional]` (the reference's are the other way round; ours are the common convention).
- A command above the caller's role, a development command in production, and a name that does not exist all answer the
  same red `help: no command <word>`: a player learns nothing about higher commands (the reference filters `$help` by
  the same checks).

### Names, aliases and roles (D173, D174)

- `$` names are looked up **without case** (`$Speed`, `$findItem`, as the reference). Names and aliases stay lowercase
  in declarations; `-` is not taken (the reference's hyphenated aliases have a plain twin: `fairylevel`, or are
  skipped). MCP keeps exact tool names.
- `%` stays the families' prefix (Phase 8, D159): open question 2 of `commands.md` is settled: `%` lines are family
  commands, not the command front end.
- Every reference name worth keeping becomes an alias of our dotted command. Where a reference name means something
  else here, the table says what wins (owner question 1 for `kill`).
- **Role mapping** for new commands (existing commands keep their roles, owner decision 2026-12-04, unless owner
  question 2 says otherwise): User → `player`; Moderator → `moderator`; BetaGameTester, ControlledGameMaster →
  `trial-gm`; GameMaster, SuperGameMaster, CommunityManager → `gm`; GameAdmin, Owner, Root → `admin`. Exception (*brain*):
  progress setters (levels, gold, reputation, specialist level) are `gm` like ours today, though the reference puts the
  hero level at GameAdmin: one rule for one kind of command.

### Game master states (D175)

`speed`, `size`, `zoom` and `godmode` are transient states of a player set by a game master: not saved, gone when the
character leaves the world, kept across map changes. They live in a `world` side table of game master overrides
(`World::gm_overrides`, keyed by `PlayerKey`, removed with the player), so `Player` stays at 640 bytes
(`player_entity_bytes` unchanged; a new budget line `gm_override_bytes` measures the side table, not enforced: it is
empty for players).

- **Speed**: the stats system's rebuild makes the speed `override.unwrap_or(sheet.speed)`; the stats reconciler and the
  movement check read the same; `cond` to the player (the reference sends it to the player only; the others see the
  speed in `mv`). `$speed` without a value (or `off`) clears it and sends `cond` again.
- **Size**: `char_sc 1 <id> <size>` to the map; `in` carries it (`in`'s size field, 10 by default per the reference's
  `size`; our `in` writes 100 today: to be checked against the reference's `in` before the task closes, open question
  3).
- **Zoom**: `guri 15 <zoom> 0 0` to the player; re-sent on each map join while set (the reference's join sends it).
- **God mode**: the damage path leaves a god-mode player's HP unchanged (the hit is still shown, with damage 0); debuffs
  still land (the reference's `godmode` is the same flag; `nodebuff` is skipped).

### Accounts (D176)

`kick`, `ban`, `unban`, `bans` and `setrank` act on accounts and sessions, which are the host's and the database's.

- `session.kick` is a `runtime` host command: the host ends the player's connection through the normal leave (final
  save, then close), on whichever shard it plays. The answer comes once the session is leaving.
- `account.ban`, `account.unban`, `account.bans`, `account.role` are `server` host commands (the server owns the
  repository, as `fixture.apply`), through the existing `account_bans` table: **no migration**. They need three
  repository methods (contract: `persistence`): `account_of_character(name) -> Option<(AccountId, CharacterId,
  String)>`, `bans(account) -> Vec<Ban>` (history, newest first, at most 20), `set_role(account, role)`. `issued_by` is
  the game master's character name, or `operator`.
- `account.ban <player> <duration> <reason>`: duration `30m`, `12h`, `7d` or `perm`; a game master up to 7 days, an
  administrator any (owner question 3); then the session is kicked when online (the lobby refuses the next login
  already). `account.unban <player> <reason>` lifts every active ban (`lift_bans`). A game master may not ban an
  account of an equal or higher role; `account.role` may not set a role at or above the caller's own (the reference's
  rule), and takes effect at the next login (the answer says so; `kick` applies it at once).

### Content searches (D177)

`item.search`, `monster.search`, `skill.search`, `buff.search`: a case-insensitive substring of the English name (and a
number matches the vnum), read through each owning system's content view (`ReadAtUse`). `Reach::Find` with no target:
every shard runs the same version, the first answer wins. MCP answers at most 100 matches by vnum, with `more: n`; the
chat shows `<n> matches for "<text>":` then `[<vnum>] <name>` lines, cut at 20 with `... $<alias> <text> page=2` for the
next page (`page` parameter).

## Command table (D178)

Columns: **Reference** (names, authority) · **Does** (what the reference does; packets) · **Ours** (`$` aliases;
*bold* = alias or behaviour added) · **Crate** · **Role** · **Contract** · **Status** · **Chat text** (template, or the
form). A `[player]` left out in game is the caller, as today.

### Existing commands

| Reference | Does | Ours | Crate | Role | Contract | Status | Chat text |
|---|---|---|---|---|---|---|---|
| `tp`, `go` (GM) | `<map>` random cell; `<x> <y>` same map, `tp` broadcast, **team mates moved too**; `<map> <x> <y>` map change | `player.teleport` (`teleport`, `tp`, ***`go`***) | runtime | gm | — | existing + alias; mates follow on `<x> <y>` (mismatch 6) | `Teleported {player} to map {map} ({x}, {y}).` (answer gains `player`) |
| `online` (CGM) | names on this channel, `Online: n` | `players.list` (`players`, ***`online`***) | runtime | gm | — | existing + alias | List: head `{count} online:`, item `{name} lv {level} {class}, ch {channel}, map {map} ({x}, {y})`, empty `Nobody online.` |
| `info`, `charInfo` (GM/GA) | character dump (online or stored) | `player.inspect` (`inspect`, ***`info`***, ***`charinfo`***) | runtime | gm | — | existing + aliases; online only | Generic |
| — | — | `sessions.list` (`sessions`) | runtime | gm | — | existing | List: item `#{session} {name} (account {account}) ch {channel}, {state}, save {save.state}` |
| `mapinfo` (GA) | reflection dump | `map.inspect` (***`mapinfo`***) | runtime | gm | — | existing + alias | Generic |
| — | — | `maps.list` (`maps`) | runtime | gm | — | existing | List: item `map {map} ch {channel} #{instance}: {players} players, {state}` |
| `changechannel` (GA) | `mz` to another channel | `channel.move` (***`changechannel`***) | portals | gm | — | existing + alias | `Moving {player} to channel {channel}.` |
| `invisible` (CGM) | toggle, `eq`, `cl`, `out`/`in` | `player.invisible` (`invisible`) | presence | gm (Q2: trial-gm) | — | existing | Field `text`: `Tester is now invisible.` / `Tester is visible again.` |
| `class`, `changeclass` (GM) | class change event | `player.class` (`class`, ***`changeclass`***) | presence | gm | — | existing + alias | `{player} is now a {class} (was {from}).` |
| `shout` (GM) | admin shout | `chat.shout` (`shout`) | chat | gm | — | existing | `Shout sent to {sum.reached:n} players.` |
| `mute` (CGM) | `<target> <minutes> <reason>`; refuses when muted | `chat.mute` (`mute`) **+ optional `reason` (Text, logged, not stored)** | chat | gm (Q2: trial-gm) | — | existing + param (mismatch 8) | `{player} is muted until {muted_until:utc}.` |
| `unmute` (CGM) | `<target> <reason>` | `chat.unmute` (`unmute`) **+ optional `reason`** | chat | gm (Q2) | — | existing + param | `{player} may chat again.` |
| `parcel`, `mail`, `gift` (Owner) | mail an item | `mail.parcel` (`parcel`, ***`gift`***) | mail | gm | — | existing + alias (`mail` not taken: reads as the mail system) | `Parcel of {requested.amount} × {requested.name} on its way to {requested.to}.` |
| `heal` (GM) | own HP/MP full, `stat` | `player.heal` (`heal`) | combat | gm | — | existing (superset: a target) | `{player} is healed.` |
| `kill` (GA: a player by name; SGM: oneself) | `int.MaxValue` hit | `player.kill` (`die`, **`kill` if Q1**) | combat | gm | — | existing; alias per Q1 | `{player} died.` |
| `butcher [range]` (GA) | kills monsters around | `monster.kill` (`kill` unless Q1, ***`butcher`***) | combat | gm | — | existing + alias | `Killed {killed:len} monsters.` |
| `addskill` (GA) | learn one skill | `skill.learn` (`skill`, ***`addskill`***) | combat | gm | — | existing + alias | Field `text`: `Learned {name} ({skill}).` / `Learned {n} skills.` / `Forgot {name}.` |
| `fs`, `killtarget` … | — | `combat.trace` (`trace`), `combat.explain` | combat | gm | — | existing | trace: Field `text` (on/off) or Lines (a hit); explain: Generic |
| `buff [duration]` (GA) | buff on self | `buff.apply` (`buff`) | buffs | gm | — | existing (superset: level, monster, mate, target) | Field `text`: `{card} on {target}: {outcome}.` / `Cleared {n} buffs.` |
| `mob` (CM) | `<vnum> <amount> [move] [hostile]` | `monster.spawn` (`mob`) | monsters | gm | — | existing (amount 1–50) | `Spawned {monsters:len} × {name} around {player}.` |
| — | — | `monster.inspect`, `stats.get`, `stats.schema`, `npc.inspect` | stats, npcs | gm | — | existing | Generic |
| — | — | `stats.show` (`stats`) | stats | gm | — | existing | Lines |
| `gold` (GM; `set gold`, `add gold` GA) | set 0..max, `gold` | `player.gold` (`gold`) | rewards | gm | — | existing (superset: `+n`, `-n`) | `{player}'s gold: {gold:n} ({delta:+n}).` |
| `level`, `lvl` (GM) | `<lvl> [mates]`, `stat`, `lev`, `in`, eff 6, 198 | `player.level` (`level`, ***`lvl`***) | rewards | gm | — | existing + alias (mismatch 2) | `{player} is level {level}, job {job}.` |
| `addxp` (GA) | xp to a target | `player.xp` (`xp`, ***`addxp`***) | rewards | gm | — | existing + alias | `{player} got {amount:n} {kind} XP: level {level}, job {job}.` |
| `reput` (GM) | `>= 0`, `fd` | `player.reputation` (`rep`, ***`reput`***) | shops | gm | — | existing + alias | `{player}'s reputation: {reputation:n}.` |
| — | — | `player.dignity` (***`dignity`***) | shops | gm | — | existing + alias | `{player}'s dignity: {dignity:n} ({icon}).` |
| `item` (GM/SGM) | `<vnum> [amount] [rare] [upgrade]` | `item.create` (`item`) | inventory | gm | — | existing, same order | `Created {amount} × {name}[ +{upgrade}][ r{rarity}] in {where}.` |
| `addshell`, `clearshell`, `generateShell`, rune stubs (GA) | shell lines | `item.shell` (`shell`), `item.runes` (`runes`), `item.cellon` (`cellon`) | inventory | gm | — | existing | Field `text` (one line per line of the item) |
| `addtattoo`, `removetattoo`, `tattooinfo` (GA) | tattoos | `player.tattoo` (`tattoo`, ***`addtattoo`***) | inventory | gm | — | existing + alias | Field `text` |
| `seeinv` (CGM) | shows the target's inventory as one's own | `player.items` (`items`) | inventory | gm | — | existing (text list, not the window) | Field `text`: one line per item `{slot}: {amount} × {name} +{upgrade} r{rarity}` |
| — | — | `item.transfer` (`give`) | runtime | gm | — | existing | `Gave {amount} × {name} to {to}.` |
| `addmate`, `addpartner` (GM) | new pet/partner | `mate.add` (`mate`, ***`addmate`***) | companions | gm | — | existing + alias (`addpartner`: `$mate <vnum> kind=partner`) | `{player} got {kind} {name} lv {level} (slot {slot}).` |
| `refreshmate`, `checkmate` | — | `mate.remove`, `mate.level`, `mate.list`, `mate.kill` | companions, combat | gm | — | existing | `Removed {kind} {slot}.` / `{kind} {slot} is level {level}.` / List `{kind} {slot}: {name} lv {level}[, team]` / `{kind} died.` |
| `setsp` (GA) | basic SP points | `sp.points` (`sppoints`, ***`setsp`***) | specialists | gm | — | existing + alias | `{player}'s SP points: {normal:n} + {additional:n}.` |
| `sp` (GA: transform) | — | `sp.set` (`sp`) | specialists | gm | — | existing | `{player}'s card: level {level}, XP {xp:n}, points {points:list}, wings {wings}.` |
| `family addxp` (GA) | FXP | `family.xp` (`fxp`), `family.inspect` (`family`) | families | gm | — | existing | `{amount:n} FXP for family {family}.` / Generic |
| — | — | `group.list` (`groups`), `group.sharing` (`sharing`) | groups | gm | — | existing | List `#{group} {mode}: {members:list}` / `Share mode: {mode}.` |
| — | — | `bazaar.medal` (`medal`) | bazaar | gm | — | existing | `{player}'s medal lasts until {medal_until:utc}.` |
| `stat`, `entities`, `targetInfo`, `debug` (GA) | server rates, dumps | `metrics`, `memory`, `metrics.reset`, `sessions.list` | runtime | gm/admin | — | existing | Generic |
| `recv`, `recvtarget` (GA) | raw packet to a client | `packets.inject` (`inject`) | runtime | admin, dev | — | existing (dev only, D32: no alias) | Generic |
| — | — | `packets.capture`, `packets.mark_joins`, `wait.packet`, `wait.log`, `time.*`, `record.*`, `realm.*`, `content.*`, `fixture.apply`, `saves.fail`, `upgrade.force`, `economy.attempt`, `audit.realm`, `audit.check` (`audit`) | runtime, server, rewards | as today | — | existing | Generic; `audit.check`: Field `text` (`Audit clean.` or one line per problem) |

### New commands

| Reference | Does | Ours | Crate | Role | Contract | Chat text |
|---|---|---|---|---|---|---|
| `help` (none) | lists commands; usage | `help` (D172) | control | player | control | §`$help` |
| `speed [n]` (CGM; no value: GM) | 1–59, `cond` to self; no value: back to the sheet's | `player.speed` (`speed`): `[speed: 1–59 or off] [player]` | stats | trial-gm | world (side table) | `{player}'s speed: {speed}[ (own {sheet})].` |
| `hlevel`, `hlvl` (GA) | hero level, hero XP 0, full HP/MP, `stat`, `st`, `sc`, `lev` | `player.hero_level` (`hlvl`, `hlevel`, `herolevel`): `<level> [player]`, 0..content's highest | rewards | gm | — | `{player} is hero level {hero}.` |
| `jlevel`, `jlvl`, `joblvl`, `joblevel` (GM) | job level, job XP 0, `lev`, `in`, eff 8 (and resets skills: not copied) | `player.job_level` (`jlvl`, `jlevel`, `joblvl`, `joblevel`): `<level> [player]`; adventurer max 20 | rewards | gm | — | `{player} is job level {job}.` |
| `splevel`, `splvl` (GM) | worn card's level, XP 0, `lev`, `in`, eff 8; refused without a card | `sp.level` (`splvl`, `splevel`): `<level> [player]` (shares `sp.set level`'s code) | specialists | gm | — | `{player}'s {card} is level {level}.` |
| `sp perf`, `perfection` (GM self, GA target) | the card's perfection values | `sp.perfection` (`perf`, `perfection`): `<count> <values…: 8 numbers> [player]` (*built*: 9 numbers, the count of perfections done first), each within the content's caps (D139) | specialists | gm | — | `{player}'s {card} perfection: {values:list}.` |
| `spcd` (SGM) | ends the transform cooldown | `sp.cooldown` (`spcd`): `[player]` | specialists | gm | — | `{player} may transform again.` |
| `sex` (GM) | toggles gender: `msg 0`, `eq`, `p_sex`, `in`, `c_mode`, eff 196 | `player.gender` (`sex`, `gender`): `[gender: male, female] [player]` (toggles without); saved | presence | gm | packets (`p_sex`) | `{player} is now {gender}.` |
| `haircolor` (GA) | `eq` to the map | `player.hair_color` (`haircolor`): `<colour> [player]`, `ids::HairColor`'s range; saved | presence | gm | — | `{player}'s hair colour: {color}.` |
| — (none) | — | `player.hair_style` (`hairstyle`): `<style> [player]`; saved; `eq` to the map (*here*: the appearance has it, a game master needs it after `sex`) | presence | gm | — | `{player}'s hair style: {style}.` |
| `size` (GM) | `char_sc` to the map | `player.size` (`size`): `<size: 1–50, 10 normal> [player]` (D175) | presence | gm | world (side table), packets (`char_sc`) | `{player}'s size: {size}.` |
| `zoom` (GM) | `guri 15 <zoom> 0 0` | `player.zoom` (`zoom`): `<zoom> [player]` (D175) | presence | gm | world (side table) | `{player}'s zoom: {zoom}.` |
| `eff` (GA) | `eff 1 <id> <vnum>` around | `effect.play` (`eff`): `<effect> [player]`, to the map (to the player alone when it is an invisible game master) | presence | gm | — | `Effect {effect} on {player}.` |
| `godmode` (GM) | toggle, no damage | `player.godmode` (`godmode`): `[state: on, off] [player]` (D175) | combat | gm | world (side table) | `God mode {state:onoff} for {player}.` |
| `sethp [mates]` (GA) | sets HP, `stat`, `st` | `player.hp` (`sethp`): `<hp: 1..max> [player]`; 0 refused (`$die`) | combat | gm | — | `{player}'s HP: {hp:n}/{hp_max:n}.` |
| `setmp [mates]` (GA) | sets MP | `player.mp` (`setmp`): `<mp: 0..max> [player]` | combat | gm | — | `{player}'s MP: {mp:n}/{mp_max:n}.` |
| `skillreset`, `resetcd`, `resetcooldown`, `sr` (SGM) | cooldowns cleared, `sr` per skill (and negative buffs removed: not copied) | `skill.reset_cooldowns` (`sr`, `resetcd`, `resetcooldown`, `skillreset`): `[player]` | combat | gm | — | `{player}'s cooldowns reset ({skills} skills).` |
| `clearinv` (GA) | takes off and deletes everything | `item.clear` (`clearinv`): `[pocket: equipment, main, etc, all] [worn: yes, no] [player]`; `destroyed` item events; saved | inventory | admin | — | `Cleared {items} items from {player}.` |
| `removeitem` (GA) | `<target> <slot> <type> [amount]` | `item.remove` (`removeitem`): `<pocket> <slot> [amount] [player]`; `destroyed` events | inventory | admin | — | `Removed {amount} × {name} from {player}.` |
| `fairylevel`, `flvl`, `flevel` (SGM) | worn fairy's element rate, `pairy` | `item.fairy` (`fairylevel`, `flvl`, `flevel`): `<rate> [player]`, 0..the content's cap; `pairy` to the map | inventory | gm | — | `{player}'s fairy: {rate}%.` |
| `drop` (GA) | `<vnum> <amount>` on the ground at one's feet | `item.drop` (`drop`): `<vnum> [amount] [player]`; owner-free ground item | rewards | gm | — | `Dropped {amount} × {name}.` |
| `cleardrops [range]` (GA) | removes ground items, `out` | `ground.clear` (`cleardrops`): `[radius: 1–30] [player]` | rewards | gm | — | `Removed {removed} items from the ground.` |
| `searchitem`, `finditem` (GM) | `[vnum] name` per match | `item.search` (`searchitem`, `finditem`): `<text> [page]` (D177) | inventory | gm | — | List: head `{count} matches for "{text}":`, item `[{vnum}] {name}` |
| `searchmonster`, `findmonster`, `searchmob` (GM) | same | `monster.search` (`searchmonster`, `findmonster`, `searchmob`) | monsters | gm | — | same |
| `searchskill`, `findskill` (GM) | same | `skill.search` (`searchskill`, `findskill`) | combat | gm | — | same |
| `searchbuff`, `findbuff` (GM) | same | `buff.search` (`searchbuff`, `findbuff`) | buffs | gm | — | same |
| `position`, `pos` (GM) | `MapId: m \| X: x \| Y: y \| Dir: d` | `player.position` (`pos`, `position`): `[player]` | runtime | gm | — | `{player}: map {map} ({x}, {y}), facing {direction}, channel {channel}.` |
| `goto` (CGM) | the caller to the target's map and cell; same channel | `player.goto` (`goto`): `<player>`; refused on another channel (`on channel <n>: $changechannel first`) | runtime | trial-gm | — | `Went to {player} on map {map} ({x}, {y}).` |
| `summon` (GM) | the target to the caller | `player.summon` (`summon`): `<player>`; same channel only | runtime | gm | — | `Summoned {player} to map {map} ({x}, {y}).` |
| `unstuck` (User) | re-joins the same map at the same cell | `player.unstuck` (`unstuck`), no parameter (the caller); 30 s cooldown, refused while trading (owner question 5) | runtime | player | — | `Map reloaded.` |
| `kick`, `kick-id` (GM) | disconnects, across channels | `session.kick` (`kick`): `<player>` (D176) | runtime | gm | — | `Kicked {player} (channel {channel}).` |
| `ban` (GM by name, CGM by id) | `<name> <hours ≤168> <reason>`, saved, kicked | `account.ban` (`ban`): `<player> <duration> <reason>` (D176) | server | gm | persistence (repository methods) | `{player}'s account is banned until {until:utc}: {reason}.` / `... banned for good: ...` |
| `unban` (GM) | `<name or id> <reason>` | `account.unban` (`unban`): `<player> <reason>` | server | gm | persistence | `{player}'s account is unbanned ({lifted} bans lifted).` |
| `penaltyinfo` (GM) | the account's penalties | `account.bans` (`penaltyinfo`, `bans`): `<player>` | server | gm | persistence | List: item `{starts:utc} to {ends:utc}: {reason} (by {issued_by})[, lifted: {lift_reason}]`, empty `No bans.` |
| `setrank`, `ranks` (Root) | sets the account's authority, not above one's own | `account.role` (`setrank`): `<player> <role>` | server | admin | persistence | `{player}'s account is now {role} (from the next login).` |
| `fl` (User) | friend request by name | `friend.add` (`fl`): `<name>`; the caller only; the same path as `fins` (realm name lookup) | friends | player | — | Field `text` (the friends system's own messages) |
| `bl` (User) | blacklist by name | `friend.block` (`bl`): `<name>` | friends | player | — | Field `text` |
| `pinv` (User) | group invite by name | `group.invite` (`pinv`): `<name>`; same map rules as `pjoin` | groups | player | — | Field `text` |
| `family-cooldown` (GA) | clears the family rejoin cooldown | `family.cooldown` (`familycooldown`): `<player>` | families | admin | — | `{player} may join a family now.` |

New: **39** commands (the rows of this table). Aliases added to existing commands: **18** (`go`, `online`, `info`,
`charinfo`, `mapinfo`, `changechannel`, `changeclass`, `gift`, `butcher`, `addskill`, `lvl`, `addxp`, `reput`,
`dignity`, `addtattoo`, `addmate`, `setsp`, and `kill` moved per Q1); one optional parameter added (`reason` on `mute`
and `unmute`). Renames of dotted names: **none** (MCP names stay stable for agents and scenarios).

### Skipped, and why

| Reference | Why |
|---|---|
| `morph`, `wings` | the form is the specialists' (D111); the reference's `c_mode` is broken (morph 200); later with costumes |
| `kill-all`, `clear-channel`, `tp-all`, `all`, `rain`, `map-gift`, `parcel-all`, `gift-all` | mass actions on every player: not wanted before open source; a later events batch |
| `nocd`, `nodebuff`, `nolimit`, `gmmode`, `debug`, `vfx`, `recurrent-walk-bubble`, `clearchat`, `fcancel`, `sound`, `mapdance`, `mapmusic` | cheats or client cosmetics with no test value beyond `godmode` and `sr`; `fcancel` works around a client bug we do not have |
| `check-monster`, `checkmate`, `targetInfo`, `entities`, `mapinfo` dump, `charInfo` dump, `stat`, `list-hw`, `char-stats`, `skillscd`, `check-pos`, `checkoptions`, `tattooinfo` | dumps covered by `player.inspect`, `map.inspect`, `monster.inspect`, `stats.get`, `combat.explain`, `player.items`; hardware IDs are not collected |
| `increase-level`, `set …`, `add …` (GA groups) | covered by `level`, `xp`, `gold +n`, `rep` with a target |
| `duplicate`, `resistances`, `setitemdate`, `pearl`, `quest-item`, `sp <vnum>` (card) | duplication breaks the audit; refund tools; `item.create` covers making items |
| `removebuff`, `clear-buff`, `bufftarget` | `buff clear` and `buff … monster=` cover them |
| `addrune`, `infoRune`, `clearrune`, `rmrune` | empty stubs there; `item.runes` covers it |
| `jerico`, `mobs`, `fill-mobs`, `quest-mob`, `map-respawn`, `npcadd`, `cportal`, `rportal`, `map-create` | spawn variants and map editing: content is data-driven and live-reloaded; `mob` covers tests |
| `change-name`, `force-cache`, `flush-all` | renames need a lobby flow; no cache; saves are write-behind with versions (`saves.md`) |
| `language`, `invite`, `mfield`, `mjoin` | one language; miniland later |
| `note` (Owner) | a GM note is a mail system decision (notes are player to player, D165); later |
| `bazaar unlist…`, `itemtoggle …` | moderation tools for a live market: later with the operator's console |
| `completed-ts`, `act4*`, `caligor`, `fernon`, `dungeon`, `act6`, `aib`, `ic`, `icebreaker`, `lod-start`, `lol`, `meteorite`, `quest …`, `raid*`, `rbb`, `ts`, `family mission/achievement`, `addtitle`, `removetitle`, `unlockalltitles`, `bp-reset`, `refresh-c`, `buffpack`, `miniland …`, `points`, `status`, `schedule`, `maintenance`, `feature`, `service`, `channel-list`, `channel <name>` | **later**: systems not built (Act 4/6, raids, time-spaces, events, quests, titles, battle pass, compliments, NPC buffer packs, miniland, maintenance); `channel <name>` is `inspect`'s channel field |
| `unlockallclassskills`, `unlockallpassives`, `clear-passives`, `removeskill` | `skill all` and `skill forget` cover them |

## Mismatches with the reference

1. **`kill`**: the reference's `$kill <name>` kills a player (`$kill` alone kills oneself), `$butcher` kills monsters;
   ours `$kill` kills monsters around. *Recommendation* (owner question 1): follow the reference (`kill` →
   `player.kill`, `butcher` → `monster.kill`; `die` stays). No scenario types `$kill`.
2. **`level`**: reference `<level> [mates]`; ours `<level> [job]`. Keep ours (the job level is also `jlvl` now); mates
   have `mate.level`. Its refusal of exactly 150 is a bug, not copied.
3. **`jlvl`** removes every learned skill and re-adds the class's base ones: not copied (learned skills are the skills
   system's, `../spec/combat/skills.md`); the job level, its experience, `lev` and effect 8 are.
4. **`gold`**: reference sets only; ours also adds and takes (`+n`, `-n`) through the gold path. Kept.
5. **`speed`**: the reference keeps the custom speed on the player until `$speed` alone; ours the same, but not saved
   (D175). Range 1–59 as the reference.
6. **`tp <x> <y>`** moves the team's companions with the player (a `tp` each): ours leaves them. *Do*: move the team
   mates standing on the map with it (`runtime` world commands; companions' positions), as the reference.
7. **`tp <map>`** without the map existing throws there; ours answers `no such map`. Kept.
8. **`mute`** takes a reason and refuses an already muted player; ours: `reason` optional (logged), a new mute replaces
   the old one (a game master shortens or extends it). *Brain.*
9. **`ban`** in hours up to 168; ours a duration word, longer for administrators (owner question 3).
10. **Roles**: `invisible`, `mute`, `unmute`, `goto`, `online`, `speed` are ControlledGameMaster commands there (our
    `trial-gm`); ours `gm` for the existing ones. Owner question 2.
11. **`sr`** also removes negative buffs there: not copied (a cooldown reset is not a cleanse; `buff clear` is).
12. **`heal`, `item`, `skill`** act on oneself there; ours take a target too. Kept (supersets).
13. **`$help`** lists only ungrouped commands there; ours every command the role allows, by topic.
14. **Answer prefix** `[COMMAND] `: not taken (owner question 4).
15. **Names without case** there; ours from this batch on (D173).
16. **`%`** is a second command prefix there; ours is the families' (D173).
17. **`sex`** only toggles there; ours toggles or takes the gender.

## Notes for implementers

- **Packets** (check field order against the reference's server packets before writing them; contract: `packets`):
  `p_sex <gender>`; `char_sc 1 <id> <size>`; `guri 15 <zoom> 0 0` (server to client); `sr <cast id>` exists
  (`packets/src/combat`); `cond`, `lev`, `eq`, `c_mode`, `eff`, `fd`, `cl` exist. `pairy` for the fairy: check whether
  `inventory` already writes it.
- **Persistence**: no migration. Repository trait methods (D176) in the Postgres and memory stores and the shared
  repository test suite.
- **Saved changes**: gender, hair colour and style ride the character snapshot (`appearance`); `item.clear` and
  `item.remove` write `destroyed` item events, so `audit.check` stays clean; levels and hero level as `player.level`
  does today.
- **Golden transcripts**: the 16 transcripts with a JSON `say` line are blessed again once the chat forms land
  (`cargo run -p scenario -- run --bless`), and the diff reviewed: only those `say` lines change. Scenarios that read
  a `$` answer's text (`items/command_lines.luau`, `combat/trace.luau`, `content/reload_in_game.luau`'s usage line)
  are updated to the new texts.
- **Determinism**: the template renderer runs in `control` (outside the game crates); `:utc` formats with a fixed
  civil-date function, no locale. Game master overrides are world state set by commands, so the recorder replays the commands
  that set them during a recording, and its snapshot keeps those set before it (`gm=` on the `player` line, additive in
  format 14, read as none when absent: council R1-4, `docs/spec/toolkit/recorder.md`).

## Tasks and batches (D179)

One batch, one branch `feature/commands-polish`, one council and one pull request into `dev`. Three tasks; at most two
agents compile at once. Task 1's first commit is the contract every other task builds on.

### C.1 Output framework, `$help`, host and world commands (contract: `game-api`, `control`, `persistence`)

- **First commit (contract):** `ChatForm` and `CommandSpec::chat` in `game-api`; `HostSpec::chat`, `Command::chat`,
  `GameAnswer` lines in `control`; every existing registration given `chat: ChatForm::Generic` mechanically (so every
  crate compiles); `runtime::answer_packets` taking lines.
- **Then:** `control::chat` (templates, generic renderer, cut) with unit tests; `$help` (D172) and its MCP form; names
  without case; error and usage lines (D180); chat forms of the `runtime`, `server` and `portals` commands; new
  `player.position`, `player.goto`, `player.summon`, `player.unstuck`, `session.kick`, `account.ban`, `account.unban`,
  `account.bans`, `account.role`; the repository methods; team mates following `tp <x> <y>`; aliases on the world
  commands.
- **Owns:** `crates/game-api/src/command.rs`, `crates/control`, `crates/runtime/src/{host.rs,commands/,content/commands.rs}`,
  `crates/server/src/admin.rs`, `crates/persistence` (repository methods), `crates/systems/portals/src/commands.rs`.
- **Scenarios:** `scenarios/commands/` (`help.luau`: a player, a game master and an administrator see their lists;
  `$help <command>`, `$help <topic>`, a higher command's help refused like an unknown one; `chat_text.luau`: green
  sentences and lists; `errors.luau`: usage line, unknown command, silent above the role, case-insensitive names);
  `scenarios/world/{goto_summon,position,unstuck}.luau`; `scenarios/accounts/{kick,ban}.luau` (a banned login refused;
  live-only if the simulator's login does not go through the lobby's ban check: then a repository test covers it in
  the simulator rung).
- **Spec:** `docs/spec/toolkit/commands.md` (§6 rewritten for chat forms, a new §`$help`, §7 the whole table, open
  questions 2 and 4 settled); `docs/spec/lobby/sessions.md` (bans and kicks); `docs/spec/characters/data.md`
  (repository methods).
- **Effort:** medium-high.

### C.2 Character and progression (contract: `world` side table, `packets`)

- **Delivers:** chat forms and aliases of `presence`, `rewards`, `shops`, `stats`, `specialists`, `companions`
  commands; new `player.speed`, `player.hero_level`, `player.job_level`, `sp.level`, `sp.perfection`, `sp.cooldown`,
  `player.gender`, `player.hair_color`, `player.hair_style`, `player.size`, `player.zoom`, `effect.play`; the game
  master overrides side table (D175) with its `gm_override_bytes` measure; `p_sex`, `char_sc`, `guri 15`.
- **Owns:** `crates/systems/{presence,rewards,shops,stats,specialists,companions}`, `crates/world/src/gm.rs` (new side
  table), `crates/packets/src/{world,movement}` additions.
- **Scenarios:** `scenarios/presence/{gender,hair,size_zoom,effect}.luau`, `scenarios/stats/speed_override.luau`,
  `scenarios/rewards/{hero_level,job_level}.luau`, `scenarios/specialists/{sp_level,perfection,cooldown}.luau`.
- **Spec:** `docs/spec/toolkit/commands.md` §7 rows; `docs/spec/world/visibility.md` (size in `in`),
  `docs/spec/stats/api.md` (speed override), `docs/spec/rewards/experience.md`, `docs/spec/specialists/cards.md`.
- **Depends on:** C.1's first commit. **Effort:** medium.

### C.3 Combat, items, searches and social (no contract beyond C.1's)

- **Delivers:** chat forms and aliases of `combat`, `buffs`, `monsters`, `inventory`, `chat`, `mail`, `groups`,
  `families`, `bazaar`, `npcs` commands; new `player.godmode`, `player.hp`, `player.mp`, `skill.reset_cooldowns`,
  `item.clear`, `item.remove`, `item.fairy`, `item.drop`, `ground.clear`, `item.search`, `monster.search`,
  `skill.search`, `buff.search`, `friend.add`, `friend.block`, `group.invite`, `family.cooldown`; `reason` on
  `mute`/`unmute`; the `kill`/`butcher` aliases per owner question 1. `player.godmode` reads C.2's side table: C.3
  starts after C.2's first commit of `world/src/gm.rs`, or C.2 writes that file in its first commit for both.
- **Owns:** `crates/systems/{combat,buffs,monsters,inventory,chat,mail,groups,friends,families,bazaar,npcs}`,
  `crates/systems/rewards/src/drops.rs` (drop and ground clear; C.2 owns the rest of `rewards`).
- **Scenarios:** `scenarios/combat/{godmode,vitals,cooldowns}.luau`, `scenarios/items/{clear,remove,fairy,search}.luau`,
  `scenarios/monsters/search.luau`, `scenarios/rewards/ground.luau`, `scenarios/social/player_commands.luau` (`$fl`,
  `$bl`, `$pinv` by a player; `$help` shows them).
- **Spec:** `docs/spec/toolkit/commands.md` §7 rows; `docs/spec/combat/{hits,skills}.md`,
  `docs/spec/items/commands.md`, `docs/spec/rewards/drops.md`, `docs/spec/chat/chat.md`, `docs/spec/social/*.md`.
- **Depends on:** C.1's first commit. **Effort:** medium.

### Order

| Step | Tasks |
|---|---|
| 1 | C.1 first commit (contract) |
| 2 | C.1 rest ∥ C.2 |
| 3 | C.3 (when C.1 or C.2 ends and frees a build slot) |
| 4 | Bless the goldens, `xtask verify`, council, fix, pull request into `dev`, CI green, merge |

## Done when

- `cargo xtask verify` passes on `feature/commands-polish` and CI is green.
- Every command has a chat form other than `Generic` unless it is a tool (the table's "Generic" rows), each with a unit
  test rendering a recorded answer; no `$` answer in any golden transcript is raw JSON.
- MCP and `server control` answers are unchanged: the scenarios that call commands over MCP pass without a new golden.
- `$help` for a player, a game master and an administrator lists exactly the commands their role allows, in at most 20
  lines; no development command appears in production (a test builds a production `Commands`).
- The new commands' scenarios pass twice in the simulator with equal goldens and once live.
- The owner, in the real client: types `$help`, `$help tp`, `$speed 40`, `$sex`, `$hlvl 10`, `$jlvl 20`, `$splvl 50`,
  `$reput 10000`, `$gold +1000`, `$pos`, `$goto`, `$summon`, `$searchitem sword`, `$sr`, `$godmode`, `$kick`, `$ban`
  and `$unban` on a test account, and reads every answer.

## Decisions

| # | Question | Answer |
|---|---|---|
| D171 | How a `$` answer reads | Handlers keep one JSON answer; each command declares a `ChatForm` (`Generic`, `Template`, `List`, `Field`, `Lines`) in `game-api`; `control` renders it for the `$` line only after the join; MCP and `server control` answer the JSON unchanged; content numbers gain names in the JSON. *Brain.* |
| D172 | `$help` | A `control` built-in, role `player`, filtered by the caller's role and the mode; topics fixed by name prefix; `$help`, `$help <topic>`, `$help <command>`; higher commands answer like unknown ones; JSON listing over MCP. *Brain; reference behaviour for the filtering.* |
| D173 | Names | Looked up without case; reference names as aliases (no `-`); no dotted name renamed; `%` stays the families' (settles `commands.md` open question 2). *Brain; reference behaviour for case.* |
| D174 | Roles of new commands | User → player, Moderator → moderator, BetaGameTester and ControlledGameMaster → trial-gm, GameMaster, SuperGameMaster, CommunityManager → gm, GameAdmin and above → admin; progress setters gm. Existing roles unchanged (owner, 2026-12-04) unless owner question 2. *Brain.* |
| D175 | Speed, size, zoom, god mode | Transient game master overrides in a `world` side table, not saved, kept across maps, gone at logout; `Player` stays 640 bytes. *Brain.* |
| D176 | Kicks, bans, roles | `session.kick` in `runtime` (*built as a world (shard) command*: the shard ends the session through the normal leave, `Request::Disconnect`, wherever the player plays; no host command needed); `account.{ban,unban,bans,role}` in `server` over the existing `account_bans` table and three repository methods, no migration; duration words; no ban or role at or above the caller's role. *Brain; reference behaviour.* |
| D177 | Content searches | One per kind in its owning system, name substring or vnum, `Reach::Find`, paged in the chat, at most 100 over MCP (*built*: `game_api::search`, pages of 18 by default so the head and the foot fit the chat's 20 lines, `limit` 1 to 100 per page over MCP; a trailing ` page=<n>` in the text is the page). *Brain; reference behaviour.* |
| D178 | The command set | The tables above: 39 new commands, 18 aliases, no renames, the rest skipped or later with reasons. *Brain; owner's list (2026-12-08).* *Built*: 117 commands in development (every name and alias once: `kill` is `player.kill`'s, `butcher` `monster.kill`'s, `kick` `session.kick`'s); `player.size` takes 1 to 255 with 100 normal (open question 1: the player entity's size is 100); the gender and hair colour are saved (task C.4); 35 tools keep the generic chat form (`server`'s `chat_forms` test lists them). |
| D179 | How it is cut | One batch `feature/commands-polish`, tasks C.1 (framework, host, accounts), C.2 (character, progression), C.3 (combat, items, searches, social). *Brain.* |
| D180 | Errors in the chat | Red, `<typed>: <message>`; a usage line `Usage: $<typed> …` after argument errors; `Unknown command $x. $help lists yours.`; silence above the role. *Brain; reference behaviour for usage after a parse failure and for silence.* |

## Questions only the owner can answer

Each takes the brain's recommendation until the owner says otherwise.

1. **What `$kill` does.** The reference's `$kill <name>` kills a player and `$butcher` kills monsters; ours `$kill`
   kills monsters. *Recommendation:* follow the reference (`$kill` a player, `$butcher` monsters, `$die` stays).
2. **Roles of the reference's controlled game master commands.** There, `invisible`, `mute`, `unmute`, `goto`,
   `online` and `speed` are open to the rank below game master (our `trial-gm`); ours are `gm`. *Recommendation:* new
   commands follow the reference (`goto`, `speed` at `trial-gm`); existing ones stay `gm` until you say otherwise; and
   `mute`/`unmute` open to `moderator` (it is the moderator's job: "moderates chat").
3. **Ban limits.** *Recommendation:* a game master up to 7 days (the reference's 168 hours), an administrator any
   length including permanent; nobody bans an equal or higher role.
4. **The `[COMMAND] ` prefix** on answers, as the reference writes. *Recommendation:* no prefix; the green colour says
   it.
5. **Player commands.** *Recommendation:* players get `$help`, `$unstuck` (30 s cooldown, refused while trading),
   `$fl`, `$bl` and `$pinv`; nothing else.
6. **Language of the chat texts.** *Recommendation:* English, written in the code with the command; translated texts
   later through the content's client texts if wanted.

## Open questions (not the owner's)

1. Whether `char_sc` and the size field of `in` use 10 (the reference's normal size) or 100 (our `in` today): read the
   reference's `in` and check in the client.
2. Whether the client needs `zoom` re-sent after each map join, or keeps it.
3. Whether `pairy` after `item.fairy` goes to the map or the player alone (the reference: the player alone; the map
   sees the fairy in `in`).
