//! The realm coordinator (D153–D156, `docs/spec/realm/coordinator.md`): the one owner of the state that spans
//! channels by nature (plan §3), reached by messages.
//!
//! - [`msg`]: the contract between the shards and the realm (requests, answers, the realm rows a save writes).
//! - [`Realm`]: the deterministic coordinator, `handle(message, now) -> what the host does`; no clock, no randomness,
//!   no I/O, fixed-order collections (`AGENTS.md` §1.6). The runtime runs it on its own thread (`realm-0`), the
//!   simulator steps it after each round of the shards.
//! - Its parts: the online [`directory`], cross-channel [`routing`], the [`reservations`] of durable operations, and
//!   the slots later tasks fill: [`friends`] (task 8.3), [`families`] (8.5, its contract in [`family_msg`]), [`mail`]
//!   (8.6); the [`bazaar`]'s listings and search index (8.8).
//! - [`text`] and [`record`]: its messages as text and its recording (format 14's realm part).

pub mod bazaar;
pub mod chat;
pub mod directory;
pub mod families;
pub mod family_msg;
pub mod friends;
pub mod mail;
pub mod msg;
mod realm;
pub mod record;
pub mod reservations;
pub mod routing;
pub mod text;
pub mod wire;

pub use bazaar::Bazaar;
pub use directory::{Directory, OnlineEntry};
pub use mail::{
    LoadedParcel, MailAnswer, MailDone, MailJob, MailNotice, MailRequest, NoteContent, NoteLimits, NoteLine, NoteList,
    NoteLook, ParcelAction, ParcelLine, ParcelOp, ParcelRow, SendNote, SentNote,
};
pub use msg::{
    BazaarAnswer, BazaarOp, BazaarOpKind, BazaarRequest, ChatAnswer, ChatRequest, Deliver, FriendLine, FriendNotice,
    FriendsAnswer, FriendsRequest, ListSource, Listing, ListingStatus, LoadedRelation, PROBE_FAULT, Presence, Profile,
    RealmAnswer, RealmAnswerKind, RealmAudience, RealmFault, RealmInbound, RealmOp, RealmOpId, RealmOutbound,
    RealmRequest, RealmWrite, Refusal, RelationChange, RelationType, ReservationKey, SearchKeys, SearchQuery,
    ShardIndex, ShoutKind, ShoutScope, Tick, WhisperRefusal, WriteResult,
};
pub use realm::{Realm, RealmStats};
pub use record::{REALM_FORMAT_VERSION, RealmDivergence, RealmEvent, RealmRecording};
