//! NosMerchant Medals (D167): a timed bonus on the character (`characters.extra` version 5, the `Ledger`), given by
//! using a medal item (`bazaar.toml` `[[medal]]`: its days and tier) or by `$medal`, announced at login, read at every
//! bazaar request against the host's wall time.

use crate::{Reads, messages};
use game_api::items::WallTime;
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Event, ItemUseCall, ItemUsed, Medal, PacketError,
    Param, ParamKind, PlayerKey, Reach, Request, Role,
};
use packets::chat::ChatColor;

/// A day, in microseconds.
pub const DAY_MICROS: i64 = 86_400_000_000;

/// The longest medal `$medal` sets, in days.
pub const MAX_COMMAND_DAYS: i64 = 3_650;

/// The tier `$medal` gives (gold).
pub const COMMAND_TIER: u8 = 2;

const USAGE: &str = "bazaar.medal <player> <days | 0>";

/// The medal in force for `player` now, if any (one that ended is none).
#[must_use]
pub fn active(ctx: &Ctx<'_>, player: PlayerKey) -> Option<Medal> {
    let now = ctx.wall_now();
    ctx.player(player)
        .and_then(|p| p.progress().social().medal)
        .filter(|medal| medal.until.0 > now.0)
}

/// Sets (or clears) `player`'s medal; its progress is saved with the next save.
fn set(ctx: &mut Ctx<'_>, player: PlayerKey, medal: Option<Medal>) {
    if let Some(p) = ctx.player_mut(player) {
        let mut social = p.progress().social();
        social.medal = medal;
        p.progress_mut().set_social(social);
    }
}

/// `u_i` of a NosMerchant Medal: its days from now, of its tier; refused while one is in force (the item kept).
///
/// Source: reference servers, the gold and silver medal handlers (refused while a medal bonus is active; the bonus's
/// end `EffectValue` days on; the item spent).
///
/// # Errors
/// [`PacketError::NotNow`] for an item `bazaar.toml` does not list as a medal.
pub fn use_medal(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let medal = *ctx
        .view::<Reads>()
        .bazaar_rules()
        .medal(call.vnum)
        .ok_or(PacketError::NotNow)?;
    if active(ctx, player).is_some() {
        messages::info(ctx, player, messages::MEDAL_ALREADY);
        return Ok(ItemUsed::Kept);
    }
    let now = ctx.wall_now();
    let until = WallTime(now.0.saturating_add(i64::from(medal.days) * DAY_MICROS));
    set(
        ctx,
        player,
        Some(Medal {
            tier: medal.tier.code(),
            until,
        }),
    );
    let line = format!("The NosMerchant Medal is active for {} days.", medal.days);
    messages::chat(ctx, player, ChatColor::YELLOW, &line);
    Ok(ItemUsed::One)
}

/// On `EnteredWorld`: a medal in force is announced (CS 11845).
///
/// Source: reference servers, the login messages (`INFORMATION_CHATMESSAGE_ON_LOGIN_BAZAAR_MEDAL`).
pub fn login_notice(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::EnteredWorld { player } = *event else {
        return;
    };
    if active(ctx, player).is_some() {
        messages::chat(ctx, player, ChatColor::YELLOW, messages::MEDAL_ACTIVE);
    }
}

/// `bazaar.medal` (`$medal`): sets a gold medal for `days` from now, or clears it with `0` (tests, support).
#[must_use]
pub fn command() -> CommandSpec {
    CommandSpec {
        name: "bazaar.medal",
        aliases: &["medal"],
        summary: "Sets a player's NosMerchant Medal (gold) for <days> from now, or clears it with 0; saved with the \
                  player.",
        params: const {
            &[
                Param::required("player", ParamKind::Player, "the character"),
                Param::required("days", ParamKind::Integer, "days from now; 0 clears"),
            ]
        },
        access: Access {
            role: Role::GameMaster,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Template("{player}'s NosMerchant Medal: {state}[ until {medal_until:utc}]."),
        handler: medal_command,
    }
}

fn medal_command(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let name = args.required("player").map_err(|_| CommandError::Usage(USAGE))?;
    let days: i64 = args.required_number("days").map_err(|_| CommandError::Usage(USAGE))?;
    if !(0..=MAX_COMMAND_DAYS).contains(&days) {
        return Err(CommandError::Usage(USAGE));
    }
    let player = ctx
        .world()
        .players()
        .find(|(_, p)| p.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))?;
    let until = (days > 0).then(|| WallTime(ctx.wall_now().0.saturating_add(days * DAY_MICROS)));
    set(
        ctx,
        player,
        until.map(|until| Medal {
            tier: COMMAND_TIER,
            until,
        }),
    );
    ctx.request(Request::Save { player });
    let name = ctx.player(player).map_or("", |p| &*p.name);
    Ok(format!(
        "{{\"player\":\"{name}\",\"medal_until\":{},\"state\":\"{}\"}}",
        until.map_or_else(|| "null".to_owned(), |until| until.0.to_string()),
        if until.is_some() { "gold" } else { "none" }
    ))
}
