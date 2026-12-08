//! The realm's contract (D153, D154, D156; `docs/spec/realm/coordinator.md` §2): what a shard asks the realm
//! ([`RealmRequest`]), what the realm answers a shard ([`RealmAnswer`]), the realm's inbox ([`RealmInbound`]) and what
//! the host does after a step ([`RealmOutbound`]), and the realm rows a character's save writes with it
//! ([`RealmWrite`]).
//!
//! Every type here is plain data: the shard, the host and the simulator carry it, and the recorder writes it as text
//! ([`crate::text`]). Later tasks extend it where marked (*extension point*), each variant in its own contract commit.

/// The families' part of the contract, for the systems (`game_api::realm::families`).
pub use crate::family_msg as families;
use crate::family_msg::{FamiliesAnswer, FamiliesRequest, FamilyOp, FamilyWrite};
pub use crate::mail::{
    GIFT_NORMAL, LoadedParcel, MailAnswer, MailDone, MailJob, MailNotice, MailRequest, NoteContent, NoteLimits,
    NoteLine, NoteList, NoteLook, ParcelAction, ParcelLine, ParcelOp, ParcelRow, SendNote, SentNote,
};
use core::fmt;
use ids::{ChannelId, CharacterId, Class, FamilyId, Gender, ItemInstanceId, MapId};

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
/// Families (task 8.5), mail parcels (task 8.6) and the bazaar (`BazaarList`, `BazaarBuy`, `BazaarClaim`,
/// `BazaarMod`, task 8.8, D167) have their variants here, each carrying the rows' values and the version its optimistic
/// check expects.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RealmWrite {
    /// No realm row: the operation's realm side is the reservation alone (the probe, `realm.probe`).
    #[default]
    None,
    /// Relations set or cleared, all in one transaction.
    Relations(Box<[RelationChange]>),
    /// A parcel made (`mail_parcels`, task 8.6), with the save of the game master whose save logs its item's `created`
    /// and `sent`.
    MailParcelCreate(Box<ParcelRow>),
    /// A parcel claimed, with the save of its receiver that stores the item: only while it is neither claimed nor
    /// deleted (else the save is refused whole).
    MailParcelClaim {
        /// The parcel.
        parcel: u64,
        /// Its receiver.
        receiver: CharacterId,
        /// Its item's number.
        item: u64,
        /// When, in microseconds since the Unix epoch.
        at: i64,
    },
    /// A parcel deleted, with the save of its receiver that logs its item's end: as a claim.
    MailParcelDelete {
        /// The parcel.
        parcel: u64,
        /// Its receiver.
        receiver: CharacterId,
        /// Its item's number.
        item: u64,
        /// When, in microseconds since the Unix epoch.
        at: i64,
    },
    /// Family rows (task 8.5): with a save (founding, an upgrade, the warehouse) or written behind (the rest).
    Family(Box<FamilyWrite>),
    /// A new listing, with its seller's save.
    BazaarList(Box<Listing>),
    /// A sale from a listing at `version`, with the buyer's save.
    BazaarBuy {
        /// The listing.
        listing: u64,
        /// The version the realm decided on.
        version: u64,
        /// How many were bought.
        amount: u16,
        /// The gold paid (held for the seller).
        gold: u64,
    },
    /// A claim (the listing deleted), with its seller's save.
    BazaarClaim {
        /// The listing.
        listing: u64,
        /// Its seller.
        seller: CharacterId,
        /// The version the realm decided on.
        version: u64,
    },
    /// A price change, with its seller's save.
    BazaarMod {
        /// The listing.
        listing: u64,
        /// Its seller.
        seller: CharacterId,
        /// The version the realm decided on.
        version: u64,
        /// The new price of one.
        price: u64,
    },
}

impl RealmWrite {
    /// The family this write disbands, if it does: once it is stored, the write-behind tells the realm
    /// ([`RealmInbound::FamilyDisbanded`]).
    #[must_use]
    pub fn disbands(&self) -> Option<FamilyId> {
        match self {
            Self::Family(write) => match **write {
                crate::family_msg::FamilyWrite::Disband { family, .. } => Some(family),
                _ => None,
            },
            _ => None,
        }
    }

    /// Its name in logs and recordings.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Relations(_) => "relations",
            Self::MailParcelCreate(_) => "mail_parcel_create",
            Self::MailParcelClaim { .. } => "mail_parcel_claim",
            Self::MailParcelDelete { .. } => "mail_parcel_delete",
            Self::Family(write) => write.name(),
            Self::BazaarList(_) => "bazaar_list",
            Self::BazaarBuy { .. } => "bazaar_buy",
            Self::BazaarClaim { .. } => "bazaar_claim",
            Self::BazaarMod { .. } => "bazaar_mod",
        }
    }
}

/// What the search filters read of a listing's item (`c_blist`, `bazaar.toml`'s category tree): computed from the
/// content by the shard that lists it, or by the host that loads it at start (the realm reads no content).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SearchKeys {
    /// Its category (0: none).
    pub category: u8,
    /// Its subcategories (0: none), at most two (a costume is also a male or female one).
    pub subs: [u8; 2],
    /// Its level band (0: none; 1–10 by tens, 11 champion gear, 12–17 champion bands).
    pub level: u8,
    /// Its rarity band (0: none; rarity + 1, or a specialist card's perfection band).
    pub rarity: u8,
    /// Its upgrade band (0: none; upgrade + 1 up to +15).
    pub upgrade: u8,
}

/// Where a listing stands at a time ([`Listing::status`]): the client's codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ListingStatus {
    /// `1`: for sale.
    ForSale = 1,
    /// `2`: everything sold (shown blue).
    SoldOut = 2,
    /// `3`: its sale ended with some unsold (shown red).
    Expired = 3,
}

/// A NosBazaar listing (D167): its item (as the world's item text, `world::items::text`, with its number), what was
/// sold, the gold held for the seller, and the search keys. The realm keeps them all, loaded at start.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Listing {
    /// Its number (an item number the seller's shard took: never twice).
    pub id: u64,
    /// The seller.
    pub seller: CharacterId,
    /// The seller's name (read with the row at start, the seller's own when listed).
    pub seller_name: Box<str>,
    /// The item's number.
    pub item_id: ItemInstanceId,
    /// The item's definition.
    pub vnum: u32,
    /// The item, as the world's item text (its amount the listing's).
    pub item: Box<str>,
    /// How many were listed.
    pub amount: u16,
    /// How many were sold.
    pub sold: u16,
    /// The price of one.
    pub price: u64,
    /// Whether it sells only whole.
    pub package: bool,
    /// Whether it was listed with a medal.
    pub medal: bool,
    /// For how many days.
    pub days: u16,
    /// When it was listed, in microseconds since the Unix epoch.
    pub listed_at: i64,
    /// When its sale ends.
    pub expires_at: i64,
    /// The gold held for the seller.
    pub gold_held: u64,
    /// The sale fee at claim, in percent of the gold held.
    pub sale_fee_percent: u8,
    /// Its version (raised by every change).
    pub version: u64,
    /// What the search filters read.
    pub keys: SearchKeys,
}

impl Listing {
    /// How many are left.
    #[must_use]
    pub const fn left(&self) -> u16 {
        self.amount.saturating_sub(self.sold)
    }

    /// Where it stands at `now` (microseconds since the Unix epoch): sold out, else expired once its end passed, else
    /// for sale.
    #[must_use]
    pub const fn status(&self, now: i64) -> ListingStatus {
        if self.left() == 0 {
            ListingStatus::SoldOut
        } else if now >= self.expires_at {
            ListingStatus::Expired
        } else {
            ListingStatus::ForSale
        }
    }

    /// Whole minutes until its sale ends at `now`; −1 when it is not for sale.
    #[must_use]
    pub const fn minutes_left(&self, now: i64) -> i64 {
        match self.status(now) {
            ListingStatus::ForSale => (self.expires_at - now) / 60_000_000,
            ListingStatus::SoldOut | ListingStatus::Expired => -1,
        }
    }
}

/// A search (`c_blist`), with the page size the content gives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SearchQuery {
    /// The page, from 0.
    pub page: u16,
    /// Listings per page.
    pub page_size: u8,
    /// The category (0 all).
    pub category: u8,
    /// The subcategory (0 all).
    pub sub: u8,
    /// The level band (0 all; 11 every champion band).
    pub level: u8,
    /// The rarity band (0 all).
    pub rarity: u8,
    /// The upgrade band (0 all).
    pub upgrade: u8,
    /// The order: 0 price ascending, 1 price descending, 2 amount ascending, 3 amount descending.
    pub order: u8,
    /// The items the name search matched; none: every item.
    pub vnums: Box<[u32]>,
}

/// What a bazaar operation is ([`BazaarOp`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BazaarOpKind {
    /// `c_reg`: list an item.
    List,
    /// `c_buy`: buy from a listing.
    Buy,
    /// `c_scalc`: claim a listing.
    Claim,
    /// `c_mod`: change a listing's price.
    Modify,
}

impl BazaarOpKind {
    /// Its name in recordings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Buy => "buy",
            Self::Claim => "claim",
            Self::Modify => "modify",
        }
    }

    /// The kind of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "list" => Self::List,
            "buy" => Self::Buy,
            "claim" => Self::Claim,
            "modify" => Self::Modify,
            _ => return None,
        })
    }
}

/// A bazaar operation the realm reserves on its listing (D156, D167): the shard asks with what the player sent; the
/// realm decides, fills in the listing as reserved ([`BazaarOp::listing_as_reserved`]) and the write the character's
/// save carries.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BazaarOp {
    /// What it is.
    pub kind: BazaarOpKind,
    /// The character acting (the seller, or the buyer).
    pub character: CharacterId,
    /// The listing.
    pub listing: u64,
    /// How many (a buy).
    pub amount: u16,
    /// The price of one: the one the buyer saw, or the new one.
    pub price: u64,
    /// The time of the request, in microseconds since the Unix epoch (expiry is decided at it).
    pub now: i64,
    /// The most listings the seller may have (a listing: its tier's).
    pub max_listings: u16,
    /// The page size of the own listings sent after a price change.
    pub page_size: u8,
    /// A listing's new listing; for the others, the listing as the realm reserved it.
    pub item: Option<Box<Listing>>,
    /// A listing's item as the seller chose it: the shard takes the listing from that item only (review R1-3). The
    /// realm carries it untouched; `None` for the others.
    pub source: Option<ListSource>,
    /// The write the character's save carries (the realm's).
    pub write: RealmWrite,
}

/// The item a listing is made from, as the seller chose it (`c_reg`'s pocket and slot), which item was there, and
/// the listing fee the client agreed to (`c_reg`'s `tax`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListSource {
    /// Its pocket.
    pub pocket: ids::Pocket,
    /// Its slot.
    pub slot: u8,
    /// Its number when the listing was asked for.
    pub item: ItemInstanceId,
    /// The listing fee checked at `c_reg`: must still match when reserved.
    pub fee: u64,
}

impl BazaarOp {
    /// The listing as reserved (or as listed).
    #[must_use]
    pub fn listing_as_reserved(&self) -> Option<&Listing> {
        self.item.as_deref()
    }
}

/// What the bazaar asks the realm that reserves nothing (D167).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BazaarRequest {
    /// `c_blist`: a page of the listings for sale at `now`.
    Search {
        /// The player.
        character: CharacterId,
        /// The time, in microseconds since the Unix epoch.
        now: i64,
        /// The search.
        query: Box<SearchQuery>,
    },
    /// `c_slist`: a page of the player's own listings, newest first.
    Mine {
        /// The player.
        character: CharacterId,
        /// The time.
        now: i64,
        /// The page.
        page: u16,
        /// The filter (0 all, else a [`ListingStatus`]).
        filter: u8,
        /// Listings per page.
        page_size: u8,
    },
    /// `c_mod … 0`: the player's listing, to ask the price change's question with its fee.
    Quote {
        /// The player.
        character: CharacterId,
        /// The listing.
        listing: u64,
        /// The new price of one.
        price: u64,
    },
}

/// What the realm answers the bazaar (D167).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BazaarAnswer {
    /// A page of a search.
    Search {
        /// The player.
        character: CharacterId,
        /// The page.
        page: u16,
        /// The time the search was made at.
        now: i64,
        /// The listings, in order.
        listings: Box<[Listing]>,
    },
    /// A page of the player's own listings.
    Mine {
        /// The player.
        character: CharacterId,
        /// The page.
        page: u16,
        /// The time it was made at.
        now: i64,
        /// The listings, newest first.
        listings: Box<[Listing]>,
    },
    /// The listing a price change asks about; none when it is not the player's.
    Quote {
        /// The player.
        character: CharacterId,
        /// The new price of one.
        price: u64,
        /// The listing.
        listing: Option<Box<Listing>>,
    },
    /// A sale was stored: for its seller, wherever it is.
    Sold {
        /// The seller.
        seller: CharacterId,
        /// The listing.
        listing: u64,
        /// The item.
        vnum: u32,
        /// How many.
        amount: u16,
    },
}

impl BazaarAnswer {
    /// The one character it is for.
    #[must_use]
    pub const fn character(&self) -> CharacterId {
        match self {
            Self::Search { character, .. } | Self::Mine { character, .. } | Self::Quote { character, .. } => *character,
            Self::Sold { seller, .. } => *seller,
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
    /// A parcel made, claimed or deleted (task 8.6): the shard of the character it is for writes the rows.
    MailParcel(Box<ParcelOp>),
    /// A family's durable operation (task 8.5): founding, an upgrade bought, a warehouse action.
    Family(Box<FamilyOp>),
    /// A bazaar operation (D167), locking its listing.
    Bazaar(Box<BazaarOp>),
}

/// The probe key whose reservation panics inside the realm: the fault containment's test ([`RealmOp::Probe`]).
pub const PROBE_FAULT: u64 = u64::MAX;

impl RealmOp {
    /// The answer kind of its answers.
    #[must_use]
    pub const fn answer_kind(&self) -> RealmAnswerKind {
        match self {
            Self::Probe { .. } => RealmAnswerKind::Probe,
            Self::MailParcel(_) => RealmAnswerKind::Mail,
            Self::Family(_) => RealmAnswerKind::Families,
            Self::Bazaar(op) => match op.kind {
                BazaarOpKind::List => RealmAnswerKind::BazaarList,
                BazaarOpKind::Buy => RealmAnswerKind::BazaarBuy,
                BazaarOpKind::Claim => RealmAnswerKind::BazaarClaim,
                BazaarOpKind::Modify => RealmAnswerKind::BazaarModify,
            },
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
            Self::MailParcel(op) => ReservationKey {
                domain: match op.action {
                    ParcelAction::Create => "parcel_new",
                    ParcelAction::Claim | ParcelAction::Delete => "parcel",
                },
                id: op.id,
            },
            Self::Family(op) => ReservationKey {
                domain: "family",
                id: op.key(),
            },
            Self::Bazaar(op) => ReservationKey {
                domain: "bazaar",
                id: op.listing,
            },
        }
    }

    /// The realm rows the character's save writes with it, when the realm knows them (a parcel's are the shard's to
    /// make: [`RealmWrite::None`] here).
    #[must_use]
    pub fn write(&self) -> RealmWrite {
        match self {
            Self::Probe { write, .. } => write.clone(),
            Self::MailParcel(_) => RealmWrite::None,
            Self::Family(op) => RealmWrite::Family(Box::new(op.write())),
            Self::Bazaar(op) => op.write.clone(),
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
    /// A whisper or a shout to route (task 8.3, D160).
    Chat(ChatRequest),
    /// A friend or blacklist request (task 8.3, D162).
    Friends(FriendsRequest),
    /// A note or parcel request (task 8.6, D165).
    Mail(MailRequest),
    /// A family request (task 8.5, D163, D164).
    Families(Box<FamiliesRequest>),
    /// A bazaar request that reserves nothing (task 8.8, D167).
    Bazaar(BazaarRequest),
}

/// What the chat system asks the realm (D160, `docs/spec/chat/chat.md`): the lines that cross channels. The shard
/// checked the sender (mute, length, the item); the realm checks the receivers (online, options, blacklists).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ChatRequest {
    /// A whisper (`/Name text`) to the character named `to` (without case).
    Whisper {
        /// The sender.
        from: CharacterId,
        /// Whether the sender is a game master (its whisper passes blocks and blacklists, and shows as one).
        gm: bool,
        /// The receiver's name, as typed.
        to: Box<str>,
        /// The text, checked and cut.
        text: Box<str>,
    },
    /// A shout (a speaker, an item speaker, hero chat) to everyone in `scope` who takes it.
    Shout {
        /// The sender.
        from: CharacterId,
        /// What it is.
        kind: ShoutKind,
        /// Who hears it.
        scope: ShoutScope,
        /// The text, checked and cut.
        text: Box<str>,
    },
}

/// What a shout is: whom it skips and how the shard writes it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShoutKind {
    /// A speaker (`say <receiver> 13 <Speaker> [<name>]: <text>`): skips who blocks speakers or blacklists the sender.
    Speaker,
    /// An item speaker (`sayitemt`): the item and its information packet; skips as a speaker.
    ItemSpeaker {
        /// The item shown.
        vnum: u32,
        /// Its information packet (`e_info …`, `IconInfo <vnum>`).
        info: Box<str>,
    },
    /// Hero chat (`msg 5 [<name>]: <text>`): skips who blocks speakers (not the blacklist: reference servers).
    Hero,
}

/// Who hears a shout (`social.toml` `speaker_scope`, `hero_scope`; owner question 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShoutScope {
    /// Every channel.
    Realm,
    /// One channel.
    Channel(ChannelId),
}

/// What the friends system asks the realm (D162, `docs/spec/social/friends.md`). The realm holds the relations, so it
/// decides; the limits come from the content the shard reads (`social.toml`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FriendsRequest {
    /// `fins 1`: `from` invites `to`.
    Invite {
        /// The inviter.
        from: CharacterId,
        /// The character invited.
        to: CharacterId,
        /// The most friends a list holds.
        max_friends: u16,
    },
    /// `fins 2` or `fins 0`: `invitee` answers `inviter`'s invitation (its shard took the pending invitation).
    Answer {
        /// Who invited.
        inviter: CharacterId,
        /// Who answers.
        invitee: CharacterId,
        /// Accepted (`2`) or refused (`0`).
        accept: bool,
        /// The most friends a list holds.
        max_friends: u16,
    },
    /// `fdel`: `from` deletes its friend `friend` (both rows go).
    Delete {
        /// Who deletes.
        from: CharacterId,
        /// The friend.
        friend: CharacterId,
    },
    /// `blins`: `from` blacklists `target`, online or not.
    Block {
        /// Who blacklists.
        from: CharacterId,
        /// The character.
        target: CharacterId,
        /// The most characters a blacklist holds.
        max_blacklist: u16,
    },
    /// `bldel`: `from` takes `target` off its blacklist.
    Unblock {
        /// Who.
        from: CharacterId,
        /// The character.
        target: CharacterId,
    },
    /// `btk`: a line of friend chat (checked and cut by the shard).
    Talk {
        /// The sender.
        from: CharacterId,
        /// The friend.
        to: CharacterId,
        /// The text.
        text: Box<str>,
    },
}

/// One relation of a character as the store holds it, with the related character's name as it is now (read with the
/// relation: never a stale copy).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoadedRelation {
    /// The related character.
    pub related: CharacterId,
    /// The relation.
    pub relation: RelationType,
    /// Its name.
    pub name: Box<str>,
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
            Self::Mail(
                request @ (MailRequest::Claim { .. } | MailRequest::Delete { .. } | MailRequest::Parcel { .. }),
            ) => Some(RealmAnswer::Refused {
                character: request.character(),
                kind: RealmAnswerKind::Mail,
                why,
            }),
            Self::Families(request) => Some(RealmAnswer::Families(Box::new(
                crate::family_msg::FamiliesAnswer::Refused {
                    to: request.character(),
                    why: crate::family_msg::FamilyRefusal::Busy,
                },
            ))),
            Self::Presence(_)
            | Self::Broadcast { .. }
            | Self::Chat(_)
            | Self::Friends(_)
            | Self::Mail(_)
            | Self::Bazaar(_) => None,
        }
    }

    /// Whether the host must never refuse it (a full inbox takes it all the same): a presence report, and a family
    /// member's entry or exit (its shard's family cache and the members' `gcon` would go stale; R1-14).
    #[must_use]
    pub fn is_never_refused(&self) -> bool {
        match self {
            Self::Presence(_) => true,
            Self::Families(request) => matches!(**request, crate::family_msg::FamiliesRequest::Online { .. }),
            _ => false,
        }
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
    /// The character is not in the world on the shard that asked (it left, or a takeover moved it): nobody there could
    /// save the operation, so nothing is reserved (D156).
    Absent,
    /// What it is about changed or is gone (a listing sold, expired, claimed, repriced, or with too few left).
    Changed,
    /// A limit is reached (too many listings).
    Limit,
    /// The character may not (its own listing to buy, another's to claim or change, a change after a sale).
    Forbidden,
}

impl Refusal {
    /// Its name in recordings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Taken => "taken",
            Self::Failed => "failed",
            Self::Absent => "absent",
            Self::Changed => "changed",
            Self::Limit => "limit",
            Self::Forbidden => "forbidden",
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
    /// Chat's answers ([`ChatAnswer`]).
    Chat,
    /// Friends' answers ([`FriendsAnswer`]).
    Friends,
    /// Mail's answers ([`MailAnswer`], the parcels' reservations).
    Mail,
    /// Families' answers ([`FamiliesAnswer`]) and their operations.
    Families,
    /// The bazaar's answers ([`BazaarAnswer`]).
    Bazaar,
    /// A bazaar listing's reservation ([`BazaarOpKind::List`]).
    BazaarList,
    /// A bazaar purchase's.
    BazaarBuy,
    /// A bazaar claim's.
    BazaarClaim,
    /// A bazaar price change's.
    BazaarModify,
}

impl RealmAnswerKind {
    /// Its name in recordings and logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Deliver => "deliver",
            Self::Probe => "probe",
            Self::Chat => "chat",
            Self::Friends => "friends",
            Self::Mail => "mail",
            Self::Families => "families",
            Self::Bazaar => "bazaar",
            Self::BazaarList => "bazaar_list",
            Self::BazaarBuy => "bazaar_buy",
            Self::BazaarClaim => "bazaar_claim",
            Self::BazaarModify => "bazaar_modify",
        }
    }

    /// The kind of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "deliver" => Self::Deliver,
            "probe" => Self::Probe,
            "chat" => Self::Chat,
            "friends" => Self::Friends,
            "mail" => Self::Mail,
            "families" => Self::Families,
            "bazaar" => Self::Bazaar,
            "bazaar_list" => Self::BazaarList,
            "bazaar_buy" => Self::BazaarBuy,
            "bazaar_claim" => Self::BazaarClaim,
            "bazaar_modify" => Self::BazaarModify,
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
    /// Chat for players of the shard.
    Chat(ChatAnswer),
    /// Friends and blacklist for players of the shard.
    Friends(FriendsAnswer),
    /// Notes and parcels for a player of the shard.
    Mail(MailAnswer),
    /// Families for players of the shard.
    Families(Box<FamiliesAnswer>),
    /// The bazaar's answer for a player of the shard.
    Bazaar(BazaarAnswer),
}

/// Why a whisper did not go (the sender is told; nothing is echoed: D160).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WhisperRefusal {
    /// Nobody of that name is online.
    Offline,
    /// The receiver blocks whispers.
    Blocked,
    /// The receiver blacklists the sender.
    Blacklisted,
}

/// Chat the realm routed (D160).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ChatAnswer {
    /// To the sender: its whisper did not go.
    WhisperRefused {
        /// The sender.
        sender: CharacterId,
        /// Why.
        why: WhisperRefusal,
    },
    /// To the sender: its whisper went (its echo; the receiver's channel when it is another).
    WhisperSent {
        /// The sender.
        sender: CharacterId,
        /// The receiver's name.
        to: Box<str>,
        /// The receiver's channel, when not the sender's.
        channel: Option<ChannelId>,
        /// The text.
        text: Box<str>,
    },
    /// To the receiver: a whisper.
    Whisper {
        /// The receiver.
        receiver: CharacterId,
        /// The sender.
        from: CharacterId,
        /// The sender's name.
        name: Box<str>,
        /// Whether the sender is a game master.
        gm: bool,
        /// The sender's channel, when not the receiver's.
        channel: Option<ChannelId>,
        /// The text.
        text: Box<str>,
    },
    /// A shout, for these players of the shard (in character order).
    Shout {
        /// The receivers.
        receivers: Box<[CharacterId]>,
        /// The sender.
        from: CharacterId,
        /// The sender's name.
        name: Box<str>,
        /// What it is.
        kind: ShoutKind,
        /// The text.
        text: Box<str>,
    },
}

/// A message of the friend and blacklist windows (`info`), by what happened.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FriendNotice {
    /// The friend list is full.
    ListFull,
    /// The other's friend list is full.
    TargetListFull,
    /// The player blacklists the other.
    Blocking,
    /// The other blacklists the player.
    Blocked,
    /// Already friends (the other's name).
    AlreadyFriend(Box<str>),
    /// The other blocks friend requests.
    RequestBlocked,
    /// A friendship was made.
    Added,
    /// The invitation was refused.
    Refused,
    /// A friend was deleted.
    Deleted,
    /// A character was blacklisted (its name).
    BlacklistAdded(Box<str>),
    /// A character was taken off the blacklist.
    BlacklistDeleted,
    /// The blacklist is full.
    BlacklistFull,
    /// Friend chat to a character not a friend.
    NotFriend,
    /// Friend chat to a friend offline.
    NotConnected,
}

/// A friend list's line ([`FriendsAnswer::Lists`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FriendLine {
    /// The friend.
    pub character: CharacterId,
    /// Friend or spouse.
    pub relation: RelationType,
    /// Whether it is online.
    pub online: bool,
    /// Its name.
    pub name: Box<str>,
}

/// Friends and blacklist the realm decided (D162).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FriendsAnswer {
    /// A message for one player.
    Notice {
        /// The player.
        to: CharacterId,
        /// What.
        notice: FriendNotice,
    },
    /// `invitee` is invited by `inviter`: its shard keeps the invitation and asks (`dlg`).
    Invited {
        /// The character invited.
        invitee: CharacterId,
        /// The inviter.
        inviter: CharacterId,
        /// The inviter's name.
        name: Box<str>,
    },
    /// A player's lists, whole (`finit`, `blinit`; its shard's blacklist cache).
    Lists {
        /// The player.
        character: CharacterId,
        /// Its friends and spouses, by character.
        friends: Box<[FriendLine]>,
        /// Its blacklist, by character: each with its name.
        blacklist: Box<[(CharacterId, Box<str>)]>,
    },
    /// A friend came online or went offline: for these players of the shard (`finfo` and a chat line).
    Status {
        /// The players told.
        to: Box<[CharacterId]>,
        /// The friend.
        friend: CharacterId,
        /// Its name.
        name: Box<str>,
        /// Online now.
        online: bool,
    },
    /// A line of friend chat for `to` (`talk`).
    Talk {
        /// The receiver.
        to: CharacterId,
        /// The sender.
        from: CharacterId,
        /// The text.
        text: Box<str>,
    },
}

impl ChatAnswer {
    /// The one character it is for, if one.
    #[must_use]
    pub const fn character(&self) -> Option<CharacterId> {
        match self {
            Self::WhisperRefused { sender, .. } | Self::WhisperSent { sender, .. } => Some(*sender),
            Self::Whisper { receiver, .. } => Some(*receiver),
            Self::Shout { .. } => None,
        }
    }
}

impl FriendsAnswer {
    /// The one character it is for, if one.
    #[must_use]
    pub const fn character(&self) -> Option<CharacterId> {
        match self {
            Self::Notice { to, .. } | Self::Talk { to, .. } => Some(*to),
            Self::Invited { invitee, .. } => Some(*invitee),
            Self::Lists { character, .. } => Some(*character),
            Self::Status { .. } => None,
        }
    }
}

impl RealmAnswer {
    /// The kind that says which handler takes it.
    #[must_use]
    pub const fn kind(&self) -> RealmAnswerKind {
        match self {
            Self::Deliver { .. } => RealmAnswerKind::Deliver,
            Self::Reserved { op, .. } => op.answer_kind(),
            Self::Refused { kind, .. } => *kind,
            Self::Chat(_) => RealmAnswerKind::Chat,
            Self::Friends(_) => RealmAnswerKind::Friends,
            Self::Mail(_) => RealmAnswerKind::Mail,
            Self::Families(_) => RealmAnswerKind::Families,
            Self::Bazaar(_) => RealmAnswerKind::Bazaar,
        }
    }

    /// The character it is for, if one.
    #[must_use]
    pub const fn character(&self) -> Option<CharacterId> {
        match self {
            Self::Deliver { .. } => None,
            Self::Reserved { character, .. } | Self::Refused { character, .. } => Some(*character),
            Self::Chat(answer) => answer.character(),
            Self::Friends(answer) => answer.character(),
            Self::Mail(answer) => Some(answer.character()),
            Self::Families(answer) => answer.character(),
            Self::Bazaar(answer) => Some(answer.character()),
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
    /// A character's relations as stored, read for [`RealmOutbound::Load`] after every realm write queued before it.
    /// Never refused.
    Loaded {
        /// The character.
        character: CharacterId,
        /// Its relations, by related character.
        relations: Box<[LoadedRelation]>,
    },
    /// Reading `character`'s relations failed after retries: kept unloaded (fail-closed) so a later entry retries.
    LoadFailed {
        /// The character.
        character: CharacterId,
    },
    /// A character was deleted from the character screen: purge cached relations referencing it and refresh online
    /// lists; it leaves its family (R1-2).
    CharacterDeleted {
        /// The deleted character.
        character: CharacterId,
        /// When, in microseconds since the Unix epoch (its family's history line).
        at: crate::family_msg::Wall,
    },
    /// The write-behind's answer to a [`RealmOutbound::Mail`] job (task 8.6). Never refused.
    Mail(MailDone),
    /// The write-behind stored a family's disbanding ([`crate::family_msg::FamilyWrite::Disband`]): its name, held
    /// since, may be founded again (the store's `families_name_lower_uniq` no longer holds it). Never refused; not
    /// sent when the write was dropped (the name stays held until the realm restarts and loads the families again).
    FamilyDisbanded {
        /// The family disbanded.
        family: ids::FamilyId,
    },
    /// A committed content change touched what the bazaar's search keys come from (the item definitions or
    /// `bazaar.toml`): the listings' keys as the new version computes them, those that changed only, by listing
    /// number; a listing reserved and not stored yet takes its new keys too (review R1-10). Never refused.
    ReindexBazaar {
        /// Each listing's new keys.
        keys: Box<[(u64, SearchKeys)]>,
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
    /// Read a character's relations through the same worker, after the writes before it, and answer
    /// [`RealmInbound::Loaded`] (D162: loaded at the character's first entry, kept while the realm runs).
    Load(CharacterId),
    /// Hand a mail job to the write-behind worker, after the writes before it; it answers [`RealmInbound::Mail`].
    Mail(MailJob),
    /// A fault was contained; the host logs it.
    Fault(RealmFault),
}
