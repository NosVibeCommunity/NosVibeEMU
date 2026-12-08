//! `player.speed` (`$speed`): a game master's walking speed for a player, instead of its sheet's (decision D175,
//! `docs/spec/stats/api.md` §7a).
//!
//! The speed is a game master override ([`game_api::GmOverrides`]): not saved, kept across map changes, gone when
//! the player leaves the world. The sheet's rebuild makes the player's speed the override when one is set
//! ([`crate::window`]), so `cond`, the walk check and `mv` all read it; the reconciler expects the same.

use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, GmOverride, GmOverrideKind, Param, ParamKind,
    PlayerKey, Reach, Registrar, Role,
};

/// The slowest speed a game master may set.
///
/// Source: reference server, its `speed` command (refuses 0).
pub const MIN_SPEED: u8 = 1;

/// The fastest speed a game master may set.
///
/// Source: reference server, its `speed` command (refuses above 59).
pub const MAX_SPEED: u8 = 59;

/// The command's usage.
pub const USAGE: &str = "player.speed [<1-59>|off] [<player>]";

/// `player.speed`.
pub const SPEED: CommandSpec = CommandSpec {
    name: "player.speed",
    aliases: &["speed"],
    summary: "Sets a player's walking speed (1 to 59) until it leaves the world, or back to its own (`off`, or no \
              value). Not saved; kept across map changes.",
    params: const {
        &[
            Param::optional("speed", ParamKind::NumberOr(&["off"]), "1 to 59, or off (default: off)"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::TrialGameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Template("{player}'s speed: {speed}[ (own {own})]."),
    handler: speed,
};

/// Registers `player.speed`.
pub fn register(r: &mut Registrar<'_>) {
    r.command(SPEED);
}

/// The value of a `speed` argument: `Some(speed)` to set (1 to 59), `None` to go back to the sheet's (`off`, or
/// none given).
///
/// # Errors
///
/// [`CommandError::Usage`] for anything else.
pub fn parse(word: Option<&str>) -> Result<Option<u8>, CommandError> {
    match word {
        None | Some("off") => Ok(None),
        Some(word) => match word.parse::<u8>() {
            Ok(speed) if (MIN_SPEED..=MAX_SPEED).contains(&speed) => Ok(Some(speed)),
            _ => Err(CommandError::Usage(USAGE)),
        },
    }
}

/// `player.speed [<speed>|off] [<player>]`: sets or clears the override, rebuilds the speed from it and sends `cond`
/// to the player. Answers the player, its speed now and, while overridden, its own (`own`, the sheet's).
///
/// Source: reference server, its two `speed` commands: with a value (1 to 59) the custom speed and `cond` to the
/// player; without, the custom speed off, the stats refreshed and `cond`. Both act on the caller only; a target is
/// ours. Not saved (D175).
fn speed(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    // The player first: every shard but its own answers `NotFound` before anything else (`Reach::Find`).
    let name = args.required("player").map_err(|_| CommandError::Usage(USAGE))?;
    let key = find(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let wanted = parse(args.get("speed"))?;
    match wanted {
        Some(speed) => {
            ctx.set_gm_override(key, GmOverride::Speed(speed))
                .map_err(|_| CommandError::NotFound("player"))?;
        }
        None => {
            ctx.clear_gm_override(key, GmOverrideKind::Speed);
        }
    }
    crate::window::refresh(ctx, key);
    if ctx.player(key).is_some_and(|p| p.location().is_some()) {
        crate::window::send_condition(ctx, key);
    }
    let p = ctx.player(key).ok_or(CommandError::NotFound("player"))?;
    let own = rules::stats::window(&p.stats.sheet).speed;
    // Names hold only letters, digits, `_`, `*` and `-` (`persistence`), nothing JSON escapes.
    Ok(match wanted {
        Some(_) => format!("{{\"player\":\"{}\",\"speed\":{},\"own\":{own}}}", p.name, p.speed),
        None => format!("{{\"player\":\"{}\",\"speed\":{},\"own\":null}}", p.name, p.speed),
    })
}

/// The player of the shard named `name`, without case.
fn find(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}
