//! The specialists system's map tick: for each player of the instance, the cooldown after turning back that ended
//! (its chat line and `sd 0`), the refill of a new day ([`crate::points::refill`], `sp` after it), then the drain of a
//! transformed player ([`crate::points::drain`]). Nothing is scheduled: what is due is read from the players' state.

use crate::{messages, points};
use game_api::{Ctx, MapInstanceId, PlayerKey};
use packets::chat::ChatColor;
use packets::specialists::SpecialistCooldown;

/// On every tick of an active instance, each player in its place in the instance's list (read again after each, as
/// combat's tick does: nothing here moves a player, but the list is not held across calls).
pub fn tick(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let at = |ctx: &Ctx<'_>, index: usize| {
        ctx.world()
            .instance(instance)
            .and_then(|map| map.players().get(index).copied())
    };
    let mut index = 0;
    while let Some(player) = at(ctx, index) {
        one(ctx, player);
        if at(ctx, index) == Some(player) {
            index += 1;
        }
    }
}

fn one(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let now = ctx.now();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let ready = p.fight.specialist_ready.is_some_and(|ready| ready <= now);
    let transformed = p.specialist.is_some();
    if ready {
        if let Some(p) = ctx.player_mut(player) {
            p.fight.specialist_ready = None;
        }
        messages::say(ctx, player, ChatColor::YELLOW, messages::COOLDOWN_OVER);
        ctx.send(player, &SpecialistCooldown { seconds: 0 });
    }
    // A new day's refill first: the drain tick due on the same map tick takes from the refilled daily points (and
    // does not turn back a player whose pools were empty before it).
    if points::refill(ctx, player) {
        points::send(ctx, player);
    }
    if transformed {
        points::drain(ctx, player, now);
    }
}
