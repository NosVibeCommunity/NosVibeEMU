//! `pjoin`: invitations, their answers and the return-point share's seam (`groups.md` §2).

use crate::texts::{
    self, ALREADY_IN_GROUP, BLACKLIST_BLOCKED, BLACKLIST_BLOCKING, BLOCKS_INVITES, FULL, INVITED_YOU, JOINED,
    LEADER_NOW, REFUSED, REQUEST_SENT,
};
use crate::{Reads, members};
use game_api::social::{GroupId, InviteKind};
use game_api::{Ctx, PacketError, PlayerKey};
use ids::CharacterId;
use packets::chat::ChatText;
use packets::groups::{GroupJoin, GroupRequest};
use packets::ui::{Dialog, DialogAnswer};
use std::borrow::Cow;

/// The social option a player blocks group invitations with (`gop 5`, stored as set when blocked).
///
/// Source: reference server, the character option enumeration (`GroupRequestBlocked` = 5).
pub const GROUP_REQUEST_BLOCKED: u8 = 5;

/// `pjoin <type> <character>`: invite (0, 1), accept (3), decline (4); 5–7 (the return point shared with the group)
/// wait for the return points (a seam: nothing happens, `groups.md` §2.5). Expired invitations go first.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `pjoin` (an unknown type too).
pub fn pjoin(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let request: GroupJoin = game_api::decode(line)?;
    let now = ctx.now();
    ctx.social_mut().invitations.expire(now);
    let target = CharacterId::new(request.target);
    match request.kind {
        GroupRequest::Requested | GroupRequest::Invited => invite(ctx, player, target),
        GroupRequest::Accepted => accept(ctx, player, target),
        GroupRequest::Declined => decline(ctx, player, target),
        GroupRequest::Sharing | GroupRequest::AcceptedShare | GroupRequest::DeclinedShare => {}
    }
    Ok(())
}

/// Why two players may not be grouped, as the `info` `from` (the one who acts: the inviter at the invitation, the
/// accepter at the acceptance) gets; `None` when they may, `Some("")` silently. Checked at the invitation and again
/// at the acceptance (D161): not on the same channel (groups are channel-local, even on a shard that runs several
/// channels), either side blacklisting the other, both in groups, or the group one of them is in full.
///
/// Source: reference server, the group action handler's checks (blacklist both ways, `GroupRequestBlocked`, both in
/// groups, a full group), in its order; plan D161 (channel-local).
fn refusal(ctx: &Ctx<'_>, from: PlayerKey, to: PlayerKey) -> Option<&'static str> {
    let world = ctx.world();
    let social = world.social();
    let (Some(a), Some(b)) = (world.player(from), world.player(to)) else {
        return Some("");
    };
    if a.channel() != b.channel() {
        return Some("");
    }
    if !social.blacklist_ready(from) || !social.blacklist_ready(to) {
        return Some("");
    }
    if social.blacklists(from, b.character()) {
        return Some(BLACKLIST_BLOCKING);
    }
    if social.blacklists(to, a.character()) {
        return Some(BLACKLIST_BLOCKED);
    }
    let max = ctx.view::<Reads>().social_rules().group().max_members;
    let full = |player| {
        social
            .groups
            .of(player)
            .and_then(|id| social.groups.get(id))
            .is_some_and(|group| group.is_full(max))
    };
    match (social.groups.of(from), social.groups.of(to)) {
        (Some(_), Some(_)) => Some(ALREADY_IN_GROUP),
        _ if full(from) || full(to) => Some(FULL),
        _ => None,
    }
}

/// An invitation: the target must be another player of this channel (not only of this shard); the checks of
/// [`refusal`] and the
/// target's `gop 5`; then the invitation (replacing an earlier one of the pair) until `[group] invite_timeout_ms`,
/// the dialog to the target and `info` to the inviter.
///
/// Source: reference server, the group action handler (requested and invited: the checks, the invitation event's
/// dialog `#pjoin^3^` / `#pjoin^4^`, `GROUP_INFO_REQUEST`); the deadline is ours (the references keep invitations
/// forever: research §2.3).
pub(crate) fn invite(ctx: &mut Ctx<'_>, player: PlayerKey, target: CharacterId) {
    let Some(to) = ctx.world().player_by_character(target) else {
        return;
    };
    if to == player {
        return;
    }
    if let Some(why) = refusal(ctx, player, to) {
        if !why.is_empty() {
            texts::info(ctx, player, why);
        }
        return;
    }
    if ctx
        .player(to)
        .is_some_and(|p| p.progress().social().option(GROUP_REQUEST_BLOCKED))
    {
        texts::info(ctx, player, BLOCKS_INVITES);
        return;
    }
    let Some((from, from_name)) = ctx.player(player).map(|p| (p.character(), p.name.clone())) else {
        return;
    };
    let Some(to_name) = ctx.player(to).map(|p| p.name.clone()) else {
        return;
    };
    let timeout = ctx.view::<Reads>().social_rules().group().invite_timeout_ms;
    let expires = ctx.now().plus_millis(u64::from(timeout));
    ctx.social_mut()
        .invitations
        .invite(from, target, InviteKind::Group, expires);
    let id = i64::try_from(from.get()).unwrap_or(-1);
    let question = texts::with(INVITED_YOU, &from_name);
    ctx.send(
        to,
        &Dialog {
            yes: DialogAnswer {
                header: "pjoin",
                arguments: Cow::Owned(vec![3, id]),
            },
            no: DialogAnswer {
                header: "pjoin",
                arguments: Cow::Owned(vec![4, id]),
            },
            message: ChatText::new(&question),
        },
    );
    texts::info(ctx, player, &texts::with(REQUEST_SENT, &to_name));
}

/// An acceptance of `inviter`'s invitation: it is taken first (an expired or missing one: nothing); the checks again,
/// from the accepter's side (its `info`: "on your blacklist" when it blacklists the inviter, "blocked" when the
/// inviter blacklists it); an accepter that blocks group invitations (`gop 5`) since is refused silently (D161: the
/// option checked at the acceptance too); then whoever has a group keeps it and the other joins it, or a new group
/// forms with the inviter leading (D161).
///
/// Source: reference server, the group action handler (accepted: the invitation removed first, the checks again, the
/// symmetric join, a new group of the inviter and the accepter, `GROUP_INFO_ADMIN` and `GROUP_INFO_JOIN`, then
/// every member's party list and tags).
fn accept(ctx: &mut Ctx<'_>, player: PlayerKey, inviter: CharacterId) {
    let Some(me) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    let now = ctx.now();
    if !ctx.social_mut().invitations.take(inviter, me, InviteKind::Group, now) {
        return;
    }
    let Some(from) = ctx.world().player_by_character(inviter) else {
        return;
    };
    if let Some(why) = refusal(ctx, player, from) {
        if !why.is_empty() {
            texts::info(ctx, player, why);
        }
        return;
    }
    if ctx
        .player(player)
        .is_some_and(|p| p.progress().social().option(GROUP_REQUEST_BLOCKED))
    {
        return;
    }
    let groups = &ctx.world().social().groups;
    let (target, leader, joiner): (Option<GroupId>, PlayerKey, PlayerKey) = match (groups.of(player), groups.of(from)) {
        (Some(id), None) => (Some(id), player, from),
        (None, Some(id)) => (Some(id), from, player),
        _ => (None, from, player),
    };
    let Some(id) = members::join(ctx, target, leader, joiner) else {
        return;
    };
    if target.is_none() {
        texts::info(ctx, from, LEADER_NOW);
    }
    let leader_name = ctx
        .world()
        .social()
        .groups
        .get(id)
        .and_then(game_api::social::Group::leader)
        .and_then(|leader| ctx.player(leader))
        .map(|p| p.name.clone())
        .unwrap_or_default();
    texts::info(ctx, joiner, &texts::with(JOINED, &leader_name));
    members::refresh(ctx, id);
}

/// A refusal of `inviter`'s invitation: it goes, and the inviter (on the same channel) gets a yellow line; also from a
/// player already in a group (the references ignore that one's refusal and keep the invitation: a defect, research
/// §6).
///
/// Source: reference server, the group action handler (declined: `GROUP_CHATMESSAGE_REQUEST_REFUSED`).
fn decline(ctx: &mut Ctx<'_>, player: PlayerKey, inviter: CharacterId) {
    let Some((me, name)) = ctx.player(player).map(|p| (p.character(), p.name.clone())) else {
        return;
    };
    let now = ctx.now();
    if !ctx.social_mut().invitations.take(inviter, me, InviteKind::Group, now) {
        return;
    }
    let channel = ctx.player(player).map(game_api::Player::channel);
    if let Some(from) = ctx
        .world()
        .player_by_character(inviter)
        .filter(|&from| ctx.player(from).map(game_api::Player::channel) == channel)
    {
        texts::yellow(ctx, from, &texts::with(REFUSED, &name));
    }
}
