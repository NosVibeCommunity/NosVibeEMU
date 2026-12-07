# World packets (Phase 2)

Every packet of entering a map, moving on it, talking, and moving to another channel. Code: `crates/packets`, modules
`world` (`character`, `appearance`, `map`), `movement`, `chat`, `channel`, `entity`, plus `DAC` in `handshake`.
Framing, ciphers and the line rules (separators, `-1`, optional and rest fields) are in
[`../connection/protocol.md`](../connection/protocol.md); the notation is that of
[`../connection/packets.md`](../connection/packets.md).

Sources are named per rule: **reference server** (the working server the owner provides; file and method in prose),
**client notes** (the client reverse engineering notes kept in the reference server's repository, which list the
fields each client handler reads), **game** (the client binary itself; addresses are of the local build). Every server
line below with a golden test was written by the reference server's own packet classes from the same values
(`crates/packets/tests/cases/world.rs`, `movement.rs`, `chat.rs`, `channel.rs`); every client line with a test was read
by the reference server's own deserializer.

## 0. Line rules shared by this phase

| Rule | Source |
|---|---|
| A client line's `^` is a space: the server reads it with `Reader::channel_line`, which splits on both. | reference server: channel session (replaces every `^` with a space before reading a packet) |
| A client line whose first word starts with `#` is a dialog answer; the shard's dispatcher drops the `#` and reads the rest as the packet, for every header (`#preq^1` is `preq 1`, `#guri^…` is `guri …`): the handler gets the line without the `#`. A `#` with no header right after it (`# preq`, `#^preq`) is an unknown header. The line is recorded and captured as the client sent it. Two reference server handlers of later phases (`guri`, item use) also read whether the line was a dialog answer; they will need that mark passed on with the line (not built). | reference server: channel session (drops the `#` of the header before it finds the handler; reads `^` as a space); client notes (dialog return packets); ours for a bare `#` (the reference server finds no handler for the empty header) |
| A client line whose first word starts with `$` is a command line, not a packet (§3, the command line). | reference server: channel session (routes `$` and `%` lines to the command handler, with the original text) |
| Booleans are written `0` and `1`; read, any other number is `InvalidValue`. | ours (the reference server reads any non-zero as true; open question 10) |
| `-1` is "none" (`Nullable`). | reference server: packet generator (writes `-1` for a missing value) |
| Coordinates are `u16`: a negative or larger number is `InvalidNumber`. | ours (open question 15) |

### 0.1 Entity reference (`EntityRef`)

Two fields, `<kind> <id>`, used by every packet that names something on the map.

| Kind | Code | Phase 2 |
|---|---|---|
| `Player` | `1` | built and read |
| `Npc` | `2` | read only |
| `Monster` | `3` | read only |
| `Object` | `9` | read only |

Any other kind is `InvalidValue`; the ID is a `u64` (`-1` is `InvalidNumber`). *Reference server: visual type enum.*
Only players can be built in this phase (`EntityRef::player`); a client line naming an NPC or a mate still decodes,
and the handler decides.

## 1. Entering a map

The server sends, in this order, after `game_start` and on every map change (*reference server: map join event
handler, the part that sends the join information*):

| # | Packet | Phase 2 | Notes |
|---|---|---|---|
| 1 | `c_info` | yes | |
| 2 | `c_mode` | yes | |
| 3 | `equip` | yes | the reference server's "refresh equipment" |
| 4 | `lev` | yes | "refresh level" |
| 5 | `stat` | yes | "refresh stat" |
| 6 | `at` | yes | |
| 7 | `gidx` | no | family; later |
| 8, 9 | `cond`, `cond` | yes | sent twice |
| 10 | `tit` | no | titles; later |
| 11 | `eq` | yes | |
| 12 | `c_map` | yes | `entering` = 1 |
| 13 | `sc` | yes | "refresh stat char" |
| 14 | fairy, mini pet, buffs, zoom, party, `cond` again, map objects | no | later phases |
| 15 | the map's entities: one `gp` per portal first, then monsters, drops, NPCs | `gp` yes | monsters and NPCs later; *reference server: map instance entities packets* |
| 16 | `in` for each player already there, to the newcomer; the newcomer's `in` to each of them | yes | *reference server: the broadcast and receive part of the same handler* |

Leaving a map, the leaver receives `c_map 0 <name> 0` and `mapout`, the others `out 1 <id>` (*reference server: map
leave event*). What the client needs on its
first entry besides these (skills, friends, gold, quick slots, ...) is open question 6.

### `c_info`: the player's own character, S→C (`CharacterInfo`)

*Source: reference server, `c_info` generator. Golden lines: `c_info Alice - -1 -1 - 42 0 1 2 5 3 1 0 0 0 0 0 0 0`.*

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `name` | `&str` | the name |
| 2 | `unknown_1` | `&str` | always `-` (open question 12) |
| 3 | `group` | `Nullable<u64>` | the group, `-1` without one |
| 4 | `family` | `Nullable<FamilyRef>` | `<family>.-1`, or `-1` without a family |
| 5 | `family_name` | `&str` | the family's name with its rank, `-` without one |
| 6 | `character` | `CharacterId` (`u64`) | |
| 7 | `authority` | `u8` | `3` for a game master, `0` otherwise |
| 8–11 | `gender`, `hair_style`, `hair_color`, `class` | `u8` each | as on the character screen |
| 12 | `reputation_icon` | `i16` | negative for the top players' icons |
| 13 | `compliment` | `i16` | |
| 14 | `morph` | `u32` | the form shown, `0` for none |
| 15 | `invisible` | `bool` | |
| 16 | `family_level` | `u8` | |
| 17 | `specialist_upgrade` | `u8` | |
| 18 | `morph_upgrade` | `u8` | |
| 19 | `arena_winner` | `u8` | |

`FamilyRef` (sep `.`): `family: u64`, `unknown_1: i32` (always `-1`; open question 12).

### `c_mode`: the character's form, S→C (`CharacterMode`)

*Source: reference server, `c_mode` generator. Golden line: `c_mode 1 42 0 0 0 0 100 0`.*

`entity: EntityRef`, `morph: u32`, `morph_upgrade: u8`, `morph_upgrade_2: u8`, `arena_winner: u8`, `size: u8`
(`100` unless changed; *reference server: player entity's default size*), `wings_morph: u32`. The reference server
overwrites the form with `200` whatever it computed (open question 1); ours sends the form.

### `lev`: levels, S→C (`Levels`)

*Source: reference server, `lev` generator. Golden line: `lev 1 0 1 0 300 2200 0 0 0 0 0 0`.*

`level: u8`, `level_xp: u64`, `job_level: u8`, `job_level_xp: u64`, `level_xp_max: u64`, `job_level_xp_max: u32`,
`reputation: i64`, `cp: i32`, `hero_level_xp: u64`, `hero_level: u8`, `hero_level_xp_max: u32`, `unknown_11: i32`
(always `0`; open question 12). Above level 92 both level experience fields are sent in thousands (*reference server:
`lev` generator*); the packet carries what it is given, the caller divides.

### `stat`: HP and MP, S→C (`Vitals`)

*Source: reference server, `stat` generator. Golden lines: `stat 221 221 60 60 0 1024`, `stat 1 5000 0 3000 1 401600`.*

`hp`, `hp_max`, `mp`, `mp_max: u32`, `transformed: bool` (the client does not read it; client notes), `options: u32`
(the character's options as bits, `world::Social::stat_bits`: [`../social/options.md`](../social/options.md) §3;
*reference server: character option enum and the `stat` generator*).

### `sc`: the statistics window, S→C (`Statistics`)

*Source: reference server, `sc` generator ("refresh stat char"). Golden line:
`sc 0 0 10 20 30 4 70 1 0 5 9 11 0 0 0 3 4 5 6 7 0 -5 12 0`.*

24 fields: main weapon (`attack_type: u8`, `upgrade: u8`, `min_damage`, `max_damage`, `hit_rate`, `critical_chance`,
`critical_damage: i32`), secondary weapon (the same seven), `armor_upgrade: u8`, `melee_defense`, `melee_dodge`,
`ranged_defense`, `ranged_dodge`, `magic_defense`, then the fire, water, light and shadow resistances (`i32`;
resistances can be negative).

### `eq`: what a character wears, S→C (`Appearance`)

*Source: reference server, `eq` generator. Golden lines: `eq 42 0 0 1 3 0 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 00`,
`eq 42 6 1 2 7 2 0.1.11.-1.-1.-1.-1.0.-1.-1.-1 57 0-2`.*

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `character` | `CharacterId` | |
| 2 | `gm_mode` | `u8` | `0` player, `2` game master, `6` invisible game master |
| 3–6 | `gender`, `hair_style`, `hair_color`, `class` | `u8` each | |
| 7 | `worn` | `WornItems` | see below |
| 8 | `main_weapon` | `PaddedUpgradeRarity` | upgrade and rarity, upgrade always written |
| 9 | `armor` | `PaddedUpgradeRarity` | |

`WornItems` (sep `.`), 11 `Nullable<ItemVnum>`: hat, armor, main weapon, secondary weapon, mask, fairy, costume suit,
costume hat, weapon skin, wings, mini pet; `-1` for an empty slot (*reference server: worn item list of the `eq` and
`in` generators*).

**Upgrade and rarity** (`UpgradeRarity`): one token, the upgrade's digits then the rarity's (`57` is upgrade 5,
rarity 7; `0-2` is upgrade 0, rarity -2). The reference server writes the upgrade only when it is not `0` in `equip`
and `in` (`7`, `-2`, `0` for nothing) and always in `eq` (`07`, `0-2`, `00`). Read, both forms are accepted: the last
digit (with its `-`) is the rarity, what precedes it the upgrade (up to 3 digits). Rarity is limited to `-9..=9`
(open question 11).

### `equip`: the equipment window, S→C (`EquippedItems`)

*Source: reference server, `equip` generator. Golden lines: `equip 0 0`, `equip 57 3 0.11.7.5.0.0 1.1.3.0.0.2`.*

`main_weapon: UpgradeRarity`, `armor: UpgradeRarity`, then the rest of the line: one `EquippedItem` per worn item,
each `slot.item.rarity.upgrade.unknown_4.rune_upgrade` (`u8`, `ItemVnum`, `i8`, `u16`, `i32` always `0`, `u8`). The
slot numbers are the reference server's equipment type enum.

### `at`: the map and cell, S→C (`MapArrival`)

*Source: reference server, `at` generator. Golden line: `at 42 1 79 116 2 0 1 -1`.*

`character: CharacterId`, `map: MapId` (`u16`), `x`, `y: u16`, `direction: u8` (the reference server always sends `2`),
`gm_flag: u8` (`2` game master, else `0`), `music: u32`, `unknown_7: i32` (always `-1`; open question 12). Client notes:
fields 9 and 10 are read when present; the reference server sends neither.

### `c_map`: the map's name, S→C (`ClientMap`)

*Source: reference server, `c_map` generator. Golden line: `c_map 0 2004 1`.*

`unknown_0: u8` (always `0`; the client does not read it, client notes), `name_id: u32` (the text ID of the map's
name), `entering: bool`.

### `gp`: a portal, S→C (`PortalOnMap`)

*Source: reference server, portal `gp` generator. Golden lines: `gp 10 20 2 -1 0 0`, `gp 0 1 145 12 3 1`.*

`x`, `y: u16`, `destination: MapId` (`u16`), `portal_type: PortalType` (`i8`, `-1` the plain portal), `portal:
PortalId` (`u32`), `disabled: bool`. **The client does not read field 5** (client notes: its `gp` handler reads fields
0 to 3 and 5 of the arguments, never 4). This settles [`maps.md`](maps.md) open question 2: the number is free; ours
sends the content's `PortalId`, the reference server `0`.

### `in`: a player on the map, S→C (`PlayerIn`)

*Source: reference server, player `in` generator. Golden lines in `tests/cases/world.rs` (plain and full).*

40 tokens. Field 1 is the kind, always `1` (`PlayerTag`: an `in` of another kind is `InvalidValue`, so an NPC's or a
monster's `in` never reads as a player's).

| # | Field | Type | # | Field | Type |
|---|---|---|---|---|---|
| 1 | `kind` | `PlayerTag` (`1`) | 21 | `fairy_morph` | `u32` |
| 2 | `name` | `&str` | 22 | `no_entry_effect` | `bool`: `0` in the `in`s a newcomer receives of those present, `1` in the newcomer's `in` those present receive ([`visibility.md`](visibility.md) §2) |
| 3 | `unknown_2` | `&str`, always `-` | 23 | `morph` | `u32` |
| 4 | `character` | `CharacterId` | 24 | `main_weapon` | `UpgradeRarity` (compact) |
| 5, 6 | `x`, `y` | `u16` | 25 | `armor` | `UpgradeRarity` (compact) |
| 7 | `direction` | `u8` | 26 | `family` | `Nullable<FamilyRef>` |
| 8 | `gm_flag` | `u8` | 27 | `family_name` | `&str` |
| 9–12 | `gender`, `hair_style`, `hair_color`, `class` | `u8` | 28 | `reputation_icon` | `i16` |
| 13 | `worn` | `WornItems` | 29 | `invisible` | `bool` |
| 14 | `hp_percent` | `u8` | 30 | `morph_upgrade` | `u8` |
| 15 | `mp_percent` | `u8` | 31 | `faction` | `u8` (`3` angel, `4` demon, else `0`) |
| 16 | `sitting` | `bool` | 32 | `morph_upgrade_2` | `u8` |
| 17 | `group` | `Nullable<u64>` | 33 | `level` | `u8` |
| 18 | `fairy_flag` | `u8` (`4` with a fairy) | 34 | `family_level` | `u8` |
| 19 | `fairy_element` | `u8` | 35 | `unknown_33` | `&str`, always `0\|0\|0` |
| 20 | `fairy_boosted` | `bool` | 36–40 | `arena_winner` `u8`, `compliment` `i16`, `size` `u8` (`100`), `hero_level` `u8`, `title` `ItemVnum` (`0` none) | |

### `out`: something left the map, S→C (`EntityOut`)

*Source: reference server, `out` generator and map leave event. Golden line: `out 1 42`.*

`entity: EntityRef`.

### `cl`: draw a player as invisible, S→C (`Invisibility`)

`character: CharacterId` (`u64`), `invisible: bool`, `gm_invisible: bool`. Sent after the `in` of each player of a
linked map, with `invisible` = 1 ([`visibility.md`](visibility.md) §1). *Golden line: `cl 42 1 0`, in the field order
of the reference server's invisibility packet class (not produced by it); reference server: map join (the forced
`cl` of the linked maps' players).*

### `mapout`: the player left its map, S→C (`MapLeft`)

*Source: reference server, map leave event (sends `c_map 0 <name> 0`, then `mapout`, to the player who leaves);
client notes, the `mapout` handler (resets the map state and hides the world interface until the next `at`). Golden
line: `mapout`.*

No fields.

### `mapclear`: draw the map's entities anew, S→C (`MapClear`)

*Source: reference server, the map clear packet (no fields) and its map clear extension: `mapclear` broadcast to the
map instance, then every entity of the map again (each portal's `gp`, then monsters, drops and NPCs; no player),
which its portal removal calls on a live map; client notes, the handler table lists a `mapclear` handler. Golden
line: `mapclear`.*

No fields. Sent by the engine's entity refresh (`Request::RefreshEntities`, [`runtime.md`](runtime.md) §6), to the
instance alone (not its linked instance), followed by each player's entity slots. The player stays where it is: no
map change. What the client removes is open (§7, 17).

## 2. Moving

### `walk`, C→S (`Walk`)

*Source: client send template `walk {int} {int} {int} {int}` (client notes); reference server, walk packet and handler.
The reference server reads `walk 80 117 1 11` as x 80, y 117, 1, speed 11.*

| # | Field | Type | Meaning |
|---|---|---|---|
| 1, 2 | `x`, `y` | `u16` | the target cell |
| 3 | `check` | `u8` | `1` when `(x + y) mod 3 == 1`, else `0` (`Walk::check_of`) |
| 4 | `speed` | `u8` | the speed the client walks at |

The check is the client's (*game: the walk sender at `0x73142d` computes `(x + y) % 3 == 1` into the third field*). The
reference server ignores it (open question 16); `Walk::has_valid_check` lets the handler decide.

### `mv`: something moved, S→C (`Moved`)

*Golden line: `mv 1 42 80 117 11`.* `entity: EntityRef`, `x`, `y: u16`, `speed: u8`. *Reference server: `mv`
generator.*

### `tp`: something was put on a cell, S→C (`Teleported`)

*Golden line: `tp 1 42 79 116 0`.* `entity`, `x`, `y`, `unknown_4: u8` (always `0`; the client reads it only when
present, client notes; open question 12). *Reference server: `tp` generator.*

### `cond`: what something may do, S→C (`Condition`)

*Golden lines: `cond 1 42 0 0 11`, `cond 1 42 1 1 0`.* `entity`, `cannot_attack: bool`, `cannot_move: bool`,
`speed: u8`. *Reference server: `cond` generator.*

### `rest`: sit or stand, both ways

C→S (`Rest`): `count: u8`, then `kind id` pairs (`RestEntities`) to the end of the line: the player, and the mates
that sit with it. *Reference server: rest packet (a list read in pairs to the end of the line) and handler.*

- The count is not trusted: the pairs are read whatever it says (`rest 0 1 42` holds one pair), as the reference
  server does.
- At most 3 pairs (`RestEntities::CAPACITY`, the player and two mates); a fourth is `TrailingElements` (open question
  5). A broken pair is `UnexpectedEnd`. Reading allocates nothing.

S→C (`RestState`): `entity`, `sitting: bool`. *Golden line: `rest 1 42 1`. Reference server: `rest` generator.*

### `dir`: face a direction, both ways

C→S (`Turn`): `direction: u8`, then `entity: EntityRef` (the direction comes first; client send template
`dir {int} {int} {long}`, client notes; *reference server reads `dir 2 1 42` as direction 2, player 42*).

S→C (`Turned`): `entity`, `direction`. *Golden line: `dir 1 42 6`. Reference server: `dir` generator.*

Directions are `0..=7`; their meanings are open question 2.

### `preq`: take the portal under the player, C→S (`TakePortal`)

`confirmed: Option<bool>`: absent from the bare request; `1` or `0` when the client answers a dialog about the portal
(`#preq^1`, §0). Any other value is `InvalidValue` (open question 10). *Reference server: portal packet (`preq` bare
reads as not confirmed, `#preq 1` as confirmed) and portal handler.*

## 3. Talking

### `say`, C→S (`Say`)

`message: ChatText`, the rest of the line from the first character after the spaces that follow the header, kept as
it is (`say   spaced  out  ` holds `spaced  out  `). Nothing after the header is `UnexpectedEnd`. *Reference server:
say packet (the rest of the line) and its handler (which trims it).*

**Chat text** (`ChatText`): the line's bytes, borrowed. `chars()` reads `^` as a space (the client writes `^` for a
space; *reference server: channel session*); writing it puts a space for every `^`, so a relayed line reads as the
reference server sends it. Two texts are equal when they read the same (`a^b` equals `a b`). The length a handler
limits is `char_count()` (characters, not bytes).

### `say`, S→C (`Speech`)

`speaker: SpeechSpeaker` (an `EntityRef`, or `Nobody` written `1 -1`: a line without a bubble, the family chat's;
task 8.3, question 9), `color: ChatColor` (`u8`), `message: ChatText`. *Golden lines: `say 1 42 0 hello world`,
`say 1 7 10 (Administrator): Server restarts soon`, `say 1 -1 6 [Ada]:hello`. Reference server: say generator, chat
colour enum.*

| Colour | Code | Used for |
|---|---|---|
| `WHITE` | `0` | a player's line on the map (*reference server: normal chat event*) |
| `YELLOW` | `10` | a game master's shout; an information line (a portal taken too soon, [`portals.md`](portals.md) §2.1; *reference server: information chat message*) |
| `RED` | `11` | a command that failed |
| `GREEN` | `12` | a command that succeeded |
| `PLAYER_SAY` | `1` | the mute's line (`docs/spec/chat/chat.md` §1) |
| `BLUE` | `6` | family chat (`say 1 -1 6`) |
| `LIGHT_YELLOW` | `7` | a time-space party's own line |
| `LIGHT_PURPLE` | `13` | a speaker |
| `BLACK_PURPLE` | `17` | an item speaker (`sayitemt`) |
| `NOSVILLE_TO_CYLLOAN`, `CYLLOAN_TO_NOSVILLE` | `30`, `31` | map chat across a chat link (`world.toml` `[[chat_links]]`) |

The enum's other codes are named too (`MATE` 2, `LIGHT_GREEN` 3, `DARK_GREY` 4, `ORANGE_WHISPER` 5, `RED_WHITE` 8,
`BUFF` 20, `INTENSE_*` 54–59). Any other code is kept (`ChatColor::new`). The speak line (`spk`), the item speaker
(`sayitemt`) and hero chat (`hero`) are in [`../chat/chat.md`](../chat/chat.md); the friends' packets in
[`../social/friends.md`](../social/friends.md).

### `msg`: a message on the screen, S→C (`ScreenMessage`)

`kind: MessageKind`, `message: ChatText`. *Golden line: `msg 2 Server restarts soon`. Reference server: message packet
and its type enum.*

| Kind | Code |
|---|---|
| `Middle` | `0` |
| `BottomCard` | `1` |
| `MiddleYellow` | `2` |
| `SmallMiddle` | `3` |
| `BottomRed` | `5` |
| `MiddleAndBottomCard` | `6` |

`4` and above `6` are `InvalidValue`.

**A shout** reaches every player as two lines: `msg 2 <text>` and `say 1 <receiver's own id> 10 (Administrator):
<text>`, the receiver itself as the speaker (*reference server: admin shout event*).

### The command line, C→S (`CommandLine`)

`$<name> <arguments>`. Not a `Packet`: the first word is the command. `CommandLine::is_command(first_word)` is the
dispatcher's test (starts with `$` and has a name); a first word that is not a command is `WrongHeader`. `name` is the
word without its `$`; `arguments` is the rest of the line unparsed, `^` included, and `arguments()` reads it field by
field with `^` as a separator. *Reference server: channel session (a line whose first word starts with `$` goes to the
command handler with the original text, `^` kept).* The reference server also accepts `%`; ours does not (open
question 3).

## 4b. NPCs and items (task 7.3)

The packets of talking to NPCs, their windows and the item use are specified with their systems:
[`../npcs/dialogs.md`](../npcs/dialogs.md) §1 (`npc_req` both ways, `n_run`, the NPC shop sign `shop 2`),
[`../npcs/windows.md`](../npcs/windows.md) §1 (`wopen`), [`../items/use.md`](../items/use.md) §1 (`u_i`); code in
`packets::npcs` and `packets::items::requests::UseItem`. `n_run` moved from `packets::companions` to `packets::npcs`
(re-exported there) when the npcs system took the header.

## 5. Moving to another channel

### `mz`: connect to that channel, S→C (`ChannelMove`)

*Golden line: `mz 127.0.0.1 4001 2`. Reference server: `mz` generator and the channel change.*

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `address` | `&str` | the channel's IPv4 address |
| 2 | `port` | `u16` | the channel's port; **at most 32767** |
| 3 | `slot` | `CharacterSlot` (`u8`) | the slot to enter with; the client sends it back in `DAC` |

*Game: the `mz` handler at `0x6f514c` needs at least 3 arguments, keeps the port as a 16-bit word and later widens it
with sign extension, so a port above 32767 becomes negative (open question 13); it keeps the slot for `DAC`.*

### `it`: the kind of move, S→C (`ChannelTravel`)

*Golden line: `it 3`. Reference server: channel change (sends `mz`, then `it 3`, then closes the connection).*

`mode: Travel` (`u8`): `ShipToAct4` `1`, `ToAct4` `2`, `ToPortAlveus` `3`. *Game: the `it` handler at `0x715fe4` reads
it with a default of `2`.* Which mode suits a plain channel move is open question 8; the reference server sends `3`.

### `DAC`: enter on the new channel, C→S (`CrossChannelLogin`, `packets::handshake`)

Sent in place of the account and password lines after the session key line
([`../connection/sessions.md`](../connection/sessions.md) §3.1 has the flow and its refusals).

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `account` | `&str` | the account's login name |
| 2 | `slot` | `CharacterSlot` (`u8`) | the slot `mz` gave |
| 3 | `region` | `Option<u8>` | the client's region from its command line, `0..=9` |

*Game: the `DAC` sender at `0x78484f` writes `"DAC " + account + " " + slot + " " + region`; the region comes from
the client's second command-line argument, clamped to `0..=9`, else `0` (`0x558ea0`). Reference server: channel
session reads the account and the slot and ignores the rest (`DAC alice 0 0` and `DAC alice 3` both read).* The lobby
still reads the line with its own parser (`lobby::channel`); switching it to this type is not a one-line change and is
left to its owner.

## 6. Error codes

Decoding never panics; each error is a `proto::DecodeError` with a kind and the field's path (`Walk.x`). Fields
after the last one a packet models are ignored, as the reference server ignores them (*`proto`: line reader*):

| Kind | When |
|---|---|
| `WrongHeader` | another packet's header; a command line without `$` or name |
| `UnexpectedEnd` | a missing field; `say` with no text; a broken `rest` pair |
| `InvalidNumber` | not a number, or out of the field's range (negative coordinates, `-1` as an ID); an upgrade-rarity token that is not one of its forms or whose rarity is outside `-9..=9` (the client reads the field as one number; tests: `world::upgrade_and_rarity_refuse_what_is_not_one_of_the_forms`) |
| `InvalidValue` | an unknown entity kind, message kind or enum code; a boolean other than `0`/`1`; an `in` whose kind is not `1` |
| `TrailingElements` | a fourth `rest` pair; more parts than a `.`-separated field has (`WornItems`, `FamilyRef`, an equipped item) |

Hostile lines for every decoder are in `crates/packets/tests/cases/hostile.rs`; the fuzz targets `packet_lines` and
`channel_stream` (`fuzz/`) decode every client packet of this phase.

## 7. Open questions

1. **`c_mode`'s form.** The reference server's generator overwrites the computed form with `200` before writing it.
   A leftover, or does the client need it? Ours sends the computed form (`0` in Phase 2); the live rung should check
   the character draws.
2. **Directions.** `dir` and `in` use `0..=7`; which value is which direction is not in any source read. `at` always
   sends `2`.
3. **`%` commands.** The reference server routes lines starting with `%` like `$`. Ours only knows `$`; does the
   client ever send `%`?
4. **`^` in server text.** We write every `^` of a relayed text as a space. Does the client draw `^` in S→C text
   literally (the reference server has one line with a `^` it sends as is)?
5. **`rest` capacity.** Three pairs (the player and two mates). Can a player sit with more?
6. **The first entry.** Which other packets the client needs on its first map entry (skills `ski`, friends `fd`,
   `gold`, `tit`, quick slots, ...) to be playable is for tasks 2.4 to 2.6 and the live rung.
7. *Settled (task 2.8):* **`gp` destination.** Our `MapId`, as the reference server sends its server map number; a
   copy of a map keeps its `MapId` ([`portals.md`](portals.md) open question 3).
8. **`it` for a plain channel move.** The reference server sends `3` (to Port Alveus) for every channel change; the
   client's default is `2`. What the client does with each in a plain move is for the live rung.
9. *Settled (task 8.3, D159):* **A speaker-less `say`.** `Speech`'s speaker is a `SpeechSpeaker`: an entity, or
   `Nobody`, written `1 -1` (read: `1 -1` only; another kind with `-1` is `InvalidValue`).
10. **Booleans.** The reference server reads any non-zero number as true (`preq 2` is confirmed); ours refuses it.
11. **Rarity range.** `UpgradeRarity` keeps rarities `-9..=9`, one digit, as the token cannot tell more apart.
    Whether the game has any rarity outside that range is for the item phase; out-of-range values are refused when
    built.
12. **Unknown fields.** `c_info` 2 (`-`), `FamilyRef`'s `-1`, `lev` 12 (`0`), `equip` items' 5th part (`0`), `at` 8
    (`-1`), `tp` 5 (`0`), `c_map` 1 (`0`), `in` 3 (`-`) and 35 (`0|0|0`): sent as the reference server sends them,
    meanings unknown.
13. **Ports.** `mz` carries a `u16`, but the client widens it as signed: a channel port above 32767 would be refused
    or wrapped. The listener configuration should keep channel ports at or below 32767.
14. *Settled (task 8.3):* **Chat colours.** Every code of the reference servers' colour enum is named.
15. **Negative coordinates.** Refused on decode; the reference server would read them and then fail its walk check.
16. **The `walk` check.** The reference server ignores it; whether ours refuses a walk with a wrong check (an
    altered client) is for task 2.4's walk handler.
17. *Settled* (owner's Phase 3 play test with the real client, 2026-12-04): **what `mapclear` clears.** `mapclear`
    plus the `gp` list do not clear the players drawn on the map, so the entity refresh sends no player again, as the
    reference server (which sends the map's portals, monsters, drops and NPCs again after it, never a player). A `gp`
    for a portal already drawn updates it in place (a disabled portal is hidden by the client); a forced rejoin to a
    map drawn as another client map redraws cleanly, players and portals shown; the client keeps its own grid, so a
    cell newly blocked is walked into client-side and the server puts the player back
    ([`../content/reload.md`](../content/reload.md) §9, question 2).
