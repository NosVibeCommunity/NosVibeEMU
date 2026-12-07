//! Wings and dragon gems (D139, `docs/spec/upgrades/specialists.md` §6–§7): a wings item gives the card a player is
//! transformed with its design (and so its buffs, D114); the look items (random, retro, mecha wings) set only the look
//! (`wings_look`) among their designs; a dragon gem sets a +20 card's element, which chooses its blessing.
//!
//! Each is a durable action (D141): busy refuses it, the item is spent through the gold and item path, the answer is
//! held. The questions come first and spend nothing.

use crate::attempt::{self, Answer, Cost, Detail, refuse};
use crate::cards::card_at;
use crate::cellons::{answer as answered, target};
use crate::{Reads, messages};
use content::{Element, WingsItem};
use game_api::items::{ItemPlace, SpecialistProgress};
use game_api::{Ctx, Event, ItemUseCall, ItemUsed, PacketError, PlayerKey};
use ids::EquipSlot;
use packets::chat::{ChatColor, ChatText};
use packets::ui::{DialogAnswer, Modal, Question};
use std::borrow::Cow;
use std::fmt::Write as _;

/// The source of a wings item's events.
pub const SOURCE: &str = "upgrade wings";
/// The source of a look item's events.
pub const LOOK_SOURCE: &str = "upgrade wings look";
/// The source of a dragon gem's events.
pub const GEM_SOURCE: &str = "upgrade card gem";

/// The `u_i` effect of a wings item (its value the design). Source: reference server, the wings item handler (effect
/// 650, the design in the effect value).
pub const WINGS_EFFECT: i32 = 650;

/// The answer a wings question's Yes sends in the `u_i` line's answer field. Source: reference server, the wings item
/// handlers (`u_i 1 <id> <pocket> <slot> 3`).
const CONFIRMED: i32 = 3;

/// The card `player` is transformed with: its instance and progress, and its upgrade.
fn transformed_card(ctx: &Ctx<'_>, player: PlayerKey) -> Option<(ids::ItemInstanceId, SpecialistProgress, u8)> {
    let p = ctx.player(player)?;
    let t = p.specialist.as_deref()?;
    let card = p
        .items()
        .worn_in(EquipSlot::Specialist)
        .filter(|card| card.id == t.card)?;
    Some((card.id, card.specialist(), card.upgrade))
}

/// The question before a wings item (`qna #u_i^1^<id>^<pocket>^<slot>^3`), at once; nothing is spent.
fn ask(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) {
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    let arguments = [
        1,
        i64::try_from(character.get()).unwrap_or(0),
        i64::from(call.pocket.code()),
        i64::from(call.slot),
        i64::from(CONFIRMED),
    ];
    ctx.send(
        player,
        &Question {
            answer: DialogAnswer {
                header: "u_i",
                arguments: Cow::Borrowed(&arguments),
            },
            message: ChatText::new(messages::ASK_WINGS),
        },
    );
}

/// Whether the `u_i` line answers the wings question.
fn confirmed(call: ItemUseCall<'_>) -> bool {
    answered(call.line).is_some_and(|answer| answer != 0)
}

/// Spends one of the used item (checked first: the item is the one used, so only a vanished stack lacks it).
fn spend_item(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>, source: &str) -> Result<(), PacketError> {
    let mut cost = Cost::gold(0);
    cost.add_at(ItemPlace::Pocket(call.pocket, call.slot), call.vnum, 1);
    if cost.check(ctx, player).is_err() {
        return Err(PacketError::NotNow);
    }
    cost.spend(ctx, player, source);
    Ok(())
}

/// Writes `progress` to the worn card, logs its change with `detail` and raises [`Event::ItemChanged`] (presence
/// redraws the look, the specialists and buffs systems change the kept buffs, `slinfo` follows).
fn set_worn(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    id: ids::ItemInstanceId,
    progress: SpecialistProgress,
    source: &str,
    detail: &Detail,
) {
    let at = ItemPlace::Worn(EquipSlot::Specialist);
    if let Some(card) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        card.set_specialist(progress);
    }
    attempt::changed(ctx, player, at, source, detail);
    ctx.emit(Event::ItemChanged { player, instance: id });
}

/// A wings item's `u_i` (kind special, effect 650, the design in its value): the player transformed, the card at +1 or
/// more, not already drawn with these wings; the question first; then the item spent, the card's design set and its
/// look reset (the design's own). Its buffs follow from the design ([`Event::ItemChanged`], D114).
///
/// Source: reference server, the wings item handler (its checks in this order: transformed, the same wings, +0, the
/// question; then the old design's buffs removed, the design set, the look and the stats sent, the new buffs).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal (nothing is spent; the question is no refusal).
pub fn use_wings(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let design = u8::try_from(call.value).ok().filter(|&design| design > 0);
    let Some(design) = design else {
        return Err(PacketError::NotNow);
    };
    let Some((id, progress, upgrade)) = transformed_card(ctx, player) else {
        refuse::middle(ctx, player, messages::NO_CARD);
        return Err(PacketError::NotNow);
    };
    if progress.wings == design && progress.shown_wings() == design {
        refuse::middle(ctx, player, messages::SAME_WINGS);
        return Err(PacketError::NotNow);
    }
    if upgrade == 0 {
        refuse::middle(ctx, player, messages::WINGS_NEED_UPGRADE);
        return Err(PacketError::NotNow);
    }
    if !confirmed(call) {
        ask(ctx, player, call);
        return Ok(ItemUsed::Kept);
    }
    if ctx.durable(player).is_err() {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Err(PacketError::NotNow);
    }
    spend_item(ctx, player, call, SOURCE)?;
    let mut changed = progress;
    changed.wings = design;
    changed.wings_look = 0;
    let mut detail = Detail::new();
    let _ = write!(
        detail,
        "{{\"wings\":[{},{design}],\"look\":[{},0]}}",
        progress.wings, progress.wings_look
    );
    set_worn(ctx, player, id, changed, SOURCE, &detail);
    Ok(ItemUsed::Kept)
}

/// The look a look item draws among `row.designs`, never the look shown now when another is possible: the number
/// `draw` in `0..`[`look_choices`] is the design's index, the shown one skipped.
#[must_use]
pub fn drawn_look(row: &WingsItem, shown: u8, draw: u32) -> u8 {
    let [first, last] = row.designs;
    let index = u8::try_from(draw).unwrap_or(0);
    let skips = (first..=last).contains(&shown) && last > first;
    let design = first.saturating_add(index);
    if skips && design >= shown {
        design.saturating_add(1)
    } else {
        design
    }
}

/// How many looks a look item may draw for a card showing `shown`: its designs but the one shown, when another is
/// possible.
#[must_use]
pub fn look_choices(row: &WingsItem, shown: u8) -> u32 {
    let [first, last] = row.designs;
    let all = u32::from(last - first) + 1;
    if (first..=last).contains(&shown) && last > first {
        all - 1
    } else {
        all
    }
}

/// A look item's `u_i` (`[[wings_item]]`: the random, retro and mecha wings): the player transformed with a card that
/// has wings, at +1 or more, showing a design of the item's `needs` when it has one; the question first; then the item
/// spent and the look drawn among its designs (never the one shown when another is possible: not the reference's draw
/// one past its last).
///
/// Source: reference server, the random wings, retro and mecha wings handlers (their checks: transformed, wings, +0,
/// the question, the retro and mecha wings' shown design; the look drawn, `c_mode` and the stats sent).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal (nothing is spent; the question is no refusal).
pub fn use_look(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let view = ctx.view::<Reads>();
    let Some(&row) = view.specialists().cards().wings_item(call.vnum) else {
        return Err(PacketError::NotNow);
    };
    let Some((id, progress, upgrade)) = transformed_card(ctx, player) else {
        refuse::middle(ctx, player, messages::NO_CARD);
        return Err(PacketError::NotNow);
    };
    if progress.wings == 0 {
        refuse::middle(ctx, player, messages::NEED_WINGS);
        return Err(PacketError::NotNow);
    }
    if upgrade == 0 {
        refuse::middle(ctx, player, messages::WINGS_NEED_UPGRADE);
        return Err(PacketError::NotNow);
    }
    let shown = progress.shown_wings();
    if row.needs.is_some_and(|[first, last]| !(first..=last).contains(&shown)) {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::WRONG_WINGS);
        return Err(PacketError::NotNow);
    }
    if !confirmed(call) {
        ask(ctx, player, call);
        return Ok(ItemUsed::Kept);
    }
    if ctx.durable(player).is_err() {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Err(PacketError::NotNow);
    }
    spend_item(ctx, player, call, LOOK_SOURCE)?;
    let number = attempt::draw(ctx, player, look_choices(&row, shown));
    let look = drawn_look(&row, shown, number);
    let mut changed = progress;
    changed.wings_look = look;
    let mut detail = Detail::new();
    let _ = write!(
        detail,
        "{{\"draw\":{number},\"of\":{},\"look\":[{},{look}]}}",
        look_choices(&row, shown),
        progress.wings_look
    );
    set_worn(ctx, player, id, changed, LOOK_SOURCE, &detail);
    Ok(ItemUsed::Kept)
}

/// A dragon gem's `u_i` (`[blessing] gem`; `u_i … <card pocket> <card slot>` in the seventh and eighth fields after
/// the header): the player's card there (not a partner's, not destroyed) at the blessing's upgrade (+20) or above; the
/// gem spent, the card's gem element set (its blessing while transformed, D139).
///
/// Source: reference server, the dragon gem item handler (a card below +20: the modal; the element of each gem; the
/// message; the gem removed).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal; the gem is kept then.
pub fn use_gem(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let view = ctx.view::<Reads>();
    let cards = view.specialists().cards();
    let Some(code) = cards.gem_element(call.vnum) else {
        return Err(PacketError::NotNow);
    };
    let element = Element::ALL.get(usize::from(code)).copied();
    let needs = cards.blessing.upgrade;
    let card = target(call.line).and_then(|at| card_at(ctx, view, player, at).map(|card| (at, card)));
    let (Some(element), Some((at, card))) = (element, card) else {
        refuse::middle(ctx, player, messages::CANT_USE);
        return Err(PacketError::NotNow);
    };
    if card.progress.destroyed {
        refuse::middle(ctx, player, messages::CARD_DEAD);
        return Err(PacketError::NotNow);
    }
    if card.upgrade < needs {
        ctx.send(
            player,
            &Modal {
                kind: 1,
                message: ChatText::new(messages::GEM_NEEDS_MAX),
            },
        );
        return Err(PacketError::NotNow);
    }
    if ctx.durable(player).is_err() {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Err(PacketError::NotNow);
    }
    spend_item(ctx, player, call, GEM_SOURCE)?;
    let before = card.progress.gem_code();
    let mut progress = card.progress;
    progress.gem_element = Some(element);
    if let Some(item) = ctx.player_mut(player).and_then(|p| p.items_mut().get_mut(at)) {
        item.set_specialist(progress);
    }
    let mut detail = Detail::new();
    let _ = write!(detail, "{{\"gem_element\":[{before},{code}]}}");
    attempt::changed(ctx, player, at, GEM_SOURCE, &detail);
    ctx.emit(Event::ItemChanged {
        player,
        instance: card.id,
    });
    let mut answer = Answer::new(ctx, player);
    answer.slot(at);
    answer.middle(messages::GEM_SET);
    Ok(ItemUsed::Kept)
}
