//! [`SimStore`]: the characters the simulator knows, and the saves it applies to them.

use content::CellPos;
use ids::{CharacterId, MapId};
use shard::{CharacterRecord, SaveSnapshot};
use std::collections::BTreeMap;

/// Stored characters, as the database would hold them: what a character enters with, and what the world's saves
/// change. It keeps the version rule of `CharacterRepository::save_character` (plan §9): a save whose version is not
/// above the stored one is refused, so a late save never overwrites a newer one.
///
/// The host's store is `persistence` (in memory or PostgreSQL); the simulator keeps its own so that it runs without
/// it. Carry it from one simulator to the next to simulate a restart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SimStore {
    characters: BTreeMap<CharacterId, CharacterRecord>,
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
        stored.map = snapshot.map;
        stored.cell = snapshot.cell;
        stored.save_version = version;
        Ok(())
    }

    /// Where a stored character stands.
    #[must_use]
    pub fn position(&self, id: CharacterId) -> Option<(MapId, CellPos)> {
        self.get(id).map(|c| (c.map, c.cell))
    }
}
