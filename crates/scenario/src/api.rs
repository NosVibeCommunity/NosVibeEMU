//! The scenario API: what a script calls, as one registration table ([`FUNCTIONS`], [`METHODS`], [`FIELDS`],
//! [`TYPES`], with the packet shapes of [`crate::shapes`]). [`install`] binds it into a Luau VM; [`crate::docs`]
//! writes `scenarios/api.d.luau` and `docs/spec/toolkit/scenario-api.md` from the same table, so the types and the
//! document cannot drift from what runs.
//!
//! Every function is written once over [`Backend`]: the two modes differ only in how long a packet may take to come
//! (`docs/spec/toolkit/scenarios.md` §2).

use crate::backend::{Backend, ClientId, JOIN_END, Setup};
use crate::error::Error;
use crate::fixture::{self, Fixture, Place};
use crate::json;
use crate::shapes::{FieldValue, header_of, shape_of};
use mlua::{FromLuaMulti, IntoLuaMulti, Lua, MultiValue, Table, UserData, UserDataFields, UserDataMethods, Value};
use serde_json::{Map, Value as Json, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long `expect` waits for a packet by default, in milliseconds (live mode; the simulator never waits).
pub const EXPECT_MS: u64 = 5_000;
/// How long `expect_none` watches by default, in milliseconds (live mode).
pub const ABSENT_MS: u64 = 1_000;
/// How long an entry waits for the rest of its map join, in milliseconds (live mode).
pub const JOIN_MS: u64 = 5_000;
/// The most channels a script may ask for.
pub const MAX_CHANNELS: u8 = 8;

/// One parameter of a function, as the documentation and the types show it.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    /// Its name.
    pub name: &'static str,
    /// Its Luau type (`string`, `number?`).
    pub ty: &'static str,
}

const fn param(name: &'static str, ty: &'static str) -> Param {
    Param { name, ty }
}

/// A global function, or one of a namespace (`world.players`).
#[derive(Clone, Copy, Debug)]
pub struct Function {
    /// Its name, dotted when in a namespace.
    pub name: &'static str,
    /// Its parameters.
    pub params: &'static [Param],
    /// Its result's Luau type, if any.
    pub returns: Option<&'static str>,
    /// What it does.
    pub summary: &'static str,
    /// What runs.
    pub call: fn(&Lua, MultiValue) -> mlua::Result<MultiValue>,
}

/// A method of a [`Client`].
#[derive(Clone, Copy, Debug)]
pub struct Method {
    /// Its name.
    pub name: &'static str,
    /// Its parameters (without `self`).
    pub params: &'static [Param],
    /// Its result's Luau type, if any.
    pub returns: Option<&'static str>,
    /// What it does.
    pub summary: &'static str,
    /// What runs.
    pub call: fn(&Lua, &Client, MultiValue) -> mlua::Result<MultiValue>,
}

/// A field of a [`Client`], read-only.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    /// Its name.
    pub name: &'static str,
    /// Its Luau type.
    pub ty: &'static str,
    /// What it holds.
    pub summary: &'static str,
    /// Reads it.
    pub get: fn(&Lua, &Client) -> mlua::Result<Value>,
}

/// A named Luau type of the API.
#[derive(Clone, Copy, Debug)]
pub struct TypeDef {
    /// Its name.
    pub name: &'static str,
    /// Its definition.
    pub body: &'static str,
    /// What it is.
    pub summary: &'static str,
}

/// The types the functions take and give (the packets' come from [`crate::shapes::SHAPES`]).
pub const TYPES: &[TypeDef] = &[
    TypeDef {
        name: "Setup",
        body: "{ channels: number?, seed: number? }",
        summary: "The world of a script: how many channels (1 to 8, default 1) and the simulator's seed (default 1; a \
                  live server keeps its own).",
    },
    TypeDef {
        name: "QuickLogin",
        body: "{ map: number?, x: number?, y: number?, slot: number?, channel: number? }",
        summary: "Where `quick_login` puts the character (`map`, `x` and `y` together, else the fixture's place), \
                  which of the fixture's characters plays (`slot`, default its first), on which channel (default 1).",
    },
    TypeDef {
        name: "Login",
        body: "{ slot: number?, channel: number? }",
        summary: "Which stored character `login` plays and on which channel.",
    },
    TypeDef {
        name: "Wait",
        body: "{ within_ms: number? }",
        summary: "How long live mode waits for a packet (`expect`, default 5000) or watches for one (`expect_none`, \
                  default 1000). The simulator never waits: what the world sends without time passing has arrived \
                  when a call returns.",
    },
    TypeDef {
        name: "Packet",
        body: "{ header: string, line: string, words: { string }, [string]: any }",
        summary: "A packet the client received: its header, the whole line, its words after the header, and the \
                  named fields of its shape when it has one (below).",
    },
    TypeDef {
        name: "Files",
        body: "{ [string]: string | false }",
        summary: "Content files by their path in the content folder (`world.toml`, `maps/<name>.toml`, \
                  `portals/<name>.toml`, `content.toml`, and the game data: `items/<nn>.toml` and the like, \
                  `upgrades/<file>.toml`, `classes.toml`, `bcards.toml`, `texts/<lang>/<table>.txt`): the file's \
                  text, or `false` to remove it. A grid is a \
                  drawing, `grids/<n>.txt` (`.` walkable, `#` blocked, one line per row), for client map `n` \
                  (`content.overlay`, `docs/spec/content/reload.md` §8).",
    },
    TypeDef {
        name: "Json",
        body: "any",
        summary: "A command's JSON answer: `null` is `nil`, an array a sequence, an object a table \
                  (`docs/spec/toolkit/commands.md` §7 lists each command's).",
    },
];

/// The global functions and namespaces.
pub const FUNCTIONS: &[Function] = &[
    Function {
        name: "setup",
        params: &[param("options", "Setup")],
        returns: None,
        summary: "Lays the world out; only before anything else.",
        call: setup,
    },
    Function {
        name: "quick_login",
        params: &[param("fixture", "string"), param("options", "QuickLogin?")],
        returns: Some("Client"),
        summary: "Applies the fixture `scenarios/fixtures/<fixture>.toml` (`fixture.apply`), the character put on \
                  the place given, and enters the world with it. Returns once the client read its whole map join \
                  (`client.join`), with nothing unread: what comes next is what the script's actions cause.",
        call: quick_login,
    },
    Function {
        name: "login",
        params: &[param("fixture", "string"), param("options", "Login?")],
        returns: Some("Client"),
        summary: "Enters the world with the account of a fixture applied before and its stored character, as it was \
                  saved: how a script checks what the world saved. Returns as `quick_login` does, its map join in \
                  `client.join`.",
        call: login,
    },
    Function {
        name: "find",
        params: &[param("packets", "{ Packet }"), param("header", "string")],
        returns: Some("Packet"),
        summary: "The first of the packets with this header (`client.join`, what `expect_join` returns); fails, \
                  naming their headers, when there is none.",
        call: find,
    },
    Function {
        name: "assert_eq",
        params: &[
            param("actual", "any"),
            param("expected", "any"),
            param("what", "string?"),
        ],
        returns: None,
        summary: "Fails unless the two are equal (tables: the same keys with equal values), saying what differs.",
        call: assert_eq,
    },
    Function {
        name: "world.players",
        params: &[],
        returns: Some("{ Json }"),
        summary: "Every player in the world (`players.list`).",
        call: world_players,
    },
    Function {
        name: "world.player",
        params: &[param("name", "string")],
        returns: Some("Json"),
        summary: "One player in detail (`player.inspect`).",
        call: world_player,
    },
    Function {
        name: "world.teleport",
        params: &[
            param("name", "string"),
            param("map", "number?"),
            param("x", "number?"),
            param("y", "number?"),
        ],
        returns: Some("Json"),
        summary: "Moves a player (`player.teleport`'s three forms): `map` alone, to a random walkable cell of the map; \
                  `map, x, y`, to that cell by a map change, even on its own map; `nil, x, y`, on its own map at once \
                  (`tp`).",
        call: world_teleport,
    },
    Function {
        name: "world.maps",
        params: &[param("map", "number?")],
        returns: Some("{ Json }"),
        summary: "The open map instances, of one map or all (`maps.list`).",
        call: world_maps,
    },
    Function {
        name: "world.invisible",
        params: &[param("name", "string"), param("on", "boolean?")],
        returns: Some("Json"),
        summary: "Makes a game master invisible (`true`), visible (`false`), or the other of the two \
                  (`player.invisible`).",
        call: world_invisible,
    },
    Function {
        name: "world.create_item",
        params: &[
            param("name", "string"),
            param("vnum", "number"),
            param("amount", "number?"),
            param("rarity", "number?"),
            param("upgrade", "number?"),
        ],
        returns: Some("Json"),
        summary: "Creates an item for a player (`item.create`): in the first free slot of its pocket, onto an equal \
                  stack first, its rarity bonus rolled with the shard's generator; the answer names its number, \
                  pocket and slot.",
        call: world_create_item,
    },
    Function {
        name: "world.audit",
        params: &[param("name", "string")],
        returns: Some("Json"),
        summary: "Audits a character against what is stored (`audit.check`, D142): the gold log's balances chain to \
                  the stored gold, every stored item was created and not destroyed, every item created and not \
                  destroyed is stored. `clean`, the counts and the first `mismatch` (nil when clean). Reads the \
                  store: what the world has not saved yet is not in it.",
        call: world_audit,
    },
    Function {
        name: "world.audit_realm",
        params: &[],
        returns: Some("Json"),
        summary: "Audits every item transfer between characters (`audit.realm`, D155): each `sent` item event pairs \
                  with one `received` of the same item and ref (or an escrow row), each `received` with its `sent`, no \
                  item stored twice. `clean`, the counts and the first `mismatch` (nil when clean). Reads the store.",
        call: world_audit_realm,
    },
    Function {
        name: "world.fail_saves",
        params: &[param("count", "number")],
        returns: Some("Json"),
        summary: "The next `count` saves fail without writing (0 stops it), as when the database is down: the \
                  simulator's store refuses them, a live server's save worker answers them failed (`saves.fail`, \
                  development only).",
        call: world_fail_saves,
    },
    Function {
        name: "world.command",
        params: &[param("name", "string"), param("args", "{ [string]: any }?")],
        returns: Some("Json"),
        summary: "Any command by name with JSON arguments. In the simulator, the commands that run on the shards \
                  only (those of the systems and the world); live, every command the server offers.",
        call: world_command,
    },
    Function {
        name: "content.edit",
        params: &[param("files", "Files")],
        returns: Some("Json"),
        summary: "Lays the files over the content (`content.overlay`) and applies it (`content.apply`): prepares the \
                  change, commits it to every shard and returns once each reconciled, with the report \
                  (`result`: `applied`, `unchanged` or `refused`, and then nothing changed). The files stay laid \
                  over until `content.reset`. A path that is not a content file fails the call, changing nothing.",
        call: content_edit,
    },
    Function {
        name: "content.plan",
        params: &[param("files", "Files?")],
        returns: Some("Json"),
        summary: "The dry run (`content.plan`), after laying the files over the content when given: what the change \
                  would touch (`diff`, `impact` per shard, `readers`, `saved`), staged as `plan` for \
                  `world.command(\"content.apply\", { plan = id })`. Changes nothing in the world.",
        call: content_plan,
    },
    Function {
        name: "content.rollback",
        params: &[param("version", "number")],
        returns: Some("Json"),
        summary: "Brings back an earlier version (`content.rollback`): a new version with its digest; the report, as \
                  `content.edit`'s. The overlay stays as it is.",
        call: content_rollback,
    },
    Function {
        name: "content.status",
        params: &[],
        returns: Some("Json"),
        summary: "The content the world runs (`content.status`): `version`, `digest`, the versions kept, the staged \
                  plan, the overlay. Version numbers grow per server: compare with an earlier `version`, never with a \
                  number.",
        call: content_status,
    },
    Function {
        name: "content.check",
        params: &[],
        returns: Some("Json"),
        summary: "Every server-side checker on every shard (`content.check`): `violations`, empty when the state the \
                  reconcilers keep agrees with the version.",
        call: content_check,
    },
    Function {
        name: "content.reset",
        params: &[],
        returns: Some("Json"),
        summary: "Clears the overlay, drops the staged plan and applies: back to the content folder's files (the files the simulator \
                  started with); the report, `unchanged` when nothing was laid over. Live, `setup` and the end of a \
                  script that changed content do it too, so no script leaks its changes into the next.",
        call: content_reset,
    },
    Function {
        name: "time.advance",
        params: &[param("ms", "number")],
        returns: Some("number"),
        summary: "Moves the world's clock forward in one jump: everything due by then (timers, saves, maps idling \
                  out) runs once, at the new time, and is done (its saves answered) when it returns. Returns the \
                  time then. Time moves only this way, the same in both modes. `ms` is at most 86400000 (a day, \
                  the live server's `time.advance` limit); more is an error in both modes.",
        call: time_advance,
    },
    Function {
        name: "time.now",
        params: &[],
        returns: Some("number"),
        summary: "The time the world's clock shows, in milliseconds (from the simulator's start; a live server's own).",
        call: time_now,
    },
];

/// The methods of a [`Client`].
pub const METHODS: &[Method] = &[
    Method {
        name: "send",
        params: &[param("line", "string")],
        returns: None,
        summary: "Sends a packet line as the game client would (a `$` line is a command).",
        call: client_send,
    },
    Method {
        name: "expect",
        params: &[param("header", "string"), param("options", "Wait?")],
        returns: Some("Packet"),
        summary: "The first unread packet with this header; it and every packet before it are read. Fails, naming \
                  the unread headers, when none comes.",
        call: client_expect,
    },
    Method {
        name: "expect_next",
        params: &[param("header", "string"), param("options", "Wait?")],
        returns: Some("Packet"),
        summary: "The next unread packet, which must have this header: it is read. Fails, naming it, when another \
                  comes first, or when none comes. A client's lines are handled in order, so after a `send` this \
                  proves nothing came before the line's answer (unlike `expect`, which reads past what comes first).",
        call: client_expect_next,
    },
    Method {
        name: "read_until",
        params: &[param("header", "string"), param("options", "Wait?")],
        returns: Some("{ Packet }"),
        summary: "Every unread packet up to the first with this header, it included, in order: all are read (what \
                  `expect` passes over, kept). Fails as `expect` does when none comes. How a script that keeps a \
                  model of its client reads everything an action caused: it sends a line whose answer comes last \
                  (two `rest` entries: the player sits down and stands up) and reads until that answer.",
        call: client_read_until,
    },
    Method {
        name: "expect_none",
        params: &[param("header", "string"), param("options", "Wait?")],
        returns: None,
        summary: "Fails if an unread packet has this header (live: watching for the time given). Reads nothing.",
        call: client_expect_none,
    },
    Method {
        name: "received",
        params: &[],
        returns: Some("{ Packet }"),
        summary: "Every unread packet that has arrived, in order, without waiting; all are read. Live, what an action \
                  causes may not have arrived yet: after a `send` or a command, wait for what it causes with `expect` \
                  (or `expect_none`), not with `received`.",
        call: client_received,
    },
    Method {
        name: "expect_join",
        params: &[param("options", "Wait?")],
        returns: Some("{ Packet }"),
        summary: "The next map join (a map change: a portal, a teleport to a map), whole, from its first packet \
                  (`c_info`) to its last: it and everything before it are read. Fails, naming the unread headers, \
                  when none comes.",
        call: client_expect_join,
    },
    Method {
        name: "follow",
        params: &[param("options", "Wait?")],
        returns: Some("Client"),
        summary: "Follows the channel move the world sent (`mz`, then the end of the connection): reads what is left \
                  until the connection closes (live: waiting up to `within_ms`, default 5000), connects to the channel \
                  `mz` names with the session's key (`DAC`) and enters the world there with the same character. \
                  Returns it as a new client on that channel once it read its whole map join (`client.join`), as \
                  `quick_login`; this one stays closed. Fails when no move came, or when it was followed already (the lobby \
                  takes a move's ticket once).",
        call: client_follow,
    },
    Method {
        name: "stats",
        params: &[param("stat", "string?")],
        returns: Some("Json"),
        summary: "Its character's stats (`stats.get`): the window, every stat with its sources and client texts, the \
                  conditional bonuses apart; with a stat, bucket or profile number's name, that one only.",
        call: client_stats,
    },
    Method {
        name: "items",
        params: &[],
        returns: Some("Json"),
        summary: "Its character's items and tattoos (`player.items`): each item's place, values and lines.",
        call: client_items,
    },
    Method {
        name: "mate",
        params: &[param("kind", "string")],
        returns: Some("Json?"),
        summary: "Its team member of a kind (`pet` or `partner`) as `mate.list` gives it: its kind, slot, monster, \
                  level, experience, loyalty, HP, MP, team mark and `mate`, its client ID on the map (`nil` while it \
                  stands on none); `nil` without one. Its orders are lines: `p:send(\"ptctl <map> 1 <mate> <x> <y>\")`.",
        call: client_mate,
    },
    Method {
        name: "leave",
        params: &[],
        returns: None,
        summary: "Ends the connection; returns once the world let the character go, its final save done.",
        call: client_leave,
    },
];

/// The fields of a [`Client`].
pub const FIELDS: &[Field] = &[
    Field {
        name: "name",
        ty: "string",
        summary: "Its character's name.",
        get: |lua, client| Ok(Value::String(lua.create_string(&client.name)?)),
    },
    Field {
        name: "id",
        ty: "number",
        summary: "Its character's ID: the ID packets carry (`in`, `out`, `at`).",
        get: |_, client| Ok(Value::Number(client.character as f64)),
    },
    Field {
        name: "account",
        ty: "number",
        summary: "Its account's ID.",
        get: |_, client| Ok(Value::Number(client.account as f64)),
    },
    Field {
        name: "channel",
        ty: "number",
        summary: "The channel it entered.",
        get: |_, client| Ok(Value::Number(f64::from(client.channel))),
    },
    Field {
        name: "join",
        ty: "{ Packet }",
        summary: "The map join it entered with, whole, from `c_info` on (`find(client.join, \"at\")`).",
        get: |lua, client| packets(lua, &client.join).map(Value::Table),
    },
    Field {
        name: "lists",
        ty: "{ Packet }",
        summary: "The friend list and the blacklist the realm sent after its entry (`finit`, `blinit`: always, empty \
                  too; `find(client.lists, \"finit\")`).",
        get: |lua, client| packets(lua, &client.lists).map(Value::Table),
    },
];

/// A client of the world, as a script holds it.
#[derive(Clone, Debug)]
pub struct Client {
    id: ClientId,
    name: String,
    character: u64,
    account: u64,
    channel: u8,
    /// Its map join on entry.
    join: Vec<String>,
    /// Its friend lists on entry (`finit`, `blinit`).
    lists: Vec<String>,
}

impl UserData for Client {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        for field in FIELDS {
            fields.add_field_method_get(field.name, |lua, this| (field.get)(lua, this));
        }
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        for method in METHODS {
            methods.add_method(method.name, |lua, this, args: MultiValue| {
                (method.call)(lua, this, args)
            });
        }
    }
}

/// What a client received and the script has not read.
#[derive(Debug, Default)]
struct Inbox {
    unread: VecDeque<String>,
}

/// A script's state, held by its VM: the world and the clients' inboxes.
pub struct Session {
    backend: Box<dyn Backend>,
    fixtures: PathBuf,
    inboxes: Vec<Inbox>,
    /// Whether the world was used (`setup` comes before).
    started: bool,
    /// When the run must end: every wait is cut there (the VM's interrupt cannot stop a wait inside the API).
    deadline: Instant,
}

impl Session {
    /// A session on `backend`, reading fixtures from `fixtures`, its waits ending by `deadline` at the latest.
    #[must_use]
    pub fn new(mut backend: Box<dyn Backend>, fixtures: PathBuf, deadline: Instant) -> Self {
        backend.set_deadline(deadline);
        Self {
            backend,
            fixtures,
            inboxes: Vec::new(),
            started: false,
            deadline,
        }
    }

    /// The end of a wait of `within_ms` from now, cut at the run's deadline; whether it was cut.
    fn wait_until(&self, within_ms: u64) -> (Instant, bool) {
        let wanted = Instant::now() + Duration::from_millis(within_ms);
        if wanted > self.deadline {
            (self.deadline, true)
        } else {
            (wanted, false)
        }
    }

    /// The world, to end it.
    pub fn backend(&mut self) -> &mut dyn Backend {
        self.backend.as_mut()
    }

    fn fixture(&self, name: &str) -> Result<Fixture, Error> {
        Ok(fixture::load(&self.fixtures, name)?)
    }

    fn inbox(&mut self, client: ClientId) -> Result<&mut Inbox, Error> {
        self.inboxes
            .get_mut(client)
            .ok_or_else(|| Error::Usage(format!("no client {client}")))
    }

    fn enter(&mut self, fixture: &Fixture, slot: u8, channel: u8) -> Result<Client, Error> {
        self.started = true;
        let entered = self.backend.enter(fixture, slot, channel)?;
        self.entered(entered, channel)
    }

    /// Keeps a client that entered, once its whole map join was read.
    fn entered(&mut self, entered: crate::backend::Entered, channel: u8) -> Result<Client, Error> {
        debug_assert_eq!(entered.client, self.inboxes.len());
        self.inboxes.push(Inbox {
            unread: entered.received.into(),
        });
        let join = self.read_join(entered.client, JOIN_MS)?;
        let lists = self.read_lists(entered.client, JOIN_MS)?;
        Ok(Client {
            id: entered.client,
            name: entered.name,
            character: entered.character,
            account: entered.account,
            channel,
            join,
            lists,
        })
    }

    /// The next map join, whole: from the first unread `c_info` up to [`JOIN_END`], waiting for them (live: until
    /// `within_ms`). It and everything before it are read.
    fn read_join(&mut self, client: ClientId, within_ms: u64) -> Result<Vec<String>, Error> {
        let start = self.wait_for(client, within_ms, |line| header_of(line) == "c_info", "c_info")?;
        let inbox = self.inbox(client)?;
        inbox.unread.drain(..start);
        let end = self.wait_for(client, within_ms, |line| line == JOIN_END, "the end of the map join")?;
        let inbox = self.inbox(client)?;
        let mut join: Vec<String> = match next_change(&inbox.unread, end) {
            // Two map changes in one step's output share one end: this join ends where the next change starts, and
            // the next `read_join` reads the rest, as when the changes come in two steps.
            Some(next) => inbox.unread.drain(..next).collect(),
            None => {
                let mut join: Vec<String> = inbox.unread.drain(..=end).collect();
                join.pop();
                join
            }
        };
        // An earlier join's end that nobody waited for.
        join.retain(|line| line != JOIN_END);
        Ok(join)
    }

    /// The friend lists an entry ends with (task 8.3, D162: the realm sends `finit` then `blinit` after every entry,
    /// empty too), waiting for them: both are read; what came between the join and them stays unread.
    fn read_lists(&mut self, client: ClientId, within_ms: u64) -> Result<Vec<String>, Error> {
        let mut lists = Vec::with_capacity(2);
        for header in ["finit", "blinit"] {
            // A backend without a realm (a test's) sends none: the entry is whole without them; out of time is out of
            // time all the same.
            let at = match self.wait_for(client, within_ms, |line| header_of(line) == header, header) {
                Ok(at) => at,
                Err(Error::OutOfTime) => return Err(Error::OutOfTime),
                Err(_) => break,
            };
            if let Some(line) = self.inbox(client)?.unread.remove(at) {
                lists.push(line);
            }
        }
        Ok(lists)
    }

    /// The index of the first unread line that `wanted`, receiving until it comes (live: by `within_ms`).
    fn wait_for(
        &mut self,
        client: ClientId,
        within_ms: u64,
        wanted: impl Fn(&str) -> bool,
        what: &str,
    ) -> Result<usize, Error> {
        let (deadline, cut) = self.wait_until(within_ms);
        loop {
            if let Some(at) = self.inbox(client)?.unread.iter().position(|line| wanted(line)) {
                return Ok(at);
            }
            let mut unread = core::mem::take(&mut self.inbox(client)?.unread);
            let came = self.backend.receive(client, deadline, &mut unread);
            self.inbox(client)?.unread = unread;
            if !came? {
                return Err(self.not_received(client, what, within_ms, cut));
            }
        }
    }

    /// The error of a wait for `what` that ended with nothing: the time limit when the run's deadline cut it on an
    /// open connection, else what was unread.
    fn not_received(&mut self, client: ClientId, what: &str, within_ms: u64, cut: bool) -> Error {
        let simulated = self.backend.mode() == crate::backend::Mode::Simulator;
        let closed = self.backend.is_closed(client);
        // A connection that closed answers for itself: nothing more can come, whether or not the run's deadline cut
        // the wait too. Only an open one whose wait was cut ran out of time.
        if cut && !simulated && !closed {
            return Error::OutOfTime;
        }
        let unread = self.inbox(client).map_or_else(
            |_| Vec::new(),
            |inbox| {
                inbox
                    .unread
                    .iter()
                    .filter(|line| *line != JOIN_END)
                    .map(|line| header_of(line).to_owned())
                    .collect()
            },
        );
        Error::NoPacket {
            header: what.to_owned(),
            within_ms: if simulated { 0 } else { within_ms },
            closed,
            unread,
        }
    }

    /// The first unread packet with `header`, everything before it read.
    fn expect(&mut self, client: ClientId, header: &str, within_ms: u64) -> Result<String, Error> {
        let at = self.wait_for(client, within_ms, |line| header_of(line) == header, header)?;
        let inbox = self.inbox(client)?;
        inbox.unread.drain(..at);
        inbox
            .unread
            .pop_front()
            .ok_or_else(|| Error::Usage("an empty inbox".into()))
    }

    /// Every unread packet up to the first with `header`, it included.
    fn read_until(&mut self, client: ClientId, header: &str, within_ms: u64) -> Result<Vec<String>, Error> {
        let at = self.wait_for(client, within_ms, |line| header_of(line) == header, header)?;
        let inbox = self.inbox(client)?;
        Ok(inbox.unread.drain(..=at).filter(|line| line != JOIN_END).collect())
    }

    /// The next unread packet, which must have `header`.
    fn expect_next(&mut self, client: ClientId, header: &str, within_ms: u64) -> Result<String, Error> {
        let at = self.wait_for(client, within_ms, |line| line != JOIN_END, header)?;
        let inbox = self.inbox(client)?;
        inbox.unread.drain(..at);
        let line = inbox
            .unread
            .pop_front()
            .ok_or_else(|| Error::Usage("an empty inbox".into()))?;
        if header_of(&line) == header {
            Ok(line)
        } else {
            Err(Error::NotNext {
                header: header.to_owned(),
                line,
            })
        }
    }

    /// Fails if a packet with `header` is unread (live: watching until `within_ms` passed).
    fn expect_none(&mut self, client: ClientId, header: &str, within_ms: u64) -> Result<(), Error> {
        let (deadline, cut) = self.wait_until(within_ms);
        let mut unread = core::mem::take(&mut self.inbox(client)?.unread);
        // Live mode returns at each packet that comes: watch on until the deadline.
        let watched = loop {
            match self.backend.receive(client, deadline, &mut unread) {
                Ok(true) if Instant::now() < deadline => {}
                Ok(_) => break Ok(()),
                Err(error) => break Err(error),
            }
        };
        let found = unread.iter().find(|line| header_of(line) == header).cloned();
        self.inbox(client)?.unread = unread;
        watched?;
        let closed = self.backend.is_closed(client);
        match found {
            Some(line) => Err(Error::Unwanted { line }),
            // The window was cut short on an open connection: nothing was proven. A closed one can send nothing
            // more, so its absence is proven however short the window was.
            None if cut && !closed && self.backend.mode() == crate::backend::Mode::Live => Err(Error::OutOfTime),
            None => Ok(()),
        }
    }

    /// Reads what is left until the client's connection closes (live: by `within_ms`), then follows the channel move
    /// the world sent it.
    fn follow(&mut self, client: &Client, within_ms: u64) -> Result<Client, Error> {
        let (deadline, cut) = self.wait_until(within_ms);
        let simulated = self.backend.mode() == crate::backend::Mode::Simulator;
        while !self.backend.is_closed(client.id) {
            let mut unread = core::mem::take(&mut self.inbox(client.id)?.unread);
            let came = self.backend.receive(client.id, deadline, &mut unread);
            self.inbox(client.id)?.unread = unread;
            let open = !came? && !self.backend.is_closed(client.id);
            // The simulator has sent everything by now; live, the wait ran out.
            if open && (simulated || Instant::now() >= deadline) {
                return Err(if cut && !simulated {
                    Error::OutOfTime
                } else {
                    Error::NoMove(client.name.clone())
                });
            }
        }
        let (entered, channel) = self.backend.follow(client.id)?;
        self.entered(entered, channel)
    }

    fn received(&mut self, client: ClientId) -> Result<Vec<String>, Error> {
        let mut unread = core::mem::take(&mut self.inbox(client)?.unread);
        let came = self.backend.receive(client, Instant::now(), &mut unread);
        came?;
        Ok(unread.into_iter().filter(|line| line != JOIN_END).collect())
    }
}

/// Binds the API into `lua` as globals and namespaces. The script's [`Session`] goes into the VM's app data.
///
/// # Errors
/// [`mlua::Error`] when the VM is out of memory.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    for function in FUNCTIONS {
        let bound = lua.create_function(move |lua, args: MultiValue| (function.call)(lua, args))?;
        match function.name.split_once('.') {
            None => globals.raw_set(function.name, bound)?,
            Some((namespace, name)) => {
                let table: Table = match globals.raw_get::<Option<Table>>(namespace)? {
                    Some(table) => table,
                    None => {
                        let table = lua.create_table()?;
                        globals.raw_set(namespace, &table)?;
                        table
                    }
                };
                table.raw_set(name, bound)?;
            }
        }
    }
    Ok(())
}

/// Runs `body` with the script's session.
fn with_session<T>(lua: &Lua, body: impl FnOnce(&mut Session) -> Result<T, Error>) -> mlua::Result<T> {
    let mut session = lua
        .app_data_mut::<Session>()
        .ok_or_else(|| mlua::Error::runtime("the scenario API runs only inside the runner"))?;
    body(&mut session).map_err(mlua::Error::from)
}

fn args<T: FromLuaMulti>(lua: &Lua, args: MultiValue) -> mlua::Result<T> {
    T::from_lua_multi(args, lua)
}

/// A whole number of a table's field, within `T`.
fn number<T: TryFrom<i64>>(table: Option<&Table>, key: &str) -> mlua::Result<Option<T>> {
    let Some(table) = table else {
        return Ok(None);
    };
    match table.get::<Option<f64>>(key)? {
        None => Ok(None),
        Some(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => T::try_from(n as i64)
            .map(Some)
            .map_err(|_| mlua::Error::runtime(format!("`{key}` is out of range"))),
        Some(_) => Err(mlua::Error::runtime(format!("`{key}` must be a whole number"))),
    }
}

/// A Luau number as `u64` (the time, milliseconds).
fn whole(n: f64, what: &str) -> mlua::Result<u64> {
    if n.fract() == 0.0 && (0.0..9.0e15).contains(&n) {
        Ok(n as u64)
    } else {
        Err(mlua::Error::runtime(format!(
            "`{what}` must be a whole number, 0 or more"
        )))
    }
}

fn setup(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let options: Table = args(lua, values)?;
    let channels = number::<u8>(Some(&options), "channels")?.unwrap_or(1);
    if !(1..=MAX_CHANNELS).contains(&channels) {
        return Err(mlua::Error::runtime("`channels` must be 1 to 8"));
    }
    let seed = number::<u64>(Some(&options), "seed")?.unwrap_or(1);
    with_session(lua, |session| {
        if session.started {
            return Err(Error::Usage("setup comes before anything else".into()));
        }
        session.started = true;
        session.backend.setup(Setup { channels, seed })
    })?;
    ().into_lua_multi(lua)
}

fn quick_login(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let (name, options): (String, Option<Table>) = args(lua, values)?;
    let options = options.as_ref();
    let place = Place {
        map: number(options, "map")?,
        x: number(options, "x")?,
        y: number(options, "y")?,
    };
    let (slot, channel) = (number(options, "slot")?, number(options, "channel")?.unwrap_or(1));
    let client = with_session(lua, |session| {
        session.started = true;
        let fixture = session.fixture(&name)?;
        let slot = fixture.slot(slot)?;
        let placed = fixture.placed(slot, place);
        session.backend.apply(&placed)?;
        session.enter(&placed, slot, channel)
    })?;
    client.into_lua_multi(lua)
}

fn login(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let (name, options): (String, Option<Table>) = args(lua, values)?;
    let options = options.as_ref();
    let (slot, channel) = (number(options, "slot")?, number(options, "channel")?.unwrap_or(1));
    let client = with_session(lua, |session| {
        let fixture = session.fixture(&name)?;
        let slot = fixture.slot(slot)?;
        session.enter(&fixture, slot, channel)
    })?;
    client.into_lua_multi(lua)
}

fn assert_eq(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let (actual, expected, what): (Value, Value, Option<String>) = args(lua, values)?;
    let mut budget = json::Budget::new(json::Limits::until(run_deadline(lua)));
    let same = equal(&actual, &expected, 0, &mut budget).map_err(|error| match error {
        json::NotJson::OutOfTime => mlua::Error::from(Error::OutOfTime),
        json::NotJson::TooDeep => mlua::Error::runtime("assert_eq: tables nested too deep"),
        other => mlua::Error::runtime(format!("assert_eq: {other}")),
    })?;
    if !same {
        let what = what.map_or_else(String::new, |what| format!("{what}: "));
        return Err(mlua::Error::runtime(format!(
            "{what}expected {}, got {}",
            show(lua, &expected),
            show(lua, &actual)
        )));
    }
    ().into_lua_multi(lua)
}

/// The run's deadline, when the API runs inside the runner.
fn run_deadline(lua: &Lua) -> Option<Instant> {
    lua.app_data_ref::<Session>().map(|session| session.deadline)
}

/// Whether two values are equal; tables by content, at most 32 deep, within `budget` (the values compared count, a
/// table held in several places at each; the run's deadline). The same table is equal to itself without a look
/// inside: a shared child is compared once per pair of places, not expanded.
fn equal(a: &Value, b: &Value, depth: usize, budget: &mut json::Budget) -> Result<bool, json::NotJson> {
    if depth > 32 {
        return Err(json::NotJson::TooDeep);
    }
    budget.spend(0)?;
    Ok(match (a, b) {
        (Value::Table(a), Value::Table(b)) if a.to_pointer() == b.to_pointer() => true,
        (Value::Table(a), Value::Table(b)) => {
            budget.enter(a)?;
            let same = equal_tables(a, b, depth, budget);
            budget.leave();
            same?
        }
        (a, b) => match (as_number(a), as_number(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a == b,
        },
    })
}

fn equal_tables(a: &Table, b: &Table, depth: usize, budget: &mut json::Budget) -> Result<bool, json::NotJson> {
    for pair in a.pairs::<Value, Value>() {
        let (key, item) = pair.map_err(|_| json::NotJson::Key)?;
        let other = b.raw_get::<Value>(key).map_err(|_| json::NotJson::Key)?;
        if !equal(&item, &other, depth + 1, budget)? {
            return Ok(false);
        }
    }
    // Every key of `b` must be in `a` too.
    for pair in b.pairs::<Value, Value>() {
        let (key, _) = pair.map_err(|_| json::NotJson::Key)?;
        budget.spend(0)?;
        if a.raw_get::<Value>(key).map_err(|_| json::NotJson::Key)?.is_nil() {
            return Ok(false);
        }
    }
    Ok(true)
}

fn as_number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(i) => Some(*i as f64),
        Value::Number(n) => Some(*n),
        _ => None,
    }
}

/// A value for a message: JSON when it has a JSON form within the limits.
fn show(lua: &Lua, value: &Value) -> String {
    match value {
        Value::String(s) => format!("{:?}", s.to_string_lossy()),
        other => json::from_lua_within(other, json::Limits::until(run_deadline(lua)))
            .map_or_else(|_| format!("a {}", other.type_name()), |json| json.to_string()),
    }
}

/// Runs a command with arguments as JSON.
fn command(lua: &Lua, name: &str, arguments: Json) -> mlua::Result<MultiValue> {
    let Json::Object(arguments) = arguments else {
        return Err(mlua::Error::runtime(
            "a command's arguments are a table with string keys",
        ));
    };
    let answer = with_session(lua, |session| {
        session.started = true;
        session.backend.command(name, arguments)
    })?;
    json::to_lua(lua, &answer)?.into_lua_multi(lua)
}

fn world_players(lua: &Lua, _: MultiValue) -> mlua::Result<MultiValue> {
    command(lua, "players.list", json!({}))
}

fn world_player(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let name: String = args(lua, values)?;
    command(lua, "player.inspect", json!({ "player": name }))
}

fn world_teleport(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let (name, map, x, y): (String, Option<f64>, Option<f64>, Option<f64>) = args(lua, values)?;
    let mut arguments = json!({ "player": name });
    if let Some(map) = map {
        arguments["map"] = json!(whole(map, "map")?);
    }
    match (x, y) {
        (Some(x), Some(y)) => {
            arguments["x"] = json!(whole(x, "x")?);
            arguments["y"] = json!(whole(y, "y")?);
        }
        (None, None) if map.is_some() => {}
        (None, None) => return Err(mlua::Error::runtime("world.teleport: a map, a cell, or both")),
        _ => return Err(mlua::Error::runtime("world.teleport: x and y go together")),
    }
    command(lua, "player.teleport", arguments)
}

fn world_maps(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let map: Option<f64> = args(lua, values)?;
    let arguments = match map {
        Some(map) => json!({ "map": whole(map, "map")? }),
        None => json!({}),
    };
    command(lua, "maps.list", arguments)
}

fn world_invisible(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let (name, on): (String, Option<bool>) = args(lua, values)?;
    let mut arguments = json!({ "player": name });
    if let Some(on) = on {
        arguments["state"] = json!(if on { "on" } else { "off" });
    }
    command(lua, "player.invisible", arguments)
}

fn world_create_item(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let (name, vnum, amount, rarity, upgrade): (String, f64, Option<f64>, Option<f64>, Option<f64>) =
        args(lua, values)?;
    let mut arguments = json!({ "player": name, "vnum": whole(vnum, "vnum")? });
    for (key, value) in [("amount", amount), ("upgrade", upgrade)] {
        if let Some(value) = value {
            arguments[key] = json!(whole(value, key)?);
        }
    }
    if let Some(rarity) = rarity {
        // A rarity may be negative (−2, −1).
        if rarity.fract() != 0.0 || !(-128.0..128.0).contains(&rarity) {
            return Err(mlua::Error::runtime("`rarity` must be a whole number"));
        }
        arguments["rarity"] = json!(rarity as i64);
    }
    command(lua, "item.create", arguments)
}

fn world_audit(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let name: String = args(lua, values)?;
    command(lua, "audit.check", json!({ "player": name }))
}

fn world_audit_realm(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let (): () = args(lua, values)?;
    command(lua, "audit.realm", json!({}))
}

fn world_fail_saves(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let count: f64 = args(lua, values)?;
    command(lua, "saves.fail", json!({ "count": whole(count, "count")? }))
}

fn world_command(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let (name, arguments): (String, Option<Value>) = args(lua, values)?;
    let arguments = match arguments {
        None => Json::Object(Map::new()),
        Some(value) => {
            json::from_lua_within(&value, json::Limits::until(run_deadline(lua))).map_err(|error| match error {
                json::NotJson::OutOfTime => mlua::Error::from(Error::OutOfTime),
                other => mlua::Error::external(other),
            })?
        }
    };
    // An empty table reads as an empty sequence.
    let arguments = match arguments {
        Json::Array(items) if items.is_empty() => Json::Object(Map::new()),
        other => other,
    };
    command(lua, &name, arguments)
}

fn time_advance(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let ms: f64 = args(lua, values)?;
    let ms = whole(ms, "ms")?;
    // The live server's limit, checked before either backend: a step the simulator would take must not pass there
    // and fail live.
    if ms > runtime::MAX_ADVANCE_MS {
        return Err(mlua::Error::runtime(format!(
            "time.advance: `ms` is at most {} (a day), as on a live server",
            runtime::MAX_ADVANCE_MS
        )));
    }
    let now = with_session(lua, |session| {
        session.started = true;
        session.backend.advance(ms)
    })?;
    (now as f64).into_lua_multi(lua)
}

fn time_now(lua: &Lua, _: MultiValue) -> mlua::Result<MultiValue> {
    let now = with_session(lua, |session| {
        session.started = true;
        session.backend.now()
    })?;
    (now as f64).into_lua_multi(lua)
}

/// The [`Files`](TYPES) table as `content.overlay`'s `files`: path → text, or `null` for `false`. Each path and text is
/// charged to a [`json::Budget`] with the run's deadline before it is copied out of the VM (the copy is native, outside
/// the VM's memory limit: one large string under many paths is copied once per path).
fn content_files(lua: &Lua, files: &Table) -> mlua::Result<Json> {
    let mut budget = json::Budget::new(json::Limits::until(run_deadline(lua)));
    let mut spend = |bytes: usize| {
        budget.spend(bytes).map_err(|error| match error {
            json::NotJson::OutOfTime => mlua::Error::from(Error::OutOfTime),
            other => mlua::Error::runtime(format!("content files: {other}")),
        })
    };
    let mut map = Map::new();
    for pair in files.pairs::<Value, Value>() {
        let (path, value) = pair?;
        let Value::String(path) = path else {
            return Err(mlua::Error::runtime("content files: a path is a string"));
        };
        let text = match &value {
            Value::String(text) => text.as_bytes().len(),
            _ => 0,
        };
        spend(path.as_bytes().len().saturating_add(text))?;
        let path = path.to_str()?.to_owned();
        let value = match value {
            Value::String(text) => Json::String(text.to_str()?.to_owned()),
            Value::Boolean(false) => Json::Null,
            _ => {
                return Err(mlua::Error::runtime(format!(
                    "content files: `{path}` must be the file's text, or false to remove it"
                )));
            }
        };
        map.insert(path, value);
    }
    Ok(Json::Object(map))
}

/// Lays `files` over the content (`content.overlay`), failing when a path is refused.
fn lay_over(session: &mut Session, files: Json, clear: bool) -> Result<(), Error> {
    let mut arguments = Map::new();
    arguments.insert("files".into(), files);
    if clear {
        // A cleared overlay drops its staged plan too: a plan of the edits cleared must not stay usable.
        arguments.insert("clear".into(), json!("yes"));
        arguments.insert("drop_plan".into(), json!("yes"));
    }
    let answer = session.backend.command("content.overlay", arguments)?;
    match answer.get("refused") {
        Some(refused) => Err(Error::Command {
            name: "content.overlay".into(),
            message: format!("refused, nothing laid over: {refused}"),
        }),
        None => Ok(()),
    }
}

/// Runs a content command with `arguments`, after laying `files` over the content when given.
fn content_call(lua: &Lua, files: Option<Table>, name: &str, arguments: Json) -> mlua::Result<MultiValue> {
    let files = files.as_ref().map(|files| content_files(lua, files)).transpose()?;
    let Json::Object(arguments) = arguments else {
        return Err(mlua::Error::runtime("a command's arguments are a table"));
    };
    let answer = with_session(lua, |session| {
        session.started = true;
        if let Some(files) = files {
            lay_over(session, files, false)?;
        }
        session.backend.command(name, arguments)
    })?;
    json::to_lua(lua, &answer)?.into_lua_multi(lua)
}

fn content_edit(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let files: Table = args(lua, values)?;
    content_call(lua, Some(files), "content.apply", json!({}))
}

fn content_plan(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let files: Option<Table> = args(lua, values)?;
    content_call(lua, files, "content.plan", json!({}))
}

fn content_rollback(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let version: f64 = args(lua, values)?;
    let version = whole(version, "version")?;
    content_call(lua, None, "content.rollback", json!({ "version": version }))
}

fn content_status(lua: &Lua, _: MultiValue) -> mlua::Result<MultiValue> {
    command(lua, "content.status", json!({}))
}

fn content_check(lua: &Lua, _: MultiValue) -> mlua::Result<MultiValue> {
    command(lua, "content.check", json!({}))
}

fn content_reset(lua: &Lua, _: MultiValue) -> mlua::Result<MultiValue> {
    let answer = with_session(lua, |session| {
        session.started = true;
        lay_over(session, Json::Object(Map::new()), true)?;
        session.backend.command("content.apply", Map::new())
    })?;
    json::to_lua(lua, &answer)?.into_lua_multi(lua)
}

/// The `within_ms` of a [`Wait`] table, or `default`.
fn within(options: Option<&Table>, default: u64) -> mlua::Result<u64> {
    Ok(number::<u64>(options, "within_ms")?.unwrap_or(default))
}

fn client_send(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let line: String = args(lua, values)?;
    with_session(lua, |session| session.backend.send(client.id, &line))?;
    ().into_lua_multi(lua)
}

fn client_expect(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let (header, options): (String, Option<Table>) = args(lua, values)?;
    let within_ms = within(options.as_ref(), EXPECT_MS)?;
    let line = with_session(lua, |session| session.expect(client.id, &header, within_ms))?;
    packet(lua, &line)?.into_lua_multi(lua)
}

fn client_expect_next(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let (header, options): (String, Option<Table>) = args(lua, values)?;
    let within_ms = within(options.as_ref(), EXPECT_MS)?;
    let line = with_session(lua, |session| session.expect_next(client.id, &header, within_ms))?;
    packet(lua, &line)?.into_lua_multi(lua)
}

fn client_read_until(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let (header, options): (String, Option<Table>) = args(lua, values)?;
    let within_ms = within(options.as_ref(), EXPECT_MS)?;
    let lines = with_session(lua, |session| session.read_until(client.id, &header, within_ms))?;
    packets(lua, &lines)?.into_lua_multi(lua)
}

fn client_expect_none(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let (header, options): (String, Option<Table>) = args(lua, values)?;
    let within_ms = within(options.as_ref(), ABSENT_MS)?;
    with_session(lua, |session| session.expect_none(client.id, &header, within_ms))?;
    ().into_lua_multi(lua)
}

fn client_received(lua: &Lua, client: &Client, _: MultiValue) -> mlua::Result<MultiValue> {
    let lines = with_session(lua, |session| session.received(client.id))?;
    packets(lua, &lines)?.into_lua_multi(lua)
}

fn client_expect_join(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let options: Option<Table> = args(lua, values)?;
    let within_ms = within(options.as_ref(), EXPECT_MS)?;
    let join = with_session(lua, |session| session.read_join(client.id, within_ms))?;
    packets(lua, &join)?.into_lua_multi(lua)
}

fn find(lua: &Lua, values: MultiValue) -> mlua::Result<MultiValue> {
    let (packets, header): (Table, String) = args(lua, values)?;
    let mut headers = Vec::new();
    for packet in packets.sequence_values::<Table>() {
        let packet = packet?;
        let found: String = packet.raw_get("header")?;
        if found == header {
            return packet.into_lua_multi(lua);
        }
        headers.push(found);
    }
    Err(mlua::Error::runtime(format!(
        "find: no `{header}` among {}",
        if headers.is_empty() {
            "no packets".to_owned()
        } else {
            headers.join(", ")
        }
    )))
}

/// Received lines as a sequence of [`Packet`](TYPES) tables.
fn packets(lua: &Lua, lines: &[String]) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(lines.len(), 0)?;
    for line in lines {
        table.raw_push(packet(lua, line)?)?;
    }
    Ok(table)
}

fn client_follow(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let options: Option<Table> = args(lua, values)?;
    let within_ms = within(options.as_ref(), EXPECT_MS)?;
    let moved = with_session(lua, |session| session.follow(client, within_ms))?;
    moved.into_lua_multi(lua)
}

fn client_stats(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let stat: Option<String> = args(lua, values)?;
    let mut arguments = json!({ "player": client.name });
    if let Some(stat) = stat {
        arguments["stat"] = json!(stat);
    }
    command(lua, "stats.get", arguments)
}

fn client_items(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let (): () = args(lua, values)?;
    command(lua, "player.items", json!({ "player": client.name }))
}

fn client_mate(lua: &Lua, client: &Client, values: MultiValue) -> mlua::Result<MultiValue> {
    let kind: String = args(lua, values)?;
    let answer = with_session(lua, |session| {
        session.started = true;
        let mut arguments = serde_json::Map::new();
        arguments.insert("player".to_owned(), json!(client.name));
        session.backend.command("mate.list", arguments)
    })?;
    let member = answer.as_array().and_then(|list| {
        list.iter()
            .find(|c| c["kind"] == json!(kind) && c["in_team"] == json!(true))
    });
    match member {
        Some(member) => json::to_lua(lua, member)?.into_lua_multi(lua),
        None => mlua::Value::Nil.into_lua_multi(lua),
    }
}

fn client_leave(lua: &Lua, client: &Client, _: MultiValue) -> mlua::Result<MultiValue> {
    with_session(lua, |session| {
        if session.backend.is_closed(client.id) {
            return Err(Error::Left(client.name.clone()));
        }
        session.backend.leave(client.id)
    })?;
    ().into_lua_multi(lua)
}

/// A received line as a [`Packet`](TYPES) table: header, line, words, and its shape's fields.
///
/// # Errors
/// [`Error::Shape`] when the line does not fit its header's shape.
pub fn packet(lua: &Lua, line: &str) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    let header = header_of(line);
    table.raw_set("header", header)?;
    table.raw_set("line", line)?;
    let words = lua.create_table()?;
    for word in line.split(' ').skip(1) {
        words.raw_push(word)?;
    }
    table.raw_set("words", words)?;
    if let Some(shape) = shape_of(line) {
        let values = shape.read(line).map_err(|error| Error::Shape {
            line: line.to_owned(),
            why: error.describe(),
        })?;
        for (name, value) in values {
            match value {
                FieldValue::Integer(n) => table.raw_set(name, n as f64)?,
                FieldValue::Bool(b) => table.raw_set(name, b)?,
                FieldValue::Text(text) => table.raw_set(name, text)?,
            }
        }
    }
    Ok(table)
}

/// Where the next map change starts in `lines[..end]`, whose first line is a join's `c_info`: at its leaving packets
/// (`c_map … 0`, `mapout`) just before the next `c_info`, or at that `c_info`; `None` when `lines[..end]` holds one join.
fn next_change(lines: &VecDeque<String>, end: usize) -> Option<usize> {
    let next = lines
        .iter()
        .take(end)
        .skip(1)
        .position(|line| header_of(line) == "c_info")?
        + 1;
    let leaving = |line: &str| header_of(line) == "mapout" || (header_of(line) == "c_map" && line.ends_with(" 0"));
    let mut start = next;
    while start > 1 && lines.get(start - 1).is_some_and(|line| leaving(line)) {
        start -= 1;
    }
    Some(start)
}

#[cfg(test)]
mod tests {
    use super::next_change;
    use std::collections::VecDeque;

    fn lines(text: &[&str]) -> VecDeque<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn one_join_has_no_next_change() {
        let one = lines(&[
            "c_info Ada",
            "at 1 3 10 2",
            "c_map 0 1003 1",
            "gp 1 2 1",
            "scenario_join_end",
        ]);
        assert_eq!(next_change(&one, 4), None);
    }

    #[test]
    fn two_joins_in_one_step_split_where_the_second_change_leaves() {
        let two = lines(&[
            "c_info Ada",
            "at 1 3 10 2",
            "c_map 0 1003 1",
            "gp 1 2 1",
            "c_map 0 1003 0",
            "mapout",
            "c_info Ada",
            "at 1 1 20 11",
            "c_map 0 1001 1",
            "scenario_join_end",
        ]);
        assert_eq!(next_change(&two, 9), Some(4));
    }

    #[test]
    fn a_second_join_without_leaving_packets_splits_at_its_c_info() {
        let two = lines(&[
            "c_info Ada",
            "at 1 3 10 2",
            "c_info Ada",
            "at 1 1 20 11",
            "scenario_join_end",
        ]);
        assert_eq!(next_change(&two, 4), Some(2));
    }
}
