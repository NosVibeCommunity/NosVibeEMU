//! The items that undo an upgrade's lasting outcome (council P7B U11, `docs/spec/upgrades/{equipment,specialists}.md`):
//! the release scroll (`[protection] release`) unfixes a fixed item, a soul revival stone (`revival`) brings a
//! destroyed specialist card back. Each is used on the item its `u_i` points at, durable like an attempt: busy refused,
//! every check before the item is spent, the change and its events, the answer held until the save is stored (D141).

use crate::attempt::{self, Answer, Cost, Detail, refuse};
use crate::cards::card_at;
use crate::cellons::target;
use crate::{Reads, messages};
use game_api::items::ItemPlace;
use game_api::{Ctx, Event, ItemUseCall, ItemUsed, PacketError, PlayerKey};
use ids::Pocket;
use packets::chat::ChatColor;
use packets::specialists::SpecialistPoints;
use packets::upgrades::ItemUseEffect;
use std::fmt::Write as _;

/// The source of a release's events.
pub const RELEASE_SOURCE: &str = "upgrade release";
/// The source of a revival's events.
pub const REVIVAL_SOURCE: &str = "upgrade card revival";

/// The effect of a release over the player. Source: reference server, the release scroll (`eff 3003`).
pub const RELEASE_EFFECT: u32 = 3003;

/// The release scroll used on the item of the equipment pocket its `u_i` points at: a weapon, armour or other
/// wearable that is fixed (else the red line, nothing spent); the scroll spent, the item no longer fixed (`changed`
/// `{"fixed":[true,false]}`), its `ivn`, `eff 3003`, `guri 17 1 <slot> <character>` and the green line, held.
///
/// Source: reference server, the upgrade item handler (release scroll 1219: a wearable at the slot, fixed, else
/// `GAMBLING_CHATMESSAGE_ITEM_IS_FIXED` in red; the scroll removed, the item unfixed, effect 3003, `guri 17 1 <slot>`,
/// `ITEM_CHATMESSAGE_UNFIXED` in green). Ours: the refusal's text (the reference's says the opposite).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the scroll is kept then.
pub fn release(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    if ctx.durable(player).is_err() {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Err(PacketError::NotNow);
    }
    let view = ctx.view::<Reads>();
    let Some(at @ ItemPlace::Pocket(Pocket::Equipment, slot)) = target(call.line) else {
        return Err(PacketError::NotNow);
    };
    let Some(item) = ctx.player(player).and_then(|p| p.items().get(at)) else {
        return Err(PacketError::NotNow);
    };
    if !view.item(item.vnum).is_some_and(|stats| stats.kind.is_wearable()) {
        return Err(PacketError::NotNow);
    }
    if !item.lines.as_deref().is_some_and(|lines| lines.fixed) {
        refuse::say(ctx, player, ChatColor::RED, messages::NOT_FIXED);
        return Err(PacketError::NotNow);
    }
    let mut cost = Cost::gold(0);
    cost.add_at(ItemPlace::Pocket(call.pocket, call.slot), call.vnum, 1);
    if cost.check(ctx, player).is_err() {
        return Err(PacketError::NotNow);
    }
    cost.spend(ctx, player, RELEASE_SOURCE);
    let mut id = None;
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at))
        && let Some(lines) = item.lines.as_deref_mut()
    {
        lines.fixed = false;
        id = Some(item.id);
        if lines.is_empty() {
            item.lines = None;
        }
    }
    let mut detail = Detail::new();
    let _ = detail.write_str("{\"fixed\":[true,false]}");
    attempt::changed(ctx, player, at, RELEASE_SOURCE, &detail);
    if let Some(instance) = id {
        ctx.emit(Event::ItemChanged { player, instance });
    }
    let character = ctx.player(player).map(game_api::Player::character);
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.effect(RELEASE_EFFECT);
    if let Some(character) = character {
        answer.hold().send(&ItemUseEffect {
            kind: ItemUseEffect::RELEASED,
            argument: 1,
            value: u16::from(slot),
            character: character.get(),
        });
    }
    answer.say(ChatColor::GREEN, messages::RELEASED);
    Ok(ItemUsed::Kept)
}

/// A soul revival stone used on the player's specialist card its `u_i` points at: a card (not a partner's) that is
/// destroyed (else nothing); the stone spent, the card intact again (`changed` `{"destroyed":[true,false]}`), the daily
/// specialist points full; the middle line, `guri 13 1 1 <character>`, `sp` and the card's `ivn`, held.
///
/// Source: reference server, the upgrade item handler (stones 1365 and 9039: a specialist card at the slot whose rarity
/// is −2, our `destroyed`; rarity 0, `SPECIALIST_SHOUTMESSAGE_RESURRECTED` in the middle, `guri 13 1 1`, the basic
/// points to their maximum, the stone removed, `sp`, the card's `ivn`).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the stone is kept then.
pub fn revive(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    if ctx.durable(player).is_err() {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Err(PacketError::NotNow);
    }
    let view = ctx.view::<Reads>();
    let Some(at) = target(call.line) else {
        return Err(PacketError::NotNow);
    };
    let Some(card) = card_at(ctx, view, player, at) else {
        return Err(PacketError::NotNow);
    };
    if !card.progress.destroyed {
        return Err(PacketError::NotNow);
    }
    let mut cost = Cost::gold(0);
    cost.add_at(ItemPlace::Pocket(call.pocket, call.slot), call.vnum, 1);
    if cost.check(ctx, player).is_err() {
        return Err(PacketError::NotNow);
    }
    cost.spend(ctx, player, REVIVAL_SOURCE);
    let limits = view.specialists().points();
    let (normal_max, additional_max) = (limits.max_normal, limits.max_additional);
    let mut points = None;
    if let Some(p) = ctx.player_mut(player) {
        if let Some(item) = p.items_mut().get_mut(at) {
            let mut progress = card.progress;
            progress.destroyed = false;
            item.set_specialist(progress);
        }
        let pool = p.progress().points;
        if pool.normal < normal_max {
            p.progress_mut().points.normal = normal_max;
        }
        points = Some(p.progress().points);
    }
    let mut detail = Detail::new();
    let _ = write!(detail, "{{\"destroyed\":[true,false],\"points\":{normal_max}}}");
    attempt::changed(ctx, player, at, REVIVAL_SOURCE, &detail);
    ctx.emit(Event::ItemChanged {
        player,
        instance: card.id,
    });
    let character = ctx.player(player).map(game_api::Player::character);
    let mut answer = Answer::new(ctx, player);
    answer.middle(messages::REVIVED);
    if let Some(character) = character {
        answer.hold().send(&ItemUseEffect {
            kind: ItemUseEffect::REVIVED,
            argument: 1,
            value: 1,
            character: character.get(),
        });
    }
    if let Some(pool) = points {
        answer.hold().send(&SpecialistPoints {
            additional: pool.additional,
            additional_max,
            normal: pool.normal,
            normal_max,
        });
    }
    answer.slot(at);
    Ok(ItemUsed::Kept)
}

/// Whether `item` is a soul revival stone of the content.
#[must_use]
pub fn is_revival(view: content::View<'_, Reads>, item: ids::ItemVnum) -> bool {
    view.specialists().cards().revival.contains(&item.get())
}
