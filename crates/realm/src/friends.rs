//! Friends and blacklist (D162): the relations of the characters online, as the realm caches them while they play.
//! Task 8.2 keeps the cache and applies the relation writes it hears of (a stored `SaveWith`, the write-behind); task
//! 8.3 loads a character's relations at entry and serves `finit`/`blinit`, `fins`, `blins` and friend chat from here.

use crate::msg::{RelationChange, RelationType};
use ids::CharacterId;
use std::collections::BTreeMap;

/// The relations the realm knows, by character then related character.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Relations {
    of: BTreeMap<CharacterId, BTreeMap<CharacterId, RelationType>>,
}

impl Relations {
    /// Applies one change.
    pub fn apply(&mut self, change: RelationChange) {
        match change.relation {
            Some(relation) => {
                self.of
                    .entry(change.character)
                    .or_default()
                    .insert(change.related, relation);
            }
            None => {
                if let Some(related) = self.of.get_mut(&change.character) {
                    related.remove(&change.related);
                    if related.is_empty() {
                        self.of.remove(&change.character);
                    }
                }
            }
        }
    }

    /// The relation of `character` to `related`, if any.
    #[must_use]
    pub fn get(&self, character: CharacterId, related: CharacterId) -> Option<RelationType> {
        self.of.get(&character)?.get(&related).copied()
    }

    /// Every relation of `character`, by related character.
    pub fn of(&self, character: CharacterId) -> impl Iterator<Item = (CharacterId, RelationType)> + '_ {
        self.of
            .get(&character)
            .into_iter()
            .flat_map(|related| related.iter().map(|(&c, &r)| (c, r)))
    }

    /// The friends of `character` (friends and spouses, hidden or not), by character.
    pub fn friends_of(&self, character: CharacterId) -> impl Iterator<Item = CharacterId> + '_ {
        self.of(character)
            .filter(|&(_, relation)| relation != RelationType::Blacklisted)
            .map(|(related, _)| related)
    }

    /// Every relation, in order (the recorder's snapshot).
    pub fn iter(&self) -> impl Iterator<Item = RelationChange> + '_ {
        self.of.iter().flat_map(|(&character, related)| {
            related.iter().map(move |(&related, &relation)| RelationChange {
                character,
                related,
                relation: Some(relation),
            })
        })
    }
}
