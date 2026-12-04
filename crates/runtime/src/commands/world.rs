//! The world's commands, run on the shards (`game_api` commands): who is in the world, where, and moving a player
//! (`docs/spec/toolkit/commands.md`, "World"). They read the players table and the map instances of each shard; the
//! server adds them to the systems' registry ([`register`]).

use content::CellPos;
use content::reload::ContentPart;
use game_api::{
    Access, Audience, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, Player, PlayerKey, Reach,
    Registrar, Request, Role, random_walkable_cell,
};
use ids::MapId;
use packets::entity::EntityRef;
use packets::movement::Teleported;
use serde_json::{Value, json};
use world::Lifecycle;

/// The name the world's commands register under.
pub const WORLD_COMMANDS: &str = "world-commands";

const PLAYER: Param = Param::required("player", ParamKind::Player, "the character's name");

const TELEPORT_USAGE: &str = "player.teleport <map> [<x> <y>] [<player>]";

/// Registers `players.list`, `player.inspect`, `player.teleport` and `maps.list` (a `game_api` registration function:
/// the server adds it to the systems', [`WORLD_COMMANDS`]).
pub fn register_world_commands(r: &mut Registrar<'_>) {
    // The teleport checks the target cell of the map it names.
    r.reads(ContentPart::MapGrid);
    r.command(CommandSpec {
        name: "players.list",
        aliases: &["players"],
        summary: "Every player in the world: character, name, account, session, channel, map and cell, level, class, \
                  role.",
        params: &[],
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Every,
        handler: players_list,
    });
    r.command(CommandSpec {
        name: "player.inspect",
        aliases: &["inspect"],
        summary: "One player in detail: what players.list shows, points, speed, flags, the last walk, the save state.",
        params: &[PLAYER],
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Find,
        handler: player_inspect,
    });
    r.command(CommandSpec {
        name: "player.teleport",
        aliases: &["teleport", "tp"],
        summary: "Moves a player to a cell of a map of its channel (a random walkable cell when none is given): on its \
                  own map with `tp`, to another map with the map change.",
        params: const {
            &[
                Param::required("map", ParamKind::Integer, "the map"),
                Param::optional("x", ParamKind::Integer, "the cell's column (with y)"),
                Param::optional("y", ParamKind::Integer, "the cell's row (with x)"),
                Param::optional("player", ParamKind::Player, "the character's name (in game: yourself)"),
            ]
        },
        access: Access {
            role: Role::GameMaster,
            changes_state: true,
        },
        reach: Reach::Find,
        handler: player_teleport,
    });
    r.command(CommandSpec {
        name: "maps.list",
        aliases: &["maps"],
        summary: "The open map instances (a map nobody visits has none): map, channel, players, active or warm.",
        params: const { &[Param::optional("map", ParamKind::Integer, "only this map")] },
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Every,
        handler: maps_list,
    });
}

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
        "role": role_name(player.role()),
    })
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

fn player_teleport(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let usage = |_| CommandError::Usage(TELEPORT_USAGE);
    // The player first: every shard but its own answers `NotFound` before anything else (`Reach::Find`).
    let name = args.required("player").map_err(usage)?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let map = MapId::new(args.required_number::<u16>("map").map_err(usage)?);
    let cell = match (
        args.number::<u16>("x").map_err(usage)?,
        args.number::<u16>("y").map_err(usage)?,
    ) {
        (Some(x), Some(y)) => Some(CellPos::new(x, y)),
        (None, None) => None,
        _ => return Err(CommandError::Usage(TELEPORT_USAGE)),
    };
    let grid_walkable =
        |ctx: &Ctx<'_>, cell: CellPos| ctx.content().map(map).is_some_and(|m| m.grid().is_walkable(cell));
    if ctx.content().map(map).is_none() {
        return Err(CommandError::NotFound("map"));
    }
    if cell.is_some_and(|cell| !grid_walkable(ctx, cell)) {
        return Err(CommandError::Refused("the cell is not walkable"));
    }
    let player = ctx.player(key).ok_or(CommandError::NotFound("player"))?;
    let character = player.character();
    let at = player
        .location()
        .ok_or(CommandError::Refused("the player stands on no map"))?;
    if at.map != map {
        // Another map: the engine's map change (leave, the map join sequence, a save); it picks the random cell.
        ctx.request(Request::ChangeMap { player: key, map, cell });
        return Ok(json!({
            "player": name, "map": map.get(), "x": cell.map(|c| c.x), "y": cell.map(|c| c.y), "changed_map": true,
        })
        .to_string());
    }
    // Its own map: it stands on the cell at once, and the map sees it there (reference server: teleport on a map,
    // which broadcasts `tp`).
    let cell = match cell {
        Some(cell) => cell,
        None => {
            let content = ctx.content();
            let grid = content.map(map).map(content::MapDef::grid);
            grid.and_then(|grid| random_walkable_cell(grid, ctx.rng()))
                .ok_or(CommandError::Refused("the map has no walkable cell"))?
        }
    };
    ctx.move_player(key, cell)
        .map_err(|_| CommandError::Refused("the player cannot stand there"))?;
    if let Some(player) = ctx.player_mut(key) {
        // A walk accepted before the teleport no longer says where the client is.
        player.last_walk = None;
    }
    let teleported = Teleported {
        entity: EntityRef::player(character),
        x: cell.x,
        y: cell.y,
        unknown_4: 0,
    };
    ctx.broadcast(Audience::Map(at.instance), &teleported);
    Ok(json!({ "player": name, "map": map.get(), "x": cell.x, "y": cell.y, "changed_map": false }).to_string())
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
