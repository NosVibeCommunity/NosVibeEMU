//! The world's commands, run on the shards (`game_api` commands): who is in the world, where, and moving a player
//! (`docs/spec/toolkit/commands.md`, "World"). They read the players table and the map instances of each shard; the
//! server adds them to the systems' registry ([`register`]).

use content::CellPos;
use game_api::{
    Access, Audience, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, Player, PlayerKey,
    Reach, Registrar, Request, Role, random_open_cell,
};
use ids::{CharacterId, MapId};
use packets::entity::EntityRef;
use packets::movement::Teleported;
use serde_json::{Value, json};
use world::Lifecycle;

/// The name the world's commands register under.
pub const WORLD_COMMANDS: &str = "world-commands";

const PLAYER: Param = Param::required("player", ParamKind::Player, "the character's name");

const TELEPORT_USAGE: &str = "player.teleport <map> | <x> <y> | <map> <x> <y> [<player>]";

content::declare_reads!(
    /// What the world's commands read: the teleport checks the target cell of the map it names, at use.
    pub struct WorldCommandReads {
        MapGrid: ReadAtUse,
    }
);

/// Registers `players.list`, `player.inspect`, `player.teleport` and `maps.list` (a `game_api` registration function:
/// the server adds it to the systems', [`WORLD_COMMANDS`]).
pub fn register_world_commands(r: &mut Registrar<'_>) {
    r.reads::<WorldCommandReads>();
    super::transfers::register(r);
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
        chat: ChatForm::Generic,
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
        chat: ChatForm::Generic,
        handler: player_inspect,
    });
    r.command(CommandSpec {
        name: "player.teleport",
        aliases: &["teleport", "tp"],
        summary: "Moves a player: `<map>` to a random cell of the map, `<map> <x> <y>` to that cell (both with the map \
                  change, even to its own map), `<x> <y>` to a cell of its own map (with `tp`). `map` and `x` without \
                  `y` are read as `<x> <y>`.",
        params: const {
            &[
                Param::optional(
                    "map",
                    ParamKind::Integer,
                    "the map (a map change); without it, the player's own map",
                ),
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
        chat: ChatForm::Generic,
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
        chat: ChatForm::Generic,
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
            ctx.move_player(key, cell)
                .map_err(|_| CommandError::Refused("the cell is not walkable"))?;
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
            // The map sees it there (reference server: a teleport on a map broadcasts `tp`), unless it is an invisible
            // game master, which only its own client sees (`visibility.md` §4).
            if invisible {
                ctx.send(key, &teleported);
            } else {
                ctx.broadcast(Audience::Map(at.instance), &teleported);
            }
            Ok(
                json!({ "player": name, "map": at.map.get(), "x": cell.x, "y": cell.y, "changed_map": false })
                    .to_string(),
            )
        }
    }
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
