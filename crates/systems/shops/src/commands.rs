//! The shops system's commands (`docs/spec/toolkit/commands.md`; plan, "GM commands"): `player.reputation` (`$rep`)
//! and `player.dignity`, for the shop tests.

use crate::buy::send_standing;
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, PlayerKey, Reach, Registrar, Role,
    Standing,
};

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(REPUTATION);
    r.command(DIGNITY);
}

const GM: Access = Access {
    role: Role::GameMaster,
    changes_state: true,
};

const REPUTATION_USAGE: &str = "player.reputation <value> [<player>]";
const DIGNITY_USAGE: &str = "player.dignity <value> [<player>]";

/// The lowest dignity (reference server: its minimum dignity, −1000).
pub const MIN_DIGNITY: i32 = -1000;

/// The highest dignity (reference server: its maximum dignity, 200).
pub const MAX_DIGNITY: i32 = 200;

/// `player.reputation <value> [<player>]`: sets the reputation; `fd`.
///
/// Source: plan (`docs/plan/phase-7.md`, "GM commands").
pub const REPUTATION: CommandSpec = CommandSpec {
    name: "player.reputation",
    aliases: &["rep", "reput"],
    summary: "Sets a player's reputation.",
    params: const {
        &[
            Param::required("value", ParamKind::Integer, "the reputation"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s reputation: {reputation:n}."),
    handler: set_reputation,
};

/// `player.dignity <value> [<player>]`: sets the dignity, from −1000 to 200; `fd`.
///
/// Source: plan (`docs/plan/phase-7.md`, "GM commands"); the range is the reference server's dignity limits.
pub const DIGNITY: CommandSpec = CommandSpec {
    name: "player.dignity",
    aliases: &["dignity"],
    summary: "Sets a player's dignity (-1000 to 200): the shop tax follows it.",
    params: const {
        &[
            Param::required("value", ParamKind::Integer, "the dignity"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s dignity: {dignity:n} (icon {icon})."),
    handler: set_dignity,
};

fn set_reputation(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(REPUTATION_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let value = args.required_number::<i64>("value").map_err(usage)?;
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    let standing = Standing {
        reputation: value,
        ..p.progress().standing()
    };
    p.progress_mut().set_standing(standing);
    send_standing(ctx, player);
    Ok(format!(
        "{{\"player\":\"{}\",\"reputation\":{value}}}",
        name_of(ctx, player)
    ))
}

fn set_dignity(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(DIGNITY_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let value = args.required_number::<i32>("value").map_err(usage)?;
    if !(MIN_DIGNITY..=MAX_DIGNITY).contains(&value) {
        return Err(CommandError::Refused("the dignity is outside -1000..200"));
    }
    let p = ctx.player_mut(player).ok_or(CommandError::NotFound("player"))?;
    let standing = Standing {
        dignity: value,
        ..p.progress().standing()
    };
    p.progress_mut().set_standing(standing);
    let icon = p.progress().standing().dignity_icon();
    send_standing(ctx, player);
    Ok(format!(
        "{{\"player\":\"{}\",\"dignity\":{value},\"icon\":{icon}}}",
        name_of(ctx, player)
    ))
}

/// The player of the shard named `name`, without case.
fn target_player(ctx: &Ctx<'_>, name: &str) -> Result<PlayerKey, CommandError> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))
}

/// The player's name, for an answer. Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing
/// JSON escapes.
fn name_of<'c>(ctx: &'c Ctx<'_>, player: PlayerKey) -> &'c str {
    ctx.player(player).map_or("", |p| &*p.name)
}
