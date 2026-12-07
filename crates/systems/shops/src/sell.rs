//! `sell`: an item or a skill back to an NPC's shop (D135, D136; `docs/spec/shops/shops.md` §5, §6).

use crate::buy::{BASIC_SKILLS, CAPTURE_SKILLS, allowed_window};
use crate::items::{self, slot_changed};
use crate::listing::NPC_ENTITY;
use crate::listing::shop_of;
use crate::messages::{self, memo_error};
use crate::{Reads, price};
use content::{ItemFlag, SkillKind};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::{Ctx, Event, GoldRefused, PacketError, PlayerKey};
use ids::{Pocket, SkillVnum};
use packets::chat::ChatColor;
use packets::shops::{Sell, memo_kind};

/// `sell 2 <npc> <pocket> <slot> <amount>` (an item) or `sell 2 <npc> <skill>` (a skill): only with the shop window
/// open at that NPC, within reach and still allowed (`buy::allowed_window`; not the reference's anywhere): an item to an item shop ([`sell_item`]), a skill to
/// a skill shop ([`sell_skill`]). Refused while a durable answer is held (D141).
///
/// Source: reference server, the sell handler (an item when the slot and the amount are both there, else a skill);
/// the window, the reach and the busy state are ours (D135).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `sell`; [`PacketError::NotNow`] for a refused request.
pub fn sell(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: Sell = game_api::decode(line)?;
    if packet.entity_kind != NPC_ENTITY {
        return Err(PacketError::NotNow);
    }
    let npc = ctx.npc_at_hand(player, packet.npc).map_err(|_| PacketError::NotNow)?;
    allowed_window(ctx, player, npc).ok_or(PacketError::NotNow)?;
    if ctx.busy(player) {
        memo_error(ctx, player, messages::BUSY);
        return Ok(());
    }
    let (shop, placement) = shop_of(ctx, npc).ok_or(PacketError::NotNow)?;
    match (packet.slot, packet.amount) {
        (Some(slot), Some(amount)) if !shop.is_skill_shop() => {
            let pocket = u8::try_from(packet.data)
                .ok()
                .and_then(Pocket::from_code)
                .ok_or(PacketError::NotNow)?;
            let slot = u8::try_from(slot).map_err(|_| PacketError::NotNow)?;
            let amount = u16::try_from(amount)
                .ok()
                .filter(|&amount| amount > 0)
                .ok_or(PacketError::NotNow)?;
            sell_item(ctx, player, placement, ItemPlace::Pocket(pocket, slot), amount)
        }
        (None, None) if shop.is_skill_shop() => {
            let skill = u16::try_from(packet.data).map_err(|_| PacketError::NotNow)?;
            sell_skill(ctx, player, SkillVnum::new(skill))
        }
        _ => Err(PacketError::NotNow),
    }
}

/// Sells `amount` of the item at `place` (at most what the slot holds): not an item priced in reputation (nothing),
/// not one marked not sellable (`s_memo 3`); the unit price `max(1, price / sell_divisor)`, the full price for an item
/// of the sell kind ([`price::sale`]); refused when the gold would pass the limit (`s_memo 3`). Then the gold (source
/// `npc shop <placement> sell`) and the item together: the whole slot `destroyed`, or the rest `changed`; `s_memo 1`,
/// `gold`, the slot's `ivn`. No buy-back (none in the sources).
///
/// Source: reference server, the sell handler (its checks, prices and texts; the gold limit).
fn sell_item(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    placement: u32,
    place: ItemPlace,
    amount: u16,
) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let item = p.items().get(place).ok_or(PacketError::NotNow)?;
    if amount > item.amount {
        return Err(PacketError::NotNow);
    }
    let (id, vnum, have) = (item.id, item.vnum, item.amount);
    let stats = view.item(vnum).ok_or(PacketError::NotNow)?;
    let attributes = view.item_attributes(vnum).ok_or(PacketError::NotNow)?;
    if attributes.flags.contains(&ItemFlag::PriceInReputation) {
        return Err(PacketError::NotNow);
    }
    if attributes.flags.contains(&ItemFlag::CannotSell) {
        memo_error(ctx, player, messages::NOT_SELLABLE);
        return Ok(());
    }
    let unit = price::sale(attributes.price, stats.kind, view.world().economy().sell_divisor);
    let total = i64::try_from(price::total(unit, amount)).map_err(|_| PacketError::NotNow)?;
    let source = format!("npc shop {placement} sell");
    let detail = format!("{{\"item\":{},\"amount\":{amount},\"unit\":{unit}}}", vnum.get());
    match ctx.change_gold(player, total, &source, Some(&detail)) {
        Ok(_) => {}
        Err(GoldRefused::AboveLimit) => {
            memo_error(ctx, player, messages::MAX_GOLD);
            return Ok(());
        }
        Err(GoldRefused::BelowZero) => return Err(PacketError::NotNow),
    }
    let now = ctx.now();
    let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
    let event = if amount == have {
        items.remove(place);
        ItemEvent {
            at: now,
            kind: ItemEventKind::Destroyed,
            item: Some(id),
            vnum,
            amount,
            source: source.into(),
            detail: None,
        }
    } else {
        let after = have - amount;
        if let Some(held) = items.get_mut(place) {
            held.amount = after;
        }
        ItemEvent {
            at: now,
            kind: ItemEventKind::Changed,
            item: Some(id),
            vnum,
            amount: after,
            source: source.into(),
            detail: Some(format!("{{\"sold\":{amount},\"amount\":[{have},{after}]}}").into()),
        }
    };
    items.log(event);
    slot_changed(ctx, player, place);
    messages::memo(ctx, player, memo_kind::BALANCE, messages::SOLD);
    items::send_gold(ctx, player);
    Ok(())
}

/// Forgets `skill` (no refund): transformed or a skill cooling down refused with their texts; a skill not known,
/// nothing; a basic or capture skill ([`BASIC_SKILLS`], [`CAPTURE_SKILLS`]) or a passive one refused (yellow chat
/// line). The upgrades of it are forgotten with it (`Event::SkillsTaught`: combat sends `ski`).
///
/// Source: reference server, the sell handler's skills (its checks, the upgrades removed with their base).
fn sell_skill(ctx: &mut Ctx<'_>, player: PlayerKey, skill: SkillVnum) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    if p.specialist.is_some() {
        messages::middle(ctx, player, messages::REMOVE_CARD);
        return Ok(());
    }
    let now = ctx.now();
    if p.fight.cooldowns.iter().any(|cooldown| cooldown.ready > now) {
        messages::middle(ctx, player, messages::COOLDOWN);
        return Ok(());
    }
    // The class's base skills are always known, never stored (`game_api::skills::knows`).
    if !game_api::skills::knows(p, skill) {
        return Err(PacketError::NotNow);
    }
    let basic = BASIC_SKILLS.contains(&skill.get());
    let passive = view.skill(skill).is_some_and(|def| def.kind == SkillKind::Passive);
    if passive || basic || CAPTURE_SKILLS.contains(&skill.get()) {
        messages::say(ctx, player, ChatColor::YELLOW, messages::NOT_REFUNDABLE);
        return Ok(());
    }
    let upgrades: Vec<SkillVnum> = p
        .progress()
        .skills()
        .iter()
        .copied()
        .filter(|&known| view.skill(known).is_some_and(|def| def.upgrade_of == Some(skill)))
        .collect();
    let progress = ctx.player_mut(player).ok_or(PacketError::NotNow)?.progress_mut();
    for upgrade in upgrades {
        progress.forget(upgrade);
    }
    progress.forget(skill);
    ctx.emit(Event::SkillsTaught { player });
    Ok(())
}
