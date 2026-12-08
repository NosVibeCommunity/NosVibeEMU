//! The groups' commands (`docs/spec/toolkit/commands.md`; `groups.md` §8): `group.list` (`$groups`),
//! `group.sharing` (`$sharing`) and a player's `group.invite` (`$pinv`).

use game_api::social::Sharing;
use game_api::{
    Access, Caller, ChatForm, ChatList, CommandCall, CommandError, CommandSpec, Ctx, Event, Param, ParamKind,
    PlayerKey, Reach, Registrar, Role,
};
use packets::chat::{ChatText, MessageKind, ScreenMessage};
use std::fmt::Write as _;

/// Registers the commands.
pub fn register(r: &mut Registrar<'_>) {
    r.command(LIST);
    r.command(SHARING);
    r.command(INVITE);
}

/// `group.list`: every group of the shard: its number, share mode and members in join order (the first leads).
///
/// Source: plan (`docs/plan/phase-8.md`, "GM commands & agent toolkit": the scenarios inspect the groups).
pub const LIST: CommandSpec = CommandSpec {
    name: "group.list",
    aliases: &["groups"],
    summary: "Lists the shard's groups: number, share mode, members in join order.",
    params: &[],
    access: Access {
        role: Role::GameMaster,
        changes_state: false,
    },
    reach: Reach::Every,
    chat: ChatForm::List(ChatList::new("#{id} {sharing}: {members:list}", "No group.").head("{count} groups:")),
    handler: list,
};

fn list(ctx: &mut Ctx<'_>, _call: CommandCall<'_>) -> Result<String, CommandError> {
    let mut out = String::from("[");
    for (index, (id, group)) in ctx.world().social().groups.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let sharing = match group.sharing {
            Sharing::ByOrder => "by_order",
            Sharing::Everyone => "everyone",
        };
        let _ = write!(out, "{{\"id\":{},\"sharing\":\"{sharing}\",\"members\":[", id.get());
        for (place, &member) in group.members.iter().enumerate() {
            if place > 0 {
                out.push(',');
            }
            let name = ctx.player(member).map_or("", |p| &p.name);
            let _ = write!(out, "\"{name}\"");
        }
        out.push_str("]}");
    }
    out.push(']');
    Ok(out)
}

const SHARING_USAGE: &str = "group.sharing by_order|everyone [<player>]";

/// `group.sharing by_order|everyone [<player>]`: what the player's `gop 8 1` or `gop 8 0` asks (the share mode, the
/// leader's: [`Event::GroupSharingRequested`]), for a test or a game master before the options' owner sends it.
///
/// Source: plan (`docs/plan/phase-8.md`, D158: the options raise the event, the groups handle it).
pub const SHARING: CommandSpec = CommandSpec {
    name: "group.sharing",
    aliases: &["sharing"],
    summary: "Asks for a group's share mode as the player's `gop 8` does.",
    params: const {
        &[
            Param::required("mode", ParamKind::Choice(&["by_order", "everyone"]), "the share mode"),
            Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Template("Asked share mode {mode} for {player}'s group."),
    handler: sharing,
};

fn sharing(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(SHARING_USAGE);
    let args = call.args();
    let by_order = args.required("mode").map_err(usage)? == "by_order";
    let name = args.required("player").map_err(usage)?;
    let player = target_player(ctx, name)?;
    ctx.emit(Event::GroupSharingRequested { player, by_order });
    let mode = if by_order { "by_order" } else { "everyone" };
    let name = ctx.player(player).map_or("", |p| &*p.name);
    Ok(format!(
        "{{\"by_order\":{by_order},\"mode\":\"{mode}\",\"player\":\"{name}\"}}"
    ))
}

fn target_player(ctx: &Ctx<'_>, name: &str) -> Result<PlayerKey, CommandError> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))
}

const INVITE_USAGE: &str = "group.invite <name>";

/// `group.invite <name>` (`$pinv`): the caller invites the player of that name on its shard to its group, through the
/// same path as the client's `pjoin 0` (the checks, the dialog, the `info` lines are the group system's own, so the
/// chat answer is empty); nobody of that name: "User not found!" in the middle of the screen. In game only: a
/// player's own invitation.
///
/// Source: reference server, its `pinv <nickname>` (a player's command: the session of that name on the channel, else
/// `msg` "User not found"; then the group request event, as `pjoin` raises it).
pub const INVITE: CommandSpec = CommandSpec {
    name: "group.invite",
    aliases: &["pinv"],
    summary: "Invites a player by name to your group, as the client's invitation does.",
    params: const { &[Param::required("name", ParamKind::Word, "the player's name")] },
    access: Access {
        role: Role::Player,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Field("text"),
    handler: invite,
};

fn invite(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    // In game only: the caller's own shard answers; the others (and an operator) find nobody to invite for.
    let Caller::Player(player) = call.caller else {
        return Err(CommandError::NotFound("player in game"));
    };
    let name = call
        .args()
        .required("name")
        .map_err(|_| CommandError::Usage(INVITE_USAGE))?;
    // On the caller's channel only, however channels map to shards (council R1-8; the reference: the session of that
    // name on the channel).
    let channel = ctx.player(player).map(|p| p.channel());
    let found = ctx
        .world()
        .players()
        .find(|(_, p)| Some(p.channel()) == channel && p.name.eq_ignore_ascii_case(name))
        .map(|(_, p)| p.character());
    match found {
        Some(target) => {
            // As `pjoin`: the expired invitations go first.
            let now = ctx.now();
            ctx.social_mut().invitations.expire(now);
            crate::invite::invite(ctx, player, target);
        }
        None => ctx.send(
            player,
            &ScreenMessage {
                kind: MessageKind::Middle,
                message: ChatText::new(USER_NOT_FOUND),
            },
        ),
    }
    Ok(format!("{{\"found\":{},\"text\":\"\"}}", found.is_some()))
}

/// The middle-screen message for a name nobody online has (`INFORMATION_MESSAGE_USER_NOT_FOUND`).
pub const USER_NOT_FOUND: &str = "User not found!";
