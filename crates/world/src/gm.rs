//! Game master overrides (decision D175, `docs/plan/commands.md`): the states a game master's command puts on a player
//! for a while: a speed, a size, a camera zoom, god mode. Transient: never saved, kept across map changes on the
//! shard, dropped when the player leaves the shard's world (logout, a channel move: the row goes, and its overrides
//! with it, [`crate::World::remove_player`]).
//!
//! A side table of the world ([`crate::World::gm_overrides`], changed through [`crate::World::set_gm_override`] and
//! [`crate::World::clear_gm_override`]), keyed by [`PlayerKey`], so the player row stays at its
//! budget (`player_entity_bytes`): a player without an override has no entry, and the table is empty in play
//! (`gm_override_bytes`, `docs/spec/toolkit/budgets.md`). Each kind is set and cleared on its own; the entry goes with
//! its last override.
//!
//! The table only holds the values: the systems that own each meaning read them (the stats rebuild's speed, the
//! damage path's god mode, the `in` and `char_sc` size, the map join's zoom) and send the packets (tasks C.2, C.3).

use crate::player::PlayerKey;
use std::collections::BTreeMap;

/// One kind of game master override.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GmOverrideKind {
    /// The walking speed, instead of the stat sheet's.
    Speed,
    /// The character's drawn size (`char_sc`, `in`).
    Size,
    /// The camera zoom (`guri 15`).
    Zoom,
    /// God mode: hits leave the player's HP as it is.
    GodMode,
}

impl GmOverrideKind {
    /// Every kind, in order.
    pub const ALL: [Self; 4] = [Self::Speed, Self::Size, Self::Zoom, Self::GodMode];
}

/// One override with its value, to set ([`GmOverrides::set`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GmOverride {
    /// The walking speed (the reference server's `$speed` takes 1 to 59; the command checks the range).
    Speed(u8),
    /// The drawn size (the reference server's `$size` takes a byte).
    Size(u8),
    /// The camera zoom (the reference server's `$zoom` takes a byte).
    Zoom(u8),
    /// God mode on.
    GodMode,
}

impl GmOverride {
    /// Its kind.
    #[must_use]
    pub const fn kind(self) -> GmOverrideKind {
        match self {
            Self::Speed(_) => GmOverrideKind::Speed,
            Self::Size(_) => GmOverrideKind::Size,
            Self::Zoom(_) => GmOverrideKind::Zoom,
            Self::GodMode => GmOverrideKind::GodMode,
        }
    }
}

/// One player's overrides; `None` (or `false`) for a kind not set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerOverrides {
    /// The walking speed.
    pub speed: Option<u8>,
    /// The drawn size.
    pub size: Option<u8>,
    /// The camera zoom.
    pub zoom: Option<u8>,
    /// God mode.
    pub god_mode: bool,
}

impl PlayerOverrides {
    /// Whether no override is set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.speed.is_none() && self.size.is_none() && self.zoom.is_none() && !self.god_mode
    }

    /// The override of `kind`, if set.
    #[must_use]
    pub const fn get(&self, kind: GmOverrideKind) -> Option<GmOverride> {
        match kind {
            GmOverrideKind::Speed => match self.speed {
                Some(speed) => Some(GmOverride::Speed(speed)),
                None => None,
            },
            GmOverrideKind::Size => match self.size {
                Some(size) => Some(GmOverride::Size(size)),
                None => None,
            },
            GmOverrideKind::Zoom => match self.zoom {
                Some(zoom) => Some(GmOverride::Zoom(zoom)),
                None => None,
            },
            GmOverrideKind::GodMode => {
                if self.god_mode {
                    Some(GmOverride::GodMode)
                } else {
                    None
                }
            }
        }
    }

    /// Sets `value`; the previous override of its kind, if any.
    pub const fn set(&mut self, value: GmOverride) -> Option<GmOverride> {
        let previous = self.get(value.kind());
        match value {
            GmOverride::Speed(speed) => self.speed = Some(speed),
            GmOverride::Size(size) => self.size = Some(size),
            GmOverride::Zoom(zoom) => self.zoom = Some(zoom),
            GmOverride::GodMode => self.god_mode = true,
        }
        previous
    }

    /// Clears the override of `kind`; what it was, if set.
    pub const fn clear(&mut self, kind: GmOverrideKind) -> Option<GmOverride> {
        let previous = self.get(kind);
        match kind {
            GmOverrideKind::Speed => self.speed = None,
            GmOverrideKind::Size => self.size = None,
            GmOverrideKind::Zoom => self.zoom = None,
            GmOverrideKind::GodMode => self.god_mode = false,
        }
        previous
    }
}

/// The side table: each player's overrides, by key; only players with one have an entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GmOverrides {
    by_player: BTreeMap<PlayerKey, PlayerOverrides>,
}

impl GmOverrides {
    /// `player`'s overrides (all unset when it has none).
    #[must_use]
    pub fn of(&self, player: PlayerKey) -> PlayerOverrides {
        self.by_player.get(&player).copied().unwrap_or_default()
    }

    /// `player`'s override of `kind`, if set.
    #[must_use]
    pub fn get(&self, player: PlayerKey, kind: GmOverrideKind) -> Option<GmOverride> {
        self.by_player.get(&player).and_then(|overrides| overrides.get(kind))
    }

    /// `player`'s speed override, if set.
    #[must_use]
    pub fn speed(&self, player: PlayerKey) -> Option<u8> {
        self.by_player.get(&player).and_then(|overrides| overrides.speed)
    }

    /// `player`'s size override, if set.
    #[must_use]
    pub fn size(&self, player: PlayerKey) -> Option<u8> {
        self.by_player.get(&player).and_then(|overrides| overrides.size)
    }

    /// `player`'s zoom override, if set.
    #[must_use]
    pub fn zoom(&self, player: PlayerKey) -> Option<u8> {
        self.by_player.get(&player).and_then(|overrides| overrides.zoom)
    }

    /// Whether `player` is in god mode.
    #[must_use]
    pub fn god_mode(&self, player: PlayerKey) -> bool {
        self.by_player.get(&player).is_some_and(|overrides| overrides.god_mode)
    }

    /// Sets `value` on `player`; the previous override of its kind, if any. Through [`crate::World::set_gm_override`],
    /// which checks the player is in the world (an entry for a key gone would stay for ever).
    pub(crate) fn set(&mut self, player: PlayerKey, value: GmOverride) -> Option<GmOverride> {
        self.by_player.entry(player).or_default().set(value)
    }

    /// Clears `player`'s override of `kind`; what it was, if set. The entry goes with its last override.
    pub(crate) fn clear(&mut self, player: PlayerKey, kind: GmOverrideKind) -> Option<GmOverride> {
        let overrides = self.by_player.get_mut(&player)?;
        let previous = overrides.clear(kind);
        if overrides.is_empty() {
            self.by_player.remove(&player);
        }
        previous
    }

    /// Drops every override of `player` (it leaves the world); what it had.
    pub(crate) fn drop_player(&mut self, player: PlayerKey) -> PlayerOverrides {
        self.by_player.remove(&player).unwrap_or_default()
    }

    /// The players with an override, in key order, and their overrides.
    pub fn iter(&self) -> impl Iterator<Item = (PlayerKey, PlayerOverrides)> + '_ {
        self.by_player.iter().map(|(&player, &overrides)| (player, overrides))
    }

    /// How many players have an override.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_player.len()
    }

    /// Whether no player has an override.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_player.is_empty()
    }

    /// What the table holds of one player, in bytes: its entry (a `BTreeMap` entry counted as twice its key and
    /// value, as the world's indexes), 0 without one.
    #[must_use]
    pub fn player_bytes(&self, player: PlayerKey) -> usize {
        if self.by_player.contains_key(&player) {
            ENTRY_BYTES
        } else {
            0
        }
    }

    /// The bytes the table holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.by_player.len() * ENTRY_BYTES
    }
}

/// One entry's estimated bytes: twice its key and value, as [`crate::World::heap_bytes`] counts `BTreeMap` entries.
const ENTRY_BYTES: usize = 2 * size_of::<(PlayerKey, PlayerOverrides)>();
