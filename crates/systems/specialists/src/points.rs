//! The character's specialist point pool (`docs/spec/specialists/points.md`, D109): `sp`, the drain while
//! transformed and fighting, the daily refill.

use crate::Reads;
use crate::transform::{Why, turn_back};
use game_api::{Audience, Ctx, Entity, GameTime, Player, PlayerKey};
use packets::specialists::{DrainMark, SpecialistPoints};

/// Whether the others see `player` (an invisible game master's packets go to itself only).
#[must_use]
pub const fn is_seen(player: &Player) -> bool {
    !player.flags.invisible
}

/// Who sees what `player` does on its map: the map, or itself alone when invisible; `None` on no map.
#[must_use]
pub fn audience(player: &Player, key: PlayerKey) -> Option<Audience> {
    let instance = player.instance()?;
    Some(if is_seen(player) {
        Audience::Map(instance)
    } else {
        Audience::Player(key)
    })
}

/// `sp` to the player: its pool.
///
/// Source: reference server, the specialist point packet (`sp <additional> 1000000 <normal> 10000`).
pub fn send(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let limits = ctx.view::<Reads>().specialists().points();
    let (normal_max, additional_max) = (limits.max_normal, limits.max_additional);
    let Some(pool) = ctx.player(player).map(|p| p.progress().points) else {
        return;
    };
    ctx.send(
        player,
        &SpecialistPoints {
            additional: pool.additional,
            additional_max,
            normal: pool.normal,
            normal_max,
        },
    );
}

/// Refills the player's daily points when the shard's day is past the one they were last refilled on; whether the
/// points changed. Day 0 (the host has not told the shard the day) refills nothing.
///
/// Source: reference server, the daily refill (every day at 00:01, the daily points back to 10,000); an offline
/// character catches up once at its next entry (ours: the refill day kept in `extra`, D109).
pub fn refill(ctx: &mut Ctx<'_>, player: PlayerKey) -> bool {
    let max = ctx.view::<Reads>().specialists().points().max_normal;
    let day = ctx.world().day();
    let due = ctx
        .player(player)
        .is_some_and(|p| day > 0 && p.progress().points.refilled_day < day);
    if !due {
        return false;
    }
    ctx.player_mut(player).is_some_and(|p| p.refill_points(day, max))
}

/// World entry slot "specialist points": the daily refill when due, then `sp`.
pub fn send_on_entry(ctx: &mut Ctx<'_>, player: PlayerKey) {
    refill(ctx, player);
    send(ctx, player);
}

/// The drain of a transformed player at `now` (D109): it runs while the player is alive and used a skill within the
/// drain window (15 s), one tick per interval (1 s); each tick takes the card's `points` from the daily pool, then
/// from the additional one; a tick that finds both empty turns the player back. A buff of the content's
/// `no_drain_cards` held skips the ticks. `scp 1` and `sp` when it starts, `scp 0` and `sp` when it stops, `sp` every
/// show interval (5 s).
///
/// Source: reference server, the drain (its order: a buff that stops it; dead; no skill in the window stops it; a
/// tick with both pools empty turns back, else it takes the cost, the daily pool only: owner question 4 takes the
/// additional one after it).
pub fn drain(ctx: &mut Ctx<'_>, player: PlayerKey, now: GameTime) {
    let view = ctx.view::<Reads>();
    let rules = view.specialists();
    let window = u64::from(rules.points().drain_window_ms);
    let stopped = ctx
        .effects(Entity::Player(player))
        .is_some_and(|effects| effects.buffs().iter().any(|buff| rules.stops_drain(buff.card)));
    if stopped {
        return;
    }
    let Some(p) = ctx.player(player) else {
        return;
    };
    let Some(t) = p.specialist.as_deref() else {
        return;
    };
    let active = !p.fight.is_dead() && p.fight.last_skill.is_some_and(|at| now.millis_since(at) < window);
    match (t.drain_at, active) {
        (None, false) => {}
        (Some(_), false) => {
            if let Some(t) = ctx.player_mut(player).and_then(|p| p.specialist.as_deref_mut()) {
                t.drain_at = None;
                t.drain_ticks = 0;
            }
            ctx.send(player, &DrainMark { draining: false });
            send(ctx, player);
        }
        (None, true) => {
            if let Some(t) = ctx.player_mut(player).and_then(|p| p.specialist.as_deref_mut()) {
                t.drain_at = Some(now);
            }
            ctx.send(player, &DrainMark { draining: true });
            tick_due(ctx, player, now, view);
            // The start shows the pool its first tick left (a tick that turned the player back showed it already).
            if ctx.player(player).is_some_and(|p| p.specialist.is_some()) {
                send(ctx, player);
            }
        }
        (Some(at), true) => {
            if at <= now {
                tick_due(ctx, player, now, view);
            }
        }
    }
}

/// One drain tick that fell due.
fn tick_due(ctx: &mut Ctx<'_>, player: PlayerKey, now: GameTime, view: content::View<'_, Reads>) {
    let limits = view.specialists().points();
    let interval = u64::from(limits.drain_interval_ms.max(1));
    let show_every = (limits.show_interval_ms.max(1)).div_ceil(limits.drain_interval_ms.max(1));
    let Some(p) = ctx.player(player) else {
        return;
    };
    let Some(t) = p.specialist.as_deref() else {
        return;
    };
    let cost = view
        .item(t.vnum)
        .and_then(|stats| stats.specialist)
        .map_or(0, |card| u32::from(card.points));
    if p.progress().points.is_empty() {
        turn_back(ctx, player, Why::NoPoints);
        return;
    }
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    p.progress_mut().points.drain(cost);
    let Some(t) = p.specialist.as_deref_mut() else {
        return;
    };
    // The next tick a period after this one was due (never behind now: a late tick does not drain twice).
    let next = t.drain_at.unwrap_or(now).plus_millis(interval);
    t.drain_at = Some(next.max(now.plus_millis(1)));
    // Counted from the last `sp`, so it never wraps whatever the show interval.
    t.drain_ticks += 1;
    if t.drain_ticks >= show_every {
        t.drain_ticks = 0;
        send(ctx, player);
    }
}

/// The item use effects of the specialist point items (kind `special`): their `usage.value` is the points they add.
///
/// Source: reference server, the specialist point potion handler (effects 150 and 152, the points in the item's
/// third data value, which the importer writes as `usage.value`).
pub const ITEM_EFFECTS: [i32; 2] = [150, 152];

/// "You can't use this item." (`ITEM_MESSAGE_CANT_USE`), in the chat in yellow.
pub const CANT_USE: &str = "You can't use this item.";

/// The use of a specialist point item (D109): its points (`usage.value`) to the additional pool, up to its maximum;
/// "You added <n> SP points!" in the middle of the screen, `sp`, one spent. A full additional pool refuses it with
/// "You can't use this item." in the chat, the item kept.
///
/// Source: reference server, the specialist point potion handler (the full pool's refusal, the points added and
/// capped, the message with the item's points, the point refresh, the item removed).
///
/// # Errors
/// Never: a refusal is answered.
pub fn use_item(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    call: game_api::ItemUseCall<'_>,
) -> Result<game_api::ItemUsed, game_api::PacketError> {
    let max = ctx.view::<Reads>().specialists().points().max_additional;
    let points = u32::try_from(call.value).unwrap_or(0);
    let Some(p) = ctx.player_mut(player) else {
        return Ok(game_api::ItemUsed::Kept);
    };
    if p.progress().points.additional >= max {
        crate::messages::say(ctx, player, packets::chat::ChatColor::YELLOW, CANT_USE);
        return Ok(game_api::ItemUsed::Kept);
    }
    let pool = &mut p.progress_mut().points;
    pool.additional = pool.additional.saturating_add(points).min(max);
    let text =
        crate::messages::Text::of(|t| core::fmt::Write::write_fmt(t, format_args!("You added {points} SP points!")));
    crate::messages::middle(ctx, player, text.as_str());
    send(ctx, player);
    Ok(game_api::ItemUsed::One)
}
