//! The trade's pure rules (`docs/spec/trade/exchange.md` §3–§5): what may be listed, the combat lockout, the net gold
//! of a side.

use game_api::items::ItemInstance;
use game_api::{Fight, GameTime};
use ids::Pocket;

/// How long after its last hit given or taken a player may not trade.
///
/// Source: reference server, the exchange request handler (`LastSkillUse` or `LastDefence` within 10 s on either side
/// refuses the request). Ours: checked at the acceptance too.
pub const COMBAT_LOCKOUT_MS: u64 = 10_000;

/// How long an invitation to trade waits for its answer.
///
/// Ours (D161's deadline for every social invitation; the references keep invitations until answered).
pub const INVITE_TIMEOUT_MS: u64 = 60_000;

/// The social option a player blocks trade requests with (`gop 1`, stored as set when blocked).
///
/// Source: reference server, the character option enumeration (`ExchangeBlocked` = 1).
pub const EXCHANGE_BLOCKED: u8 = 1;

/// Whether `fight` hit something or was hit within [`COMBAT_LOCKOUT_MS`] before `now`.
#[must_use]
pub fn in_combat(fight: &Fight, now: GameTime) -> bool {
    [fight.last_damage, fight.last_skill]
        .into_iter()
        .flatten()
        .any(|at| now < at.plus_millis(COMBAT_LOCKOUT_MS))
}

/// The pocket of a client's pocket code, when items may be traded from it: equipment, main, etc.
///
/// Source: reference server, the `exc_list` handler (the client lists from these three; worn items, specialist cards
/// and costumes are not in them).
#[must_use]
pub fn tradable_pocket(code: u8) -> Option<Pocket> {
    Pocket::from_code(code).filter(|pocket| matches!(pocket, Pocket::Equipment | Pocket::Main | Pocket::Etc))
}

/// Why an item may not go into a trade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlistable {
    /// Nothing at the place (or another item than the one listed).
    NoItem,
    /// An amount of 0, more than the stack, or a part of an item with lines (which cannot be split).
    Amount,
    /// The item may not be traded: its definition says so (`cannot_trade`) or is gone (an inert item), it is bound,
    /// or it is a destroyed specialist card.
    NotTradable,
}

/// Whether `amount` of `item` may be traded; `cannot_trade` is its definition's flag, `None` when the content no longer
/// has the definition.
///
/// Source: reference server, the `exc_list` handler (the item exists, 1 ≤ amount ≤ its stack, `IsTradable`, not
/// `IsBound`). Ours: an inert item, a destroyed card and a part of an item with lines are refused too.
///
/// # Errors
/// [`Unlistable`].
pub fn listable(item: Option<&ItemInstance>, cannot_trade: Option<bool>, amount: u16) -> Result<(), Unlistable> {
    let item = item.ok_or(Unlistable::NoItem)?;
    if amount == 0 || amount > item.amount || (amount < item.amount && item.lines.is_some()) {
        return Err(Unlistable::Amount);
    }
    if cannot_trade != Some(false) || item.bound.is_some() || item.listed_rarity() == -2 {
        return Err(Unlistable::NotTradable);
    }
    Ok(())
}

/// Why a side's gold refuses a trade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldProblem {
    /// It offers more than it carries.
    NotEnough,
    /// It would end above the most a character carries.
    AboveLimit,
}

/// The gold a side carrying `gold` ends with when it gives `give` and receives `take`, within `limit`.
///
/// Source: reference server, the transfer (refused above the most gold). Ours: the **net** balance is checked (the
/// reference adds what is received to what is carried before taking what is given, refusing trades that end below the
/// limit: research A4.8).
///
/// # Errors
/// [`GoldProblem`].
pub fn net_gold(gold: u64, give: u64, take: u64, limit: u64) -> Result<u64, GoldProblem> {
    let left = gold.checked_sub(give).ok_or(GoldProblem::NotEnough)?;
    left.checked_add(take)
        .filter(|&end| end <= limit)
        .ok_or(GoldProblem::AboveLimit)
}
