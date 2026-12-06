//! A mate's basic attack ordered by the client (`docs/spec/companions/combat.md` §2).

use crate::entity::EntityRef;
use proto_derive::Packet;

/// `suctl <cast> <unknown> <mate> <target kind> <target id>`, client to server: the client orders one of its mates to
/// attack (its basic attack; a pet may use its monster's skill instead, by its rate).
///
/// Source: reference server, the `suctl` packet (cast ID, an unknown number, the mate's ID, the target's visual type
/// and ID) and its handler.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "suctl")]
pub struct MateAttack {
    /// The cast ID the client names (its basic attack: not read).
    pub cast_id: i32,
    /// Unknown (not read).
    pub unknown_2: i32,
    /// The mate's client ID.
    pub mate: u32,
    /// The target.
    pub target: EntityRef,
}
