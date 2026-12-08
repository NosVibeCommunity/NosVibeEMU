//! The command of portals: `channel.move` (`docs/spec/world/channels.md` §2, `docs/spec/toolkit/commands.md` §7).
//!
//! It declares its parameters, so every front end (MCP, `server control`, the `$` line) reads its arguments the same
//! way and hands them over as keyed arguments (`game_api::Args`). `player` is a character's name, matched without
//! case; in game, left out, the front end puts the caller's own. The answer is one JSON object as text.
//!
//! `player.teleport` is the world's command (`runtime`'s world commands): the teleport reads and moves any player,
//! which no single system owns; portals keep their own move on a map ([`crate::teleport`]) for same-map portals.

use core::fmt::Write as _;
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, PlayerKey, Reach, Request, Role,
};
use ids::ChannelId;

const MOVE_USAGE: &str = "channel.move <channel> [<player>]";

/// `channel.move <channel> [<player>]`: moves a player to another channel. The engine saves it, then the host hands its
/// session a cross-channel ticket, sends `mz` and `it` and ends the connection; the client reconnects to the target
/// channel and enters with `DAC` (`docs/spec/connection/sessions.md` §3.1).
///
/// Source: reference server, the channel change event; game masters (owner, 2026-12-04: `channels.md` §5).
pub const MOVE_CHANNEL: CommandSpec = CommandSpec {
    name: "channel.move",
    aliases: &["changechannel"],
    summary: "Moves a player to another channel after saving it: the client reconnects there (mz, it).",
    params: const {
        &[
            Param::required("channel", ParamKind::Integer, "the target channel"),
            Param::optional("player", ParamKind::Player, "the character's name (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Template("Moving {player} to channel {channel}."),
    handler: move_channel,
};

fn move_channel(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(MOVE_USAGE);
    let args = call.args();
    // The player first: every shard but its own answers `NotFound` before anything else (`Reach::Find`).
    let name = args.required("player").map_err(usage)?;
    let target = by_name(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let channel = ChannelId::new(args.required_number::<u8>("channel").map_err(usage)?);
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

/// The player of the shard named `name`, without case: names are unique without case
/// (`docs/spec/characters/selection.md` §2).
fn by_name(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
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
