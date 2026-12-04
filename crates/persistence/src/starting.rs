//! [`StartingValues`]: what a new character starts with.
//!
//! These are content data (plan §7): they belong in the content repository and will be loaded from there with the
//! rest of the game data (the starting items: `world.toml`'s `start.items`, D77, which the content does not have yet).
//! Until then they are this typed struct, with the defaults below in code (`docs/spec/characters/data.md`, "Starting
//! values", open question 1).

use crate::character::{CharacterExtra, CharacterOptions, CharacterStats, Position};
use crate::item::{ItemPlace, ItemValues, NewItem};
use ids::{Class, EquipSlot, ItemVnum, MapId, Pocket};

/// The class, the stats and the items of a new character.
#[derive(Debug, Clone, PartialEq)]
pub struct StartingValues {
    /// The class it starts as.
    pub class: Class,
    /// Its starting progress, state and options.
    pub stats: CharacterStats,
    /// Its starting items (D77).
    pub items: Vec<NewItem>,
}

impl StartingValues {
    /// A new character from the ordinary creation packet: an adventurer at level 1 in NosVille, wearing a weapon (1),
    /// armour (12) and a secondary weapon (8), with 10 of item 2024 and one of item 2081 in its etc pocket.
    ///
    /// Items: the reference server's base inventory (D77).
    ///
    /// Source: the reference server's base character, with the values its creation handler sets on top (dignity,
    /// miniland points, options). Its handler also raises the level to 55, the job level to 20 and the reputation to
    /// 60,000: a choice of that server, not the game's, so it is not the default here (owner, 2026-12-04: the official
    /// values; `docs/spec/characters/data.md`, "Starting values").
    #[must_use]
    pub fn adventurer() -> Self {
        Self {
            class: Class::Adventurer,
            stats: CharacterStats {
                level: 1,
                level_xp: 0,
                job_level: 1,
                job_level_xp: 0,
                hero_level: 0,
                hero_xp: 0,
                hp: 221,
                mp: 221,
                gold: 0,
                reputation: 0,
                position: Position {
                    map: MapId::new(1),
                    x: 78,
                    y: 109,
                },
                extra: Self::extra(),
            },
            items: vec![
                worn(EquipSlot::MainWeapon, 1),
                worn(EquipSlot::Armor, 12),
                worn(EquipSlot::SecondaryWeapon, 8),
                carried(Pocket::Etc, 0, 2024, 10),
                carried(Pocket::Etc, 1, 2081, 1),
            ],
        }
    }

    /// A new martial artist, from its own creation packet: level 81, job level 55.
    ///
    /// Source: the reference server's martial artist creation handler (level, job level, hit and mana points,
    /// reputation 60,000), on the same base character as [`adventurer`](Self::adventurer); the official values (owner,
    /// 2026-12-04: `docs/spec/characters/data.md`, "Starting values"). Items: its martial artist base inventory (items
    /// 5826 and 5832 in the main pocket, D77).
    #[must_use]
    pub fn martial_artist() -> Self {
        let mut start = Self::adventurer();
        start.class = Class::MartialArtist;
        start.stats.level = 81;
        start.stats.job_level = 55;
        start.stats.hp = 9801;
        start.stats.mp = 3306;
        start.stats.reputation = 60_000;
        start.items = vec![carried(Pocket::Main, 0, 5826, 1), carried(Pocket::Main, 1, 5832, 1)];
        start
    }

    fn extra() -> CharacterExtra {
        CharacterExtra {
            dignity: 100.0,
            sp_points: 10_000,
            sp_additional_points: 0,
            miniland_points: 2000,
            max_pets: 10,
            max_partners: 3,
            options: CharacterOptions {
                quick_get_up: true,
                ui_blocked: true,
                pet_auto_revive: true,
                partner_auto_revive: true,
                hide_hat: false,
            },
            tattoos: [None; 2],
        }
    }
}

/// A starting item worn in `slot`.
fn worn(slot: EquipSlot, vnum: u32) -> NewItem {
    NewItem {
        place: ItemPlace::Worn(slot),
        values: ItemValues::new(ItemVnum::new(vnum), 1),
    }
}

/// `amount` of a starting item in a pocket's slot.
fn carried(pocket: Pocket, slot: u8, vnum: u32, amount: u16) -> NewItem {
    NewItem {
        place: ItemPlace::Pocket(pocket, slot),
        values: ItemValues::new(ItemVnum::new(vnum), amount),
    }
}
