//! The share mode (`gop 8`, `groups.md` §7): the leader's; the drops follow it (`rewards::drops`).

use crate::texts::{self, NOT_LEADER, SHARING_BY_ORDER, SHARING_EVERYONE};
use game_api::social::Sharing;
use game_api::{Ctx, Event};

/// On [`Event::GroupSharingRequested`] (`gop 8 <0|1>`, decoded by the options' owner): the leader sets its group's
/// mode (1 by order, 0 everyone) and every member is told; another member is told it does not lead; nothing outside
/// a group.
///
/// Source: reference server, the character option handler's group sharing (leader only, `ByOrder` for 1 and
/// `Everyone` for 0, `msg 0` to every member).
pub fn on_sharing_requested(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::GroupSharingRequested { player, by_order } = *event else {
        return;
    };
    let Some(id) = ctx.world().social().groups.of(player) else {
        return;
    };
    let Some(group) = ctx.world().social().groups.get(id) else {
        return;
    };
    if group.leader() != Some(player) {
        texts::shout(ctx, player, NOT_LEADER);
        return;
    }
    let members = group.members.clone();
    let (mode, text) = if by_order {
        (Sharing::ByOrder, SHARING_BY_ORDER)
    } else {
        (Sharing::Everyone, SHARING_EVERYONE)
    };
    if let Some(sharing) = ctx.social_mut().groups.sharing_mut(id) {
        *sharing = mode;
    }
    for member in members {
        texts::shout(ctx, member, text);
    }
}
