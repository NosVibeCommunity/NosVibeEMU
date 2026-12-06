//! Specialist cards: transforming (`sl`, `delay`, the `guri` animations), the cooldown after turning back (`sd`), the
//! point pool (`sp`) and its drain mark (`scp`) (`docs/spec/specialists/transformation.md`, `points.md`).
//!
//! Sources: reference server, the specialist transform packet and handler, the delay, guri, `sd`, `sp` and `scp`
//! packets and their generators.

use crate::entity::EntityRef;
use ids::CharacterId;
use proto_derive::Packet;

/// `sl`, client to server: the specialist card. `0` starts the bar (or turns back while transformed), `1` transforms
/// once the bar is over (the client sends it when `delay` ends), `10` spends points on the worn card.
///
/// Source: reference server, the specialist transform packet (`<type> <unknown> <unknown> <transport> <attack>
/// <defence> <element> <hp>`; the last five only with type 10).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sl")]
pub struct SpecialistRequest {
    /// `0`, `1` or `10`.
    pub kind: u8,
    /// Not read.
    pub unknown_1: Option<i64>,
    /// Not read.
    pub unknown_2: Option<i64>,
    /// The card's transport number (type 10).
    pub card: Option<i64>,
    /// Points to spend on attack (type 10).
    pub attack: Option<i16>,
    /// Points to spend on defence (type 10).
    pub defence: Option<i16>,
    /// Points to spend on the element (type 10).
    pub element: Option<i16>,
    /// Points to spend on HP and MP (type 10).
    pub hp: Option<i16>,
}

impl SpecialistRequest {
    /// Start the bar, or turn back.
    pub const BAR: u8 = 0;
    /// Transform, the bar over.
    pub const TRANSFORM: u8 = 1;
    /// Spend points.
    pub const SPEND: u8 = 10;
}

/// `delay`, server to client: a bar of `ms` milliseconds; the client sends `argument` (`#` and the packet with `^` for
/// its spaces) when it ends, unless the player moves.
///
/// Source: reference server, the delay packet (`delay <ms> <type> #<packet with ^>`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "delay")]
pub struct Delay<'a> {
    /// How long, in milliseconds.
    pub ms: u32,
    /// The bar's kind: [`Delay::TRANSFORMING`].
    pub kind: u8,
    /// What the client sends at its end.
    pub argument: &'a str,
}

impl Delay<'_> {
    /// The specialist bar.
    ///
    /// Source: reference server, guri type "transforming" (3).
    pub const TRANSFORMING: u8 = 3;
    /// The argument of the specialist bar: `sl 1`.
    pub const TRANSFORM_ARGUMENT: &'static str = "#sl^1";
}

/// `guri 2 1 <character> 0`, server to the map: a player starts its specialist bar (the dancing animation).
///
/// Source: reference server, the specialist transform handler (`guri 2` with argument 1, the "in exploration" form).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct TransformBar {
    /// Always `2`.
    pub kind: u8,
    /// Always `1`.
    pub argument: u8,
    /// The player.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// Always `0`.
    pub unknown_3: u8,
}

impl TransformBar {
    /// The bar of `character`.
    #[must_use]
    pub const fn of(character: CharacterId) -> Self {
        Self {
            kind: 2,
            argument: 1,
            character,
            unknown_3: 0,
        }
    }
}

/// `guri 6 <entity> <animation> 0`, server to the map: an entity plays an animation; animation 0 ends the dancing a
/// bar started ("end dancing").
///
/// Source: reference server, the entity animation guri and its end-dancing form (`guri 6 1 <id> 0 0`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct EntityAnimation {
    /// Always `6`.
    pub kind: u8,
    /// The entity.
    pub entity: EntityRef,
    /// The animation.
    pub animation: u32,
    /// Always `0`.
    pub unknown_4: u8,
}

impl EntityAnimation {
    /// The end of `character`'s dancing.
    #[must_use]
    pub const fn end_dancing(character: CharacterId) -> Self {
        Self {
            kind: 6,
            entity: EntityRef::player(character),
            animation: 0,
            unknown_4: 0,
        }
    }
}

/// `sd`, server to client: the seconds before the specialist card may be used again; `0` when it may.
///
/// Source: reference server, the specialist cooldown packet.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sd")]
pub struct SpecialistCooldown {
    /// The seconds left.
    pub seconds: u32,
}

/// `sp`, server to client: the specialist point pool.
///
/// Source: reference server, the specialist point packet (`sp <additional> <max additional> <normal> <max normal>`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sp")]
pub struct SpecialistPoints {
    /// The additional points.
    pub additional: u32,
    /// The most additional points.
    pub additional_max: u32,
    /// The daily points.
    pub normal: u32,
    /// The most daily points.
    pub normal_max: u32,
}

/// `scp`, server to client: `1` when the point drain starts, `0` when it stops.
///
/// Source: reference server, the drain (`scp 1` at its first tick, `scp 0` when 15 s pass without a skill or the
/// player turns back).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "scp")]
pub struct DrainMark {
    /// Whether the drain runs.
    pub draining: bool,
}
