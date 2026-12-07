//! `exc_list`: a side's offer (`docs/spec/trade/exchange.md` §3), sent once and locked until the trade ends.

use crate::rules::{Unlistable, listable, tradable_pocket};
use crate::texts::{self, NOT_ENOUGH_GOLD, NOT_TRADABLE};
use crate::{Reads, close};
use content::ItemFlag;
use game_api::items::ItemPlace;
use game_api::{Ctx, PacketError, PlayerKey, TradeItem};
use ids::Pocket;
use packets::trade::{ExchangeEntries, ExchangeEntry, ExchangeList, ExchangeWindow, MAX_OFFERED};
use std::borrow::Cow;

/// Why an offer closes the trade, as its side is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refused {
    /// Nothing is said.
    Silent,
    /// `msg 0 <text>`.
    Shout(&'static str),
}

/// `exc_list <gold> <bank gold> [<pocket> <slot> <amount>]...`: the player's offer. Ignored outside a trade and once
/// its side registered (a registered offer cannot change). Otherwise checked whole: the other side still trades with
/// it, it waits for no durable answer, no bank gold (no bank yet), 0 ≤ gold ≤ what it carries, and each item from the
/// equipment, main or etc pocket, listed once, present, 1 ≤ amount ≤ its stack, tradable ([`listable`]). Any failure
/// closes the trade. Then its side keeps the offer (each item's place, number and amount), registered, and the other
/// side's window shows it.
///
/// Source: reference server, the `exc_list` handler and the exchange register handler (an offer once; each check
/// closes the exchange; `TRADE_SHOUTMESSAGE_ITEM_NOT_TRADABLE`; the window to the other side). Ours: a place listed
/// twice is refused (the reference moves it twice: research A4.1), non-zero bank gold is refused until a bank exists,
/// and the item's number is kept so the transfer moves the item listed (`exchange.md` §5).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `exc_list` (more than 10 items, a triplet cut short).
pub fn exc_list(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let offer: ExchangeList<'_> = game_api::decode(line)?;
    let Some(side) = ctx.player(player).and_then(|p| p.trade()) else {
        return Ok(());
    };
    if side.registered {
        return Ok(());
    }
    let partner = side
        .partner
        .and_then(|partner| ctx.world().player_by_character(partner));
    let me = ctx.player(player).map(game_api::Player::character);
    let Some(partner) = partner.filter(|&partner| {
        ctx.player(partner)
            .and_then(|p| p.trade())
            .is_some_and(|other| other.partner == me)
    }) else {
        close::close(ctx, player);
        return Ok(());
    };
    let mut listed = [None; MAX_OFFERED];
    let mut entries = [ENTRY; MAX_OFFERED];
    match check(ctx, player, &offer, &mut listed, &mut entries) {
        Ok(gold) => {
            let count = offer.items().len();
            let Some(registrant) = me else {
                return Ok(());
            };
            if let Some(p) = ctx.player_mut(player) {
                let side = p.trade_mut();
                side.items = listed.iter().take(count).flatten().copied().collect();
                side.gold = gold;
                side.registered = true;
            }
            ctx.send(
                partner,
                &ExchangeWindow {
                    mode: packets::trade::EXCHANGE_WINDOW,
                    registrant: registrant.get(),
                    gold,
                    bank_gold: 0,
                    items: ExchangeEntries(Cow::Borrowed(entries.get(..count).unwrap_or_default())),
                },
            );
        }
        Err(why) => {
            close::close(ctx, player);
            if let Refused::Shout(text) = why {
                texts::shout(ctx, player, text);
            }
        }
    }
    Ok(())
}

/// A placeholder entry of the window's buffer.
const ENTRY: ExchangeEntry = ExchangeEntry::Stack {
    index: 0,
    pocket: 0,
    vnum: ids::ItemVnum::new(0),
    amount: 0,
};

/// Checks `offer` (see [`exc_list`]), writing each item as kept and as shown into `listed` and `entries`; the gold
/// offered.
fn check(
    ctx: &Ctx<'_>,
    player: PlayerKey,
    offer: &ExchangeList<'_>,
    listed: &mut [Option<TradeItem>; MAX_OFFERED],
    entries: &mut [ExchangeEntry; MAX_OFFERED],
) -> Result<u64, Refused> {
    if ctx.busy(player) || offer.bank_gold != 0 {
        return Err(Refused::Silent);
    }
    let p = ctx.player(player).ok_or(Refused::Silent)?;
    let gold = u64::try_from(offer.gold).map_err(|_| Refused::Silent)?;
    if gold > p.progress().gold() {
        return Err(Refused::Shout(NOT_ENOUGH_GOLD));
    }
    let view = ctx.view::<Reads>();
    for (index, offered) in offer.items().iter().enumerate() {
        let pocket = tradable_pocket(offered.pocket).ok_or(Refused::Silent)?;
        let twice = listed
            .iter()
            .take(index)
            .flatten()
            .any(|earlier| earlier.pocket == pocket && earlier.slot == offered.slot);
        if twice {
            return Err(Refused::Silent);
        }
        let place = ItemPlace::Pocket(pocket, offered.slot);
        let item = p.items().get(place);
        let cannot = item
            .and_then(|item| view.item_attributes(item.vnum))
            .map(|attributes| attributes.flags.contains(&ItemFlag::CannotTrade));
        match listable(item, cannot, offered.amount) {
            Ok(()) => {}
            Err(Unlistable::NotTradable) => return Err(Refused::Shout(NOT_TRADABLE)),
            Err(Unlistable::NoItem | Unlistable::Amount) => return Err(Refused::Silent),
        }
        let (Some(item), Some(slot), Some(entry), Ok(at)) =
            (item, listed.get_mut(index), entries.get_mut(index), u8::try_from(index))
        else {
            return Err(Refused::Silent);
        };
        *slot = Some(TradeItem {
            pocket,
            slot: offered.slot,
            item: item.id,
            amount: offered.amount,
        });
        *entry = if pocket == Pocket::Equipment {
            ExchangeEntry::Equipment {
                index: at,
                vnum: item.vnum,
                rarity: item.rarity.get(),
                upgrade: item.upgrade,
                runes: game_api::listing::rune_level(item),
            }
        } else {
            ExchangeEntry::Stack {
                index: at,
                pocket: pocket.code(),
                vnum: item.vnum,
                amount: offered.amount,
            }
        };
    }
    Ok(gold)
}
