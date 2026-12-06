//! Buffs (`docs/spec/combat/buffs.md` §4): `bf` (a buff landed, was refreshed, or ended) and `bf_e` (a constant
//! card's effect).

use crate::entity::EntityRef;
use proto_derive::Packet;

/// A buff as `bf` shows it: `<charge>.<card>.<time>`.
///
/// Source: reference server, the buff sub-packet (charge, card ID, time).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[packet(sep = '.')]
pub struct BuffCell {
    /// A charge buff's charge; `0` for every other.
    pub charge: u32,
    /// The card.
    pub card: u16,
    /// Its time left in tenths of a second; `0` when it ends (or runs without an end).
    pub time: u64,
}

/// `bf`, server to client: a buff on an entity landed or was refreshed (its time left), or ended (time `0`).
///
/// Source: reference server, the buff packet and its generators (`bf <type> <id> <charge>.<card>.<time> <caster
/// level>`; the time in tenths, 0 when the buff is removed).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "bf")]
pub struct BuffShown {
    /// Whose.
    pub entity: EntityRef,
    /// The buff.
    pub buff: BuffCell,
    /// Its caster's level.
    pub level: u8,
}

/// `bf_e`, server to an instance: a constant card's effect on an entity (sent with time `0`, then with its duration).
///
/// Source: reference server, the constant buff effect packet (`bf_e <type> <id> <card> <time>`, the time in
/// milliseconds), broadcast when a card with a constant effect lands.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "bf_e")]
pub struct BuffEffectShown {
    /// Whose.
    pub entity: EntityRef,
    /// The card.
    pub card: u16,
    /// `0`, then its duration in milliseconds.
    pub time: u64,
}
