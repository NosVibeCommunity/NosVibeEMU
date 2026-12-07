//! A partner's equipment (task 6.5, D118; `docs/spec/items/equipment.md` §6): `wear <slot> <partner>`,
//! `wear_pc <slot> <partner>` (its specialist card) and `remove <slot> <partner>`.
//!
//! A partner wears a weapon (a secondary weapon too, worn as the weapon), an armour, gloves, boots and a partner card in
//! its places of its owner's inventory (`ItemPlace::Partner`). The rules are one pure function, [`check`], from the
//! reference server's partner equip handler, each a test; the handlers move the item, send what the client redraws and
//! raise [`game_api::Event::PartnerGearChanged`] (the companions system rebuilds the sheet and sends the window). A
//! partner is named by its slot plus one; any of the owner's partners, in the team or in the kennel.

use crate::{Reads, listing, messages};
use content::{AttackKind, Companions, ItemStats};
use game_api::items::{ItemInstance, ItemPlace};
use game_api::{CompanionRef, Ctx, Event, PacketError, PlayerKey};
use ids::{Class, EquipSlot, ItemKind, PartnerPart, Pocket};
use packets::items::{TakeOff, Wear, WearCard};

/// What the rules need to know of the partner and its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartnerWearer {
    /// The partner's level.
    pub level: u8,
    /// Its monster's attack kind (`None`: the monster has none, or the content lacks it).
    pub attack: Option<AttackKind>,
    /// Transformed with its card.
    pub transformed: bool,
    /// Whole seconds left of its card's cooldown after turning back (0: none).
    pub card_cooldown: u64,
    /// Its owner's hero level.
    pub owner_hero_level: u8,
}

/// Why a partner does not put an item on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartnerRefusal {
    /// Refused without a word: not an item a partner wears at all, a card that is not a partner's, a card while
    /// transformed.
    Silent,
    /// "Your partner can't wear this item." in the chat.
    CantWear,
    /// The card's cooldown after turning back: "Partner Specialist Card is in cooldown - n sec." in the middle.
    Cooldown(u64),
}

/// The partner's attack kind an item's classes give: none or the swordsman's melee, the archer's ranged, the mage's
/// magic; any other set fits no partner.
///
/// Source: reference server, mate extensions (an item's class 0 or 2 melee, 4 ranged, 8 magic).
#[must_use]
pub fn kind_of_classes(classes: &[Class]) -> Option<AttackKind> {
    match classes {
        [] | [Class::Swordsman] => Some(AttackKind::Melee),
        [Class::Archer] => Some(AttackKind::Ranged),
        [Class::Mage] => Some(AttackKind::Magic),
        _ => None,
    }
}

/// The attack kind of a partner card's `partner_class` (0 melee, 1 ranged, 2 magic).
///
/// Source: reference server, mate extensions (the partner specialist's class).
#[must_use]
pub const fn kind_of_card(partner_class: u8) -> Option<AttackKind> {
    match partner_class {
        0 => Some(AttackKind::Melee),
        1 => Some(AttackKind::Ranged),
        2 => Some(AttackKind::Magic),
        _ => None,
    }
}

/// Whether a partner may put on `stats` (an item of `vnum`), and in which part (`docs/spec/items/equipment.md` §6).
///
/// Source: reference server, the partner equip handler and the mate's wear checks, in their order:
/// 1. an item of a slot a partner has not (anything but weapons, armour, gloves, boots and a specialist card) is
///    refused ("Your partner can't wear this item.");
/// 2. a main weapon must be one of the partner weapons, an armour one of the partner armours (`companions.toml`
///    `[partner_gear]`); a secondary weapon, gloves and boots need no list;
/// 3. a card: not a partner's card, or the partner transformed, is refused silently; its partner class must be the
///    partner's attack kind; not while its cooldown after turning back runs;
/// 4. the item's kind must be a weapon, armour, fashion or specialist card;
/// 5. a heroic item needs the owner's hero level and a partner of `heroic_level`; another item the partner's level;
/// 6. a weapon's or armour's class must be the partner's attack kind (gloves, boots and a secondary weapon: any).
///
/// # Errors
/// The [`PartnerRefusal`].
pub fn check(
    wearer: &PartnerWearer,
    stats: &ItemStats,
    rules: &Companions,
    vnum: u32,
) -> Result<PartnerPart, PartnerRefusal> {
    let slot = stats.slot.ok_or(PartnerRefusal::Silent)?;
    let part = PartnerPart::of_slot(slot).ok_or(PartnerRefusal::CantWear)?;
    let gear = &rules.doc().partner_gear;
    match slot {
        EquipSlot::MainWeapon if !gear.weapons.contains(&vnum) => return Err(PartnerRefusal::CantWear),
        EquipSlot::Armor if !gear.armours.contains(&vnum) => return Err(PartnerRefusal::CantWear),
        _ => {}
    }
    if slot == EquipSlot::Specialist {
        let card = stats
            .specialist
            .filter(|card| card.partner)
            .ok_or(PartnerRefusal::Silent)?;
        if wearer.transformed {
            return Err(PartnerRefusal::Silent);
        }
        if kind_of_card(card.partner_class).is_none_or(|kind| Some(kind) != wearer.attack) {
            return Err(PartnerRefusal::CantWear);
        }
        if wearer.card_cooldown > 0 {
            return Err(PartnerRefusal::Cooldown(wearer.card_cooldown));
        }
    }
    if !matches!(
        stats.kind,
        ItemKind::Weapon | ItemKind::Armor | ItemKind::Fashion | ItemKind::Specialist
    ) {
        return Err(PartnerRefusal::CantWear);
    }
    let level_fits = if stats.heroic {
        wearer.owner_hero_level >= stats.level && wearer.level >= gear.heroic_level
    } else {
        stats.level <= wearer.level
    };
    if !level_fits {
        return Err(PartnerRefusal::CantWear);
    }
    if matches!(slot, EquipSlot::MainWeapon | EquipSlot::Armor)
        && kind_of_classes(&stats.classes).is_none_or(|kind| Some(kind) != wearer.attack)
    {
        return Err(PartnerRefusal::CantWear);
    }
    Ok(part)
}

/// The partner of `player` named by `number` (its slot plus one), with what the rules read of it.
fn wearer(ctx: &Ctx<'_>, player: PlayerKey, number: u16) -> Option<(CompanionRef, PartnerWearer)> {
    let slot = u8::try_from(number.checked_sub(1)?).ok()?;
    let at = CompanionRef::partner(slot);
    let p = ctx.player(player)?;
    let record = p.companions()?.get(at)?;
    let view = ctx.view::<Reads>();
    let now = ctx.now();
    let card_cooldown = record
        .live
        .card_ready_at
        .map_or(0, |ready| ready.millis_since(now).div_ceil(1000));
    Some((
        at,
        PartnerWearer {
            level: record.level,
            attack: view.monster(record.vnum).and_then(|def| def.attack.kind),
            transformed: record.live.transformed,
            card_cooldown,
            owner_hero_level: p.levels.hero,
        },
    ))
}

/// Tells the player why its partner did not put the item on.
fn refuse(ctx: &mut Ctx<'_>, player: PlayerKey, refusal: PartnerRefusal) {
    match refusal {
        PartnerRefusal::Silent => {}
        PartnerRefusal::CantWear => messages::say(ctx, player, messages::PARTNER_CANT_WEAR),
        PartnerRefusal::Cooldown(seconds) => {
            messages::middle_text(ctx, player, &messages::partner_card_cooldown(seconds));
        }
    }
}

/// `wear <slot> <partner>` and `wear_pc <slot> <partner>`: the partner puts on the item of `place` (its owner's
/// equipment pocket, or the specialist pocket for a card); one it wore there goes to the freed pocket slot.
fn put_on(ctx: &mut Ctx<'_>, player: PlayerKey, number: u16, place: ItemPlace) -> Result<(), PacketError> {
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    p.location().ok_or(PacketError::NotNow)?;
    let item = p.items().get(place).ok_or(PacketError::NotNow)?;
    let vnum = item.vnum;
    let (at, wearer) = wearer(ctx, player, number).ok_or(PacketError::NotNow)?;
    let view = ctx.view::<Reads>();
    let stats = view.item(vnum).ok_or(PacketError::NotNow)?;
    let part = match check(&wearer, stats, view.companions(), vnum.get()) {
        Ok(part) => part,
        Err(refusal) => {
            refuse(ctx, player, refusal);
            return Err(PacketError::NotNow);
        }
    };
    let to = ItemPlace::Partner { mate: at.slot, part };
    let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
    items.move_item(place, to).map_err(|_| PacketError::NotNow)?;
    listing::send_slot(ctx, player, place);
    ctx.emit(Event::PartnerGearChanged { player, partner: at });
    Ok(())
}

/// `wear <slot> <partner>` with a partner's number (`wear` with 0 is the character's: [`crate::equip::wear`]).
///
/// # Errors
/// [`PacketError::NotNow`] for no such partner, a player on no map, an empty slot, and every refusal.
pub fn wear(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &Wear) -> Result<(), PacketError> {
    put_on(
        ctx,
        player,
        u16::from(packet.pet),
        ItemPlace::Pocket(Pocket::Equipment, packet.slot),
    )
}

/// `wear_pc <slot> <partner>`: the partner puts on the card of the specialist pocket's `slot`.
///
/// Source: reference server, the partner card wear handler (partner number 0 ignored).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `wear_pc`; [`PacketError::NotNow`] as [`wear`].
pub fn wear_card(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: WearCard = game_api::decode(line)?;
    if crate::messages::trading(ctx, player) || crate::messages::busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    put_on(
        ctx,
        player,
        u16::from(packet.pet),
        ItemPlace::Pocket(Pocket::Specialist, packet.slot),
    )
}

/// `remove <slot> <partner>`: the partner takes off the item of the part the client names by `slot` (its equipment
/// slot code), into the first free slot of its definition's pocket.
///
/// The card is not taken off while the partner is transformed ("You can't change Specialist Card now!" in the chat;
/// the reference server turns it back first: spec question), nor while its cooldown after turning back runs (its
/// message). A full pocket refuses as for the character.
///
/// Source: reference server, the partner take-off handler.
///
/// # Errors
/// [`PacketError::NotNow`] for no such partner, a slot code no part has, a player on no map, nothing worn there, a
/// refusal and a full pocket.
pub fn take_off(ctx: &mut Ctx<'_>, player: PlayerKey, packet: &TakeOff) -> Result<(), PacketError> {
    let slot = EquipSlot::from_code(packet.slot).ok_or(PacketError::NotNow)?;
    let part = PartnerPart::of_slot(slot)
        .filter(|part| part.slot() == slot)
        .ok_or(PacketError::NotNow)?;
    let (at, wearer) = wearer(ctx, player, packet.pet).ok_or(PacketError::NotNow)?;
    let place = ItemPlace::Partner { mate: at.slot, part };
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    p.location().ok_or(PacketError::NotNow)?;
    let item: &ItemInstance = p.items().get(place).ok_or(PacketError::NotNow)?;
    if part == PartnerPart::Specialist {
        if wearer.transformed {
            messages::say(ctx, player, messages::CARD_BLOCKED);
            return Err(PacketError::NotNow);
        }
        if wearer.card_cooldown > 0 {
            refuse(ctx, player, PartnerRefusal::Cooldown(wearer.card_cooldown));
            return Err(PacketError::NotNow);
        }
    }
    let pocket = ctx
        .view::<Reads>()
        .item_attributes(item.vnum)
        .map_or(Pocket::Equipment, |attributes| attributes.pocket);
    let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
    let Some(free) = items.first_free(pocket) else {
        messages::middle(ctx, player, messages::NO_ROOM);
        messages::say(ctx, player, messages::NO_ROOM);
        return Err(PacketError::NotNow);
    };
    let to = ItemPlace::Pocket(pocket, free);
    items.move_item(place, to).map_err(|_| PacketError::NotNow)?;
    listing::send_slot(ctx, player, to);
    ctx.emit(Event::PartnerGearChanged { player, partner: at });
    Ok(())
}
