//! Specialist perfection (D139, `docs/spec/upgrades/specialists.md` §5): `up_gr 41 <pocket> <slot>` in the perfection
//! window. A success adds its points to one of the card's eight values, drawn by weight among those below 50; no value
//! passes 50 (not the reference's).

use crate::attempt::{self, Answer, Cost, Detail, Roll, refuse};
use crate::cards::card_at;
use crate::route::place;
use crate::{Reads, messages};
use content::{PERFECTION_LIMITS, PerfectionWeights};
use game_api::{Ctx, Event, ForcedOutcome, PacketError, PlayerKey};
use packets::chat::ChatColor;
use packets::upgrades::{ShopEnd, UpgradeRequest};
use std::fmt::Write as _;

/// The source of its events.
pub const SOURCE: &str = "upgrade card perfection";

/// The effect of a success over the player. Source: reference server, its effect type enum (`UpgradeSuccess` 3005).
pub const SUCCESS_EFFECT: u32 = 3005;

/// The most perfections a card takes.
pub const MAX_COUNT: u16 = PERFECTION_LIMITS[0];

/// The most a value reaches (D139).
pub const MAX_VALUE: u8 = 50;

/// The weight of each value that may still be drawn: its weight below [`MAX_VALUE`], 0 at it.
#[must_use]
pub fn weights(weights: &PerfectionWeights, values: [u8; 8]) -> [u32; 8] {
    let mut out = [0; 8];
    for ((out, weight), value) in out.iter_mut().zip(weights.in_order()).zip(values) {
        if value < MAX_VALUE {
            *out = u32::from(weight);
        }
    }
    out
}

/// The value `number` (in `0..` the weights' sum) falls on: the first whose running sum passes it.
#[must_use]
pub fn pick(weights: [u32; 8], number: u32) -> Option<usize> {
    let mut top = 0;
    for (index, weight) in weights.into_iter().enumerate() {
        top += weight;
        if weight > 0 && number < top {
            return Some(index);
        }
    }
    None
}

/// `up_gr 41 <pocket> <slot>`: the player's card at that place (not a partner's), not destroyed, with fewer than 100
/// perfections, a row for its count, a stone for its group, and a value still below 50 that may be drawn; gold and the
/// row's stones. The roll (the row's success rate, the rest fails); a success draws the points (`[least, most]`), then
/// the value by weight among those below 50, adds the points up to 50 and counts one perfection. The answer held.
///
/// Source: reference server, the upgrade packet handler (`SP_PERFECTION`: a destroyed card's message) and the
/// perfection event handler (its checks: a partner's card, destroyed, 100 perfections, the row, gold, the stones;
/// the outcome first, then the points, then the value by weight among those below 50; its messages).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    let cards = view.specialists().cards();
    let Some(at) = place(packet.pocket, packet.slot) else {
        return refused(ctx, player, None);
    };
    let Some(card) = card_at(ctx, view, player, at) else {
        return refused(ctx, player, None);
    };
    if card.progress.destroyed {
        return refused(ctx, player, Some(messages::CARD_DEAD));
    }
    let perfection = card.progress.perfection;
    let count = u16::from(perfection.count);
    if count >= MAX_COUNT {
        return refused(ctx, player, None);
    }
    let Some(step) = cards.perfection_step(count) else {
        return refused(ctx, player, None);
    };
    let Some(stone) = cards.stone(card.vnum) else {
        return refused(ctx, player, None);
    };
    let open = weights(&cards.perfection_weights, perfection.values);
    if open.iter().all(|&weight| weight == 0) {
        return refused(ctx, player, Some(messages::PERFECTION_FULL));
    }
    let mut cost = Cost::gold(u64::from(step.gold));
    cost.add(stone, u32::from(step.stones));
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let (success, [least, most]) = (step.success, step.points);
    cost.spend(ctx, player, SOURCE);

    let roll = attempt::roll(ctx, player);
    let won = match roll {
        Roll::Forced(outcome) => outcome == ForcedOutcome::Success,
        Roll::Drawn(_) => roll.band(&[u32::from(success)]) == Some(0),
    };
    let mut detail = Detail::new();
    let _ = write!(
        detail,
        "{{\"roll\":{},\"of\":{},\"outcome\":\"{}\"",
        roll.value(),
        content::RATE_UNIT,
        if won { "success" } else { "fail" },
    );
    let mut gained = None;
    if won {
        let points = least + u8::try_from(attempt::draw(ctx, player, u32::from(most - least) + 1)).unwrap_or(0);
        let total: u32 = open.iter().sum();
        let number = attempt::draw(ctx, player, total);
        if let Some(index) = pick(open, number) {
            let value = perfection.values[index];
            let added = points.min(MAX_VALUE - value);
            if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
                let mut progress = item.specialist();
                progress.perfection.values[index] = value + added;
                progress.perfection.count += 1;
                item.set_specialist(progress);
            }
            let _ = write!(
                detail,
                ",\"value\":\"{}\",\"points\":[{value},{}],\"count\":[{count},{}]",
                rules::stats::PERFECTION_VALUES[index],
                value + added,
                count + 1,
            );
            gained = Some((index, added));
        }
    }
    detail.push('}');
    attempt::changed(ctx, player, at, SOURCE, &detail);
    ctx.emit(Event::ItemChanged {
        player,
        instance: card.id,
    });
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    match gained {
        Some((index, added)) => {
            answer.effect(SUCCESS_EFFECT);
            let line = messages::perfected(messages::PERFECTION_VALUES[index], added);
            answer.both(ChatColor::GREEN, &line);
        }
        None => answer.both(ChatColor::RED, messages::PERFECTION_FAILED),
    }
    answer.end(ShopEnd::NPC);
    Ok(())
}

/// A refusal: `why` in the middle of the screen, if any, then the end of the working animation.
fn refused(ctx: &mut Ctx<'_>, player: PlayerKey, why: Option<&str>) -> Result<(), PacketError> {
    if let Some(why) = why {
        refuse::middle(ctx, player, why);
    }
    refuse::end_dancing(ctx, player);
    Err(PacketError::NotNow)
}
