//! The character's specialist point pool (`docs/spec/specialists/points.md`, D109): `sp`, the drain while
//! transformed and fighting, the daily refill.

use crate::transform::{Why, turn_back};
use crate::{Reads, timing};
use game_api::{Audience, Ctx, GameTime, MAX_ADDITIONAL_POINTS, MAX_NORMAL_POINTS, Player, PlayerKey};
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
    let Some(pool) = ctx.player(player).map(|p| p.progress().points) else {
        return;
    };
    ctx.send(
        player,
        &SpecialistPoints {
            additional: pool.additional,
            additional_max: MAX_ADDITIONAL_POINTS,
            normal: pool.normal,
            normal_max: MAX_NORMAL_POINTS,
        },
    );
}

/// Refills the player's daily points when the shard's day is past the one they were last refilled on; whether the
/// points changed. Day 0 (the host has not told the shard the day) refills nothing.
///
/// Source: reference server, the daily refill (every day at 00:01, the daily points back to 10,000); an offline
/// character catches up once at its next entry (ours: the refill day kept in `extra`, D109).
pub fn refill(ctx: &mut Ctx<'_>, player: PlayerKey) -> bool {
    let day = ctx.world().day();
    let due = ctx
        .player(player)
        .is_some_and(|p| day > 0 && p.progress().points.refilled_day < day);
    if !due {
        return false;
    }
    ctx.player_mut(player).is_some_and(|p| p.refill_points(day))
}

/// World entry slot "specialist points": the daily refill when due, then `sp`.
pub fn send_on_entry(ctx: &mut Ctx<'_>, player: PlayerKey) {
    refill(ctx, player);
    send(ctx, player);
}

/// The drain of a transformed player at `now` (D109): it runs while the player is alive and used a skill in the last
/// 15 s, one tick per second; each tick takes the card's `points` from the daily pool, then from the additional one;
/// a tick that finds both empty turns the player back. `scp 1` when it starts, `scp 0` and `sp` when it stops, `sp`
/// every fifth tick.
///
/// Source: reference server, the drain (its order: a tick with both pools empty turns back, else it takes the cost,
/// the daily pool only: owner question 4 takes the additional one after it).
pub fn drain(ctx: &mut Ctx<'_>, player: PlayerKey, now: GameTime) {
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let Some(t) = p.specialist.as_deref() else {
        return;
    };
    let active = !p.fight.is_dead()
        && p.fight
            .last_skill
            .is_some_and(|at| now.millis_since(at) < timing::DRAIN_WINDOW_MS);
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
    let next = t.drain_at.unwrap_or(now).plus_millis(timing::DRAIN_PERIOD_MS);
    t.drain_at = Some(next.max(now.plus_millis(1)));
    t.drain_ticks = t.drain_ticks.wrapping_add(1);
    if t.drain_ticks % timing::SP_EVERY_TICKS == 0 {
        send(ctx, player);
    }
}
