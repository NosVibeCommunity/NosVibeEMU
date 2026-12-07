# The scenario API

<!-- Generated from the runner's registration table (crates/scenario/src/api.rs, shapes.rs) by `cargo run -p scenario -- api`: do not edit. -->

What a scenario script calls, in both modes. How scenarios run, their transcripts and how determinism is kept: [`scenarios.md`](scenarios.md). The types are also in `scenarios/api.d.luau` for an editor.

## Functions

- `setup(options: Setup)`: Lays the world out; only before anything else.
- `quick_login(fixture: string, options: QuickLogin?): Client`: Applies the fixture `scenarios/fixtures/<fixture>.toml` (`fixture.apply`), the character put on the place given, and enters the world with it. Returns once the client read its whole map join (`client.join`), with nothing unread: what comes next is what the script's actions cause.
- `login(fixture: string, options: Login?): Client`: Enters the world with the account of a fixture applied before and its stored character, as it was saved: how a script checks what the world saved. Returns as `quick_login` does, its map join in `client.join`.
- `find(packets: { Packet }, header: string): Packet`: The first of the packets with this header (`client.join`, what `expect_join` returns); fails, naming their headers, when there is none.
- `assert_eq(actual: any, expected: any, what: string?)`: Fails unless the two are equal (tables: the same keys with equal values), saying what differs.

## `world`

- `world.players(): { Json }`: Every player in the world (`players.list`).
- `world.player(name: string): Json`: One player in detail (`player.inspect`).
- `world.teleport(name: string, map: number?, x: number?, y: number?): Json`: Moves a player (`player.teleport`'s three forms): `map` alone, to a random walkable cell of the map; `map, x, y`, to that cell by a map change, even on its own map; `nil, x, y`, on its own map at once (`tp`).
- `world.maps(map: number?): { Json }`: The open map instances, of one map or all (`maps.list`).
- `world.invisible(name: string, on: boolean?): Json`: Makes a game master invisible (`true`), visible (`false`), or the other of the two (`player.invisible`).
- `world.create_item(name: string, vnum: number, amount: number?, rarity: number?, upgrade: number?): Json`: Creates an item for a player (`item.create`): in the first free slot of its pocket, onto an equal stack first, its rarity bonus rolled with the shard's generator; the answer names its number, pocket and slot.
- `world.audit(name: string): Json`: Audits a character against what is stored (`audit.check`, D142): the gold log's balances chain to the stored gold, every stored item was created and not destroyed, every item created and not destroyed is stored. `clean`, the counts and the first `mismatch` (nil when clean). Reads the store: what the world has not saved yet is not in it.
- `world.audit_realm(): Json`: Audits every item transfer between characters (`audit.realm`, D155): each `sent` item event pairs with one `received` of the same item and ref (or an escrow row), each `received` with its `sent`, no item stored twice. `clean`, the counts and the first `mismatch` (nil when clean). Reads the store.
- `world.fail_saves(count: number): Json`: The next `count` saves fail without writing (0 stops it), as when the database is down: the simulator's store refuses them, a live server's save worker answers them failed (`saves.fail`, development only).
- `world.command(name: string, args: { [string]: any }?): Json`: Any command by name with JSON arguments. In the simulator, the commands that run on the shards only (those of the systems and the world); live, every command the server offers.

## `content`

- `content.edit(files: Files): Json`: Lays the files over the content (`content.overlay`) and applies it (`content.apply`): prepares the change, commits it to every shard and returns once each reconciled, with the report (`result`: `applied`, `unchanged` or `refused`, and then nothing changed). The files stay laid over until `content.reset`. A path that is not a content file fails the call, changing nothing.
- `content.plan(files: Files?): Json`: The dry run (`content.plan`), after laying the files over the content when given: what the change would touch (`diff`, `impact` per shard, `readers`, `saved`), staged as `plan` for `world.command("content.apply", { plan = id })`. Changes nothing in the world.
- `content.rollback(version: number): Json`: Brings back an earlier version (`content.rollback`): a new version with its digest; the report, as `content.edit`'s. The overlay stays as it is.
- `content.status(): Json`: The content the world runs (`content.status`): `version`, `digest`, the versions kept, the staged plan, the overlay. Version numbers grow per server: compare with an earlier `version`, never with a number.
- `content.check(): Json`: Every server-side checker on every shard (`content.check`): `violations`, empty when the state the reconcilers keep agrees with the version.
- `content.reset(): Json`: Clears the overlay, drops the staged plan and applies: back to the content folder's files (the files the simulator started with); the report, `unchanged` when nothing was laid over. Live, `setup` and the end of a script that changed content do it too, so no script leaks its changes into the next.

## `time`

- `time.advance(ms: number): number`: Moves the world's clock forward in one jump: everything due by then (timers, saves, maps idling out) runs once, at the new time, and is done (its saves answered) when it returns. Returns the time then. Time moves only this way, the same in both modes. `ms` is at most 86400000 (a day, the live server's `time.advance` limit); more is an error in both modes.
- `time.now(): number`: The time the world's clock shows, in milliseconds (from the simulator's start; a live server's own).

## `Client`

What `quick_login` and `login` return.

- `client.name: string`: Its character's name.
- `client.id: number`: Its character's ID: the ID packets carry (`in`, `out`, `at`).
- `client.account: number`: Its account's ID.
- `client.channel: number`: The channel it entered.
- `client.join: { Packet }`: The map join it entered with, whole, from `c_info` on (`find(client.join, "at")`).
- `client.lists: { Packet }`: The friend list and the blacklist the realm sent after its entry (`finit`, `blinit`: always, empty too; `find(client.lists, "finit")`).
- `client:send(line: string)`: Sends a packet line as the game client would (a `$` line is a command).
- `client:expect(header: string, options: Wait?): Packet`: The first unread packet with this header; it and every packet before it are read. Fails, naming the unread headers, when none comes.
- `client:expect_next(header: string, options: Wait?): Packet`: The next unread packet, which must have this header: it is read. Fails, naming it, when another comes first, or when none comes. A client's lines are handled in order, so after a `send` this proves nothing came before the line's answer (unlike `expect`, which reads past what comes first).
- `client:read_until(header: string, options: Wait?): { Packet }`: Every unread packet up to the first with this header, it included, in order: all are read (what `expect` passes over, kept). Fails as `expect` does when none comes. How a script that keeps a model of its client reads everything an action caused: it sends a line whose answer comes last (two `rest` entries: the player sits down and stands up) and reads until that answer.
- `client:expect_none(header: string, options: Wait?)`: Fails if an unread packet has this header (live: watching for the time given). Reads nothing.
- `client:received(): { Packet }`: Every unread packet that has arrived, in order, without waiting; all are read. Live, what an action causes may not have arrived yet: after a `send` or a command, wait for what it causes with `expect` (or `expect_none`), not with `received`.
- `client:expect_join(options: Wait?): { Packet }`: The next map join (a map change: a portal, a teleport to a map), whole, from its first packet (`c_info`) to its last: it and everything before it are read. Fails, naming the unread headers, when none comes.
- `client:follow(options: Wait?): Client`: Follows the channel move the world sent (`mz`, then the end of the connection): reads what is left until the connection closes (live: waiting up to `within_ms`, default 5000), connects to the channel `mz` names with the session's key (`DAC`) and enters the world there with the same character. Returns it as a new client on that channel once it read its whole map join (`client.join`), as `quick_login`; this one stays closed. Fails when no move came, or when it was followed already (the lobby takes a move's ticket once).
- `client:stats(stat: string?): Json`: Its character's stats (`stats.get`): the window, every stat with its sources and client texts, the conditional bonuses apart; with a stat, bucket or profile number's name, that one only.
- `client:items(): Json`: Its character's items and tattoos (`player.items`): each item's place, values and lines.
- `client:mate(kind: string): Json?`: Its team member of a kind (`pet` or `partner`) as `mate.list` gives it: its kind, slot, monster, level, experience, loyalty, HP, MP, team mark and `mate`, its client ID on the map (`nil` while it stands on none); `nil` without one. Its orders are lines: `p:send("ptctl <map> 1 <mate> <x> <y>")`.
- `client:leave()`: Ends the connection; returns once the world let the character go, its final save done.

## Types

- `Setup = { channels: number?, seed: number? }`: The world of a script: how many channels (1 to 8, default 1) and the simulator's seed (default 1; a live server keeps its own).
- `QuickLogin = { map: number?, x: number?, y: number?, slot: number?, channel: number? }`: Where `quick_login` puts the character (`map`, `x` and `y` together, else the fixture's place), which of the fixture's characters plays (`slot`, default its first), on which channel (default 1).
- `Login = { slot: number?, channel: number? }`: Which stored character `login` plays and on which channel.
- `Wait = { within_ms: number? }`: How long live mode waits for a packet (`expect`, default 5000) or watches for one (`expect_none`, default 1000). The simulator never waits: what the world sends without time passing has arrived when a call returns.
- `Packet = { header: string, line: string, words: { string }, [string]: any }`: A packet the client received: its header, the whole line, its words after the header, and the named fields of its shape when it has one (below).
- `Files = { [string]: string | false }`: Content files by their path in the content folder (`world.toml`, `maps/<name>.toml`, `portals/<name>.toml`, `content.toml`, and the game data: `items/<nn>.toml` and the like, `upgrades/<file>.toml`, `classes.toml`, `bcards.toml`, `texts/<lang>/<table>.txt`): the file's text, or `false` to remove it. A grid is a drawing, `grids/<n>.txt` (`.` walkable, `#` blocked, one line per row), for client map `n` (`content.overlay`, `docs/spec/content/reload.md` §8).
- `Json = any`: A command's JSON answer: `null` is `nil`, an array a sequence, an object a table (`docs/spec/toolkit/commands.md` §7 lists each command's).

## Packet shapes

A received packet whose header has a shape also has its words by name, in order, as the packet's type in `packets` names them (an entity is two words, `kind` and `id`; flags are booleans). A line that does not fit its shape fails the script.

| Header | Type | Fields | What |
|---|---|---|---|
| `at` | `AtPacket` | `character` `map` `x` `y` `direction` `gm_flag` `music` `unknown_7` | The player stands on this map, on this cell (map join). |
| `c_map` | `CMapPacket` | `unknown_0` `name_id` `entering`? | The name of the map the player enters (`entering`) or leaves. |
| `c_info` | `CInfoPacket` | `name`" `unknown_1`" `group` `family`" `family_name`" `character` `authority` `gender` `hair_style` `hair_color` `class` `reputation_icon` `compliment` `morph` `invisible`? `family_level` `specialist_upgrade` `morph_upgrade` `arena_winner` | The player's own character, first of the map join. |
| `eq` | `EqPacket` | `character` `gm_mode` `gender` `hair_style` `hair_color` `class` `worn`" `main_weapon`" `armor`" | How a character looks; `gm_mode` 2 for a game master, 6 for an invisible one. |
| `in 1` | `InPlayerPacket` | `kind` `name`" `unknown_2`" `character` `x` `y` `direction` `gm_flag` `gender` `hair_style` `hair_color` `class` `worn`" `hp_percent` `mp_percent` `sitting`? `group` `fairy_flag` `fairy_element` `fairy_boosted`? `fairy_morph` `no_entry_effect`? `morph` `main_weapon`" `armor`" `family`" `family_name`" `reputation_icon` `invisible`? `morph_upgrade` `faction` `morph_upgrade_2` `level` `family_level` `unknown_33`" `arena_winner` `compliment` `size` `hero_level` `title` | A player is on the map (`in 1`): its name, character, cell and look. |
| `in 3` | `InMonsterPacket` | `kind` `vnum` `id` `x` `y` `direction` `hp_percent` `mp_percent` `unknown_8` `unknown_9` `unknown_10` `unknown_11` `no_entry_effect`? `unknown_13` `morph` `unknown_15`" `unknown_16` `unknown_17` `unknown_18` `unknown_19` `unknown_20` `unknown_21` `unknown_22` `unknown_23` `unknown_24` `invisible`? | A monster is on the map (`in 3`): its definition, client ID, cell and HP and MP in percent. |
| `in 2` | `InNpcPacket` | `kind` `vnum` `id` `x` `y` `direction` `hp_percent` `mp_percent` `dialog` `faction` `owner_kind` `owner` `no_entry_effect`? `sitting`? `morph` `name`" `unknown_16` `unknown_17` `unknown_18` `tail`… | An NPC is on the map (`in 2`): its definition, client ID, cell, HP and MP in percent and dialog; a mate too, a transformed partner in its card's form (its look, the card's name, then its skills in `tail`). |
| `out` | `OutPacket` | `kind` `id` | An entity left the map or is no longer seen. |
| `mapout` | `MapoutPacket` | none | The player left its map. |
| `mapclear` | `MapclearPacket` | none | The client clears what it drew of its map's entities; the map's portals follow (a reload that removed or moved one of them). |
| `tp` | `TpPacket` | `kind` `id` `x` `y` `unknown_4` | An entity stands on a cell at once. |
| `mv` | `MvPacket` | `kind` `id` `x` `y` `speed` | An entity walks to a cell. |
| `eff` | `EffPacket` | `kind` `id` `effect` | An entity plays an effect (5000 over a monster: it noticed the player). |
| `cond` | `CondPacket` | `kind` `id` `cannot_attack`? `cannot_move`? `speed` | What an entity may do, and its speed. |
| `rest` | `RestPacket` | `kind` `id` `sitting`? | An entity sits down (`sitting`) or stands up. |
| `dir` | `DirPacket` | `kind` `id` `direction` | An entity faces a direction (0 to 7). |
| `gp` | `GpPacket` | `x` `y` `destination` `portal_type` `portal` `disabled`? | A portal of the map the player joins: its cell, the map it leads to, its type, number, and whether it is drawn disabled. |
| `cl` | `ClPacket` | `character` `invisible`? `gm_invisible`? | How a player is drawn: invisible (a player of the linked map), and invisible as a game master. |
| `mz` | `MzPacket` | `address`" `port` `slot` | A channel move: the address and port of the channel to reconnect to, and the character's slot. |
| `it` | `ItPacket` | `mode` | How the client shows the channel move that follows (`3`: to Port Alveus). |
| `say` | `SayPacket` | `kind` `id` `color` `message`… | A chat line: who speaks, its colour (12 a command's answer, 11 its error), the text. |
| `spk` | `SpkPacket` | `kind` `id` `speak_type` `name`" `message`… | A whisper, group or family line: its sender, its type (5 whisper, 15 a game master's), the sender's name, the text. |
| `sayitemt` | `SayitemtPacket` | `kind` `id` `color` `unknown_4` `vnum` `name`" `message`" `info`… | An item speaker's line: its sender, colour 17, the item, the sender's name, the text (`|` for spaces, `%s` for the item's name), the item's information packet. |
| `msg` | `MsgPacket` | `kind` `message`… | A message on the screen: where (0 middle, 2 middle yellow, 5 bottom red), the text. |
| `talk` | `TalkPacket` | `character` `message`… | A friend's line of friend chat: the friend, the text. |
| `finfo` | `FinfoPacket` | `status`" | A friend came online or went offline: `<id>.<1|0>.<name>`. |
| `stat` | `StatPacket` | `hp` `hp_max` `mp` `mp_max` `transformed`? `options` | HP and MP, their maxima, and the character's options as bits (`gop`). |

Fields: plain a number, `?` a flag (boolean), `"` a word (string), `…` the rest of the line (string).
