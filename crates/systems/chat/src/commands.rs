//! Chat's commands: the game master's shout to every channel, and the mute (`docs/spec/toolkit/commands.md`).

use crate::messages;
use game_api::items::WallTime;
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, PlayerKey, Reach, Registrar,
    Request, Role,
};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;

const SHOUT_USAGE: &str = "chat.shout <message>";
const MUTE_USAGE: &str = "chat.mute <player> <minutes> [reason]";
const UNMUTE_USAGE: &str = "chat.unmute <player> [reason]";

/// The longest mute, in minutes: a year.
pub const MAX_MUTE_MINUTES: i64 = 366 * 24 * 60;

/// Registers `chat.shout`, `chat.mute` and `chat.unmute`.
pub fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "chat.shout",
        aliases: &["shout"],
        summary: "Shouts a message to every player on every channel: `msg 2` in the middle of the screen and a yellow \
                  chat line from the Administrator.",
        params: const { &[Param::required("message", ParamKind::Text, "what to shout")] },
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Every,
        chat: ChatForm::Template("Shout sent to {sum.reached:n} players."),
        handler: shout,
    });
    r.command(CommandSpec {
        name: "chat.mute",
        aliases: &["mute"],
        summary: "Mutes a player for some minutes: no map chat, whisper, speaker, hero, friend, group or family line \
                  until then. Saved with the character.",
        params: const {
            &[
                Param::required("player", ParamKind::Player, "who"),
                Param::required("minutes", ParamKind::Integer, "for how many minutes (1 to a year)"),
                Param::optional("reason", ParamKind::Text, "why (repeated in the answer, not stored)"),
            ]
        },
        access: Access {
            role: Role::Moderator,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Template("{player} is muted until {muted_until:utc}[ ({reason})]."),
        handler: mute,
    });
    r.command(CommandSpec {
        name: "chat.unmute",
        aliases: &["unmute"],
        summary: "Lifts a player's mute.",
        params: const {
            &[
                Param::required("player", ParamKind::Player, "who"),
                Param::optional("reason", ParamKind::Text, "why (repeated in the answer, not stored)"),
            ]
        },
        access: Access {
            role: Role::Moderator,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Template("{player} may chat again[ ({reason})]."),
        handler: unmute,
    });
}

/// `chat.shout`: each shard shows it to its own players (the command runs on every shard: `Reach::Every`, so every
/// channel sees it once, never twice): `msg 2 <text>` and `say 1 <their own id> 10 (Administrator): <text>`.
///
/// Source: reference servers, the admin shout event (the two lines to every session, the receiver as the speaker)
/// and its cross-channel message (every channel); D160 (no double delivery: one copy per shard).
fn shout(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let text = call
        .args()
        .required("message")
        .map_err(|_| CommandError::Usage(SHOUT_USAGE))?;
    let text = text.trim();
    if text.is_empty() {
        return Err(CommandError::Usage(SHOUT_USAGE));
    }
    let said = format!("({}): {text}", messages::ADMINISTRATOR);
    let players: Vec<(PlayerKey, ids::CharacterId)> = ctx
        .world()
        .players()
        .map(|(key, player)| (key, player.character()))
        .collect();
    for &(key, character) in &players {
        ctx.send(
            key,
            &ScreenMessage {
                kind: MessageKind::MiddleYellow,
                message: ChatText::new(text),
            },
        );
        ctx.send(
            key,
            &Speech {
                speaker: EntityRef::player(character).into(),
                color: ChatColor::YELLOW,
                message: ChatText::new(&said),
            },
        );
    }
    Ok(format!("[{{\"reached\":{}}}]", players.len()))
}

/// `chat.mute`: the player's mute ends `minutes` from now (wall-clock time, saved with it: `characters.extra`); the
/// realm's directory hears of it; the player is told and saved. A new mute replaces a running one (a game master
/// shortens or lengthens it). The `reason` is repeated in the answer, not stored (open question 3 of
/// `../chat/chat.md`).
///
/// Source: reference servers, the mute (`MuteRemainingTime`, checked on map chat and speakers there; D160: on every
/// player-authored channel here); reference server, its `mute <target> <minutes> <reason>` (a moderator's role is
/// ours: `docs/plan/commands.md` owner question 2; it refuses an already muted player: ours replaces the mute,
/// mismatch 8 there).
fn mute(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let name = args.required("player").map_err(|_| CommandError::Usage(MUTE_USAGE))?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let minutes: i64 = args
        .required_number("minutes")
        .map_err(|_| CommandError::Usage(MUTE_USAGE))?;
    if !(1..=MAX_MUTE_MINUTES).contains(&minutes) {
        return Err(CommandError::Usage(MUTE_USAGE));
    }
    let until = WallTime(ctx.wall_now().0.saturating_add(minutes * 60 * 1_000_000));
    set_mute(ctx, key, Some(until));
    messages::middle(ctx, key, messages::YOU_ARE_MUTED);
    let name = ctx.player(key).map_or("", |p| &*p.name);
    let mut answer = format!("{{\"player\":\"{name}\",\"muted_until\":{}", until.0);
    with_reason(&mut answer, args.get("reason"));
    Ok(answer)
}

/// `chat.unmute`: the player's mute lifted, saved, the realm told; the `reason` repeated in the answer.
///
/// Source: reference server, its `unmute <target> <reason>` (it refuses a player who is not muted: ours answers the
/// same either way).
fn unmute(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let name = args.required("player").map_err(|_| CommandError::Usage(UNMUTE_USAGE))?;
    let key = find_player(ctx, name).ok_or(CommandError::NotFound("player"))?;
    set_mute(ctx, key, None);
    let name = ctx.player(key).map_or("", |p| &*p.name);
    let mut answer = format!("{{\"player\":\"{name}\",\"muted_until\":null");
    with_reason(&mut answer, args.get("reason"));
    Ok(answer)
}

/// Sets a player's mute, saves it and tells the realm's directory.
fn set_mute(ctx: &mut Ctx<'_>, player: PlayerKey, until: Option<WallTime>) {
    if let Some(p) = ctx.player_mut(player) {
        let mut social = p.progress().social();
        social.muted_until = until;
        p.progress_mut().set_social(social);
    }
    ctx.presence_changed(player);
    ctx.request(Request::Save { player });
}

/// The player of the shard named `name` (names are unique without regard to case).
fn find_player(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

/// Ends an answer (without its closing brace) with the reason given, if any (`"reason":"…"`), and the brace.
fn with_reason(answer: &mut String, reason: Option<&str>) {
    if let Some(reason) = reason.map(str::trim).filter(|reason| !reason.is_empty()) {
        answer.push_str(",\"reason\":");
        game_api::search::quote(answer, reason);
    }
    answer.push('}');
}
