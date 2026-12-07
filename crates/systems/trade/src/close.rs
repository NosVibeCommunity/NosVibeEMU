//! The end of a trade without a transfer (`docs/spec/trade/exchange.md` §6): `req_exc 4`, a refusal, or a side that
//! left its map, left the world or died. Both sides' state goes and both get `exc_close 0`.

use game_api::{Ctx, Entity, Event, PlayerKey};
use packets::trade::{ExchangeClose, ExchangeOutcome};

/// Ends `player`'s trade, if any, and its partner's when the partner trades with it: `exc_close 0` to each side that
/// was in it. Whether `player` was trading.
///
/// Source: reference server, closing an exchange (both sides' state removed, `exc_close 0` to both).
pub fn close(ctx: &mut Ctx<'_>, player: PlayerKey) -> bool {
    let Some((me, side)) = ctx
        .player_mut(player)
        .and_then(|p| Some((p.character(), p.end_trade()?)))
    else {
        return false;
    };
    ctx.send(player, &CANCELLED);
    let partner = side
        .partner
        .and_then(|partner| ctx.world().player_by_character(partner))
        .filter(|&partner| ctx.player(partner).and_then(|p| p.trade()).and_then(|t| t.partner) == Some(me));
    if let Some(partner) = partner {
        if let Some(p) = ctx.player_mut(partner) {
            p.end_trade();
        }
        ctx.send(partner, &CANCELLED);
    }
    true
}

/// `exc_close 0`.
const CANCELLED: ExchangeClose = ExchangeClose {
    outcome: ExchangeOutcome::Cancelled,
};

/// On [`Event::LeftMap`]: a side that leaves its map (a portal, a teleport, a channel move) ends the trade.
///
/// Source: reference server, the map leave handler (closes the exchange).
pub fn on_left_map(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::LeftMap { player, .. } = *event {
        close(ctx, player);
    }
}

/// On [`Event::LeavingWorld`]: a side that leaves the world ends the trade.
///
/// Source: reference server, the save on disconnection (closes the exchange).
pub fn on_leaving_world(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::LeavingWorld { player } = *event {
        close(ctx, player);
    }
}

/// On [`Event::Died`] of a player: a side that dies ends the trade.
///
/// Ours: the reference keeps a trade open through a death (research A3, "cancel triggers").
pub fn on_died(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::Died {
        entity: Entity::Player(player),
        ..
    } = *event
    {
        close(ctx, player);
    }
}
