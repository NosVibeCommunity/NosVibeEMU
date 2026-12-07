//! The specialist card upgrade +1 to +20 (D138, `docs/spec/upgrades/specialists.md` §2–§4): `up_gr 9` (unprotected),
//! `25`, `26`, `90` (protected by the step's scroll, the server's pick), the free scrolls `35`, `38`, `42` (their own
//! cards only), and the sigil's `u_i` (a free protected attempt below its upgrade).
//!
//! A failed attempt that rolls the destruction keeps the card in its pocket as `specialist.destroyed` (D138: not the
//! reference's rarity −2): it cannot be worn, transformed into, upgraded or perfected, and `slinfo` shows it.

use crate::attempt::{self, Answer, Cost, Detail, Roll, refuse};
use crate::cellons::target;
use crate::route::place;
use crate::{Reads, messages};
use content::{CardUpgradeStep, View};
use game_api::items::{ItemPlace, SpecialistProgress};
use game_api::{Ctx, Event, ForcedOutcome, ItemUseCall, ItemUsed, PacketError, PlayerKey};
use ids::{ItemKind, ItemVnum};
use packets::chat::ChatColor;
use packets::npcs::OpenWindow as WindowPacket;
use packets::upgrades::{ShopEnd, UpgradeRequest, upgrade_type};
use std::fmt::Write as _;

/// The source of a card upgrade's events.
pub const SOURCE: &str = "upgrade card";
/// The source of a free scroll's attempt.
pub const FREE_SOURCE: &str = "upgrade card free";
/// The source of the sigil's attempt.
pub const SIGIL_SOURCE: &str = "upgrade card sigil";

/// The effect of a success over the player. Source: reference server, its effect type enum (`UpgradeSuccess` 3005).
pub const SUCCESS_EFFECT: u32 = 3005;
/// The effect of a protected destruction. Source: reference server, its effect type enum (`UpgradeFail` 3004).
pub const FAIL_EFFECT: u32 = 3004;

/// From this upgrade on, a success is shouted to the shard. Source: reference server, the card upgrade handler (the
/// shout at `Upgrade >= 15`).
pub const SHOUT_FROM: u8 = 15;

/// A player's specialist card at a pocket place: its definition, upgrade and progress.
#[derive(Clone, Copy, Debug)]
pub struct Card {
    /// Its definition.
    pub vnum: ItemVnum,
    /// Its instance.
    pub id: ids::ItemInstanceId,
    /// Its upgrade.
    pub upgrade: u8,
    /// Its progress.
    pub progress: SpecialistProgress,
}

/// The player's specialist card (not a partner's) at `at`, a pocket place.
#[must_use]
pub fn card_at(ctx: &Ctx<'_>, view: View<'_, Reads>, player: PlayerKey, at: ItemPlace) -> Option<Card> {
    if !matches!(at, ItemPlace::Pocket(..)) {
        return None;
    }
    let item = ctx.player(player)?.items().get(at)?;
    let stats = view.item(item.vnum)?;
    let player_card = stats.kind == ItemKind::Specialist && stats.specialist.is_some_and(|card| !card.partner);
    player_card.then(|| Card {
        vnum: item.vnum,
        id: item.id,
        upgrade: item.upgrade,
        progress: item.specialist(),
    })
}

/// The outcome of a card upgrade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// One upgrade more.
    Success,
    /// Nothing changes.
    Fail,
    /// The card is destroyed (kept when protected).
    Destroy,
}

impl Outcome {
    /// Its name in the event's detail.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Fail => "fail",
            Self::Destroy => "destroy",
        }
    }

    /// The outcome a roll decides with the step's rates: the first `success` numbers succeed, the next `destroy`
    /// destroy, the rest fail (D143). A forced outcome: `success`, `destroy`, anything else fails.
    #[must_use]
    pub fn of(roll: Roll, success: u16, destroy: u16) -> Self {
        match roll {
            Roll::Forced(ForcedOutcome::Success) => Self::Success,
            Roll::Forced(ForcedOutcome::Destroy) => Self::Destroy,
            Roll::Forced(_) => Self::Fail,
            Roll::Drawn(_) => match roll.band(&[u32::from(success), u32::from(destroy)]) {
                Some(0) => Self::Success,
                Some(1) => Self::Destroy,
                _ => Self::Fail,
            },
        }
    }
}

/// How an attempt is paid and protected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `up_gr 9`: gold, materials and souls; a destruction destroys.
    Plain,
    /// `up_gr 25`, `26`, `90`: the same and the step's scroll; a destruction is kept, the souls kept unless it succeeds.
    Scroll,
    /// A free scroll or the sigil: the item alone, protected.
    Free,
}

/// `up_gr 9|25|26|90 <pocket> <slot>`: the player's card at that place (a specialist card, not a partner's), not
/// destroyed, with a step for its upgrade (+0 to +19), at the step's card level; gold, the step's materials and the
/// souls of the card's groups; protected: the step's first scroll held (the limited copy first). Then the roll, its
/// outcome, the answer held.
///
/// Source: reference server, the upgrade packet handler (`SP_UPGRADE`, `SP_UPGRADE_SCROLL_*`) and the card upgrade
/// event handler (its checks: the level, gold, feathers, full moons, the card's souls, the scroll; its outcomes).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let kind = if packet.kind == upgrade_type::SPECIALIST {
        Kind::Plain
    } else {
        Kind::Scroll
    };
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
    let Some(step) = cards.upgrade_step(card.upgrade) else {
        return refused(ctx, player, None);
    };
    if card.progress.level < step.level {
        let line = messages::card_level_low(step.level);
        return refused(ctx, player, Some(&line));
    }
    let mut cost = Cost::gold(u64::from(step.gold));
    cost.add_materials(&step.materials, |_| 100);
    let mut souls = Cost::gold(0);
    for soul in cards.souls(step, card.vnum) {
        souls.add(ItemVnum::new(soul.item), u32::from(soul.amount));
    }
    if kind == Kind::Scroll {
        let Some(scroll) = pick_scroll(ctx, player, step) else {
            return refused(ctx, player, None);
        };
        cost.add(scroll, 1);
    }
    let mut all = cost;
    for &(item, amount) in souls.items() {
        all.add(item, amount);
    }
    if let Err(missing) = all.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let (success, destroy) = (step.success, step.destroy);
    cost.spend(ctx, player, SOURCE);
    attempt_card(ctx, player, at, card, (success, destroy), kind, &souls, SOURCE);
    Ok(())
}

/// The scroll a protected attempt at `step` spends: the first of its scrolls the player holds (the limited copy is
/// listed first); the last one when none is held (the check then names it as missing); none when the step lists none.
///
/// Source: reference server, the protection scroll choice (`GetSpProtectionScrollToUse`: the limited copy when held).
fn pick_scroll(ctx: &Ctx<'_>, player: PlayerKey, step: &CardUpgradeStep) -> Option<ItemVnum> {
    let items = ctx.player(player)?.items();
    let held = |&&item: &&u32| attempt::carried(items, ItemVnum::new(item)) > 0;
    step.scrolls
        .iter()
        .find(held)
        .or_else(|| step.scrolls.last())
        .map(|&item| ItemVnum::new(item))
}

/// `up_gr 35|38|42 <pocket> <slot>` (the free scroll's window, opened by its `u_i`): the card at that place is one of
/// the scroll's own cards (`[[free_scroll]] cards`: not the reference's any card), not destroyed, with a step for its
/// upgrade; the scroll is spent, nothing else (not the reference's souls of every card); a protected attempt.
///
/// Source: reference server, the upgrade packet handler (`FREE_*_UPGRADE`: the card's number, a destroyed card's
/// message) and the card upgrade event handler's free path (no level, gold or materials; protected; the scroll spent).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn free(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &UpgradeRequest) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    let cards = view.specialists().cards();
    let Some(row) = cards.free_scroll(packet.kind) else {
        return refused(ctx, player, None);
    };
    let Some(at) = place(packet.pocket, packet.slot) else {
        return refused(ctx, player, None);
    };
    let Some(card) = card_at(ctx, view, player, at).filter(|card| row.cards.contains(&card.vnum.get())) else {
        return refused(ctx, player, None);
    };
    if card.progress.destroyed {
        return refused(ctx, player, Some(messages::CARD_DEAD));
    }
    let Some(step) = cards.upgrade_step(card.upgrade) else {
        return refused(ctx, player, None);
    };
    let mut cost = Cost::gold(0);
    cost.add(ItemVnum::new(row.item), 1);
    if let Err(missing) = cost.check(ctx, player) {
        attempt::missing(ctx, player, missing);
        return Err(PacketError::NotNow);
    }
    let rates = (step.success, step.destroy);
    cost.spend(ctx, player, FREE_SOURCE);
    attempt_card(ctx, player, at, card, rates, Kind::Free, &Cost::gold(0), FREE_SOURCE);
    Ok(())
}

/// A free scroll's `u_i`: its window opens (`wopen <type> 0`, the `up_gr` type it is used with), recorded as the
/// scroll's own (D133: the attempt checks the scroll is still there). Nothing is spent.
///
/// Source: reference server, the general item handler (the chicken, pyjama and pirate scrolls: `wopen 35`, `38`,
/// `42`).
///
/// # Errors
/// [`PacketError::NotNow`] for an item that is no free scroll.
pub fn open_free(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let view = ctx.view::<Reads>();
    let Some(code) = view
        .specialists()
        .cards()
        .free_scroll
        .iter()
        .find(|row| row.item == call.vnum.get())
        .map(|row| row.kind)
    else {
        return Err(PacketError::NotNow);
    };
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    p.open_window(game_api::OpenWindow {
        window: game_api::WindowKind::Item {
            code,
            pocket: call.pocket,
            slot: call.slot,
        },
        npc: None,
        version: view.version(),
        shown: None,
    });
    ctx.send(player, &WindowPacket { code, data: 0 });
    Ok(ItemUsed::Kept)
}

/// The sigil's `u_i` (`u_i … <card pocket> <card slot>` in the seventh and eighth fields after the header): the card
/// there, not destroyed, below the sigil's upgrade (`[sigil] below`), with a step; the sigil is spent; a free protected
/// attempt. The client has no sigil today (`[sigil] item = 0`): the use never matches, the code is ready for one.
///
/// Source: reference server, the sigil item handler (effect 10,000: a specialist card below +15, then the free
/// protected attempt and the sigil removed).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the sigil is kept then.
pub fn use_sigil(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    if ctx.durable(player).is_err() {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Err(PacketError::NotNow);
    }
    let view = ctx.view::<Reads>();
    let cards = view.specialists().cards();
    let below = cards.sigil.below;
    let card = target(call.line).and_then(|at| card_at(ctx, view, player, at).map(|card| (at, card)));
    let Some((at, card)) = card.filter(|(_, card)| card.upgrade < below) else {
        refuse::middle(ctx, player, messages::CANT_USE);
        return Err(PacketError::NotNow);
    };
    if card.progress.destroyed {
        refuse::middle(ctx, player, messages::CARD_DEAD);
        return Err(PacketError::NotNow);
    }
    let Some(step) = cards.upgrade_step(card.upgrade) else {
        refuse::middle(ctx, player, messages::CANT_USE);
        return Err(PacketError::NotNow);
    };
    let mut cost = Cost::gold(0);
    cost.add_at(ItemPlace::Pocket(call.pocket, call.slot), call.vnum, 1);
    if cost.check(ctx, player).is_err() {
        return Err(PacketError::NotNow);
    }
    let rates = (step.success, step.destroy);
    cost.spend(ctx, player, SIGIL_SOURCE);
    attempt_card(ctx, player, at, card, rates, Kind::Free, &Cost::gold(0), SIGIL_SOURCE);
    Ok(ItemUsed::Kept)
}

/// Rolls, applies and answers an attempt on `card` at `at`, already paid but for `souls` (spent unless the attempt is
/// protected and does not succeed).
///
/// Source: reference server, the card upgrade event handler (success: one upgrade, the success effect, the souls
/// spent, the shout from +15; destruction: destroyed and the souls spent, or with protection the fail effect and the
/// card kept; failure: the souls spent unless protected; `shop_end 2` after a protected attempt, `1` otherwise).
#[allow(clippy::too_many_arguments)] // the attempt's whole state, passed once from each entry
fn attempt_card(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    at: ItemPlace,
    card: Card,
    (success, destroy): (u16, u16),
    kind: Kind,
    souls: &Cost,
    source: &str,
) {
    let protected = kind != Kind::Plain;
    let roll = attempt::roll(ctx, player);
    let outcome = Outcome::of(roll, success, destroy);
    if outcome == Outcome::Success || !protected {
        souls.spend(ctx, player, source);
    }
    let before = card.upgrade;
    let after = before + u8::from(outcome == Outcome::Success);
    let destroyed = outcome == Outcome::Destroy && !protected;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        item.upgrade = after;
        if destroyed {
            let mut progress = item.specialist();
            progress.destroyed = true;
            item.set_specialist(progress);
        }
    }
    let mut detail = Detail::new();
    let _ = write!(
        detail,
        "{{\"roll\":{},\"of\":{},\"outcome\":\"{}\",\"upgrade\":[{before},{after}],\"protected\":{protected},\
         \"destroyed\":{destroyed}}}",
        roll.value(),
        content::RATE_UNIT,
        outcome.name(),
    );
    attempt::changed(ctx, player, at, source, &detail);
    ctx.emit(Event::ItemChanged {
        player,
        instance: card.id,
    });
    if outcome == Outcome::Success {
        // The family history's (task 8.5): the families system logs a card above +7.
        ctx.emit(Event::Upgraded {
            player,
            vnum: card.vnum,
            upgrade: after,
            specialist: true,
        });
    }
    let name = attempt::item_name(ctx.view::<Reads>(), card.vnum);
    let shout = (outcome == Outcome::Success && after >= SHOUT_FROM).then(|| {
        let who = ctx.player(player).map_or("", |p| &*p.name);
        messages::upgraded(who, name, after)
    });
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    match outcome {
        Outcome::Success => {
            answer.effect(SUCCESS_EFFECT);
            answer.both(ChatColor::GREEN, messages::CARD_SUCCESS);
        }
        Outcome::Destroy if protected => {
            answer.effect(FAIL_EFFECT);
            answer.both(ChatColor::RED, messages::CARD_SAVED);
        }
        Outcome::Destroy => answer.both(ChatColor::RED, messages::CARD_DESTROYED),
        Outcome::Fail => answer.both(ChatColor::RED, messages::CARD_FAILED),
    }
    if let Some(shout) = shout {
        answer.shout(&shout);
    }
    answer.end(if protected { ShopEnd::ITEM } else { ShopEnd::NPC });
}

/// A refusal: `why` in the middle of the screen, if any, then the end of the working animation.
fn refused(ctx: &mut Ctx<'_>, player: PlayerKey, why: Option<&str>) -> Result<(), PacketError> {
    if let Some(why) = why {
        refuse::middle(ctx, player, why);
    }
    refuse::end_dancing(ctx, player);
    Err(PacketError::NotNow)
}
