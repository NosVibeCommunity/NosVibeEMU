//! Trade (task 8.7, D166; `docs/spec/trade/exchange.md`): two players of one map instance exchange items and gold.
//!
//! - [`request`]: `req_exc` (ask 1, accept 2, confirm 3, cancel 4, decline 5): the checks on both sides, the
//!   invitation with its deadline, the windows that open (`exc_list 1 <id> -1`, `gbex`).
//! - [`offer`]: `exc_list`: each side's offer, checked and locked once sent, drawn in the other side's window.
//! - [`transfer`]: the second confirmation: every check again, the exact net gold and space of both sides, then both
//!   sides at once (item numbers kept, a partial stack split first), with `sent`/`received` item events, gold events,
//!   both answers held and one joint save (D155, D156).
//! - [`close`]: the end of a trade (`exc_close 0` to both): cancelled, refused, or a side that left its map, left the
//!   world or died.
//! - [`rules`]: the pure rules (combat lockout, what may be listed, net gold).
//!
//! Each side lives in its player's boxed interaction (`Player::trade`, D157), so a player who trades nothing pays
//! nothing on its row; the invitations are the shard's social side table's ([`game_api::social`]). The inventory
//! answers `eqinfo 5` from the same state, and the movement, inventory, NPC and shop handlers refuse while a player
//! trades, all through the world: no system depends on this one.

pub mod close;
pub mod offer;
pub mod request;
pub mod rules;
pub mod texts;
pub mod transfer;

use game_api::{EventKind, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "trade";

content::declare_reads!(
    /// What the trade reads, every part at use: a side keeps item places, numbers and amounts only, so a reload shows
    /// at the next check (an item made untradable since its listing is refused at the transfer).
    pub struct Reads {
        ItemAttributes: ReadAtUse, // `cannot_trade`, the pocket and stack an item goes to
        WorldSettings: ReadAtUse,  // `[economy] max_gold`, the most gold a side may end with
        MapAttributes: ReadAtUse,  // whether the map is a base map (trades happen only there)
    }
);

/// Registers the trade system: its reads, its packets and its subscribers.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();

    r.packet("req_exc", request::req_exc);
    r.packet("exc_list", offer::exc_list);

    r.on(EventKind::LeftMap, close::on_left_map);
    r.on(EventKind::LeavingWorld, close::on_leaving_world);
    r.on(EventKind::Died, close::on_died);
}
