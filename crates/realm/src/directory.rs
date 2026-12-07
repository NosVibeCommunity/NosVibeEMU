//! The online directory (D153, `docs/spec/realm/coordinator.md` §3): who is in the world, on which shard and channel,
//! where, at what level, with which options, and a case-folded name index. Game state fed by the shards' presence
//! reports, kept apart from the host's takeover lock (`runtime`'s `Hub.presences`).

use crate::msg::{Profile, ShardIndex};
use ids::{CharacterId, MapId};
use std::collections::{BTreeMap, BTreeSet};

/// A character in the world, as the directory keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnlineEntry {
    /// The shard it is on.
    pub shard: ShardIndex,
    /// What the directory keeps of it.
    pub profile: Profile,
}

/// The directory (see the module documentation). Fixed-order maps: every walk over it is the same in every run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Directory {
    online: BTreeMap<CharacterId, OnlineEntry>,
    by_name: BTreeMap<Box<str>, CharacterId>,
}

/// A name as the index keeps it: ASCII letters folded to lower case (character names are ASCII, `persistence`'s
/// `CharacterName`; the database folds them the same way).
#[must_use]
pub fn fold(name: &str) -> Box<str> {
    name.to_ascii_lowercase().into_boxed_str()
}

impl Directory {
    /// `character` entered on `shard`: it replaces any entry it had (a takeover on another shard reports its entry
    /// before or after the old shard's leave; the leave of the old shard is then ignored, [`Directory::left`]).
    pub fn entered(&mut self, shard: ShardIndex, character: CharacterId, profile: Profile) {
        self.remove(character);
        self.by_name.insert(fold(&profile.name), character);
        self.online.insert(character, OnlineEntry { shard, profile });
    }

    /// `character`'s profile changed on `shard`: ignored unless it is there.
    pub fn updated(&mut self, shard: ShardIndex, character: CharacterId, profile: Profile) {
        if self.online.get(&character).is_some_and(|entry| entry.shard == shard) {
            self.entered(shard, character, profile);
        }
    }

    /// `character` joined `map` on `shard`: ignored unless it is there.
    pub fn map_changed(&mut self, shard: ShardIndex, character: CharacterId, map: MapId) {
        if let Some(entry) = self.online.get_mut(&character).filter(|entry| entry.shard == shard) {
            entry.profile.map = map;
        }
    }

    /// `character` left the world on `shard`: ignored unless it is there (it entered elsewhere since).
    pub fn left(&mut self, shard: ShardIndex, character: CharacterId) {
        if self.online.get(&character).is_some_and(|entry| entry.shard == shard) {
            self.remove(character);
        }
    }

    fn remove(&mut self, character: CharacterId) {
        if let Some(entry) = self.online.remove(&character) {
            let name = fold(&entry.profile.name);
            if self.by_name.get(&name) == Some(&character) {
                self.by_name.remove(&name);
            }
        }
    }

    /// A character in the world.
    #[must_use]
    pub fn get(&self, character: CharacterId) -> Option<&OnlineEntry> {
        self.online.get(&character)
    }

    /// The character in the world named `name`, without case.
    #[must_use]
    pub fn by_name(&self, name: &str) -> Option<(CharacterId, &OnlineEntry)> {
        let character = *self.by_name.get(&fold(name))?;
        Some((character, self.online.get(&character)?))
    }

    /// Everyone in the world, by character.
    pub fn iter(&self) -> impl Iterator<Item = (CharacterId, &OnlineEntry)> {
        self.online.iter().map(|(&character, entry)| (character, entry))
    }

    /// The shards with at least one character in the world, in order.
    #[must_use]
    pub fn shards(&self) -> BTreeSet<ShardIndex> {
        self.online.values().map(|entry| entry.shard).collect()
    }

    /// How many are in the world.
    #[must_use]
    pub fn len(&self) -> usize {
        self.online.len()
    }

    /// Whether nobody is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.online.is_empty()
    }
}
