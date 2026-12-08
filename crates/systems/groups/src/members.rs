//! Who is in a group, and what each change sends at once (D161: no deferred manager tick; `groups.md` §3–§5).

use crate::texts::{self, DISBANDED, LEFT, NEW_LEADER};
use crate::{Reads, bars};
use content::Lang;
use game_api::social::GroupId;
use game_api::{Audience, Ctx, Event, PacketError, PlayerKey, World};
use ids::{TextKey, TextTable};
use packets::groups::{GroupIndex, GroupLeave, GroupTags};
use std::borrow::Cow;

/// Sends `player` its party list (`pinit`: its team on the map, then its group's members). A team member is named
/// as the companions name it: its own name, else its monster's (`^` for every space; `@` without either).
pub fn send_party(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let name = move |record: &game_api::Companion| {
        let text = record.name.as_deref().or_else(|| {
            let def = view.monster(record.vnum)?;
            view.text(Lang::Uk, TextKey::new(TextTable::Monster, def.name))
        });
        text.map_or_else(|| "@".to_owned(), |text| text.replace(' ', "^"))
    };
    game_api::party::send_list(ctx, player, &name);
}

/// The group tags of `player`: its group's number and members in join order, or `-1` and itself.
fn index_of(world: &World, player: PlayerKey) -> Option<(i64, Vec<u64>)> {
    let character = world.player(player)?.character().get();
    let social = world.social();
    let Some((id, group)) = social
        .groups
        .of(player)
        .and_then(|id| Some((id, social.groups.get(id)?)))
    else {
        return Some((-1, vec![character]));
    };
    let members = group
        .members
        .iter()
        .filter_map(|&m| world.player(m).map(|p| p.character().get()))
        .collect();
    Some((i64::from(id.get()), members))
}

/// Broadcasts `player`'s group tags (`pidx`) to its map (it included); nothing while it stands on none.
///
/// Source: reference server, the group tags broadcast to the member's map on a join, a leave and a map join.
pub fn broadcast_index(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(instance) = ctx.player(player).and_then(game_api::Player::instance) else {
        return;
    };
    let Some((group, members)) = index_of(ctx.world(), player) else {
        return;
    };
    ctx.broadcast(
        Audience::Map(instance),
        &GroupIndex {
            group,
            members: GroupTags(Cow::Owned(members)),
        },
    );
}

/// After a change of group `id`: each member gets its party list and broadcasts its group tags to its map.
pub fn refresh(ctx: &mut Ctx<'_>, id: GroupId) {
    let members = ctx
        .world()
        .social()
        .groups
        .get(id)
        .map(|g| g.members.clone())
        .unwrap_or_default();
    for member in members {
        send_party(ctx, member);
        broadcast_index(ctx, member);
    }
}

/// Puts `joiner` into `id`, or forms a group of `leader` and `joiner` when `id` is `None` (the leader first, D161),
/// with the bars' timer for a new group; the caller sends the members' lines ([`refresh`]). The group, `None` when
/// nothing changed (the tables refused: a player already in a group, a group gone).
pub fn join(ctx: &mut Ctx<'_>, id: Option<GroupId>, leader: PlayerKey, joiner: PlayerKey) -> Option<GroupId> {
    let id = match id {
        Some(id) => ctx.social_mut().groups.join(id, joiner).then_some(id)?,
        None => {
            let id = ctx.social_mut().groups.form(&[leader, joiner])?;
            bars::start(ctx, id);
            id
        }
    };
    Some(id)
}

/// `pleave`: the player leaves its group (nothing outside one).
///
/// Source: reference server, the `pleave` handler (the leave event).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `pleave`.
pub fn pleave(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: GroupLeave = game_api::decode(line)?;
    leave(ctx, player, true);
    Ok(())
}

/// Takes `player` out of its group: it is told (`msg 0`) and gets its own list and tags when it stays in the world
/// (`present`); a group left with one member disbands (that member told, its list and tags solo again); a leader that
/// left passes the lead to the first remaining member in join order (told with `info`); the others' lists and tags
/// follow.
///
/// Source: reference server, the leave handler (the leaver's message, the group closed at one member, the next
/// leader told; our succession: the first in join order, not `ElementAt(1)`, D161), applied at once (not on the
/// group manager's tick).
pub fn leave(ctx: &mut Ctx<'_>, player: PlayerKey, present: bool) {
    let Some(id) = ctx.world().social().groups.of(player) else {
        return;
    };
    let was_leader = ctx
        .world()
        .social()
        .groups
        .get(id)
        .is_some_and(|g| g.leader() == Some(player));
    let before = ctx
        .world()
        .social()
        .groups
        .get(id)
        .map(|g| g.members.clone())
        .unwrap_or_default();
    let Some((_, disbanded)) = ctx.social_mut().groups.leave(player) else {
        return;
    };
    if present {
        texts::shout(ctx, player, LEFT);
        send_party(ctx, player);
        broadcast_index(ctx, player);
    }
    if disbanded {
        for rest in before.into_iter().filter(|&m| m != player) {
            texts::shout(ctx, rest, DISBANDED);
            send_party(ctx, rest);
            broadcast_index(ctx, rest);
        }
        return;
    }
    if was_leader
        && let Some(leader) = ctx
            .world()
            .social()
            .groups
            .get(id)
            .and_then(game_api::social::Group::leader)
    {
        texts::info(ctx, leader, NEW_LEADER);
    }
    refresh(ctx, id);
}

/// On [`Event::LeavingWorld`]: the player leaves its group (a disconnect, a channel move; never a map change) and its
/// pending invitations go, either way.
///
/// Source: reference server, the save on disconnect (the leave event); the invitations' removal is ours (the
/// references keep the target's: a defect, research §6).
pub fn on_leaving_world(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LeavingWorld { player } = *event else {
        return;
    };
    leave(ctx, player, false);
    if let Some(character) = ctx.player(player).map(game_api::Player::character) {
        ctx.social_mut().invitations.drop_character(character);
    }
}

/// On [`Event::JoinedMap`] of a member (a map change keeps the group, D161): the other members' lists again, its
/// group tags to its new map; and the joiner gets the tags of every other group with a member on the map (the `in`
/// of a player does not carry its group yet: `groups.md` Q5).
///
/// Source: reference server, map join (the party list to the joiner and to every other member, the joiner's group
/// tags to the map).
pub fn on_joined_map(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::JoinedMap { player } = *event else {
        return;
    };
    let Some(instance) = ctx.player(player).and_then(game_api::Player::instance) else {
        return;
    };
    let own = ctx.world().social().groups.of(player);
    if let Some(id) = own {
        let others: Vec<PlayerKey> = ctx
            .world()
            .social()
            .groups
            .get(id)
            .map(|g| g.members.iter().copied().filter(|&m| m != player).collect())
            .unwrap_or_default();
        for other in others {
            send_party(ctx, other);
        }
        broadcast_index(ctx, player);
    }
    if ctx.world().social().groups.is_empty() {
        return;
    }
    // One member's tags per other group standing here (they name the whole group): the groups of the instance's
    // players, in group order, each by its first member here (plan §11: the instance's players, never every group).
    let social = ctx.world().social();
    let Some(here) = ctx.world().instance(instance) else {
        return;
    };
    let mut groups: Vec<GroupId> = here
        .players()
        .iter()
        .filter_map(|&other| social.groups.of(other))
        .filter(|&id| Some(id) != own)
        .collect();
    groups.sort_unstable();
    groups.dedup();
    let shown: Vec<PlayerKey> = groups
        .into_iter()
        .filter_map(|id| {
            social
                .groups
                .get(id)?
                .members
                .iter()
                .copied()
                .find(|&m| ctx.player(m).and_then(game_api::Player::instance) == Some(instance))
        })
        .collect();
    for member in shown {
        let Some((group, members)) = index_of(ctx.world(), member) else {
            continue;
        };
        ctx.send(
            player,
            &GroupIndex {
                group,
                members: GroupTags(Cow::Owned(members)),
            },
        );
    }
}
