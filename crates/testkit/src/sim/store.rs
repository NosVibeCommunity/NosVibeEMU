//! [`SimStore`]: the characters the simulator knows, and the saves it applies to them.

use content::CellPos;
use ids::{CharacterId, MapId};
use shard::{CharacterRecord, SaveSnapshot};
use std::collections::BTreeMap;
use world::GoldEvent;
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
    /// The gold events saves stored, by character and key (D140).
    gold_events: BTreeMap<(CharacterId, (u64, u32)), GoldEvent>,
    /// How many of the next saves fail as a database that is down would (`world.fail_saves`, D141).
    failing: u32,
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
    /// The store failed it on request ([`SimStore::fail_next`]): a database that is down.
    Failed,
    /// An item or gold event's detail is not a JSON object: the database refuses it as unstorable, every time
    /// (`persistence`'s `check_events`; council P7B U1).
    Unstorable,
}

/// Whether an event's detail is storable: none, or a JSON object's text.
fn storable(detail: Option<&str>) -> bool {
    detail.is_none_or(|detail| serde_json::from_str::<serde_json::Value>(detail).is_ok_and(|value| value.is_object()))
}

impl SimStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores a character (replacing one with its ID, and its events), with a `created` event for each item it holds
    /// (source `fixture`, key version 0), as the host's store logs a new or fixture character's items: an audit of it
    /// is clean from the start (council P7A N14: `world.audit` failed with `not_created` right after a fixture's
    /// login).
    pub fn insert(&mut self, character: CharacterRecord) {
        let id = character.id;
        self.events.retain(|&(of, _), _| of != id);
        self.gold_events.retain(|&(of, _), _| of != id);
        for (seq, (_, item)) in (0u32..).zip(&character.items.items) {
            let event = ItemEvent {
                at: world::GameTime::ZERO,
                kind: world::items::ItemEventKind::Created,
                item: Some(item.id),
                vnum: item.vnum,
                amount: item.amount,
                source: "fixture".into(),
                // Its values as created, as the host's store logs them (PR #19: the audit compares the stored rarity
                // and upgrade with the last ones logged).
                detail: Some(format!("{{\"rarity\":{},\"upgrade\":{}}}", item.rarity.get(), item.upgrade).into()),
            };
            self.events.insert((id, (0, seq)), event);
        }
        self.characters.insert(id, character);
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
        if self.failing > 0 {
            self.failing -= 1;
            return Err(SaveRefused::Failed);
        }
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
        let unstorable = events.iter().any(|pending| !storable(pending.event.detail.as_deref()))
            || progress
                .gold_events
                .iter()
                .any(|pending| !storable(pending.event.detail.as_deref()));
        if unstorable {
            return Err(SaveRefused::Unstorable);
        }
        stored.map = map;
        stored.cell = cell;
        stored.hp = hp;
        stored.mp = mp;
        stored.class = class;
        stored.hair_style = hair_style;
        stored.level = levels.level;
        stored.job_level = levels.job;
        stored.hero_level = levels.hero;
        let mut progress = progress;
        let gold_events = core::mem::take(&mut progress.gold_events);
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
        for pending in gold_events {
            if let Some(key) = pending.key {
                self.gold_events.entry((id, key)).or_insert(pending.event);
            }
        }
        Ok(())
    }

    /// The next `count` saves fail, writing nothing, as when the database is down (the scenarios'
    /// `world.fail_saves`, D141); 0 stops it.
    pub const fn fail_next(&mut self, count: u32) {
        self.failing = count;
    }

    /// The gold events stored for a character, by key.
    pub fn gold_events(&self, id: CharacterId) -> impl Iterator<Item = (&(u64, u32), &GoldEvent)> {
        self.gold_events
            .range((id, (0, 0))..=(id, (u64::MAX, u32::MAX)))
            .map(|((_, key), event)| (key, event))
    }

    /// The audit of the stored character named `name` (without case), as `audit.check` answers it on a store (D142);
    /// `None` when no stored character has the name.
    #[must_use]
    pub fn audit(&self, name: &str) -> Option<persistence::AuditReport> {
        let character = self.characters.values().find(|c| c.name.eq_ignore_ascii_case(name))?;
        let data = runtime::audit_data(
            character,
            self.item_events(character.id),
            self.gold_events(character.id),
        );
        Some(persistence::audit(&data))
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
