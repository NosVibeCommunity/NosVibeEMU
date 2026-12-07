//! [`StartingValues`]: what a new character starts with.
//!
//! These are content data (plan §7): the starting items are the content's (`world.toml`'s `start.items`, D77), filled
//! in by the lobby from the content the world runs when a character is created (task 4.7). The stats are still this
//! typed struct, with the defaults below in code (`docs/spec/characters/data.md`, "Starting values", open question 1).

use crate::character::{CharacterExtra, CharacterOptions, CharacterStats, Position};
use crate::item::NewItem;
use ids::{Class, MapId};

/// The class, the stats and the items of a new character.
#[derive(Debug, Clone, PartialEq)]
pub struct StartingValues {
    /// The class it starts as.
    pub class: Class,
    /// Its starting progress, state and options.
    pub stats: CharacterStats,
    /// Its starting items (D77): none here; the lobby takes them from the content at creation.
    pub items: Vec<NewItem>,
}

impl StartingValues {
    /// A new character from the ordinary creation packet: an adventurer at level 1 in NosVille. Its items are the
    /// content's (`world.toml`'s `start.items`; the reference server's base inventory, D77), not set here.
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
            items: Vec::new(),
        }
    }

    /// A new martial artist, from its own creation packet: level 81, job level 55.
    ///
    /// Source: the reference server's martial artist creation handler (level, job level, hit and mana points,
    /// reputation 60,000), on the same base character as [`adventurer`](Self::adventurer); the official values (owner,
    /// 2026-12-04: `docs/spec/characters/data.md`, "Starting values"). Its items are the content's, as the
    /// adventurer's.
    #[must_use]
    pub fn martial_artist() -> Self {
        let mut start = Self::adventurer();
        start.class = Class::MartialArtist;
        start.stats.level = 81;
        start.stats.job_level = 55;
        start.stats.hp = 9801;
        start.stats.mp = 3306;
        start.stats.reputation = 60_000;
        start
    }

    fn extra() -> CharacterExtra {
        CharacterExtra {
            dignity: 100.0,
            sp_points: 10_000,
            sp_additional_points: 0,
            sp_refilled_day: 0,
            miniland_points: 2000,
            max_pets: 10,
            max_partners: 3,
            options: CharacterOptions::default()
                .with(CharacterOptions::QUICK_GET_UP, true)
                .with(CharacterOptions::UI_BLOCKED, true)
                .with(CharacterOptions::PET_AUTO_REVIVE, true)
                .with(CharacterOptions::PARTNER_AUTO_REVIVE, true),
            tattoos: [None; 2],
            skills: Vec::new(),
            quick_bar: Vec::new(),
            buffs: Vec::new(),
            muted_until: None,
            bazaar_medal: None,
            family_left_at: None,
        }
    }
}
