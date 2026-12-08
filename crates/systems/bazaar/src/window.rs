//! NosBazaar's window (D167): opened at its NPC (`n_run 60`) or anywhere on a general map with a NosMerchant Medal
//! (`c_skill`), closed with `c_close` (and, as every window, on leaving the map). Every bazaar request checks it at
//! use ([`checked`]): the window open, its NPC still in reach or a medal in force, and the request's throttle.

use crate::{Reads, medal, messages};
use game_api::{Ctx, NpcKey, NpcRunCall, OpenWindow, PacketError, PlayerKey, WindowKind};
use packets::bazaar::{BAZAAR_WINDOW, BazaarClose, BazaarSkill, BazaarWindow};

/// Hours shown for a medal without an end.
pub const NO_END_HOURS: u16 = 999;

/// `n_run 60 <arg> 2 <npc>`: the window at NosBazaar's NPC (the npcs system checked the NPC in reach and its dialog's
/// button).
///
/// Source: reference servers, the NosBazaar NPC dialog handler.
///
/// # Errors
/// [`PacketError::NotNow`] without an NPC.
pub fn open_at_npc(ctx: &mut Ctx<'_>, player: PlayerKey, call: NpcRunCall) -> Result<(), PacketError> {
    let npc = call.npc.ok_or(PacketError::NotNow)?;
    open(ctx, player, Some(npc));
    Ok(())
}

/// `c_skill`: the window anywhere on a general map with a NosMerchant Medal in force; refused while trading or
/// waiting for a save.
///
/// Source: reference servers, the `c_skill` handler (a medal; refused in a trade or a shop, off the base maps; CS
/// 11869 without a medal).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `c_skill`; [`PacketError::NotNow`] without a player.
pub fn open_with_medal(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: BazaarSkill = game_api::decode(line)?;
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let map = p.location().ok_or(PacketError::NotNow)?.map;
    let trading = p.trade().is_some();
    if medal::active(ctx, player).is_none() {
        messages::info(ctx, player, messages::NEEDS_MEDAL);
        return Ok(());
    }
    let general = ctx.view::<Reads>().map(map).is_some_and(|map| map.flags().is_base());
    if !general {
        messages::info(ctx, player, messages::GENERAL_MAP);
        return Ok(());
    }
    if trading || ctx.busy(player) {
        return Err(PacketError::NotNow);
    }
    open(ctx, player, None);
    Ok(())
}

/// `c_close [<0|1>]`: the bazaar's window closes.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `c_close`.
pub fn close(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: BazaarClose = game_api::decode(line)?;
    if let Some(p) = ctx.player_mut(player)
        && p.window()
            .is_some_and(|open| matches!(open.window, WindowKind::Bazaar { .. }))
    {
        p.close_window();
    }
    Ok(())
}

/// Opens the window (it replaces the one open): `wopen 32 <medal> <hours>` and the notice.
///
/// Source: reference servers, the bazaar window packet (the medal's tier, its whole hours left, 999 without an end,
/// 0 without a medal) and CS 11868.
fn open(ctx: &mut Ctx<'_>, player: PlayerKey, npc: Option<NpcKey>) {
    let medal = medal::active(ctx, player);
    let now = ctx.wall_now();
    let version = ctx.view::<Reads>().version();
    let (tier, hours) = medal.map_or((0, 0), |medal| {
        let hours = medal.until.0.saturating_sub(now.0) / 3_600_000_000;
        (
            medal.tier,
            u16::try_from(hours).unwrap_or(NO_END_HOURS).min(NO_END_HOURS),
        )
    });
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    p.open_window(OpenWindow {
        window: WindowKind::Bazaar {
            medal: medal.is_some(),
            throttles: [0; game_api::BAZAAR_THROTTLES],
        },
        npc,
        version,
        shown: None,
    });
    ctx.send(
        player,
        &BazaarWindow {
            code: BAZAAR_WINDOW,
            medal: tier,
            hours,
        },
    );
    messages::middle(ctx, player, messages::NOTICE);
}

/// Which throttle a request takes: each kind its own stamp, so a search never holds a purchase back (review R1-6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Throttle {
    /// None (a claim, a price change's question).
    None,
    /// A search (`c_blist`, `request_throttle_ms`).
    Search,
    /// One's own listings (`c_slist`, `list_throttle_ms`).
    Mine,
    /// A listing (`c_reg`, `request_throttle_ms`).
    List,
    /// A purchase (`c_buy`, `request_throttle_ms`).
    Buy,
    /// A price change confirmed (`c_mod … 1`, `request_throttle_ms`).
    Modify,
}

impl Throttle {
    /// Its stamp's place in [`WindowKind::Bazaar`]'s `throttles` (`game_api::BAZAAR_THROTTLES`'s order).
    #[must_use]
    pub const fn index(self) -> Option<usize> {
        match self {
            Self::None => None,
            Self::Search => Some(0),
            Self::Mine => Some(1),
            Self::List => Some(2),
            Self::Buy => Some(3),
            Self::Modify => Some(4),
        }
    }
}

/// Why a request's window check failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The window is not the bazaar's, or no longer usable (it was closed).
    Closed,
    /// The request came inside its throttle (the window stays open).
    Throttled,
}

impl From<Refused> for PacketError {
    fn from(_: Refused) -> Self {
        Self::NotNow
    }
}

/// The window a request is made in, checked: it is the bazaar's, its NPC still in reach or a medal in force (a medal
/// that ended closes it, CS 11844), and the request's throttle passed (its time noted). Whether a medal is in force.
///
/// Source: reference servers, the bazaar requests' checks (`HasNosBazaarOpen`, an NPC on the map or a medal; the
/// request delays of the configuration); D132 (the NPC's reach, which the reference does not check).
///
/// # Errors
/// [`Refused::Closed`] when the window fails (nothing sent: the client's window stays as it is),
/// [`Refused::Throttled`] inside the throttle.
pub fn checked(ctx: &mut Ctx<'_>, player: PlayerKey, throttle: Throttle) -> Result<bool, Refused> {
    let open = *ctx
        .player(player)
        .and_then(game_api::Player::window)
        .ok_or(Refused::Closed)?;
    let WindowKind::Bazaar { mut throttles, .. } = open.window else {
        return Err(Refused::Closed);
    };
    let medal = medal::active(ctx, player).is_some();
    let reach = open.npc.is_some_and(|npc| ctx.npc_in_reach(player, npc).is_ok());
    if !reach && !medal {
        if let Some(p) = ctx.player_mut(player) {
            p.close_window();
        }
        if open.npc.is_none() {
            messages::info(ctx, player, messages::MEDAL_EXPIRED);
        }
        return Err(Refused::Closed);
    }
    let Some(index) = throttle.index() else {
        return Ok(medal);
    };
    let rules = ctx.view::<Reads>().bazaar_rules().doc();
    let wait = u64::from(if throttle == Throttle::Mine {
        rules.list_throttle_ms
    } else {
        rules.request_throttle_ms
    });
    let now = ctx.now().as_millis();
    let last = throttles.get(index).copied().unwrap_or(0);
    if last != 0 && now.saturating_sub(last) < wait {
        return Err(Refused::Throttled);
    }
    if let Some(stamp) = throttles.get_mut(index) {
        *stamp = now.max(1);
    }
    let window = WindowKind::Bazaar { medal, throttles };
    if let Some(p) = ctx.player_mut(player) {
        p.open_window(OpenWindow { window, ..open });
    }
    Ok(medal)
}

/// Whether the player may still act in the bazaar now that the realm reserved its operation: the window still the
/// bazaar's with its NPC in reach or a medal in force (else it closes, as [`checked`] does), and no trade open
/// (review R1-4). No throttle is taken.
pub fn still_open(ctx: &mut Ctx<'_>, player: PlayerKey) -> bool {
    checked(ctx, player, Throttle::None).is_ok() && ctx.player(player).is_some_and(|p| p.trade().is_none())
}
