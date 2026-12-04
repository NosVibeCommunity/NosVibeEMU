//! The commands of portals: `player.teleport` and `channel.move` (`docs/spec/world/portals.md` §4,
//! `docs/spec/world/channels.md` §2).
//!
//! **Arguments** are keyed words, `name=value` separated by one space, in any order (`player=Alice map=2 x=3 y=10`):
//! the form the command front ends of task 2.10 hand to every handler. `player` is a character's name, matched
//! without case; a game master in game may leave it out to name itself. **Answers** are one JSON object as text.

use content::CellPos;
use core::fmt::Write as _;
use game_api::{
    Access, Caller, CommandCall, CommandError, CommandSpec, Ctx, MoveError, PlayerKey, Request, Role, random_open_cell,
};
use ids::{ChannelId, MapId};

/// `player.teleport player=<name> map=<id> [x=<x> y=<y>]`: puts a player on a cell of a map of its channel, or on a
/// random open cell of the map without `x` and `y`. On the player's own map it stands there at once (`tp`); on
/// another map the engine changes its map (out on the old one, the map join on the new one, a save).
///
/// Source: reference server, teleport commands (to a map's random position, to a cell of the current map, to a cell
/// of a map); game masters and above.
pub const TELEPORT: CommandSpec = CommandSpec {
    name: "player.teleport",
    summary: "puts a player on a cell of a map (player=<name> map=<id> [x=<x> y=<y>]; a random open cell without x and y)",
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    handler: teleport,
};

/// `channel.move player=<name> channel=<id>`: moves a player to another channel. The engine saves it, then the host
/// hands its session a cross-channel ticket, sends `mz` and `it` and ends the connection; the client reconnects to
/// the target channel and enters with `DAC` (`docs/spec/connection/sessions.md` §3.1).
///
/// Source: reference server, channel change command and channel change event; the plan gives it to game masters
/// (`channels.md` open question 1).
pub const MOVE_CHANNEL: CommandSpec = CommandSpec {
    name: "channel.move",
    summary: "moves a player to another channel after saving it (player=<name> channel=<id>)",
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    handler: move_channel,
};

const TELEPORT_USAGE: &str = "player=<name> map=<id> [x=<x> y=<y>]";
const MOVE_USAGE: &str = "player=<name> channel=<id>";

fn teleport(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = CommandError::Usage(TELEPORT_USAGE);
    let target = target(ctx, call, usage)?;
    let map = number(call.args, "map", usage)?.ok_or(usage).map(MapId::new)?;
    let x = number(call.args, "x", usage)?;
    let y = number(call.args, "y", usage)?;
    let content = ctx.content();
    let grid = content.map(map).ok_or(CommandError::NotFound("map"))?.grid();
    let cell = match (x, y) {
        (Some(x), Some(y)) => {
            let cell = CellPos::new(x, y);
            if !grid.is_walkable(cell) {
                return Err(CommandError::Refused("the cell is not walkable"));
            }
            cell
        }
        (None, None) => {
            random_open_cell(grid, ctx.rng()).ok_or(CommandError::Refused("the map has no walkable cell"))?
        }
        _ => return Err(usage),
    };
    crate::teleport::put(ctx, target, map, cell).map_err(moved)?;
    let mut answer = player_answer(ctx, target);
    let _ = write!(answer, ",\"map\":{},\"x\":{},\"y\":{}}}", map.get(), cell.x, cell.y);
    Ok(answer)
}

fn move_channel(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = CommandError::Usage(MOVE_USAGE);
    let target = target(ctx, call, usage)?;
    let channel = number(call.args, "channel", usage)?.ok_or(usage).map(ChannelId::new)?;
    let moving = ctx.player(target).ok_or(CommandError::NotFound("player"))?;
    if moving.channel() == channel {
        return Err(CommandError::Refused("the player is on that channel already"));
    }
    if moving.location().is_none() {
        return Err(CommandError::Refused("the player stands on no map"));
    }
    // Whether the channel exists and takes players is the host's to know: it refuses the move after the save if not
    // (`channels.md` §2).
    ctx.request(Request::MoveChannel {
        player: target,
        channel,
    });
    let mut answer = player_answer(ctx, target);
    let _ = write!(answer, ",\"channel\":{}}}", channel.get());
    Ok(answer)
}

/// The player a command names: `player=<name>`, or the game master who runs it in game when left out.
fn target(ctx: &Ctx<'_>, call: CommandCall<'_>, usage: CommandError) -> Result<PlayerKey, CommandError> {
    match (keyed(call.args, "player"), call.caller) {
        (Some(name), _) => by_name(ctx, name).ok_or(CommandError::NotFound("player")),
        (None, Caller::Player(caller)) => Ok(caller),
        (None, Caller::Operator) => Err(usage),
    }
}

/// The player of the shard named `name`, without case: names are unique without case
/// (`docs/spec/characters/selection.md` §2).
fn by_name(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

/// The value of `name=` among the keyed words of `args`.
fn keyed<'a>(args: &'a str, name: &str) -> Option<&'a str> {
    args.split(' ').find_map(|word| {
        word.split_once('=')
            .filter(|(key, _)| *key == name)
            .map(|(_, value)| value)
    })
}

/// The whole number `name=`, if given.
fn number<T: core::str::FromStr>(args: &str, name: &str, usage: CommandError) -> Result<Option<T>, CommandError> {
    keyed(args, name)
        .map(|text| text.parse().map_err(|_| usage))
        .transpose()
}

/// Why a teleport did not move the player, for the caller.
const fn moved(error: MoveError) -> CommandError {
    match error {
        MoveError::NoPlayer => CommandError::NotFound("player"),
        MoveError::NotPlaced => CommandError::Refused("the player stands on no map"),
        MoveError::Blocked => CommandError::Refused("the cell is not walkable"),
    }
}

/// The start of an answer about a player: `{"player":"<name>","character":<id>`, without the closing brace.
fn player_answer(ctx: &Ctx<'_>, player: PlayerKey) -> String {
    let mut answer = String::from("{\"player\":");
    if let Some(found) = ctx.player(player) {
        json_string(&mut answer, &found.name);
        let _ = write!(answer, ",\"character\":{}", found.character().get());
    } else {
        answer.push_str("null");
    }
    answer
}

/// Writes `text` as a JSON string.
fn json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
