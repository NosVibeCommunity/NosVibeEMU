//! `req_exc`: asking, accepting, declining, confirming and cancelling a trade (`docs/spec/trade/exchange.md` §2).

use crate::rules::{EXCHANGE_BLOCKED, INVITE_TIMEOUT_MS, in_combat};
use crate::texts::{self, ALREADY_TRADING, ASKED, BLACKLIST_BLOCKED, BLACKLIST_BLOCKING, BLOCKS_TRADES, INCOMING};
use crate::{Reads, close, transfer};
use game_api::social::InviteKind;
use game_api::{Ctx, PacketError, PlayerKey, TradeSide};
use ids::CharacterId;
use packets::chat::{ChatColor, ChatText};
use packets::trade::{BankExchangeInfo, ExchangeRequest, ExchangeRequestKind, ExchangeWindowEmpty};
use packets::ui::{Dialog, DialogAnswer};
use std::borrow::Cow;

/// `req_exc <type> [<character>]`: ask (1), accept (2), confirm (3), cancel (4), decline (5). Expired invitations go
/// first.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `req_exc`; [`PacketError::NotNow`] for an ask, an acceptance or a
/// refusal without a character.
pub fn req_exc(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let request: ExchangeRequest = game_api::decode(line)?;
    let now = ctx.now();
    ctx.social_mut().invitations.expire(now);
    let target = || request.target.map(CharacterId::new).ok_or(PacketError::NotNow);
    match request.kind {
        ExchangeRequestKind::Requested => invite(ctx, player, target()?),
        ExchangeRequestKind::Accepted => accept(ctx, player, target()?),
        ExchangeRequestKind::Declined => decline(ctx, player, target()?),
        ExchangeRequestKind::Confirmed => transfer::confirm(ctx, player),
        ExchangeRequestKind::Cancelled => {
            close::close(ctx, player);
            if let Some(me) = ctx.player(player).map(|p| p.character()) {
                ctx.social_mut().invitations.cancel_outgoing(me, InviteKind::Trade);
            }
        }
    }
    Ok(())
}

/// Why two players may not start a trade, as `from` (the one who acts) is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    /// Nothing is said.
    Silent,
    /// `info <text>`.
    Info(&'static str),
    /// `modal 0 <text>`.
    Modal(&'static str),
    /// `info`: the other side fought in the last 10 s (its name in the line).
    OtherInBattle,
    /// A red chat line.
    Red(&'static str),
}

/// Why `from` and `to` may not start a trade now, checked at the request and again at the acceptance; `None` when
/// they may. In order: both on one map instance of a base map, both alive, neither waiting for a durable answer
/// (D141), both blacklists known (fail closed while the realm has not answered), neither blacklisting the other,
/// neither in a trade, neither in combat in the last 10 s, and `to` not blocking trades (`gop 1`).
///
/// Source: reference server, the exchange request handler (the same map instance; a base map; blacklist both ways,
/// `BLACKLIST_INFO_BLOCKING` / `_BLOCKED`; `TRADE_MODAL_ALREADY_IN_EXCHANGE`; the 10 s battle checks, the other side's
/// first; `ExchangeBlocked`, `TRADE_CHATMESSAGE_BLOCKED` in red). Ours: dead and busy players, and the checks at the
/// acceptance (the reference checks only the map and a trade there).
fn refusal(ctx: &Ctx<'_>, from: PlayerKey, to: PlayerKey) -> Option<Refusal> {
    let world = ctx.world();
    let social = world.social();
    let now = ctx.now();
    let (Some(a), Some(b)) = (world.player(from), world.player(to)) else {
        return Some(Refusal::Silent);
    };
    let (Some(here), Some(there)) = (a.location(), b.location()) else {
        return Some(Refusal::Silent);
    };
    let base = ctx
        .view::<Reads>()
        .map(here.map)
        .is_some_and(|map| map.flags().is_base());
    if here.instance != there.instance || !base {
        return Some(Refusal::Silent);
    }
    let dead = |p: &game_api::Player| p.hp == 0 || p.fight.is_dead();
    if dead(a) || dead(b) || a.is_holding() || b.is_holding() {
        return Some(Refusal::Silent);
    }
    if !social.blacklist_ready(from) || !social.blacklist_ready(to) {
        return Some(Refusal::Silent);
    }
    if social.blacklists(from, b.character()) {
        return Some(Refusal::Info(BLACKLIST_BLOCKING));
    }
    if social.blacklists(to, a.character()) {
        return Some(Refusal::Info(BLACKLIST_BLOCKED));
    }
    if a.trade().is_some() || b.trade().is_some() {
        return Some(Refusal::Modal(ALREADY_TRADING));
    }
    if in_combat(&b.fight, now) {
        return Some(Refusal::OtherInBattle);
    }
    if in_combat(&a.fight, now) {
        return Some(Refusal::Info(texts::YOU_IN_BATTLE));
    }
    if b.progress().social().option(EXCHANGE_BLOCKED) {
        return Some(Refusal::Red(BLOCKS_TRADES));
    }
    None
}

/// Tells `from` why it may not trade with `to`.
fn tell(ctx: &mut Ctx<'_>, from: PlayerKey, to: PlayerKey, why: Refusal) {
    match why {
        Refusal::Silent => {}
        Refusal::Info(text) => texts::info(ctx, from, text),
        Refusal::Modal(text) => texts::modal(ctx, from, text),
        Refusal::OtherInBattle => {
            let name = ctx.player(to).map(|p| p.name.clone()).unwrap_or_default();
            texts::info(ctx, from, &texts::with(texts::PLAYER_IN_BATTLE, &[&name]));
        }
        Refusal::Red(text) => texts::chat(ctx, from, ChatColor::RED, text),
    }
}

/// An ask: the target must be another player of this shard; the checks of [`refusal`]; a second ask while the first
/// waits is ignored. Then the invitation (for [`INVITE_TIMEOUT_MS`]), a cancel box to the requester and the dialog to
/// the target (Yes sends `req_exc 2 <requester>`, No `req_exc 5 <requester>`).
///
/// Source: reference server, the exchange request handler (`TRADE_DIALOG_ASK_FOR_TRADE` as a cancel modal, then the
/// invitation) and the invitation handler (the dialog, `TRADE_DIALOG_INCOMING_EXCHANGE` with name, level and hero
/// level; a second identical invitation ignored while the first waits).
fn invite(ctx: &mut Ctx<'_>, player: PlayerKey, target: CharacterId) {
    let Some(to) = ctx.world().player_by_character(target) else {
        return;
    };
    if to == player {
        return;
    }
    if let Some(why) = refusal(ctx, player, to) {
        tell(ctx, player, to, why);
        return;
    }
    let Some((from, name, level, hero)) = ctx
        .player(player)
        .map(|p| (p.character(), p.name.clone(), p.levels.level, p.levels.hero))
    else {
        return;
    };
    let Some(to_name) = ctx.player(to).map(|p| p.name.clone()) else {
        return;
    };
    let now = ctx.now();
    if ctx
        .world()
        .social()
        .invitations
        .is_pending(from, target, InviteKind::Trade, now)
    {
        return;
    }
    ctx.social_mut()
        .invitations
        .invite(from, target, InviteKind::Trade, now.plus_millis(INVITE_TIMEOUT_MS));
    texts::modal(ctx, player, &texts::with(ASKED, &[&to_name]));
    let id = i64::try_from(from.get()).unwrap_or(-1);
    let question = texts::with(INCOMING, &[&name, &level.to_string(), &hero.to_string()]);
    ctx.send(
        to,
        &Dialog {
            yes: DialogAnswer {
                header: "req_exc",
                arguments: Cow::Owned(vec![2, id]),
            },
            no: DialogAnswer {
                header: "req_exc",
                arguments: Cow::Owned(vec![5, id]),
            },
            message: ChatText::new(&question),
        },
    );
}

/// An acceptance of `requester`'s invitation: taken first (an expired or missing one: nothing); the checks of
/// [`refusal`] again from the accepter's side, and an accepter that blocks trades since is refused silently. Then both
/// sides trade with each other: a window an NPC opened for either closes (no shop or upgrade acts during a trade), and
/// each gets the empty window and `gbex 0 <gold> 0 0` (no bank yet).
///
/// Source: reference server, the exchange request handler (accept: the invitation removed, neither in a trade) and the
/// exchange join handler (both sides' state, the empty windows, then `gbex` to both).
fn accept(ctx: &mut Ctx<'_>, player: PlayerKey, requester: CharacterId) {
    let Some(me) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    let now = ctx.now();
    if !ctx.social_mut().invitations.take(requester, me, InviteKind::Trade, now) {
        return;
    }
    let Some(from) = ctx.world().player_by_character(requester) else {
        return;
    };
    if from == player {
        return;
    }
    if let Some(why) = refusal(ctx, player, from) {
        tell(ctx, player, from, why);
        return;
    }
    if ctx
        .player(player)
        .is_some_and(|p| p.progress().social().option(EXCHANGE_BLOCKED))
    {
        return;
    }
    for (side, partner) in [(player, requester), (from, me)] {
        if let Some(p) = ctx.player_mut(side) {
            p.close_window();
            *p.trade_mut() = TradeSide {
                partner: Some(partner),
                ..TradeSide::default()
            };
        }
    }
    ctx.send(player, &ExchangeWindowEmpty::new(requester.get()));
    ctx.send(from, &ExchangeWindowEmpty::new(me.get()));
    for side in [player, from] {
        let gold = ctx.player(side).map_or(0, |p| p.progress().gold());
        ctx.send(
            side,
            &BankExchangeInfo {
                bank_gold: 0,
                gold,
                rank: 0,
                penalty: 0,
            },
        );
    }
}

/// A refusal of `requester`'s invitation: it goes; the requester (on this shard) and the one who declined each get a
/// yellow line.
///
/// Source: reference server, the exchange request handler (declined: `TRADE_CHATMESSAGE_REFUSED` to the requester,
/// `TRADE_CHATMESSAGE_YOU_REFUSED` to the one who declined, both yellow).
fn decline(ctx: &mut Ctx<'_>, player: PlayerKey, requester: CharacterId) {
    let Some((me, name)) = ctx.player(player).map(|p| (p.character(), p.name.clone())) else {
        return;
    };
    let now = ctx.now();
    if !ctx.social_mut().invitations.take(requester, me, InviteKind::Trade, now) {
        return;
    }
    if let Some(from) = ctx.world().player_by_character(requester) {
        texts::chat(ctx, from, ChatColor::YELLOW, &texts::with(texts::REFUSED, &[&name]));
    }
    texts::chat(ctx, player, ChatColor::YELLOW, texts::YOU_REFUSED);
}
