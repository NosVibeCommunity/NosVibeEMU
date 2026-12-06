//! Monsters and NPCs on a map (`docs/spec/monsters/entities.md` §6): `in 3` and `in 2` (an entity appears), `st` (its
//! state, answering `ncif`), `eff` (an entity plays an effect: `docs/spec/monsters/ai.md` §3). `out`, `mv`, `cond` and `tp` apply to any entity and live in [`crate::world`] and
//! [`crate::movement`]; an [`EntityRef`] names the monster or NPC there ([`EntityRef::monster`], [`EntityRef::npc`]).
//!
//! Sources: reference server, the monster and NPC `in` packets and their generators (`in` of a monster, of an NPC),
//! the `st` packet and its generator, the `ncif` packet and its handler.

use crate::entity::{EntityKind, EntityRef};
use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};
use proto_derive::Packet;

/// The first field of a monster's `in`: `3` ([`EntityKind::Monster`]); another kind does not decode, so a player's or
/// an NPC's `in` never reads as a monster's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MonsterTag;

impl Field<'_> for MonsterTag {
    fn encode(&self, w: &mut Writer<'_>) {
        EntityKind::Monster.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match EntityKind::decode(r)? {
            EntityKind::Monster => Ok(Self),
            _ => Err(DecodeError::new(DecodeErrorKind::InvalidValue)),
        }
    }
}

/// The first field of an NPC's `in`: `2` ([`EntityKind::Npc`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NpcTag;

impl Field<'_> for NpcTag {
    fn encode(&self, w: &mut Writer<'_>) {
        EntityKind::Npc.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match EntityKind::decode(r)? {
            EntityKind::Npc => Ok(Self),
            _ => Err(DecodeError::new(DecodeErrorKind::InvalidValue)),
        }
    }
}

/// `in 3`, server to client: a monster is on the map. The joiner gets one per monster; a spawn or a respawn is
/// broadcast to the instance.
///
/// Source: reference server, the monster `in` packet (26 fields) and its generator, which fills the vnum, the ID, the
/// cell, the direction, the HP and MP percentages, the entry effect, the form and invisibility, and leaves the rest
/// at the packet's defaults (written here as the `unknown_*` fields).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "in")]
pub struct MonsterIn<'a> {
    /// `3`: the monster layout of `in`.
    pub kind: MonsterTag,
    /// The monster's definition.
    pub vnum: u32,
    /// Its client ID on the instance.
    pub id: u32,
    /// Its column.
    pub x: u16,
    /// Its row.
    pub y: u16,
    /// The direction it faces.
    pub direction: u8,
    /// Its HP in percent.
    pub hp_percent: u8,
    /// Its MP in percent.
    pub mp_percent: u8,
    /// Always `0`.
    pub unknown_8: i32,
    /// Always `0`.
    pub unknown_9: i32,
    /// Always `0`.
    pub unknown_10: i32,
    /// Always `-1`.
    pub unknown_11: i32,
    /// Whether the client skips the appearing effect: `1` in the map join's list, `0` when it (re)spawns before the
    /// players' eyes (a monster of the fixed race appears without it).
    pub no_entry_effect: bool,
    /// Always `0`.
    pub unknown_13: i32,
    /// The form it is drawn as, `0` for its own.
    pub morph: i16,
    /// Always `-`.
    pub unknown_15: &'a str,
    /// Always `0`.
    pub unknown_16: i32,
    /// Always `-1`.
    pub unknown_17: i32,
    /// Always `0`.
    pub unknown_18: i32,
    /// Always `0`.
    pub unknown_19: i32,
    /// Always `0`.
    pub unknown_20: i32,
    /// Always `0`.
    pub unknown_21: i32,
    /// Always `0`.
    pub unknown_22: i32,
    /// Always `0`.
    pub unknown_23: i32,
    /// Always `0`.
    pub unknown_24: i32,
    /// Whether it is invisible.
    pub invisible: bool,
}

impl MonsterIn<'static> {
    /// A monster's `in` with the fields the reference server always writes the same.
    #[must_use]
    #[expect(clippy::too_many_arguments, reason = "the fields of the packet that vary")]
    pub const fn new(
        vnum: u32,
        id: u32,
        x: u16,
        y: u16,
        direction: u8,
        hp_percent: u8,
        mp_percent: u8,
        no_entry_effect: bool,
    ) -> Self {
        Self {
            kind: MonsterTag,
            vnum,
            id,
            x,
            y,
            direction,
            hp_percent,
            mp_percent,
            unknown_8: 0,
            unknown_9: 0,
            unknown_10: 0,
            unknown_11: -1,
            no_entry_effect,
            unknown_13: 0,
            morph: 0,
            unknown_15: "-",
            unknown_16: 0,
            unknown_17: -1,
            unknown_18: 0,
            unknown_19: 0,
            unknown_20: 0,
            unknown_21: 0,
            unknown_22: 0,
            unknown_23: 0,
            unknown_24: 0,
            invisible: false,
        }
    }
}

/// `in 2`, server to client: an NPC is on the map (mates and partners share the layout: later phases).
///
/// Source: reference server, the NPC `in` packet (29 fields) and its generator: vnum, ID, cell, direction, HP and MP
/// percentages, the dialog, the owner (`0` and `-1` without one), the entry effect, sitting, the name (`@` for the
/// definition's own), and the time-space fields (`0`, `0` outside one).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "in")]
pub struct NpcIn<'a> {
    /// `2`: the NPC layout of `in`.
    pub kind: NpcTag,
    /// The NPC's definition.
    pub vnum: u32,
    /// Its client ID on the instance.
    pub id: u32,
    /// Its column.
    pub x: u16,
    /// Its row.
    pub y: u16,
    /// The direction it faces.
    pub direction: u8,
    /// Its HP in percent.
    pub hp_percent: u8,
    /// Its MP in percent.
    pub mp_percent: u8,
    /// The dialog it opens, `0` without one.
    pub dialog: u32,
    /// Its faction, `0` for none.
    pub faction: u8,
    /// The kind of its owner (`3` for a partner's owner), `0` without one.
    pub owner_kind: u8,
    /// Its owner, `-1` without one.
    pub owner: i64,
    /// Whether the client skips the appearing effect (`1` in the map join's list).
    pub no_entry_effect: bool,
    /// Whether it sits.
    pub sitting: bool,
    /// The form it is drawn as, `-1` for its own.
    pub morph: i32,
    /// Its name, `@` for its definition's own; `^` for every space.
    pub name: &'a str,
    /// Always `0`.
    pub unknown_16: i32,
    /// Always `-1`.
    pub unknown_17: i32,
    /// Always `0`.
    pub unknown_18: i32,
    /// Always `0`.
    pub unknown_19: i32,
    /// Always `0`.
    pub unknown_20: i32,
    /// Always `0`.
    pub unknown_21: i32,
    /// Always `0`.
    pub unknown_22: i32,
    /// Always `0`.
    pub unknown_23: i32,
    /// Always `0`.
    pub unknown_24: i32,
    /// Always `0`.
    pub unknown_25: i32,
    /// `647` for a time-space's NPC, `0` otherwise.
    pub unknown_26: i32,
    /// The name of the time-space's owner, `0` otherwise.
    pub time_space_owner: &'a str,
    /// Always `0`.
    pub unknown_28: i32,
}

impl NpcIn<'static> {
    /// An NPC's `in` with the fields the reference server writes the same for a placed NPC.
    #[must_use]
    #[expect(clippy::too_many_arguments, reason = "the fields of the packet that vary")]
    pub const fn new(
        vnum: u32,
        id: u32,
        x: u16,
        y: u16,
        direction: u8,
        hp_percent: u8,
        mp_percent: u8,
        dialog: u32,
        no_entry_effect: bool,
    ) -> Self {
        Self {
            kind: NpcTag,
            vnum,
            id,
            x,
            y,
            direction,
            hp_percent,
            mp_percent,
            dialog,
            faction: 0,
            owner_kind: 0,
            owner: -1,
            no_entry_effect,
            sitting: false,
            morph: -1,
            name: "@",
            unknown_16: 0,
            unknown_17: -1,
            unknown_18: 0,
            unknown_19: 0,
            unknown_20: 0,
            unknown_21: 0,
            unknown_22: 0,
            unknown_23: 0,
            unknown_24: 0,
            unknown_25: 0,
            unknown_26: 0,
            time_space_owner: "0",
            unknown_28: 0,
        }
    }
}

/// `eff`, server to client: an entity plays an effect (a graphic of the client's effect table) where it stands. The
/// monsters' AI sends a monster's `eff 3 <id> 5000` to the player it notices (the exclamation mark over it).
///
/// Source: reference server, the effect packet and its generator (`eff <type> <id> <effect>`); the noticed mark is
/// its "targeted" effect, 5000.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "eff")]
pub struct EntityEffect {
    /// Who plays it.
    pub entity: EntityRef,
    /// The effect.
    pub effect: u32,
}

impl EntityEffect {
    /// The mark a monster shows over itself to the player it noticed.
    pub const NOTICED: u32 = 5000;
}

/// `ncif`, client to server: the player selected an entity (clicked it); the server answers its `st`.
///
/// Source: reference server, the `ncif` packet (`<type> <id>`) and its handler (answers `st` for a living entity of the
/// map other than the player itself).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "ncif")]
pub struct SelectEntity {
    /// The entity.
    pub entity: EntityRef,
}

/// The running buffs of an `st`, each `<card>.<caster level>`, space separated (at most [`TargetBuffs::CAPACITY`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TargetBuffs {
    buffs: [Option<(u16, u8)>; TargetBuffs::CAPACITY],
}

impl TargetBuffs {
    /// The most buffs an `st` carries here.
    pub const CAPACITY: usize = 16;

    /// The buffs of `list` (card, caster level); `None` when there are more than [`TargetBuffs::CAPACITY`].
    #[must_use]
    pub fn new(list: &[(u16, u8)]) -> Option<Self> {
        if list.len() > Self::CAPACITY {
            return None;
        }
        let mut buffs = [None; Self::CAPACITY];
        for (slot, buff) in buffs.iter_mut().zip(list) {
            *slot = Some(*buff);
        }
        Some(Self { buffs })
    }

    /// The buffs, in order.
    pub fn iter(&self) -> impl Iterator<Item = (u16, u8)> + '_ {
        self.buffs.iter().map_while(|buff| *buff)
    }
}

impl Field<'_> for TargetBuffs {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, (card, level)) in self.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            card.encode(w);
            w.separator(b'.');
            level.encode(w);
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut buffs = [None; Self::CAPACITY];
        let mut slots = buffs.iter_mut();
        while !r.is_at_end() {
            let slot = slots
                .next()
                .ok_or(DecodeError::new(DecodeErrorKind::TrailingElements))?;
            let token = r.token()?;
            let (card, level) = token
                .split_once('.')
                .ok_or(DecodeError::new(DecodeErrorKind::InvalidValue))?;
            let card = card
                .parse()
                .map_err(|_| DecodeError::new(DecodeErrorKind::InvalidNumber))?;
            let level = level
                .parse()
                .map_err(|_| DecodeError::new(DecodeErrorKind::InvalidNumber))?;
            *slot = Some((card, level));
        }
        Ok(Self { buffs })
    }
}

/// `st`, server to client: an entity's state for the target window.
///
/// Source: reference server, the `st` packet and its generator: kind and ID, level, hero level (a player's, `0`
/// otherwise), HP and MP in percent, HP and MP, their maxima, a value the client needs (the target window's icon:
/// `3` or `4` show one; `0`), then the running buffs (card and caster level), left out when there are none.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "st")]
pub struct EntityState {
    /// The entity.
    pub entity: EntityRef,
    /// Its level.
    pub level: u8,
    /// Its hero level (`0` but for a player).
    pub hero_level: u8,
    /// HP in percent.
    pub hp_percent: u8,
    /// MP in percent.
    pub mp_percent: u8,
    /// HP.
    pub hp: u32,
    /// MP.
    pub mp: u32,
    /// Maximum HP.
    pub max_hp: u32,
    /// Maximum MP.
    pub max_mp: u32,
    /// The target window's icon: `0`.
    pub icon: i16,
    /// The running buffs, left out without any.
    #[packet(rest)]
    pub buffs: Option<TargetBuffs>,
}
