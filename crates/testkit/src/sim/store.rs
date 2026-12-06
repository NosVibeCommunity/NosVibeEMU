//! [`SimStore`]: the characters the simulator knows, and the saves it applies to them.

use content::CellPos;
use ids::{CharacterId, MapId};
use shard::{CharacterRecord, SaveSnapshot};
use std::collections::BTreeMap;
use world::items::{ItemEvent, ItemsSnapshot};

/// Stored characters, as the database would hold them: what a character enters with, and what the world's saves
/// change (position, items, tattoos), with the item events they logged. It keeps the rules of
/// `CharacterRepository::save_character` (plan §9): a save whose version is not above the stored one is refused and
/// writes nothing, so a late save never overwrites a newer one; an event is stored once by its key.
///
/// The host's store is `persistence` (in memory or PostgreSQL); the simulator keeps its own so that it runs without
/// it. Carry it from one simulator to the next to simulate a restart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SimStore {
    characters: BTreeMap<CharacterId, CharacterRecord>,
    /// The item events saves stored, by character and key.
    events: BTreeMap<(CharacterId, (u64, u32)), ItemEvent>,
}

/// A save refused by the version rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveRefused {
    /// No such character.
    Unknown,
    /// The stored version is the same or newer.
    Stale {
        /// The stored version.
        stored: u64,
    },
}

impl SimStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores a character (replacing one with its ID).
    pub fn insert(&mut self, character: CharacterRecord) {
        self.characters.insert(character.id, character);
    }

    /// A stored character.
    #[must_use]
    pub fn get(&self, id: CharacterId) -> Option<&CharacterRecord> {
        self.characters.get(&id)
    }

    /// Applies a world save.
    ///
    /// # Errors
    /// [`SaveRefused`] when the character is unknown or the version is not above the stored one.
    pub fn save(&mut self, id: CharacterId, snapshot: SaveSnapshot, version: u64) -> Result<(), SaveRefused> {
        let stored = self.characters.get_mut(&id).ok_or(SaveRefused::Unknown)?;
        if version <= stored.save_version {
            return Err(SaveRefused::Stale {
                stored: stored.save_version,
            });
        }
        let SaveSnapshot {
            map,
            cell,
            hp,
            mp,
            levels,
            items,
            progress,
            class,
            hair_style,
        } = snapshot;
        let ItemsSnapshot { items, tattoos, events } = items;
        stored.map = map;
        stored.cell = cell;
        stored.hp = hp;
        stored.mp = mp;
        stored.class = class;
        stored.hair_style = hair_style;
        stored.level = levels.level;
        stored.job_level = levels.job;
        stored.hero_level = levels.hero;
        *stored.progress = progress;
        *stored.items = ItemsSnapshot {
            items,
            tattoos,
            events: Vec::new(),
        };
        stored.save_version = version;
        for pending in events {
            if let Some(key) = pending.key {
                self.events.entry((id, key)).or_insert(pending.event);
            }
        }
        Ok(())
    }

    /// The item events stored for a character, by key.
    pub fn item_events(&self, id: CharacterId) -> impl Iterator<Item = (&(u64, u32), &ItemEvent)> {
        self.events
            .range((id, (0, 0))..=(id, (u64::MAX, u32::MAX)))
            .map(|((_, key), event)| (key, event))
    }

    /// Where a stored character stands.
    #[must_use]
    pub fn position(&self, id: CharacterId) -> Option<(MapId, CellPos)> {
        self.get(id).map(|c| (c.map, c.cell))
    }
}
