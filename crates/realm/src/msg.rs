//! The realm's contract (D153, D154, D156; `docs/spec/realm/coordinator.md` §2): what a shard asks the realm
//! ([`RealmRequest`]), what the realm answers a shard ([`RealmAnswer`]), the realm's inbox ([`RealmInbound`]) and what
//! the host does after a step ([`RealmOutbound`]), and the realm rows a character's save writes with it
//! ([`RealmWrite`]).
//!
//! Every type here is plain data: the shard, the host and the simulator carry it, and the recorder writes it as text
//! ([`crate::text`]). Later tasks extend it where marked (*extension point*), each variant in its own contract commit.

use core::fmt;
use ids::{ChannelId, CharacterId, Class, FamilyId, Gender, MapId};

/// A shard's number, from 0 (`shard::ShardConfig::index`).
pub type ShardIndex = u16;

/// The realm's time: milliseconds of the host's game clock, as the shards' (the realm has no clock of its own,
/// `AGENTS.md` §1.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tick(pub u64);

impl Tick {
    /// Milliseconds.
    #[must_use]
    pub const fn as_millis(self) -> u64 {
        self.0
    }
}

/// What the realm's online directory keeps of a character in the world: what routing, name lookups and the social
/// windows read (D153). The shard sends it whole on entry and on every change ([`Presence`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Profile {
    /// Its name, as stored (the directory finds it without case).
    pub name: Box<str>,
    /// Its channel.
    pub channel: ChannelId,
    /// The map it stands on (its last, between two maps).
    pub map: MapId,
    /// Its level.
    pub level: u8,
    /// Its hero level.
    pub hero_level: u8,
    /// Its class.
    pub class: Class,
    /// Its gender.
    pub gender: Gender,
    /// Its options' bits (`gop`, `world::Social::options`): whom whispers, invitations and shouts reach.
    pub options: u32,
    /// Until when it is muted, in microseconds since the Unix epoch.
    pub muted_until: Option<i64>,
    /// Its family.
    pub family: Option<FamilyId>,
}

/// A character's presence, as its shard's engine reports it (never a system: `docs/spec/realm/coordinator.md` §3).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Presence {
    /// It entered the world on the sending shard.
    Entered {
        /// The character.
        character: CharacterId,
        /// What the directory keeps.
        profile: Box<Profile>,
    },
    /// Something the directory keeps changed (levels, options, mute, family).
    Updated {
        /// The character.
        character: CharacterId,
        /// What the directory keeps now.
        profile: Box<Profile>,
    },
    /// It joined another map.
    MapChanged {
        /// The character.
        character: CharacterId,
        /// The map.
        map: MapId,
    },
    /// It left the world on the sending shard.
    Left {
        /// The character.
        character: CharacterId,
    },
}

impl Presence {
    /// The character it is about.
    #[must_use]
    pub const fn character(&self) -> CharacterId {
        match self {
            Self::Entered { character, .. }
            | Self::Updated { character, .. }
            | Self::MapChanged { character, .. }
            | Self::Left { character } => *character,
        }
    }
}

/// Who a realm broadcast reaches, on every channel (D154). The realm resolves it with its directory into deliveries
/// per shard ([`Deliver`]), so each shard writes the text in its receivers' codepages.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RealmAudience {
    /// Everyone online.
    All,
    /// Everyone online but one (the one who acted: an upgrade's shout, whose own copy waits in its held answer).
    AllExcept(CharacterId),
    /// Everyone on a channel.
    Channel(ChannelId),
    /// One character, wherever it is.
    Character(CharacterId),
    /// The online members of a family.
    Family(FamilyId),
    /// The online friends of a character (its relations of [`RelationType::Friend`] and the spouses).
    Friends(CharacterId),
}

/// The players of one shard a delivery reaches ([`RealmAnswer::Deliver`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Deliver {
    /// Every player of the shard.
    All,
    /// Every player of the shard but one.
    AllExcept(CharacterId),
    /// Every player of a channel of the shard.
    Channel(ChannelId),
    /// These characters, in this order (those that left meanwhile are skipped).
    Characters(Box<[CharacterId]>),
}

/// A relation between two characters (`character_relations.relation_type`, migration 0007): the client's codes.
///
/// Source: reference server, its character relation types (blocked −1, friend 1, hidden spouse 2, spouse 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RelationType {
    /// Blacklisted.
    Blacklisted,
    /// A friend.
    Friend,
    /// A spouse not shown as one (read-only seam, D162).
    HiddenSpouse,
    /// A spouse (read-only seam, D162).
    Spouse,
}

impl RelationType {
    /// The stored and wire code.
    #[must_use]
    pub const fn code(self) -> i16 {
        match self {
            Self::Blacklisted => -1,
            Self::Friend => 1,
            Self::HiddenSpouse => 2,
            Self::Spouse => 5,
        }
    }

    /// The type of a code.
    #[must_use]
    pub const fn from_code(code: i16) -> Option<Self> {
        Some(match code {
            -1 => Self::Blacklisted,
            1 => Self::Friend,
            2 => Self::HiddenSpouse,
            5 => Self::Spouse,
            _ => return None,
        })
    }
}

/// One direction of a relation set or cleared (`character_relations`): a friendship is two of them, written together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelationChange {
    /// Whose relation.
    pub character: CharacterId,
    /// To whom.
    pub related: CharacterId,
    /// The relation after the change; `None` clears it.
    pub relation: Option<RelationType>,
}

/// The realm rows a write changes (D156): with a character's save in one transaction (`SaveWith`, the realm decided and
/// reserved it first), or alone through the realm's write-behind ([`RealmOutbound::Persist`], non-economic state).
///
/// *Extension point:* families (`FamilyCreate`, `FamilyUpgrade`, `FamilyWarehouse`, task 8.5), mail parcels
/// (`MailParcelClaim`, task 8.6) and the bazaar (`BazaarList`, `BazaarBuy`, `BazaarClaim`, `BazaarMod`, task 8.8) add
/// their variants here, each carrying the rows' values and the version its optimistic check expects.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RealmWrite {
    /// No realm row: the operation's realm side is the reservation alone (the probe, `realm.probe`).
    #[default]
    None,
    /// Relations set or cleared, all in one transaction.
    Relations(Box<[RelationChange]>),
}

impl RealmWrite {
    /// Its name in logs and recordings.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Relations(_) => "relations",
        }
    }
}

/// A durable operation's number, from the realm (unique while the realm runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RealmOpId(pub u64);

impl fmt::Display for RealmOpId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "op {}", self.0)
    }
}

/// A durable operation a shard asks the realm to reserve (D156): the realm decides whether it may happen, holds what
/// it locks until the character's save that writes it is stored ([`RealmInbound::WriteDone`]), and answers with the
/// write the save carries ([`RealmAnswer::Reserved`]).
///
/// *Extension point:* the bazaar's, mail's and families' operations (tasks 8.5, 8.6, 8.8).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RealmOp {
    /// The durable path's own probe (`realm.probe`, development and tests): it locks `key` and writes `write` with the
    /// character's save. [`PROBE_FAULT`] as the key is a fault on purpose (the containment's tests).
    Probe {
        /// What it locks.
        key: u64,
        /// What the save writes with it.
        write: RealmWrite,
    },
}

/// The probe key whose reservation panics inside the realm: the fault containment's test ([`RealmOp::Probe`]).
pub const PROBE_FAULT: u64 = u64::MAX;

impl RealmOp {
    /// The answer kind of its answers.
    #[must_use]
    pub const fn answer_kind(&self) -> RealmAnswerKind {
        match self {
            Self::Probe { .. } => RealmAnswerKind::Probe,
        }
    }

    /// What it locks while reserved: two operations with the same key never run at once.
    #[must_use]
    pub const fn key(&self) -> ReservationKey {
        match self {
            Self::Probe { key, .. } => ReservationKey {
                domain: "probe",
                id: *key,
            },
        }
    }

    /// The realm rows the character's save writes with it.
    #[must_use]
    pub const fn write(&self) -> &RealmWrite {
        match self {
            Self::Probe { write, .. } => write,
        }
    }
}

/// What a reservation locks: a domain (`probe`, later `listing`, `parcel`, `family`) and a number in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReservationKey {
    /// The domain.
    pub domain: &'static str,
    /// The number.
    pub id: u64,
}

/// What a shard's system asks the realm (`game_api::Ctx::realm`), or the engine's presence reports.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RealmRequest {
    /// The engine's report of a character's presence. Never refused (the directory would go stale).
    Presence(Presence),
    /// Text to show an audience on every channel (a shout, a GM message): a packet's text, written per receiver's
    /// codepage by its shard.
    Broadcast {
        /// Who.
        audience: RealmAudience,
        /// The packet's text.
        text: Box<str>,
    },
    /// Reserve a durable operation for `character` (answered [`RealmAnswer::Reserved`] or [`RealmAnswer::Refused`]).
    Reserve {
        /// The character it is for (the answer goes to its shard).
        character: CharacterId,
        /// The operation.
        op: RealmOp,
    },
}

impl RealmRequest {
    /// The answer a requester gets when the realm cannot take the request (its inbox is full, D153): the system's
    /// "busy"; `None` for a request nobody waits for (a broadcast is dropped and logged; a presence is never refused).
    #[must_use]
    pub fn refused(&self, why: Refusal) -> Option<RealmAnswer> {
        match self {
            Self::Reserve { character, op } => Some(RealmAnswer::Refused {
                character: *character,
                kind: op.answer_kind(),
                why,
            }),
            Self::Presence(_) | Self::Broadcast { .. } => None,
        }
    }

    /// Whether the host must never refuse it (a full inbox takes it all the same).
    #[must_use]
    pub const fn is_never_refused(&self) -> bool {
        matches!(self, Self::Presence(_))
    }
}

/// Why the realm refused an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// The realm's inbox is full: try again.
    Busy,
    /// Another operation holds what it locks.
    Taken,
    /// The realm faulted while it ran (the fault is logged, its reservation released).
    Failed,
}

impl Refusal {
    /// Its name in recordings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Taken => "taken",
            Self::Failed => "failed",
        }
    }
}

/// Which system an answer goes to (`game_api::Registrar::realm_answer`): one handler per kind.
///
/// *Extension point:* each later realm module adds its kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RealmAnswerKind {
    /// A delivery: the shard's engine writes it, no system.
    Deliver,
    /// The probe's answers (`realm.probe`).
    Probe,
}

impl RealmAnswerKind {
    /// Its name in recordings and logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Deliver => "deliver",
            Self::Probe => "probe",
        }
    }

    /// The kind of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "deliver" => Self::Deliver,
            "probe" => Self::Probe,
            _ => return None,
        })
    }
}

/// What the realm answers a shard (`shard::Inbound::Realm`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RealmAnswer {
    /// Text for players of the shard: the shard's share of a broadcast.
    Deliver {
        /// Whom.
        to: Deliver,
        /// The packet's text.
        text: Box<str>,
    },
    /// An operation is reserved: the character's shard applies its side, holds the answer and saves it with `op`'s
    /// write (`game_api::Ctx::save_with`).
    Reserved {
        /// The character.
        character: CharacterId,
        /// The reservation's number (the save names it back).
        op_id: RealmOpId,
        /// The operation, as reserved.
        op: RealmOp,
    },
    /// An operation was refused.
    Refused {
        /// The character.
        character: CharacterId,
        /// The answer kind of the operation.
        kind: RealmAnswerKind,
        /// Why.
        why: Refusal,
    },
}

impl RealmAnswer {
    /// The kind that says which handler takes it.
    #[must_use]
    pub const fn kind(&self) -> RealmAnswerKind {
        match self {
            Self::Deliver { .. } => RealmAnswerKind::Deliver,
            Self::Reserved { op, .. } => op.answer_kind(),
            Self::Refused { kind, .. } => *kind,
        }
    }

    /// The character it is for, if one.
    #[must_use]
    pub const fn character(&self) -> Option<CharacterId> {
        match self {
            Self::Deliver { .. } => None,
            Self::Reserved { character, .. } | Self::Refused { character, .. } => Some(*character),
        }
    }
}

/// What became of the save that carried an operation's write (D156).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WriteResult {
    /// Stored, with the character's save: the reservation is final.
    Stored,
    /// The attempt failed: the save is sent again (the host's save worker keeps it until stored), so the reservation is
    /// kept.
    Failed,
    /// It will never be stored (the character's last save of it was dropped): the reservation is released.
    Abandoned,
}

impl WriteResult {
    /// Its name in recordings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Failed => "failed",
            Self::Abandoned => "abandoned",
        }
    }
}

/// A message to the realm.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RealmInbound {
    /// A shard's request.
    Request {
        /// The shard.
        shard: ShardIndex,
        /// The request.
        request: RealmRequest,
    },
    /// The host's save worker wrote (or gave up) a save that carried an operation's write. Never refused.
    WriteDone {
        /// The operation.
        op: RealmOpId,
        /// What became of it.
        result: WriteResult,
    },
}

/// A fault the realm contained: a request's handling panicked (`docs/spec/realm/coordinator.md` §5).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RealmFault {
    /// What it was handling.
    pub during: &'static str,
    /// The panic's message.
    pub message: String,
    /// The reservations the faulted request held, released.
    pub released: Vec<RealmOpId>,
}

/// What the host does after a realm step, in order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RealmOutbound {
    /// Put an answer in a shard's inbox.
    ToShard {
        /// The shard.
        shard: ShardIndex,
        /// The answer.
        answer: RealmAnswer,
    },
    /// Write realm rows through the realm's write-behind worker (non-economic state: relations, notes, family logs).
    Persist(RealmWrite),
    /// A fault was contained; the host logs it.
    Fault(RealmFault),
}
