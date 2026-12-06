//! The codes of items: the pocket an item goes to, the slot it is worn in, its kind and its rarity. The codes are the
//! client's (packets carry them, the database stores them); the names are those the content files write
//! (`docs/spec/content/format.md`, `[[item]]`).

use crate::appearance::UnknownCode;

/// A closed list of game codes, each with its name in content files.
macro_rules! codes {
    (
        $(#[$doc:meta])*
        $name:ident { $($(#[$vdoc:meta])* $variant:ident = $code:literal, $text:literal;)* }
    ) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($(#[$vdoc])* $variant,)*
        }

        impl $name {
            /// Every value, in code order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// The game's code.
            #[must_use]
            pub const fn code(self) -> u8 {
                match self {
                    $(Self::$variant => $code,)*
                }
            }

            /// The value of a game code.
            #[must_use]
            pub const fn from_code(code: u8) -> Option<Self> {
                match code {
                    $($code => Some(Self::$variant),)*
                    _ => None,
                }
            }

            /// Its name in content files (`snake_case`).
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            /// The value of a name in content files.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($text => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }

        impl From<$name> for u8 {
            fn from(value: $name) -> Self {
                value.code()
            }
        }

        impl TryFrom<u8> for $name {
            type Error = UnknownCode;

            fn try_from(code: u8) -> Result<Self, Self::Error> {
                Self::from_code(code).ok_or(UnknownCode(code))
            }
        }
    };
}

codes!(
    /// The pocket of the inventory an item goes to. Source: reference server, inventory type enum (its `200`, "worn",
    /// is a database marker of its own, not a client code: worn items are [`EquipSlot`]s).
    Pocket {
        /// `0`: weapons, armour, jewellery, fairies.
        Equipment = 0, "equipment";
        /// `1`: potions, food, scrolls, boxes.
        Main = 1, "main";
        /// `2`: materials and quest items.
        Etc = 2, "etc";
        /// `3`: miniland objects.
        Miniland = 3, "miniland";
        /// `6`: specialist cards.
        Specialist = 6, "specialist";
        /// `7`: costumes.
        Costume = 7, "costume";
    }
);

codes!(
    /// The 18 slots a character wears items in. Source: reference server, equipment type enum (the client's slot
    /// numbers in `equip`, `eq` and `wear`).
    EquipSlot {
        /// `0`.
        MainWeapon = 0, "main_weapon";
        /// `1`.
        Armor = 1, "armor";
        /// `2`.
        Hat = 2, "hat";
        /// `3`.
        Gloves = 3, "gloves";
        /// `4`.
        Boots = 4, "boots";
        /// `5`.
        SecondaryWeapon = 5, "secondary_weapon";
        /// `6`.
        Necklace = 6, "necklace";
        /// `7`.
        Ring = 7, "ring";
        /// `8`.
        Bracelet = 8, "bracelet";
        /// `9`.
        Mask = 9, "mask";
        /// `10`.
        Fairy = 10, "fairy";
        /// `11`.
        Amulet = 11, "amulet";
        /// `12`: the specialist card.
        Specialist = 12, "specialist";
        /// `13`.
        CostumeSuit = 13, "costume_suit";
        /// `14`.
        CostumeHat = 14, "costume_hat";
        /// `15`.
        WeaponSkin = 15, "weapon_skin";
        /// `16`.
        Wings = 16, "wings";
        /// `17`.
        MiniPet = 17, "mini_pet";
    }
);

impl EquipSlot {
    /// How many slots.
    pub const COUNT: usize = 18;
}

codes!(
    /// The five places a partner wears an item in (`docs/spec/companions/entities.md` §5, D118). The codes are ours
    /// (the database's: `items.place` is `200 + partner slot × 8 + code`); the client names a partner's places by
    /// [`EquipSlot`] ([`PartnerPart::slot`]). Source: reference server, partner equipment (weapon, armour, gloves,
    /// boots and the specialist card; a secondary weapon is worn as the weapon).
    PartnerPart {
        /// `0`: the weapon (main or secondary).
        Weapon = 0, "weapon";
        /// `1`.
        Armor = 1, "armor";
        /// `2`.
        Gloves = 2, "gloves";
        /// `3`.
        Boots = 3, "boots";
        /// `4`: the partner's specialist card.
        Specialist = 4, "specialist";
    }
);

impl PartnerPart {
    /// How many parts.
    pub const COUNT: usize = 5;

    /// The equipment slot the client names it by.
    #[must_use]
    pub const fn slot(self) -> EquipSlot {
        match self {
            Self::Weapon => EquipSlot::MainWeapon,
            Self::Armor => EquipSlot::Armor,
            Self::Gloves => EquipSlot::Gloves,
            Self::Boots => EquipSlot::Boots,
            Self::Specialist => EquipSlot::Specialist,
        }
    }

    /// The part an item of `slot` is worn in by a partner (a secondary weapon as the weapon); none for a slot a
    /// partner has not.
    ///
    /// Source: reference server, partner equipment (its secondary weapon is stored as the main weapon).
    #[must_use]
    pub const fn of_slot(slot: EquipSlot) -> Option<Self> {
        match slot {
            EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon => Some(Self::Weapon),
            EquipSlot::Armor => Some(Self::Armor),
            EquipSlot::Gloves => Some(Self::Gloves),
            EquipSlot::Boots => Some(Self::Boots),
            EquipSlot::Specialist => Some(Self::Specialist),
            _ => None,
        }
    }
}

codes!(
    /// What an item is. The code is the client's pocket number followed by its item type in `Item.dat` (pocket 1,
    /// type 4 is `14`, special). Source: reference server, item type enum and its item file reader.
    ItemKind {
        /// `0`.
        Weapon = 0, "weapon";
        /// `1`.
        Armor = 1, "armor";
        /// `2`: hats, gloves, boots, masks, costumes, wings, weapon skins.
        Fashion = 2, "fashion";
        /// `3`: necklaces, rings, bracelets, amulets, fairies, mini pets.
        Jewelry = 3, "jewelry";
        /// `4`: specialist cards (and partner specialist cards).
        Specialist = 4, "specialist";
        /// `5`: boxes (mates, raid boxes, fairy boosters).
        Box = 5, "box";
        /// `6`: shells.
        Shell = 6, "shell";
        /// `10`.
        Main = 10, "main";
        /// `11`: upgrade materials and scrolls.
        Upgrade = 11, "upgrade";
        /// `12`.
        Production = 12, "production";
        /// `13`.
        Map = 13, "map";
        /// `14`.
        Special = 14, "special";
        /// `15`.
        Potion = 15, "potion";
        /// `16`.
        Event = 16, "event";
        /// `17`.
        Title = 17, "title";
        /// `18`.
        Quest1 = 18, "quest1";
        /// `20`.
        Sell = 20, "sell";
        /// `21`.
        Food = 21, "food";
        /// `22`.
        Snack = 22, "snack";
        /// `23`.
        Fish = 23, "fish";
        /// `24`.
        Magical = 24, "magical";
        /// `25`.
        Material = 25, "material";
        /// `26`: items for pets and partners.
        PetPartnerItem = 26, "pet_partner_item";
        /// `27`.
        Ammo = 27, "ammo";
        /// `28`.
        Quest2 = 28, "quest2";
        /// `30`.
        House = 30, "house";
        /// `31`.
        Terrace = 31, "terrace";
        /// `32`.
        Minigame = 32, "minigame";
        /// `33`.
        Garden = 33, "garden";
        /// `34`.
        MinilandTheme = 34, "miniland_theme";
    }
);

impl ItemKind {
    /// Whether a character can wear an item of this kind: weapons, armour, fashion, jewellery and specialist cards
    /// (`docs/plan/phase-4.md`, equip rules; reference server, its wear handler).
    #[must_use]
    pub const fn is_wearable(self) -> bool {
        matches!(
            self,
            Self::Weapon | Self::Armor | Self::Fashion | Self::Jewelry | Self::Specialist
        )
    }

    /// The slots an item of this kind may be worn in; none for a kind that is not worn.
    #[must_use]
    pub const fn slots(self) -> &'static [EquipSlot] {
        use EquipSlot as S;
        match self {
            Self::Weapon => &[S::MainWeapon, S::SecondaryWeapon],
            Self::Armor => &[S::Armor],
            Self::Fashion => &[
                S::Hat,
                S::Gloves,
                S::Boots,
                S::Mask,
                S::CostumeSuit,
                S::CostumeHat,
                S::WeaponSkin,
                S::Wings,
            ],
            Self::Jewelry => &[S::Necklace, S::Ring, S::Bracelet, S::Amulet, S::Fairy, S::MiniPet],
            Self::Specialist => &[S::Specialist],
            _ => &[],
        }
    }
}

/// An item instance's rarity, from −2 (damaged) to 8. Source: reference server, item instance rarity (a signed byte
/// its rarity rolls keep in this range).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rarity(i8);

impl Rarity {
    /// The lowest rarity.
    pub const MIN: Self = Self(-2);
    /// The ordinary rarity.
    pub const NORMAL: Self = Self(0);
    /// The highest rarity.
    pub const MAX: Self = Self(8);

    /// The rarity of a value, or none outside −2..=8.
    #[must_use]
    pub const fn new(value: i8) -> Option<Self> {
        if value >= Self::MIN.0 && value <= Self::MAX.0 {
            Some(Self(value))
        } else {
            None
        }
    }

    /// Its value.
    #[must_use]
    pub const fn get(self) -> i8 {
        self.0
    }
}

impl TryFrom<i8> for Rarity {
    type Error = i8;

    fn try_from(value: i8) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(value)
    }
}

impl From<Rarity> for i8 {
    fn from(rarity: Rarity) -> Self {
        rarity.0
    }
}
