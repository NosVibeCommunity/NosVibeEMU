//! The world's commands, run on the shards (`game_api` commands): who is in the world, where, and moving a player
//! (`docs/spec/toolkit/commands.md`, "World"). They read the players table and the map instances of each shard; the
//! server adds them to the systems' registry ([`register`]).

use content::CellPos;
use game_api::{
    Access, Audience, ChatForm, ChatList, CommandCall, CommandError, CommandSpec, Ctx, DisconnectReason, Param,
    ParamKind, Player, PlayerKey, Reach, Registrar, Request, Role, landing_cell, random_open_cell,
};
use ids::{CharacterId, MapId};
use packets::entity::EntityRef;
use packets::movement::Teleported;
use serde_json::{Value, json};
use world::{Lifecycle, MateKey};

/// The name the world's commands register under.
pub const WORLD_COMMANDS: &str = "world-commands";

const PLAYER: Param = Param::required("player", ParamKind::Player, "the character's name");

const TELEPORT_USAGE: &str = "player.teleport <map> | <x> <y> | <map> <x> <y> [<player>]";

content::declare_reads!(
    /// What the world's commands read, at use: the teleport, `goto`, `summon` and `unstuck` check the cells of the map
    /// they name.
    pub struct WorldCommandReads {
        MapGrid: ReadAtUse,
    }
);

/// How long a player waits after a map change before `$unstuck` (owner question 5 of `docs/plan/commands.md`).
pub const UNSTUCK_COOLDOWN_MS: u64 = 30_000;

/// Registers `players.list`, `player.inspect`, `player.teleport`, `maps.list`, `player.position`, `player.goto`,
/// `player.summon`, `player.unstuck` and `session.kick` (a `game_api` registration function: the server adds it to the
/// systems', [`WORLD_COMMANDS`]).
pub fn register_world_commands(r: &mut Registrar<'_>) {
    r.reads::<WorldCommandReads>();
    super::transfers::register(r);
    r.command(PLAYERS_LIST);
    r.command(PLAYER_INSPECT);
    r.command(PLAYER_TELEPORT);
    r.command(MAPS_LIST);
    r.command(PLAYER_POSITION);
    r.command(PLAYER_GOTO);
    r.command(PLAYER_SUMMON);
    r.command(PLAYER_UNSTUCK);
    r.command(SESSION_KICK);
}

const fn read(role: Role) -> Access {
    Access {
        role,
        changes_state: false,
    }
}

const fn write(role: Role) -> Access {
    Access {
        role,
        changes_state: true,
    }
}

const SELF: Param = Param::optional("player", ParamKind::Player, "the character's name (in game: yourself)");

/// `players.list` (`$players`, `$online`: the reference server's `online`).
pub const PLAYERS_LIST: CommandSpec = CommandSpec {
    name: "players.list",
    aliases: &["players", "online"],
    summary: "Every player in the world: character, name, account, session, channel, map and cell, level, class, role.",
    params: &[],
    access: read(Role::GameMaster),
    reach: Reach::Every,
    chat: ChatForm::List(
        ChatList::new(
            "{name} lv {level} {class_name}, ch {channel}, map {map} ({x}, {y})",
            "Nobody online.",
        )
        .head("{count} online:"),
    ),
    handler: players_list,
};

/// `player.inspect` (`$inspect`, `$info`, `$charinfo`: the reference server's character dumps): a tool's dump.
pub const PLAYER_INSPECT: CommandSpec = CommandSpec {
    name: "player.inspect",
    aliases: &["inspect", "info", "charinfo"],
    summary: "One player in detail: what players.list shows, points, speed, flags, the last walk, the save state.",
    params: &[PLAYER],
    access: read(Role::GameMaster),
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: player_inspect,
};

/// `player.teleport` (`$teleport`, `$tp`, `$go`: the reference server's teleport module).
pub const PLAYER_TELEPORT: CommandSpec = CommandSpec {
    name: "player.teleport",
    aliases: &["teleport", "tp", "go"],
    summary: "Moves a player: `<map>` to a random cell of the map, `<map> <x> <y>` to that cell (both with the map \
              change, even to its own map), `<x> <y>` to a cell of its own map (with `tp`; its team mates follow). \
              `map` and `x` without `y` are read as `<x> <y>`.",
    params: const {
        &[
            Param::optional(
                "map",
                ParamKind::Integer,
                "the map (a map change); without it, the player's own map",
            ),
            Param::optional("x", ParamKind::Integer, "the cell's column (with y)"),
            Param::optional("y", ParamKind::Integer, "the cell's row (with x)"),
            SELF,
        ]
    },
    access: write(Role::GameMaster),
    reach: Reach::Find,
    chat: ChatForm::Template("Teleported {player} to map {map} ({x}, {y})."),
    handler: player_teleport,
};

/// `maps.list` (`$maps`).
pub const MAPS_LIST: CommandSpec = CommandSpec {
    name: "maps.list",
    aliases: &["maps"],
    summary: "The open map instances (a map nobody visits has none): map, channel, players, active or warm.",
    params: const { &[Param::optional("map", ParamKind::Integer, "only this map")] },
    access: read(Role::GameMaster),
    reach: Reach::Every,
    chat: ChatForm::List(ChatList::new(
        "map {map} ch {channel}, {instance}: {players} players, {state}",
        "No open map.",
    )),
    handler: maps_list,
};

/// `player.position` (`$pos`, `$position`: the reference server's `position`).
pub const PLAYER_POSITION: CommandSpec = CommandSpec {
    name: "player.position",
    aliases: &["pos", "position"],
    summary: "Where a player stands: map, cell, the direction it faces, channel.",
    params: &[SELF],
    access: read(Role::GameMaster),
    reach: Reach::Find,
    chat: ChatForm::Template("{player}: map {map} ({x}, {y}), facing {direction}, channel {channel}."),
    handler: player_position,
};

/// `player.goto` (`$goto`: the reference server's `goto`, a controlled game master's).
pub const PLAYER_GOTO: CommandSpec = CommandSpec {
    name: "player.goto",
    aliases: &["goto"],
    summary: "Takes you to a player's map and cell, on your channel (another channel: $changechannel first).",
    params: &[PLAYER],
    access: write(Role::TrialGameMaster),
    reach: Reach::Find,
    chat: ChatForm::Template("Went to {player} on map {map} ({x}, {y})."),
    handler: player_goto,
};

/// `player.summon` (`$summon`: the reference server's `summon`).
pub const PLAYER_SUMMON: CommandSpec = CommandSpec {
    name: "player.summon",
    aliases: &["summon"],
    summary: "Brings a player of your channel to your map and cell.",
    params: &[PLAYER],
    access: write(Role::GameMaster),
    reach: Reach::Find,
    chat: ChatForm::Template("Summoned {player} to map {map} ({x}, {y})."),
    handler: player_summon,
};

/// `player.unstuck` (`$unstuck`: the reference server's `unstuck`, every player's).
pub const PLAYER_UNSTUCK: CommandSpec = CommandSpec {
    name: "player.unstuck",
    aliases: &["unstuck"],
    summary: "Loads your map again where you stand (30 s after a map change; not while trading).",
    params: &[],
    access: write(Role::Player),
    reach: Reach::Find,
    chat: ChatForm::Template("Map reloaded."),
    handler: player_unstuck,
};

/// `session.kick` (`$kick`: the reference server's `kick`).
pub const SESSION_KICK: CommandSpec = CommandSpec {
    name: "session.kick",
    aliases: &["kick"],
    summary: "Ends a player's connection: it leaves the world with its final save.",
    params: &[PLAYER],
    access: write(Role::GameMaster),
    reach: Reach::Find,
    chat: ChatForm::Template("Kicked {player} (channel {channel})."),
    handler: session_kick,
};

/// The player of the shard named `name` (names are unique without regard to case: `persistence`).
fn find_player(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

/// The role's name in answers.
pub(crate) const fn role_name(role: Role) -> &'static str {
    match role {
        Role::Player => "player",
        Role::Moderator => "moderator",
        Role::TrialGameMaster => "trial-gm",
        Role::GameMaster => "gm",
        Role::Administrator => "admin",
    }
}

fn summary(player: &Player) -> Value {
    let at = player.location();
    json!({
        "character": player.character().get(),
        "name": &*player.name,
        "account": player.account().get(),
        "session": player.session().get(),
        "channel": player.channel().get(),
        "map": at.map(|at| at.map.get()),
        "x": at.map(|at| at.cell.x),
        "y": at.map(|at| at.cell.y),
        "level": player.levels.level,
        "class": player.appearance.class.code(),
        "class_name": class_name(player.appearance.class),
        "role": role_name(player.role()),
    })
}

/// A class's name in the chat.
const fn class_name(class: ids::Class) -> &'static str {
    match class {
        ids::Class::Adventurer => "adventurer",
        ids::Class::Swordsman => "swordsman",
        ids::Class::Archer => "archer",
        ids::Class::Mage => "mage",
        ids::Class::MartialArtist => "martial artist",
    }
}

fn players_list(ctx: &mut Ctx<'_>, _: CommandCall<'_>) -> Result<String, CommandError> {
    let players: Vec<Value> = ctx.world().players().map(|(_, player)| summary(player)).collect();
    Ok(Value::Array(players).to_string())
}

fn player_inspect(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let name = call
        .args()
        .required("player")
        .map_err(|_| CommandError::Usage("player.inspect <player>"))?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let player = ctx.player(key).ok_or(CommandError::NotFound("player"))?;
    let mut answer = summary(player);
    let save = player.save();
    let details = json!({
        "job_level": player.levels.job,
        "hero_level": player.levels.hero,
        "hp": player.hp,
        "mp": player.mp,
        "level_xp": player.progress().earned.level_xp,
        "job_xp": player.progress().earned.job_xp,
        "hero_xp": player.progress().earned.hero_xp,
        "gold": player.progress().gold(),
        "speed": player.speed,
        "direction": player.direction,
        "sitting": player.flags.sitting,
        "invisible": player.flags.invisible,
        "last_walk": player.last_walk.map(|walk| json!({
            "from": [walk.from.x, walk.from.y],
            "to": [walk.to.x, walk.to.y],
            "at_ms": walk.at.as_millis(),
        })),
        "map_changed_at_ms": player.map_changed_at().as_millis(),
        "save": {
            "version": save.version,
            "sent": save.sent,
            "answered": save.answered,
            "confirmed": save.confirmed,
            "dirty": save.dirty,
        },
    });
    if let (Value::Object(answer), Value::Object(details)) = (&mut answer, details) {
        answer.extend(details);
    }
    Ok(answer.to_string())
}

/// Where a teleport goes.
#[derive(Clone, Copy, Debug)]
enum Destination {
    /// The map change to a map (to the given cell, or a random one), even the player's own.
    Map(MapId, Option<CellPos>),
    /// A cell of the player's own map, at once, with `tp`.
    Here(CellPos),
}

/// The destination of the teleport's arguments, after the reference server's three forms of its `tp`: `<map>` (a
/// random place of the map), `<x> <y>` (on the current map) and `<map> <x> <y>` (a map change, even to the same map).
/// A `$` line places `$tp 3 1` on `map` and `x`: `map` and `x` without `y` are the `<x> <y>` form.
fn destination(args: &game_api::Args<'_>) -> Result<Destination, CommandError> {
    let usage = |_| CommandError::Usage(TELEPORT_USAGE);
    let map = args.number::<u16>("map").map_err(usage)?;
    let x = args.number::<u16>("x").map_err(usage)?;
    let y = args.number::<u16>("y").map_err(usage)?;
    match (map, x, y) {
        (Some(map), Some(x), Some(y)) => Ok(Destination::Map(MapId::new(map), Some(CellPos::new(x, y)))),
        (Some(map), None, None) => Ok(Destination::Map(MapId::new(map), None)),
        (None, Some(x), Some(y)) | (Some(x), Some(y), None) => Ok(Destination::Here(CellPos::new(x, y))),
        _ => Err(CommandError::Usage(TELEPORT_USAGE)),
    }
}

fn player_teleport(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    // The player first: every shard but its own answers `NotFound` before anything else (`Reach::Find`), and only the
    // player's absence is `NotFound`: every other error is the player's shard's answer.
    let name = args
        .required("player")
        .map_err(|_| CommandError::Usage(TELEPORT_USAGE))?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let destination = destination(&args)?;
    let player = ctx.player(key).ok_or(CommandError::NotFound("player"))?;
    let (character, invisible) = (player.character(), player.flags.invisible);
    let at = player
        .location()
        .ok_or(CommandError::Refused("the player stands on no map"))?;
    match destination {
        Destination::Map(map, cell) => {
            // The destination is settled here, so the map change cannot drop the request and the answer says where
            // the player ends up (a fault while it joins the map moves it to the safe place: `runtime.md`).
            let grid = ctx
                .view::<WorldCommandReads>()
                .grid(map)
                .ok_or(CommandError::Refused("no such map"))?;
            let cell = match cell {
                Some(cell) if grid.is_walkable(cell) => cell,
                Some(_) => return Err(CommandError::Refused("the cell is not walkable")),
                // The engine's own choice for a map change without a cell (`entry.md`).
                None => {
                    random_open_cell(grid, ctx.rng()).ok_or(CommandError::Refused("the map has no walkable cell"))?
                }
            };
            ctx.request(Request::ChangeMap {
                player: key,
                map,
                cell: Some(cell),
            });
            // The answer is written once the map change ran (council J7): where the player stands then.
            ctx.answer_when_settled(teleported);
            Ok(json!({
                "player": name, "character": character.get(), "map": map.get(), "x": cell.x, "y": cell.y,
            })
            .to_string())
        }
        Destination::Here(cell) => {
            stand_on(ctx, key, cell, at.instance, invisible)?;
            Ok(
                json!({ "player": name, "map": at.map.get(), "x": cell.x, "y": cell.y, "changed_map": false })
                    .to_string(),
            )
        }
    }
}

/// Puts a player on a cell of the instance it stands on, at once: its last walk forgotten, `tp` to the map (to the
/// player alone when it is an invisible game master, `visibility.md` §4), and its living team mates on the map with
/// it, a `tp` each (reference server: a game master's teleport on a map takes the team mates along, `commands.md`
/// mismatch 6).
fn stand_on(
    ctx: &mut Ctx<'_>,
    key: PlayerKey,
    cell: CellPos,
    instance: world::MapInstanceId,
    invisible: bool,
) -> Result<(), CommandError> {
    ctx.move_player(key, cell)
        .map_err(|_| CommandError::Refused("the cell is not walkable"))?;
    let Some(player) = ctx.player_mut(key) else {
        return Err(CommandError::NotFound("player"));
    };
    // A walk accepted before the teleport no longer says where the client is.
    player.last_walk = None;
    let character = player.character();
    let mates: Vec<MateKey> = player
        .companions()
        .map(|companions| {
            // A fallen mate waiting for its saver stays where it fell (its revival places it by its owner).
            companions
                .team_members()
                .filter(|companion| companion.is_alive())
                .filter_map(world::Companion::mate)
                .collect()
        })
        .unwrap_or_default();
    let mut entities = vec![(EntityRef::player(character), Audience::Map(instance))];
    for mate in mates {
        if ctx.move_mate(mate, cell).is_ok()
            && let Some(mate) = ctx.mate(mate)
        {
            // A mate's client number is its instance's: the linked map's players know none by it
            // (`visibility.md` §1), so its `tp` stays on the instance (council R1-3).
            entities.push((EntityRef::npc(mate.client_id().get()), Audience::Instance(instance)));
        }
    }
    for (entity, audience) in entities {
        let teleported = Teleported {
            entity,
            x: cell.x,
            y: cell.y,
            unknown_4: 0,
        };
        // The map sees it there (reference server: a teleport on a map broadcasts `tp`), unless it is an invisible
        // game master, which only its own client sees (`visibility.md` §4).
        if invisible {
            ctx.send(key, &teleported);
        } else {
            ctx.broadcast(audience, &teleported);
        }
    }
    Ok(())
}

/// Moves `mover` to `cell` of `map`: on the instance it stands on when that is the map's (a `tp`, [`stand_on`]), else
/// with the map change, answered once it ran ([`teleported`]). `shown` is the name the answer gives (`goto`: the
/// player gone to; `summon`: the player summoned).
fn go_to(ctx: &mut Ctx<'_>, mover: PlayerKey, shown: &str, to: world::Location) -> Result<String, CommandError> {
    let player = ctx.player(mover).ok_or(CommandError::NotFound("player"))?;
    let (character, invisible) = (player.character(), player.flags.invisible);
    let at = player
        .location()
        .ok_or(CommandError::Refused("the player stands on no map"))?;
    if at.instance == to.instance {
        stand_on(ctx, mover, to.cell, at.instance, invisible)?;
        return Ok(json!({
            "player": shown, "map": to.map.get(), "x": to.cell.x, "y": to.cell.y, "changed_map": false,
        })
        .to_string());
    }
    ctx.view::<WorldCommandReads>()
        .grid(to.map)
        .ok_or(CommandError::Refused("no such map"))?;
    ctx.request(Request::ChangeMap {
        player: mover,
        map: to.map,
        cell: Some(to.cell),
    });
    ctx.answer_when_settled(teleported);
    Ok(json!({
        "player": shown, "character": character.get(), "map": to.map.get(), "x": to.cell.x, "y": to.cell.y,
    })
    .to_string())
}

/// Where the player named `name` stands, if this shard holds it in the world: its key, its channel and its place.
fn located(ctx: &Ctx<'_>, name: &str) -> Result<(PlayerKey, ids::ChannelId, world::Location), CommandError> {
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let player = ctx.player(key).ok_or(CommandError::NotFound("player"))?;
    let at = player
        .location()
        .ok_or(CommandError::Refused("the player stands on no map"))?;
    Ok((key, player.channel(), at))
}

/// The caller of a command that moves it or to it (`goto`, `summon`): a game master in game, on the target's shard and
/// channel. The other shards run a player's command as the operator (`commands.md` §3), so a target on another shard
/// reads "another channel", and so does an operator's call.
fn caller_beside(
    ctx: &Ctx<'_>,
    call: &CommandCall<'_>,
    channel: ids::ChannelId,
) -> Result<(PlayerKey, world::Location), CommandError> {
    const ELSEWHERE: CommandError =
        CommandError::Refused("the player is on another channel than yours: $changechannel first");
    let game_api::Caller::Player(caller) = call.caller else {
        return Err(ELSEWHERE);
    };
    let player = ctx.player(caller).ok_or(ELSEWHERE)?;
    if player.channel() != channel {
        return Err(ELSEWHERE);
    }
    let at = player.location().ok_or(CommandError::Refused("you stand on no map"))?;
    Ok((caller, at))
}

fn player_position(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let name = call
        .args()
        .required("player")
        .map_err(|_| CommandError::Usage("player.position <player>"))?;
    let (key, channel, at) = located(ctx, name)?;
    let player = ctx.player(key).ok_or(CommandError::NotFound("player"))?;
    Ok(json!({
        "player": &*player.name,
        "map": at.map.get(),
        "x": at.cell.x,
        "y": at.cell.y,
        "direction": player.direction,
        "channel": channel.get(),
        "instance": at.instance.to_string(),
    })
    .to_string())
}

fn player_goto(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let name = call
        .args()
        .required("player")
        .map_err(|_| CommandError::Usage("player.goto <player>"))?;
    let (target, channel, to) = located(ctx, name)?;
    let (caller, _) = caller_beside(ctx, &call, channel)?;
    let shown: Box<str> = ctx.player(target).map_or_else(|| name.into(), |p| p.name.clone());
    go_to(ctx, caller, &shown, to)
}

fn player_summon(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let name = call
        .args()
        .required("player")
        .map_err(|_| CommandError::Usage("player.summon <player>"))?;
    let (target, channel, _) = located(ctx, name)?;
    let (_, to) = caller_beside(ctx, &call, channel)?;
    let shown: Box<str> = ctx.player(target).map_or_else(|| name.into(), |p| p.name.clone());
    go_to(ctx, target, &shown, to)
}

/// `$unstuck`: the caller joins its map again on its cell (or the nearest walkable one, `world::landing_cell`), with
/// the map change, so the client loads the map again (reference server: `unstuck` changes map to the player's own map
/// and cell). Here: refused within [`UNSTUCK_COOLDOWN_MS`] of the last map change (an unstuck is one), while trading,
/// and while dead.
fn player_unstuck(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    // Only the caller's own shard runs it for a player; the others (and an operator's call) hold nobody to move.
    let game_api::Caller::Player(key) = call.caller else {
        return Err(CommandError::NotFound("player"));
    };
    let now = ctx.now();
    let player = ctx.player(key).ok_or(CommandError::NotFound("player"))?;
    let at = player.location().ok_or(CommandError::Refused("you stand on no map"))?;
    if player.trade().is_some() {
        return Err(CommandError::Refused("not while trading"));
    }
    if player.hp == 0 {
        return Err(CommandError::Refused("not while dead"));
    }
    if now.millis_since(player.map_changed_at()) < UNSTUCK_COOLDOWN_MS {
        return Err(CommandError::Refused("wait 30 seconds after a map change"));
    }
    let (character, name) = (player.character(), player.name.clone());
    let cell = {
        let view = ctx.view::<WorldCommandReads>();
        let grid = view.grid(at.map).ok_or(CommandError::Refused("no such map"))?;
        landing_cell(grid, at.cell, ctx.rng()).ok_or(CommandError::Refused("the map has no walkable cell"))?
    };
    ctx.request(Request::ChangeMap {
        player: key,
        map: at.map,
        cell: Some(cell),
    });
    ctx.answer_when_settled(teleported);
    Ok(
        json!({ "player": &*name, "character": character.get(), "map": at.map.get(), "x": cell.x, "y": cell.y })
            .to_string(),
    )
}

/// `$kick <player>`: the player's connection ends; it leaves the world with its final save (`docs/spec/lobby/
/// sessions.md`). The answer leaves after the step's flush, once the connection is closing.
fn session_kick(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let name = call
        .args()
        .required("player")
        .map_err(|_| CommandError::Usage("session.kick <player>"))?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let player = ctx.player(key).ok_or(CommandError::NotFound("player"))?;
    // Nobody acts on an equal or higher role (owner, `docs/plan/commands.md` question 3; the role the player has in the
    // world); the operator may kick anyone, as it may ban anyone (council R1-2).
    if call.role.is_some_and(|own| player.role() >= own) {
        return Err(CommandError::Refused(
            "you may not kick a player of your role or higher",
        ));
    }
    let answer = json!({
        "player": &*player.name,
        "character": player.character().get(),
        "channel": player.channel().get(),
    });
    ctx.request(Request::Disconnect {
        player: key,
        reason: DisconnectReason::Kicked,
    });
    Ok(answer.to_string())
}

/// The answer of a teleport with a map change, once the change ran: where the player stands, when it is where it was
/// sent. `asked` is the handler's answer: the player's name and character, and the destination.
fn teleported(ctx: &Ctx<'_>, asked: &str) -> Result<String, CommandError> {
    const FAILED: CommandError = CommandError::Refused(
        "the map change failed: the player is not where it was sent (a fault while joining the map moves it to the \
         safe place; see the log)",
    );
    let asked: Value = serde_json::from_str(asked).map_err(|_| FAILED)?;
    let character = asked["character"].as_u64().map(CharacterId::new).ok_or(FAILED)?;
    let player = ctx
        .world()
        .player_by_character(character)
        .and_then(|key| ctx.player(key))
        .ok_or(CommandError::Refused("the player left the world during the map change"))?;
    let at = player.location().ok_or(FAILED)?;
    let sent = (asked["map"].as_u64(), asked["x"].as_u64(), asked["y"].as_u64());
    // The instance too (council L3): the map change joins the map's base instance on the player's channel, and fault
    // recovery puts the player on a staging instance of the safe map, at the safe cell. A teleport to the safe place
    // whose join failed ends on the same map and cell as asked, on another instance.
    let on_base = ctx.world().base_instance(player.channel(), at.map) == Some(at.instance);
    if !on_base
        || sent
            != (
                Some(at.map.get().into()),
                Some(at.cell.x.into()),
                Some(at.cell.y.into()),
            )
    {
        return Err(FAILED);
    }
    Ok(json!({
        "player": asked["player"], "map": at.map.get(), "x": at.cell.x, "y": at.cell.y, "changed_map": true,
    })
    .to_string())
}

fn maps_list(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let only = call
        .args()
        .number::<u16>("map")
        .map_err(|_| CommandError::Usage("maps.list [<map>]"))?
        .map(MapId::new);
    let instances: Vec<Value> = ctx
        .world()
        .instances()
        .filter(|(_, instance)| only.is_none_or(|map| instance.map() == map))
        .map(|(id, instance)| {
            let (state, warm_since) = match instance.lifecycle() {
                Lifecycle::Active => ("active", None),
                Lifecycle::Warm { since } => ("warm", Some(since.as_millis())),
            };
            json!({
                "map": instance.map().get(),
                "channel": instance.channel().get(),
                "instance": id.to_string(),
                "players": instance.players().len(),
                "state": state,
                "warm_since_ms": warm_since,
            })
        })
        .collect();
    Ok(Value::Array(instances).to_string())
}
