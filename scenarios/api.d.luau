-- The scenario API's types (docs/spec/toolkit/scenarios.md), for a Luau language server's definitions.
-- Generated from the runner's registration table by `cargo run -p scenario -- api`: do not edit.

-- The world of a script: how many channels (1 to 8, default 1) and the simulator's seed (default 1; a live server keeps its own).
type Setup = { channels: number?, seed: number? }

-- Where `quick_login` puts the character (`map`, `x` and `y` together, else the fixture's place), which of the fixture's characters plays (`slot`, default its first), on which channel (default 1).
type QuickLogin = { map: number?, x: number?, y: number?, slot: number?, channel: number? }

-- Which stored character `login` plays and on which channel.
type Login = { slot: number?, channel: number? }

-- How long live mode waits for a packet (`expect`, default 5000) or watches for one (`expect_none`, default 1000). The simulator never waits: what the world sends without time passing has arrived when a call returns.
type Wait = { within_ms: number? }

-- A packet the client received: its header, the whole line, its words after the header, and the named fields of its shape when it has one (below).
type Packet = { header: string, line: string, words: { string }, [string]: any }

-- Content files by their path in the content folder (`world.toml`, `maps/<name>.toml`, `portals/<name>.toml`, `content.toml`, and the game data: `items/<nn>.toml` and the like, `upgrades/<file>.toml`, `classes.toml`, `bcards.toml`, `texts/<lang>/<table>.txt`): the file's text, or `false` to remove it. A grid is a drawing, `grids/<n>.txt` (`.` walkable, `#` blocked, one line per row), for client map `n` (`content.overlay`, `docs/spec/content/reload.md` §8).
type Files = { [string]: string | false }

-- A command's JSON answer: `null` is `nil`, an array a sequence, an object a table (`docs/spec/toolkit/commands.md` §7 lists each command's).
type Json = any

-- `at`: The player stands on this map, on this cell (map join).
type AtPacket = Packet & { character: number, map: number, x: number, y: number, direction: number, gm_flag: number, music: number, unknown_7: number }

-- `c_map`: The name of the map the player enters (`entering`) or leaves.
type CMapPacket = Packet & { unknown_0: number, name_id: number, entering: boolean }

-- `c_info`: The player's own character, first of the map join.
type CInfoPacket = Packet & { name: string, unknown_1: string, group: number, family: string, family_name: string, character: number, authority: number, gender: number, hair_style: number, hair_color: number, class: number, reputation_icon: number, compliment: number, morph: number, invisible: boolean, family_level: number, specialist_upgrade: number, morph_upgrade: number, arena_winner: number }

-- `eq`: How a character looks; `gm_mode` 2 for a game master, 6 for an invisible one.
type EqPacket = Packet & { character: number, gm_mode: number, gender: number, hair_style: number, hair_color: number, class: number, worn: string, main_weapon: string, armor: string }

-- `in`: A player is on the map (`in 1`): its name, character, cell and look.
type InPlayerPacket = Packet & { kind: number, name: string, unknown_2: string, character: number, x: number, y: number, direction: number, gm_flag: number, gender: number, hair_style: number, hair_color: number, class: number, worn: string, hp_percent: number, mp_percent: number, sitting: boolean, group: number, fairy_flag: number, fairy_element: number, fairy_boosted: boolean, fairy_morph: number, no_entry_effect: boolean, morph: number, main_weapon: string, armor: string, family: string, family_name: string, reputation_icon: number, invisible: boolean, morph_upgrade: number, faction: number, morph_upgrade_2: number, level: number, family_level: number, unknown_33: string, arena_winner: number, compliment: number, size: number, hero_level: number, title: number }

-- `in`: A monster is on the map (`in 3`): its definition, client ID, cell and HP and MP in percent.
type InMonsterPacket = Packet & { kind: number, vnum: number, id: number, x: number, y: number, direction: number, hp_percent: number, mp_percent: number, unknown_8: number, unknown_9: number, unknown_10: number, unknown_11: number, no_entry_effect: boolean, unknown_13: number, morph: number, unknown_15: string, unknown_16: number, unknown_17: number, unknown_18: number, unknown_19: number, unknown_20: number, unknown_21: number, unknown_22: number, unknown_23: number, unknown_24: number, invisible: boolean }

-- `in`: An NPC is on the map (`in 2`): its definition, client ID, cell, HP and MP in percent and dialog; a mate too, a transformed partner in its card's form (its look, the card's name, then its skills in `tail`).
type InNpcPacket = Packet & { kind: number, vnum: number, id: number, x: number, y: number, direction: number, hp_percent: number, mp_percent: number, dialog: number, faction: number, owner_kind: number, owner: number, no_entry_effect: boolean, sitting: boolean, morph: number, name: string, unknown_16: number, unknown_17: number, unknown_18: number, tail: string }

-- `out`: An entity left the map or is no longer seen.
type OutPacket = Packet & { kind: number, id: number }

-- `mapout`: The player left its map.
type MapoutPacket = Packet & {}

-- `mapclear`: The client clears what it drew of its map's entities; the map's portals follow (a reload that removed or moved one of them).
type MapclearPacket = Packet & {}

-- `tp`: An entity stands on a cell at once.
type TpPacket = Packet & { kind: number, id: number, x: number, y: number, unknown_4: number }

-- `mv`: An entity walks to a cell.
type MvPacket = Packet & { kind: number, id: number, x: number, y: number, speed: number }

-- `eff`: An entity plays an effect (5000 over a monster: it noticed the player).
type EffPacket = Packet & { kind: number, id: number, effect: number }

-- `cond`: What an entity may do, and its speed.
type CondPacket = Packet & { kind: number, id: number, cannot_attack: boolean, cannot_move: boolean, speed: number }

-- `rest`: An entity sits down (`sitting`) or stands up.
type RestPacket = Packet & { kind: number, id: number, sitting: boolean }

-- `dir`: An entity faces a direction (0 to 7).
type DirPacket = Packet & { kind: number, id: number, direction: number }

-- `gp`: A portal of the map the player joins: its cell, the map it leads to, its type, number, and whether it is drawn disabled.
type GpPacket = Packet & { x: number, y: number, destination: number, portal_type: number, portal: number, disabled: boolean }

-- `cl`: How a player is drawn: invisible (a player of the linked map), and invisible as a game master.
type ClPacket = Packet & { character: number, invisible: boolean, gm_invisible: boolean }

-- `mz`: A channel move: the address and port of the channel to reconnect to, and the character's slot.
type MzPacket = Packet & { address: string, port: number, slot: number }

-- `it`: How the client shows the channel move that follows (`3`: to Port Alveus).
type ItPacket = Packet & { mode: number }

-- `say`: A chat line: who speaks, its colour (12 a command's answer, 11 its error), the text.
type SayPacket = Packet & { kind: number, id: number, color: number, message: string }

-- `spk`: A whisper, group or family line: its sender, its type (5 whisper, 15 a game master's), the sender's name, the text.
type SpkPacket = Packet & { kind: number, id: number, speak_type: number, name: string, message: string }

-- `sayitemt`: An item speaker's line: its sender, colour 17, the item, the sender's name, the text (`|` for spaces, `%s` for the item's name), the item's information packet.
type SayitemtPacket = Packet & { kind: number, id: number, color: number, unknown_4: number, vnum: number, name: string, message: string, info: string }

-- `msg`: A message on the screen: where (0 middle, 2 middle yellow, 5 bottom red), the text.
type MsgPacket = Packet & { kind: number, message: string }

-- `talk`: A friend's line of friend chat: the friend, the text.
type TalkPacket = Packet & { character: number, message: string }

-- `finfo`: A friend came online or went offline: `<id>.<1|0>.<name>`.
type FinfoPacket = Packet & { status: string }

-- `stat`: HP and MP, their maxima, and the character's options as bits (`gop`).
type StatPacket = Packet & { hp: number, hp_max: number, mp: number, mp_max: number, transformed: boolean, options: number }

declare class Client
    name: string
    id: number
    account: number
    channel: number
    join: { Packet }
    lists: { Packet }
    function send(self: Client, line: string)
    function expect(self: Client, header: string, options: Wait?): Packet
    function expect_next(self: Client, header: string, options: Wait?): Packet
    function read_until(self: Client, header: string, options: Wait?): { Packet }
    function expect_none(self: Client, header: string, options: Wait?)
    function received(self: Client): { Packet }
    function expect_join(self: Client, options: Wait?): { Packet }
    function follow(self: Client, options: Wait?): Client
    function stats(self: Client, stat: string?): Json
    function items(self: Client): Json
    function mate(self: Client, kind: string): Json?
    function leave(self: Client)
end

declare function setup(options: Setup)
declare function quick_login(fixture: string, options: QuickLogin?): Client
declare function login(fixture: string, options: Login?): Client
declare function find(packets: { Packet }, header: string): Packet
declare function assert_eq(actual: any, expected: any, what: string?)

declare world: {
    players: () -> { Json },
    player: (name: string) -> Json,
    teleport: (name: string, map: number?, x: number?, y: number?) -> Json,
    maps: (map: number?) -> { Json },
    invisible: (name: string, on: boolean?) -> Json,
    create_item: (name: string, vnum: number, amount: number?, rarity: number?, upgrade: number?) -> Json,
    audit: (name: string) -> Json,
    audit_realm: () -> Json,
    fail_saves: (count: number) -> Json,
    command: (name: string, args: { [string]: any }?) -> Json,
}

declare content: {
    edit: (files: Files) -> Json,
    plan: (files: Files?) -> Json,
    rollback: (version: number) -> Json,
    status: () -> Json,
    check: () -> Json,
    reset: () -> Json,
}

declare time: {
    advance: (ms: number) -> number,
    now: () -> number,
}
