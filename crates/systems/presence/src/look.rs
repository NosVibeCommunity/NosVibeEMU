//! How a character looks from what it wears (`docs/spec/world/entry.md` §2, `docs/spec/items/packets.md` §2): the
//! worn items and marks of `eq` and `in`, and its fairy (`pairy`, and the fairy fields of `in`). Shown to the map
//! when it changes ([`Event::Equipped`], [`Event::TakenOff`], which the inventory system emits).
//!
//! Only item numbers are read from the inventory; the fairy's element and look are its definition's, read at use. An
//! inert item (its definition removed) is drawn by its number (the client has its own item files); an inert fairy
//! shows no element, rate or look.

use crate::Reads;
use crate::visibility::is_seen;
use content::View;
use game_api::items::Inventory;
use game_api::{Audience, Ctx, Event, Player, PlayerKey};
use ids::EquipSlot;
use packets::world::{Appearance, FairyLook, PaddedUpgradeRarity, UpgradeRarity, WornItems};

/// What `in` and `pairy` show of a fairy: `4` when one is worn.
///
/// Source: reference server, fairy packet and player `in` (fairy flag `4`).
pub const FAIRY_FLAG: u8 = 4;

/// The fairy a character shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fairy {
    /// [`FAIRY_FLAG`] with a fairy, `0` without.
    pub flag: u8,
    /// Its element (the client's code).
    pub element: u8,
    /// Its element rate: the definition's and the instance's.
    pub rate: u16,
    /// Its look.
    pub morph: u16,
}

/// The items a character is drawn with, by slot, `-1` for an empty one.
///
/// Source: reference server, the equipment list of `eq` and `in` (hat, armour, main weapon, secondary weapon, mask,
/// fairy, costume suit, costume hat, weapon skin, wings, mini-pet). The hat hidden and a costume's skin are not kept
/// yet: open questions of `docs/spec/items/packets.md`.
#[must_use]
pub fn worn_items(items: &Inventory) -> WornItems {
    WornItems::from_worn(|slot| items.worn_in(slot).map(|item| item.vnum))
}

/// The upgrade and rarity marks of a worn slot, none when empty.
#[must_use]
pub fn marks(items: &Inventory, slot: EquipSlot) -> UpgradeRarity {
    items
        .worn_in(slot)
        .and_then(|item| UpgradeRarity::new(item.upgrade, item.rarity.get()))
        .unwrap_or(UpgradeRarity::NONE)
}

/// The fairy a character wears, as its definition and instance give it.
///
/// Source: reference server, fairy packet (the character's element, which is its fairy's without a specialist card;
/// the fairy's element rate and look).
#[must_use]
pub fn fairy(view: View<'_, Reads>, items: &Inventory) -> Fairy {
    let Some(item) = items.worn_in(EquipSlot::Fairy) else {
        return Fairy::default();
    };
    let extra = item.lines.as_deref().and_then(|lines| lines.fairy_rate).unwrap_or(0);
    let element = view.item(item.vnum).and_then(|stats| stats.element);
    // The content's morph is signed (some items store -1); a fairy's look is never negative: none then.
    let morph = view
        .item_attributes(item.vnum)
        .map_or(0, |attributes| u16::try_from(attributes.morph).unwrap_or(0));
    Fairy {
        flag: FAIRY_FLAG,
        element: element.map_or(0, |element| element.element as u8),
        rate: element.map_or(0, |element| element.rate.saturating_add(extra)),
        morph: if element.is_some() { morph } else { 0 },
    }
}

/// `eq`: how a player looks; `gm_mode` `2` for a game master, `6` for an invisible one.
///
/// Source: reference server, `eq` generation.
#[must_use]
pub fn appearance(player: &Player) -> Appearance {
    let gm_mode = match (player.role().is_game_master(), player.flags.invisible) {
        (false, _) => 0,
        (true, false) => 2,
        (true, true) => 6,
    };
    let items = player.items();
    Appearance {
        character: player.character(),
        gm_mode,
        gender: player.appearance.gender,
        hair_style: player.appearance.hair_style,
        hair_color: player.appearance.hair_color,
        class: player.appearance.class,
        worn: worn_items(items),
        main_weapon: PaddedUpgradeRarity(marks(items, EquipSlot::MainWeapon)),
        armor: PaddedUpgradeRarity(marks(items, EquipSlot::Armor)),
    }
}

/// `pairy` of a player.
#[must_use]
pub fn fairy_look(view: View<'_, Reads>, player: &Player) -> FairyLook {
    let fairy = fairy(view, player.items());
    FairyLook {
        kind: 1,
        character: player.character(),
        fairy: fairy.flag,
        element: fairy.element,
        rate: fairy.rate,
        morph: fairy.morph,
    }
}

/// Map join slot "equipment look": the joiner's `eq`.
pub fn send_look(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(packet) = ctx.player(player).map(appearance) else {
        return;
    };
    ctx.send(player, &packet);
}

/// Map join slot "fairy": the joiner's `pairy`, with or without a fairy.
///
/// Source: reference server, map join (its fairy refresh, sent on every join).
pub fn send_fairy(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let Some(packet) = ctx.player(player).map(|p| fairy_look(view, p)) else {
        return;
    };
    ctx.send(player, &packet);
}

/// On [`Event::Equipped`] and [`Event::TakenOff`]: the player's new `eq` to its map (and the linked map), and its
/// `pairy` when the fairy changed; to the player alone when the others do not see it (an invisible game master).
///
/// Source: reference server, equip and take-off handlers (`eq` to the map; the fairy packet to the map).
pub fn show_change(ctx: &mut Ctx<'_>, event: &Event) {
    let (Event::Equipped { player, slot } | Event::TakenOff { player, slot }) = *event else {
        return;
    };
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let audience = match p.instance() {
        Some(instance) if is_seen(p) => Audience::Map(instance),
        _ => Audience::Player(player),
    };
    let look = appearance(p);
    let fairy = (slot == EquipSlot::Fairy).then(|| fairy_look(view, p));
    ctx.broadcast(audience, &look);
    if let Some(fairy) = fairy {
        ctx.broadcast(audience, &fairy);
    }
}
