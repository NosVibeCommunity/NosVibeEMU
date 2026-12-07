//! The members' bars (`pst 1`, `groups.md` §4): every second, each member gets one line per other member. One timer
//! per group, scheduled when it forms and ending with it: a shard without groups does nothing.

use game_api::social::GroupId;
use game_api::{Ctx, Entity, PlayerKey, SystemTimer, TimerTarget, World};
use packets::companions::PstBuff;
use packets::entity::EntityRef;
use packets::groups::{GroupMemberStatus, MemberBuffs};
use std::borrow::Cow;

/// How often the bars are sent, in milliseconds.
///
/// Source: reference server, the group manager's refresh (every second).
pub const REFRESH_MS: u64 = 1_000;

/// The most buffs a bar lists (the companions' `pst` bound).
pub const BAR_BUFFS: usize = 32;

/// Starts the bars of group `id`: its first refresh a second from now.
pub fn start(ctx: &mut Ctx<'_>, id: GroupId) {
    ctx.schedule(
        REFRESH_MS,
        SystemTimer {
            handler: refresh,
            target: TimerTarget::Shard,
            data: u64::from(id.get()),
        },
    );
}

/// A group's timer: its bars, then the next refresh; nothing (and no next one) once the group is gone. A group's
/// number is never used again on the shard, so a group formed later never takes over this timer.
fn refresh(ctx: &mut Ctx<'_>, _target: TimerTarget, data: u64) {
    let id = GroupId::new(u32::try_from(data).unwrap_or(0));
    let Some(members) = ctx.world().social().groups.get(id).map(|g| g.members.clone()) else {
        return;
    };
    send_bars(ctx, &members);
    start(ctx, id);
}

/// To each of `members`, the bar of every other member, in join order.
///
/// Source: reference server, the party bars generator (`pst 1` per other member).
pub fn send_bars(ctx: &mut Ctx<'_>, members: &[PlayerKey]) {
    for &to in members {
        for (place, &member) in members.iter().enumerate() {
            if member == to {
                continue;
            }
            ctx.send_with(to, |world, out| {
                let mut buffs = [PstBuff { card: 0, level: 0 }; BAR_BUFFS];
                if let Some(status) = status(world, member, place, &mut buffs) {
                    out.packet(&status);
                }
            });
        }
    }
}

/// HP or MP in percent of `maximum`, rounded down: `0` at none, at least `1` while any is left, at most `100`; `100`
/// with no maximum known.
///
/// Source: reference server, the HP and MP percentages of a player (as presence writes them).
#[must_use]
pub fn percent(current: u32, maximum: i32) -> u8 {
    if current == 0 {
        return 0;
    }
    let Ok(maximum) = u64::try_from(maximum) else {
        return 100;
    };
    if maximum == 0 {
        return 100;
    }
    u8::try_from((u64::from(current) * 100 / maximum).clamp(1, 100)).unwrap_or(100)
}

/// The bar of `member` at `place` in join order, its buffs copied into `buffs`.
fn status<'b>(
    world: &World,
    member: PlayerKey,
    place: usize,
    buffs: &'b mut [PstBuff; BAR_BUFFS],
) -> Option<GroupMemberStatus<'b>> {
    let p = world.player(member)?;
    let running = world
        .effects(Entity::Player(member))
        .map_or(&[][..], game_api::Effects::buffs);
    let mut count = 0;
    for (slot, buff) in buffs.iter_mut().zip(running) {
        *slot = PstBuff {
            card: buff.card.get(),
            level: buff.level,
        };
        count += 1;
    }
    let vitals = p.stats.sheet.vitals();
    Some(GroupMemberStatus {
        member: EntityRef::player(p.character()),
        slot: u8::try_from(place)
            .unwrap_or(0)
            .saturating_add(packets::groups::GROUP_SLOT_OFFSET),
        hp_percent: percent(p.hp, vitals.hp_max),
        mp_percent: percent(p.mp, vitals.mp_max),
        hp: p.hp,
        mp: p.mp,
        class: p.appearance.class.code(),
        gender: p.appearance.gender.code(),
        morph: game_api::party::morph(p),
        buffs: (count > 0).then(|| MemberBuffs(Cow::Borrowed(buffs.get(..count).unwrap_or_default()))),
    })
}
