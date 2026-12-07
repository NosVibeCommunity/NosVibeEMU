//! Wearing and taking off: `wear` and `remove` (`docs/spec/items/equipment.md`).
//!
//! The rules are one pure function, [`check`], ported from the reference server's equip handler (each rule a test);
//! the handlers read the player and the definition, apply the move (`game_api::items::Inventory`), send what the
//! client redraws and emit the event the stats system and presence follow.

use crate::{Reads, listing, messages};
use content::{ItemAttributes, ItemStats, Sex, Specialist, View};
use game_api::items::{ItemEvent, ItemEventKind, ItemInstance, ItemPlace, MoveError};
use game_api::{Ctx, Event, PacketError, Player, PlayerKey};
use ids::{CharacterId, Class, EquipSlot, Gender, ItemKind, Pocket};
use packets::items::{TakeOff, Wear};

/// What the rules need to know of the wearer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wearer {
    /// The character.
    pub character: CharacterId,
    /// Its class.
    pub class: Class,
    /// Its gender.
    pub gender: Gender,
    /// Its level.
    pub level: u8,
    /// Its job level.
    pub job_level: u8,
    /// Its hero level.
    pub hero_level: u8,
    /// The card it is transformed with (D113: its element and the fairy elements it accepts); `None` untransformed.
    pub transformed: Option<Specialist>,
}

impl Wearer {
    /// The wearer a player is, its transformation's card element read from `view`.
    #[must_use]
    pub fn of(player: &Player, view: View<'_, Reads>) -> Self {
        let transformed = player
            .specialist
            .as_deref()
            .map(|t| view.item(t.vnum).and_then(|stats| stats.specialist).unwrap_or_default());
        Self {
            character: player.character(),
            class: player.appearance.class,
            gender: player.appearance.gender,
            level: player.levels.level,
            job_level: player.levels.job,
            hero_level: player.levels.hero,
            transformed,
        }
    }
}

/// Why a `wear` does not put the item on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Refused without a word: not something worn, a partner's specialist card (a partner's own: `wear_pc`), a
    /// specialist card while transformed, or an answer to the bind question for an item already bound.
    Silent,
    /// A fairy whose element does not fit the card the wearer is transformed with (D113).
    FairyElement,
    /// "You can't wear this item.": an inert item, the level, the sex, the class, or bound to another character.
    CantWear,
    /// A destroyed specialist card (`specialist.destroyed`, D138: not the reference's rarity −2).
    CardDestroyed,
    /// The job level is too low.
    LowJob,
    /// The item binds when worn: the player is asked first, and `wear <slot> 0 1` answers.
    AskBind,
}

/// What a `wear` the rules allow does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowed {
    /// The slot it goes to (the definition's).
    pub slot: EquipSlot,
    /// Whether it gets bound to the wearer now.
    pub bind: bool,
}

/// The slots whose items ask before they bind when timed. Source: reference server, equip handler (costume hat,
/// costume suit, weapon skin).
const ASK_WHEN_TIMED: [EquipSlot; 3] = [EquipSlot::CostumeHat, EquipSlot::CostumeSuit, EquipSlot::WeaponSkin];

/// The slots whose heroic items of rarity 1 and above ask before they bind. Source: reference server, equip handler
/// (main weapon, armour, secondary weapon).
const ASK_WHEN_HEROIC: [EquipSlot; 3] = [EquipSlot::MainWeapon, EquipSlot::Armor, EquipSlot::SecondaryWeapon];

/// The element rates of the fairies that bind when worn (without asking). Source: reference server, equip handler.
const BINDING_FAIRY_RATES: [u16; 2] = [70, 80];

/// The rules of `wear` for `item` (its definition's stats and attributes, `None` when it was removed), in the reference
/// server's order:
///
/// 1. an inert item (its definition removed) is refused (ours: D67);
/// 2. an item that is not worn is refused silently; so is a partner's specialist card, and a specialist card while
///    transformed; a destroyed specialist card (`specialist.destroyed`, D138) is refused with its message;
/// 3. the level (the hero level for a heroic item) must reach the item's, and the sex must fit;
/// 4. the class must be one of the item's, except for jewellery, gloves and boots;
///    while transformed, a fairy must fit the card's element (`content::Specialist::accepts_fairy`, D113);
/// 5. an item bound to another character is refused (the reference server checks it for weapons and armour; ours for
///    every item: a bound item never changes owner, so this is a guard);
/// 6. the job level must reach the item's;
/// 7. an answer to the bind question for an item already bound is ignored;
/// 8. a mini-pet not bound asks, then binds;
/// 9. an item that binds when worn binds: timed costumes, costume hats and weapon skins and heroic weapons and armour
///    of rarity 1 and above ask first (`bind` is the answer); timed jewellery and fairies of 70 or 80 % bind without
///    asking.
///
/// # Errors
/// The [`Refusal`].
pub fn check(
    wearer: &Wearer,
    item: &ItemInstance,
    definition: Option<(&ItemStats, &ItemAttributes)>,
    bind: bool,
) -> Result<Allowed, Refusal> {
    let (stats, attributes) = definition.ok_or(Refusal::CantWear)?;
    let slot = stats.slot.filter(|_| stats.kind.is_wearable()).ok_or(Refusal::Silent)?;
    if stats.kind == ItemKind::Specialist {
        if stats.specialist.is_some_and(|card| card.partner) || wearer.transformed.is_some() {
            return Err(Refusal::Silent);
        }
        if item.specialist().destroyed {
            return Err(Refusal::CardDestroyed);
        }
    }
    let level = if stats.heroic { wearer.hero_level } else { wearer.level };
    if stats.level > level || !sex_fits(stats.sex, wearer.gender) {
        return Err(Refusal::CantWear);
    }
    let class_free = stats.kind == ItemKind::Jewelry || matches!(slot, EquipSlot::Gloves | EquipSlot::Boots);
    if !class_free && !stats.classes.contains(&wearer.class) {
        return Err(Refusal::CantWear);
    }
    if slot == EquipSlot::Fairy
        && let Some(card) = wearer.transformed
        && let Some(fairy) = stats.element
        && !card.accepts_fairy(fairy.element)
    {
        return Err(Refusal::FairyElement);
    }
    if item.bound.is_some_and(|owner| owner != wearer.character) {
        return Err(Refusal::CantWear);
    }
    if wearer.job_level < stats.job_level {
        return Err(Refusal::LowJob);
    }
    let bound = item.bound.is_some();
    if bound && bind {
        return Err(Refusal::Silent);
    }
    if slot == EquipSlot::MiniPet && !bound {
        return if bind {
            Ok(Allowed { slot, bind: true })
        } else {
            Err(Refusal::AskBind)
        };
    }
    let timed = attributes.duration.is_some();
    let heroic_rare = stats.heroic && item.rarity.get() >= 1;
    let binding_fairy = slot == EquipSlot::Fairy
        && stats
            .element
            .is_some_and(|element| BINDING_FAIRY_RATES.contains(&element.max_rate));
    let binds = !bound
        && ((timed && (ASK_WHEN_TIMED.contains(&slot) || stats.kind == ItemKind::Jewelry))
            || (ASK_WHEN_HEROIC.contains(&slot) && heroic_rare)
            || binding_fairy);
    if binds && !bind && (ASK_WHEN_TIMED.contains(&slot) || ASK_WHEN_HEROIC.contains(&slot)) {
        return Err(Refusal::AskBind);
    }
    Ok(Allowed { slot, bind: binds })
}

/// Whether an item for `sex` may be worn by `gender` (any when the item names none).
const fn sex_fits(sex: Option<Sex>, gender: Gender) -> bool {
    match sex {
        None => true,
        Some(Sex::Male) => matches!(gender, Gender::Male),
        Some(Sex::Female) => matches!(gender, Gender::Female),
    }
}

/// `wear <slot> <pet> [bind]`: put on the item of the equipment pocket's `slot` (`docs/spec/items/equipment.md` §2).
///
/// A refusal is answered as [`check`] says ([`Refusal`]); the bind question is `qna` whose Yes sends
/// `wear <slot> 0 1`. Worn: the item goes to its definition's slot, one worn there goes to the freed pocket slot;
/// the client gets that slot's `ivn` (emptied, or the item taken off) and `equip`, and [`Event::Equipped`] is
/// emitted (presence shows the map the new look; the stats system recomputes).
///
/// Source: reference server, `wear` handler and equip handler (`ivn` emptied before `equip`, the item taken off
/// after it).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `wear`; [`PacketError::NotNow`] for a player on no map, an empty
/// slot, and every refusal. A partner's number (`pet` ≠ 0) is a partner's `wear` ([`crate::partner::wear`]).
pub fn wear(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: Wear = game_api::decode(line)?;
    if packet.pet != 0 {
        if messages::trading(ctx, player) || messages::busy(ctx, player) {
            return Err(PacketError::NotNow);
        }
        return crate::partner::wear(ctx, player, &packet);
    }
    wear_from(ctx, player, Pocket::Equipment, packet.slot, packet.bind == Some(true))
}

/// Wears the item of `pocket`'s `slot` (`wear` from the equipment pocket; `u_i` of a specialist card or a costume
/// from its own pocket, D134): [`check`] decides; an item worn there goes to the freed slot of `pocket`. `bind` is the
/// answer to the bind question, which `wear <slot> 0 1` answers for the equipment pocket and `u_i 1 <character>
/// <pocket> <slot> 1` for the others (the reference answers `wear` there too, which names the equipment pocket's
/// slot: not copied).
///
/// # Errors
/// [`PacketError::NotNow`] for a player on no map, an empty slot, and every refusal.
pub fn wear_from(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    pocket: Pocket,
    slot: u8,
    bind: bool,
) -> Result<(), PacketError> {
    let place = ItemPlace::Pocket(pocket, slot);
    if messages::trading(ctx, player) || messages::busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    p.location().ok_or(PacketError::NotNow)?;
    let item = p.items().get(place).ok_or(PacketError::NotNow)?;
    let definition = view.item(item.vnum).zip(view.item_attributes(item.vnum));
    let allowed = match check(&Wearer::of(p, view), item, definition, bind) {
        Ok(allowed) => allowed,
        Err(refusal) => {
            refuse(ctx, player, pocket, slot, refusal);
            return match refusal {
                Refusal::AskBind => Ok(()),
                _ => Err(PacketError::NotNow),
            };
        }
    };
    let character = p.character();
    let swapped = p.items().worn_in(allowed.slot).is_some();
    let now = ctx.now();
    let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
    items
        .move_item(place, ItemPlace::Worn(allowed.slot))
        .map_err(|_| PacketError::NotNow)?;
    if allowed.bind
        && let Some(worn) = items.get_mut(ItemPlace::Worn(allowed.slot))
    {
        worn.bound = Some(character);
        let event = ItemEvent {
            at: now,
            kind: ItemEventKind::Changed,
            item: Some(worn.id),
            vnum: worn.vnum,
            amount: worn.amount,
            source: "client wear".into(),
            detail: Some(format!("{{\"bound\":{}}}", character.get()).into()),
        };
        items.log(event);
    }
    if !swapped {
        listing::send_slot(ctx, player, place);
    }
    listing::send_equipment(ctx, player);
    if swapped {
        listing::send_slot(ctx, player, place);
    }
    ctx.emit(Event::Equipped {
        player,
        slot: allowed.slot,
    });
    Ok(())
}

/// Tells the player why its `wear` was refused.
fn refuse(ctx: &mut Ctx<'_>, player: PlayerKey, pocket: Pocket, slot: u8, refusal: Refusal) {
    match refusal {
        Refusal::Silent => {}
        Refusal::CantWear => messages::say(ctx, player, messages::CANT_WEAR),
        Refusal::CardDestroyed => messages::middle(ctx, player, messages::CARD_DESTROYED),
        Refusal::FairyElement => messages::middle(ctx, player, messages::FAIRY_ELEMENT),
        Refusal::LowJob => messages::say(ctx, player, messages::LOW_JOB),
        Refusal::AskBind if pocket == Pocket::Equipment => {
            messages::ask(ctx, player, "wear", &[i64::from(slot), 0, 1], messages::ASK_BIND);
        }
        Refusal::AskBind => {
            let character = ctx
                .player(player)
                .map_or(0, |p| i64::try_from(p.character().get()).unwrap_or(0));
            let answer = [1, character, i64::from(pocket.code()), i64::from(slot), 1];
            messages::ask(ctx, player, "u_i", &answer, messages::ASK_BIND);
        }
    }
}

/// `remove <slot> <pet>`: take off the item of a worn slot, into the first free slot of its definition's pocket (the
/// equipment pocket for an inert item) (`docs/spec/items/equipment.md` §3).
///
/// A full pocket refuses, with "Not enough space in inventory!" in the middle of the screen and in the chat. Taken
/// off: the client gets `equip` and the pocket slot's `ivn`, and [`Event::TakenOff`] is emitted.
///
/// The specialist card is not taken off while transformed: "You can't change Specialist Card now!" in the chat (D107;
/// the reference server turns the player back first, `docs/spec/specialists/transformation.md` question 4).
///
/// Source: reference server, `remove` handler and take-off handler (the room check, then `equip`, then the item's
/// `ivn`).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `remove`; [`PacketError::NotNow`] for a slot code no slot has, a
/// player on no map, nothing worn there, and a full pocket. A partner's number (`pet` ≠ 0) is a partner's `remove`
/// ([`crate::partner::take_off`]).
pub fn take_off(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: TakeOff = game_api::decode(line)?;
    if messages::busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    if packet.pet != 0 {
        return crate::partner::take_off(ctx, player, &packet);
    }
    let slot = EquipSlot::from_code(packet.slot).ok_or(PacketError::NotNow)?;
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    p.location().ok_or(PacketError::NotNow)?;
    let item = p.items().worn_in(slot).ok_or(PacketError::NotNow)?;
    if slot == EquipSlot::Specialist && p.specialist.is_some() {
        messages::say(ctx, player, messages::CARD_BLOCKED);
        return Err(PacketError::NotNow);
    }
    let pocket = view
        .item_attributes(item.vnum)
        .map_or(Pocket::Equipment, |attributes| attributes.pocket);
    let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
    match items.take_off(slot, pocket) {
        Ok(free) => {
            listing::send_equipment(ctx, player);
            listing::send_slot(ctx, player, ItemPlace::Pocket(pocket, free));
            ctx.emit(Event::TakenOff { player, slot });
            Ok(())
        }
        Err(MoveError::Full) => {
            messages::middle(ctx, player, messages::NO_ROOM);
            messages::say(ctx, player, messages::NO_ROOM);
            Err(PacketError::NotNow)
        }
        Err(_) => Err(PacketError::NotNow),
    }
}
