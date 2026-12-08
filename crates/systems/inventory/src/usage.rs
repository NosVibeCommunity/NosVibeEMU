//! `u_i`: using an item (D134, `docs/spec/items/use.md`). The inventory system owns the packet: it finds the item,
//! wears a specialist card or a costume from its own pocket, and hands every other item to the handler registered
//! for its kind and use effect ([`game_api::Registrar::item_use`]), then spends one if the handler says so. Its own
//! handler is the recovery potion's.

use crate::{Reads, equip, listing, messages};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::{Ctx, Entity, Event, ItemUseCall, ItemUseKey, ItemUsed, PacketError, PlayerKey};
use ids::{ItemKind, Pocket};
use packets::items::requests::UseItem;
use std::fmt::Write as _;

/// How long after a recovery potion the next one waits, in milliseconds.
///
/// Source: reference server, the potion handler (500 ms since the last potion).
pub const POTION_WAIT_MS: u64 = 500;

/// The answer of a use its handler refused for a reason the player should know (`ITEM_MESSAGE_CANT_USE`), in the chat
/// in yellow.
pub const CANT_USE: &str = "You can't use this item.";

/// `u_i <entity kind> <user> <pocket> <slot> [<option> …]`: the item of the pocket slot is used.
///
/// - a dead player, an invisible game master, a pocket code no pocket has, an empty slot, an item the content lacks:
///   nothing;
/// - a specialist card (not a partner's) in the specialist pocket, a costume in the costume pocket: worn from there
///   (`equip::wear_from`; the bind question's answer is `u_i … 1`);
/// - otherwise the handler registered for the item's kind and use effect (`usage.effect`; without one, its tier's for
///   an item `bazaar.toml` lists as a `[[medal]]`, else 0) runs; without one, nothing (the reference logs it). When it answers [`ItemUsed::One`], one of the item is spent: the slot's
///   `ivn`, and a `changed` (some left) or `destroyed` (none left) event of source `use <vnum>`.
///
/// Source: reference server, the item use packet handler (refused in an exchange, with a shop open, sealed,
/// invisible, dead; pockets above 8 ignored; cards and costumes worn through the equip event; the rest to the item
/// handler container by item type and effect) and its container (a missing handler logged, nothing answered).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `u_i`; [`PacketError::NotNow`] for what does nothing; the
/// handler's own errors.
pub fn use_item(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: UseItem<'_> = game_api::decode(line)?;
    let pocket = Pocket::from_code(packet.pocket).ok_or(PacketError::NotNow)?;
    let place = ItemPlace::Pocket(pocket, packet.slot);
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    p.location().ok_or(PacketError::NotNow)?;
    if p.hp == 0 || p.fight.is_dead() || p.flags.invisible || p.trade().is_some() {
        return Err(PacketError::NotNow);
    }
    let item = p.items().get(place).ok_or(PacketError::NotNow)?;
    let vnum = item.vnum;
    let stats = view.item(vnum).ok_or(PacketError::NotNow)?;
    let attributes = view.item_attributes(vnum).ok_or(PacketError::NotNow)?;
    let partner_card = stats.specialist.is_some_and(|card| card.partner);
    match (pocket, stats.kind) {
        (Pocket::Specialist, ItemKind::Specialist) if !partner_card => {
            return equip::wear_from(ctx, player, pocket, packet.slot, bind_answer(&packet));
        }
        (Pocket::Costume, ItemKind::Fashion) => {
            return equip::wear_from(ctx, player, pocket, packet.slot, bind_answer(&packet));
        }
        _ => {}
    }
    let usage = attributes.usage.unwrap_or_default();
    // A NosMerchant Medal: `Item.dat` gives it no use effect, `bazaar.toml`'s `[[medal]]` names it (D167).
    let effect = match usage.effect {
        0 => view
            .bazaar_rules()
            .medal(vnum)
            .map_or(0, |medal| medal.tier.use_effect()),
        effect => effect,
    };
    let key = ItemUseKey {
        kind: stats.kind,
        effect,
    };
    let call = ItemUseCall {
        pocket,
        slot: packet.slot,
        vnum,
        value: usage.value,
        line,
    };
    match ctx.dispatch_item_use(key, player, call) {
        None => Err(PacketError::NotNow),
        Some(Ok(ItemUsed::One)) => {
            spend_one(ctx, player, place);
            Ok(())
        }
        Some(Ok(ItemUsed::Kept)) => Ok(()),
        Some(Err(error)) => Err(error),
    }
}

/// Whether a card's or costume's `u_i` answers the bind question (`u_i 1 <character> <pocket> <slot> 1`).
fn bind_answer(packet: &UseItem<'_>) -> bool {
    packet
        .rest
        .and_then(|rest| rest.0.split([' ', '^']).next())
        .is_some_and(|option| option == "1")
}

/// Spends one of the item at `place` (it is there: the caller just used it): the slot's `ivn`, and a `changed` event
/// with the amount left, or `destroyed` for the last one; source `use <vnum>`.
fn spend_one(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace) {
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let items = p.items_mut();
    let Some(item) = items.get_mut(place) else {
        return;
    };
    let (id, vnum) = (item.id, item.vnum);
    item.amount = item.amount.saturating_sub(1);
    let left = item.amount;
    let mut source = String::new();
    let _ = write!(source, "use {}", vnum.get());
    let event = if left > 0 {
        ItemEvent {
            at: now,
            kind: ItemEventKind::Changed,
            item: Some(id),
            vnum,
            amount: 1,
            source: source.into(),
            detail: Some(format!("{{\"spent\":1,\"amount\":{left}}}").into()),
        }
    } else {
        items.remove(place);
        ItemEvent {
            at: now,
            kind: ItemEventKind::Destroyed,
            item: Some(id),
            vnum,
            amount: 1,
            source: source.into(),
            detail: None,
        }
    };
    items.log(event);
    listing::send_slot(ctx, player, place);
}

/// The use of a recovery potion (kind `potion`, effect 0): the HP and MP of its `heal` to the player, or a full pool
/// for a full potion (`world.toml` `[[full_potion]]`: its maximum) (`Event::HealRequested`: combat's heal path,
/// clamped to the maxima), one spent. Refused, keeping the potion: one that restores nothing ("You can't use this
/// item."); dead; within [`POTION_WAIT_MS`] of the last potion; nothing it restores missing (HP and MP both full, or an HP-only potion at full HP, an MP-only one at full MP).
///
/// Source: reference server, the potion handler (500 ms between potions; nothing at full HP and MP; the item's HP
/// and MP healed; its full HP, full MP and full HP and MP potions by number heal the maximum; then one removed);
/// council P7A N8 (the full potions are content; a potion restoring nothing is kept); the family's potion upgrade
/// adds its percent ([`with_family_bonus`], task 8.5). Not here: mates healed with the owner, the recovery item
/// modifiers of BCards and shells, Act 4's 30 s and its refusal of full potions, the map flags (`use.md` §5).
///
/// # Errors
/// [`PacketError::NotNow`] for a refusal.
pub fn potion(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let view = ctx.view::<Reads>();
    let heal = view
        .item_attributes(call.vnum)
        .and_then(|attributes| attributes.heal)
        .unwrap_or_default();
    let full = view.world().full_potion(call.vnum);
    // A potion that restores nothing is never spent (council P7A N8).
    if heal.hp == 0 && heal.mp == 0 && full.is_none() {
        cant_use(ctx, player);
        return Err(PacketError::NotNow);
    }
    let now = ctx.now();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    if p.fight.is_dead() {
        return Err(PacketError::NotNow);
    }
    let vitals = p.stats.sheet.vitals();
    let (hp_max, mp_max) = (
        u32::try_from(vitals.hp_max).unwrap_or(0),
        u32::try_from(vitals.mp_max).unwrap_or(0),
    );
    // A full potion fills its pools to their maxima (the heal path clamps to the missing part).
    // The family's potion upgrade adds its percent to what the potion restores (not to a full potion's maximum).
    let bonus = ctx
        .world()
        .social()
        .cache(player)
        .and_then(|cache| cache.family.as_ref())
        .map_or(0, |family| family.potion);
    let hp = if full.is_some_and(|full| full.hp) {
        hp_max
    } else {
        with_family_bonus(heal.hp, bonus)
    };
    let mp = if full.is_some_and(|full| full.mp) {
        mp_max
    } else {
        with_family_bonus(heal.mp, bonus)
    };
    // Kept when it restores nothing the player lacks: an HP potion at full HP, an MP potion at full MP (PR #18 F4).
    if (hp == 0 || p.hp >= hp_max) && (mp == 0 || p.mp >= mp_max) {
        return Err(PacketError::NotNow);
    }
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    if !p.potion_ready(now, POTION_WAIT_MS) {
        return Err(PacketError::NotNow);
    }
    p.note_potion(now);
    ctx.emit(Event::HealRequested {
        target: Entity::Player(player),
        hp,
        mp,
        healer: None,
    });
    Ok(ItemUsed::One)
}

/// What a potion restoring `amount` restores with the family's potion upgrade of `percent`: `amount × (100 +
/// percent) / 100`, rounded down.
///
/// Source: reference servers, the potion handler (the family's potion value added to what the potion restores;
/// research 2 §1.7); the client's Salim texts (not to divine potions: a full potion fills to the maximum here).
#[must_use]
pub fn with_family_bonus(amount: u16, percent: u8) -> u32 {
    u32::from(amount) * (100 + u32::from(percent)) / 100
}

/// Refuses a use with "You can't use this item." in the chat (for the handlers that answer it).
pub fn cant_use(ctx: &mut Ctx<'_>, player: PlayerKey) {
    messages::say(ctx, player, CANT_USE);
}
