//! What a character wears, as the client draws it: the items of `eq` and `in`, the upgrade and rarity marks, and the
//! equipment list of `equip`.
//!
//! Sources: reference server, the `eq` and `equip` packets, the equipment list and the upgrade-and-rarity
//! generators of the character packet extensions.

use std::borrow::Cow;

use ids::{CharacterId, Class, EquipSlot, Gender, HairColor, HairStyle, ItemVnum};
use proto::{DecodeError, DecodeErrorKind, Field, Nullable, Reader, Writer};
use proto_derive::Packet;

/// The items a character is drawn with, one per slot, `-1` for an empty slot: one field of 11 elements separated by
/// `.`.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct WornItems {
    /// The hat; `0` (not `-1`) when the character hides it.
    #[packet(as = u32)]
    pub hat: Nullable<ItemVnum>,
    /// The armour.
    #[packet(as = u32)]
    pub armor: Nullable<ItemVnum>,
    /// The main weapon.
    #[packet(as = u32)]
    pub main_weapon: Nullable<ItemVnum>,
    /// The secondary weapon.
    #[packet(as = u32)]
    pub secondary_weapon: Nullable<ItemVnum>,
    /// The mask.
    #[packet(as = u32)]
    pub mask: Nullable<ItemVnum>,
    /// The fairy.
    #[packet(as = u32)]
    pub fairy: Nullable<ItemVnum>,
    /// The costume, or its skin.
    #[packet(as = u32)]
    pub costume_suit: Nullable<ItemVnum>,
    /// The costume hat, or its skin; `0` when the character hides its hat.
    #[packet(as = u32)]
    pub costume_hat: Nullable<ItemVnum>,
    /// The weapon skin.
    #[packet(as = u32)]
    pub weapon_skin: Nullable<ItemVnum>,
    /// The wings costume.
    #[packet(as = u32)]
    pub wings: Nullable<ItemVnum>,
    /// The mini-pet.
    #[packet(as = u32)]
    pub mini_pet: Nullable<ItemVnum>,
}

impl WornItems {
    /// The items of what is worn in each slot (`worn` gives a slot's item, if any), in the client's order.
    #[must_use]
    pub fn from_worn(worn: impl Fn(EquipSlot) -> Option<ItemVnum>) -> Self {
        Self {
            hat: Nullable(worn(EquipSlot::Hat)),
            armor: Nullable(worn(EquipSlot::Armor)),
            main_weapon: Nullable(worn(EquipSlot::MainWeapon)),
            secondary_weapon: Nullable(worn(EquipSlot::SecondaryWeapon)),
            mask: Nullable(worn(EquipSlot::Mask)),
            fairy: Nullable(worn(EquipSlot::Fairy)),
            costume_suit: Nullable(worn(EquipSlot::CostumeSuit)),
            costume_hat: Nullable(worn(EquipSlot::CostumeHat)),
            weapon_skin: Nullable(worn(EquipSlot::WeaponSkin)),
            wings: Nullable(worn(EquipSlot::Wings)),
            mini_pet: Nullable(worn(EquipSlot::MiniPet)),
        }
    }
}

/// An item's upgrade and rarity in one field: the upgrade's digits, then the rarity's (`57` for upgrade 5, rarity 7;
/// `5-2` for upgrade 5, rarity −2). Written without the upgrade when it is `0` (`7`, `-2`); see
/// [`PaddedUpgradeRarity`] for `eq`'s form, which always writes it.
///
/// The client reads the field as one number, so this is `upgrade × 10 + rarity` for a rarity of `0..=9`. The text is
/// only unambiguous for one-digit rarities, so the rarity is kept within `-9..=9`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct UpgradeRarity {
    upgrade: u8,
    rarity: i8,
}

impl UpgradeRarity {
    /// No item, or an item without upgrade and rarity: `0`.
    pub const NONE: Self = Self { upgrade: 0, rarity: 0 };

    /// The marks of an item, or `None` when the rarity is outside `-9..=9`.
    #[must_use]
    pub const fn new(upgrade: u8, rarity: i8) -> Option<Self> {
        if rarity < -9 || rarity > 9 {
            return None;
        }
        Some(Self { upgrade, rarity })
    }

    /// The upgrade.
    #[must_use]
    pub const fn upgrade(self) -> u8 {
        self.upgrade
    }

    /// The rarity.
    #[must_use]
    pub const fn rarity(self) -> i8 {
        self.rarity
    }

    fn write(self, w: &mut Writer<'_>, always_upgrade: bool) {
        if always_upgrade || self.upgrade != 0 {
            self.upgrade.encode(w);
        }
        self.rarity.encode(w);
    }

    /// Reads either form: a leading `-` is the rarity's sign (no upgrade); another `-` starts the rarity; otherwise
    /// the last digit is the rarity and the digits before it, if any, the upgrade.
    fn parse(token: &str) -> Result<Self, DecodeError> {
        let invalid = DecodeError::new(DecodeErrorKind::InvalidNumber);
        let split = match token.get(1..).and_then(|tail| tail.find('-')) {
            Some(at) => at + 1,
            None if token.starts_with('-') => 0,
            None => token.len().checked_sub(1).ok_or(invalid)?,
        };
        let (upgrade, rarity) = (token.get(..split), token.get(split..));
        let (upgrade, rarity) = upgrade.zip(rarity).ok_or(invalid)?;
        let upgrade = if upgrade.is_empty() { 0 } else { digits(upgrade)? };
        let rarity = match rarity.strip_prefix('-') {
            Some(magnitude) => -digits::<i8>(magnitude)?,
            None => digits(rarity)?,
        };
        Self::new(upgrade, rarity).ok_or(invalid)
    }
}

/// A decimal number of ASCII digits only (no sign), within its type.
fn digits<T: TryFrom<u16>>(text: &str) -> Result<T, DecodeError> {
    let invalid = DecodeError::new(DecodeErrorKind::InvalidNumber);
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) || text.len() > 3 {
        return Err(invalid);
    }
    let value = text
        .bytes()
        .fold(0_u16, |value, digit| value * 10 + u16::from(digit - b'0'));
    T::try_from(value).map_err(|_| invalid)
}

/// The upgrade-less form of `in` and `equip`.
impl Field<'_> for UpgradeRarity {
    fn encode(&self, w: &mut Writer<'_>) {
        self.write(w, false);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Self::parse(r.token()?)
    }
}

/// [`UpgradeRarity`] in `eq`'s form: the upgrade always written (`00` for none, `07` for rarity 7 without upgrade).
/// The client reads the same number from either form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PaddedUpgradeRarity(pub UpgradeRarity);

impl Field<'_> for PaddedUpgradeRarity {
    fn encode(&self, w: &mut Writer<'_>) {
        self.0.write(w, true);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        UpgradeRarity::parse(r.token()?).map(Self)
    }
}

/// `eq`, server to client: how a character looks, the player's own in the map-join.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "eq")]
pub struct Appearance {
    /// The character.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// `0` for a player, `2` for a game master, `6` for an invisible game master.
    pub gm_mode: u8,
    /// The character's gender.
    #[packet(as = u8)]
    pub gender: Gender,
    /// The character's hair style.
    #[packet(as = u8)]
    pub hair_style: HairStyle,
    /// The hair colour drawn: the character's, or the design of a dyeable hat it wears.
    #[packet(as = u8)]
    pub hair_color: HairColor,
    /// The character's class.
    #[packet(as = u8)]
    pub class: Class,
    /// What it wears.
    pub worn: WornItems,
    /// The main weapon's marks, `00` without one.
    pub main_weapon: PaddedUpgradeRarity,
    /// The armour's marks, `00` without one.
    pub armor: PaddedUpgradeRarity,
}

/// `equip`, server to client: the equipment window's items.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "equip")]
pub struct EquippedItems<'a> {
    /// The main weapon's marks, `0` without one.
    pub main_weapon: UpgradeRarity,
    /// The armour's marks, `0` without one.
    pub armor: UpgradeRarity,
    /// The items worn; absent when there is none (the line then ends after the armour).
    #[packet(rest)]
    pub items: Option<EquipmentList<'a>>,
}

/// The items of [`EquippedItems`], separated by spaces. Never empty on a line: an empty list is written as the
/// absent field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentList<'a>(pub Cow<'a, [EquippedItem]>);

impl<'a> Field<'a> for EquipmentList<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, item) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            item.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut items = Vec::new();
        while !r.is_at_end() {
            items.push(EquippedItem::decode(r)?);
        }
        Ok(Self(Cow::Owned(items)))
    }
}

/// One item of `equip`: `<slot>.<item>.<rarity>.<upgrade>.0.<rune upgrade>`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct EquippedItem {
    /// The equipment slot it is worn in (reference server: equipment type enum).
    pub slot: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// Its rarity.
    pub rarity: i8,
    /// Its upgrade, or its design for a dyeable item.
    pub upgrade: u16,
    /// Always `0`; meaning unknown.
    pub unknown_4: i32,
    /// The upgrade of its carved runes.
    pub rune_upgrade: u8,
}

/// `pairy`, server to client: the fairy a character shows (to its map when it changes, to itself on a map join).
///
/// Source: reference server, fairy packet (`pairy 1 <character> 0 0 0 0` without a fairy; with one, `4`, the
/// character's element, the fairy's element rate and its look).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pairy")]
pub struct FairyLook {
    /// The entity kind: `1`, a player.
    pub kind: u8,
    /// The character.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// `4` with a fairy, `0` without.
    pub fairy: u8,
    /// The element it shows (`0` neutral, `1` fire, `2` water, `3` light, `4` shadow).
    pub element: u8,
    /// The fairy's element rate.
    pub rate: u16,
    /// The fairy's look.
    pub morph: u16,
}
