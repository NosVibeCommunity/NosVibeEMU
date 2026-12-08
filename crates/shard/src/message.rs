//! The messages of a shard: [`Inbound`] (its inbox) and [`Outbound`] (what the host does after a step).

use content::{CellPos, Content, Diff};
use core::fmt;
use game_api::{CommandError, DisconnectReason};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, ItemVnum, MapId};
use proto::Region;
use std::sync::Arc;
use world::items::{IdRun, ItemsSnapshot};
use world::{Levels, ProgressRecord, Role, SessionId};

/// A character as stored, as the shard receives it on entry. The shard's own type: the host converts from the
/// database's, so game crates never see `persistence`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterRecord {
    /// Its ID.
    pub id: CharacterId,
    /// Its name.
    pub name: Box<str>,
    /// Its class.
    pub class: Class,
    /// Its gender.
    pub gender: Gender,
    /// Its hair style.
    pub hair_style: HairStyle,
    /// Its hair colour.
    pub hair_color: HairColor,
    /// Level.
    pub level: u8,
    /// Job level.
    pub job_level: u8,
    /// Hero level.
    pub hero_level: u8,
    /// Hit points.
    pub hp: u32,
    /// Mana points.
    pub mp: u32,
    /// The map it was saved on.
    pub map: MapId,
    /// The cell it was saved on.
    pub cell: CellPos,
    /// Its items and tattoos as stored, and the item events of an older session it carries on (a takeover). Boxed:
    /// every inbox message is as large as the largest.
    pub items: Box<ItemsSnapshot>,
    /// Its learned skills, quick bar and saved buffs as stored (`characters.extra` version 3). Boxed, as the items.
    pub progress: Box<ProgressRecord>,
    /// The stored save version (0: never saved by the world, a new character).
    pub save_version: u64,
}

/// A command call waiting for its answer: the host's number for it, given back in [`Outbound::Reply`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub u64);

/// The caller of a command, as the host names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandCaller {
    /// A player in game, by session (its `$` line).
    Session(SessionId),
    /// The operator or an agent (MCP, the CLI).
    Operator,
    /// A player of another shard, by its role: the front end checked the role against the command's, so it runs for
    /// the operator here, with that role for a command that acts on someone only below it (`session.kick`).
    OnBehalf(Role),
}

/// A content version to switch to, and what changed from the one the shard runs on ([`Inbound::Commit`]).
#[derive(Clone)]
pub struct Commit {
    /// The new version.
    pub content: Arc<Content>,
    /// What changed from the version before it: what the reconcilers repair.
    pub diff: Arc<Diff>,
}

impl PartialEq for Commit {
    /// The same version (number and digest) with the same diff.
    fn eq(&self, other: &Self) -> bool {
        self.content.version() == other.content.version()
            && self.content.digest() == other.content.digest()
            && self.diff == other.diff
    }
}

impl Eq for Commit {}

impl fmt::Debug for Commit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Commit")
            .field("version", &self.content.version())
            .field("digest", &format_args!("{:016x}", self.content.digest()))
            .field("parts", &self.diff.parts().collect::<Vec<_>>())
            .finish()
    }
}

/// Why a save did not reach the database (the host's save worker gave up, or a later session took the character).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveFailed;

/// What became of a save that is not lost ([`Inbound::SaveDone`]): stored, or replaced by a newer snapshot of the same
/// session before it was written (D141: only a stored one releases a held answer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    /// It is stored, under this version: the snapshot's, or above it when the worker found an older session's later
    /// save stored and wrote this one over it; the shard numbers its next saves above it.
    Stored(u64),
    /// It was not written: a newer snapshot of the same session waits and is written instead. That one holds this
    /// one's state too, and is answered itself.
    Superseded,
}

/// A message to a shard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inbound {
    /// A character enters the world (the lobby's hand-over).
    Enter {
        /// The session the host numbered.
        session: SessionId,
        /// The account.
        account: AccountId,
        /// What the account may do.
        role: Role,
        /// The character as stored.
        character: CharacterRecord,
        /// The highest save version the host's worker took for the character (an older session's saves, still being
        /// written or written since the row was read): the shard numbers its saves above it and above the stored
        /// version. 0 when none.
        save_floor: u64,
        /// The channel, one of the shard's.
        channel: ChannelId,
        /// The client's region (its codepage).
        region: Region,
    },
    /// The session's inbound queue went from empty to non-empty: take its lines ([`PacketQueues::take`]).
    Packets {
        /// The session.
        session: SessionId,
    },
    /// The session's connection ended.
    Exit {
        /// The session.
        session: SessionId,
    },
    /// A command to run.
    Command {
        /// The host's number for the answer.
        id: CommandId,
        /// Its name.
        name: Box<str>,
        /// Its arguments.
        args: Box<str>,
        /// Who runs it.
        caller: CommandCaller,
    },
    /// The answer of the host's save worker to [`Outbound::Save`].
    SaveDone {
        /// The character.
        character: CharacterId,
        /// The session whose snapshot it was: an answer reaches only the player of that session (a later session of
        /// the same character never takes an older one's answer, nor its held answer's release).
        session: SessionId,
        /// The version saved.
        version: u64,
        /// Stored or superseded (contract change of D141: only a stored version releases a held answer), or failed.
        result: Result<Saved, SaveFailed>,
    },
    /// The server stops: everyone still in the world leaves with a final save.
    Shutdown,
    /// A new content version (`docs/spec/content/reload.md` §4): the shard switches to it at once and queues the
    /// reconcile work of what changed ([`crate::Shard::run_reconciles`]). Cannot fail.
    Commit(Commit),
    /// A block of item numbers for the shard (D66): the host's answer to [`Outbound::ItemIds`], or the first block it
    /// sends at the start.
    ItemIds {
        /// The numbers, as runs of consecutive ones.
        runs: Box<[IdRun]>,
    },
    /// No new instance of these items is made until the next commit or the reload's [`Inbound::ItemLift`] (D67, PR #12
    /// P3): the host blocks the items a production commit removes before it counts their instances a last time; the
    /// commit lifts it itself (`docs/spec/content/reload.md` §2, "Removed items"). Ignored when a reload as late or later
    /// was seen (`world::items::ItemBlock`, PR #12 Q1).
    ItemBlock {
        /// The reload's generation: each reload that blocks takes a higher one.
        generation: u64,
        /// The items.
        vnums: Box<[ItemVnum]>,
    },
    /// A new day began at the configured time (`[world] day_starts_at`, in the zone of `[world] utc_offset_minutes`), or
    /// the shard started: the day's number (days since 1970-01-01 in that zone, counted from that time). The specialist points
    /// refill once per day on it (D109, `docs/spec/specialists/points.md` §3). Game code has no wall clock (`AGENTS.md`
    /// §1.6): this message is its only source of the day, and a recording keeps it.
    DayChanged {
        /// The day.
        day: u32,
    },
    /// The reload of this generation was refused or abandoned before its commit: its block is lifted, unless a later
    /// reload's block holds now (PR #12 Q1).
    ItemLift {
        /// The reload's generation.
        generation: u64,
    },
    /// The realm's answer (D154): a delivery the engine writes to its players, or an answer for the system registered
    /// for its kind (`game_api::Registrar::realm_answer`).
    Realm(realm::RealmAnswer),
}

/// The part of a character the world saves: its position on a base map (`docs/spec/world/runtime.md`, "Saves"), its
/// HP and MP, its levels, its items and tattoos, the item events not known to be stored (`docs/spec/world/saves.md` §4), and its
/// experience, gold, skills, quick bar and saved buffs. Later phases add their fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveSnapshot {
    /// The map.
    pub map: MapId,
    /// The cell.
    pub cell: CellPos,
    /// Hit points.
    pub hp: u32,
    /// Mana points.
    pub mp: u32,
    /// Its level, job level and hero level.
    pub levels: Levels,
    /// Every item, the tattoos, and every event not known to be stored, each keyed.
    pub items: ItemsSnapshot,
    /// The learned skills, the quick bar, the saved buffs with the time each has left.
    pub progress: ProgressRecord,
    /// Its class (a game master may change it: `player.class`).
    pub class: Class,
    /// Its gender (a game master's `player.gender`).
    pub gender: Gender,
    /// Its hair style (a change to adventurer resets it; a game master's `player.hair_style`).
    pub hair_style: HairStyle,
    /// Its hair colour (a game master's `player.hair_color`).
    pub hair_color: HairColor,
}

/// One character's part of a save: whose, of which session, what, under which version (D156: a joint save has two, a
/// save with realm rows one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavePart {
    /// The character.
    pub character: CharacterId,
    /// The session whose snapshot it is: [`Inbound::SaveDone`] names it back.
    pub session: SessionId,
    /// What to save.
    pub snapshot: SaveSnapshot,
    /// Its version: above every earlier one of the character.
    pub version: u64,
}

/// A part of a joint save ([`Outbound::SaveJoint`]).
pub type JointPart = SavePart;

/// A joint save's number on its shard, from 1 (logs and recordings).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JointId(pub u64);

/// A fault contained by the shard: a handler (or the engine) panicked (`docs/spec/world/runtime.md`, "Faults").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultReport {
    /// The system whose code was running (`engine` for the shard's own).
    pub system: &'static str,
    /// What it was running.
    pub during: &'static str,
    /// The panic's message.
    pub message: String,
    /// The map instance that was dropped, by map and channel, if the fault had one.
    pub instance: Option<(MapId, ChannelId)>,
    /// How many players stood on it and were moved to the safe place (or disconnected, on a second fault).
    pub players: usize,
}

/// What the host does after a step, in order. Output bytes are not here: the host takes them with
/// [`crate::Shard::flush_output`] first.
///
/// `Save` is the largest and the most frequent: a box would cost an allocation per save to shrink a list the shard
/// keeps (and reuses) for one step.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::large_enum_variant, reason = "see the type's documentation")]
pub enum Outbound {
    /// Save a snapshot of a character; answer with [`Inbound::SaveDone`]. A newer version replaces a queued older one.
    Save {
        /// The character.
        character: CharacterId,
        /// The session whose snapshot it is: [`Inbound::SaveDone`] names it back.
        session: SessionId,
        /// What to save.
        snapshot: SaveSnapshot,
        /// Its version: above every earlier one of the character.
        version: u64,
    },
    /// The entry was refused: the character never stood in the world. Close the connection.
    Refused {
        /// The session.
        session: SessionId,
        /// Why.
        reason: DisconnectReason,
    },
    /// End a connection; its exit comes back as [`Inbound::Exit`].
    Disconnect {
        /// The session.
        session: SessionId,
        /// Why.
        reason: DisconnectReason,
    },
    /// A character left the world. The session's leave completes once `final_save` (if any) is answered (D22): the
    /// final save sent now, or else the newest save still unanswered.
    Left {
        /// The session.
        session: SessionId,
        /// The character.
        character: CharacterId,
        /// The version of its final save, if one was sent.
        final_save: Option<u64>,
    },
    /// Move a session to another channel once `after_save` (if any) is durable (D22): the save sent now, or else the
    /// newest save still unanswered.
    ChannelMove {
        /// The session.
        session: SessionId,
        /// The channel.
        channel: ChannelId,
        /// The save to wait for.
        after_save: Option<u64>,
    },
    /// A command's answer.
    Reply {
        /// The host's number for the call.
        id: CommandId,
        /// The answer.
        result: Result<String, CommandError>,
    },
    /// A fault was contained; the host logs it.
    Fault(FaultReport),
    /// After [`Inbound::Shutdown`]: the shard has nothing left and stops.
    Stopped,
    /// The shard has fewer than half a block of item numbers left: reserve `count` more and send them
    /// ([`Inbound::ItemIds`]). Asked once until answered.
    ItemIds {
        /// How many.
        count: u32,
    },
    /// Save two characters in one transaction, both or neither (D156: a trade); answer each part with
    /// [`Inbound::SaveDone`]. A later save of either is written as a joint of both until this one is stored.
    SaveJoint {
        /// The two parts.
        saves: Box<[JointPart; 2]>,
        /// Its number.
        id: JointId,
    },
    /// Save a character with the realm rows of an operation the realm reserved, in one transaction (D156); answer the
    /// shard with [`Inbound::SaveDone`] and the realm with `realm::RealmInbound::WriteDone`.
    SaveWith {
        /// The character's part.
        save: Box<SavePart>,
        /// The realm rows.
        realm: realm::RealmWrite,
        /// The operation.
        op_id: realm::RealmOpId,
    },
    /// Tell the realm an operation it reserved for this shard will never be saved (`realm::RealmInbound::WriteDone`
    /// with `realm::WriteResult::Abandoned`): its answer was handled without a [`Outbound::SaveWith`] (its character
    /// left, its handler gave up or faulted) or reached a stopped shard. The realm releases its reservation (D156).
    Abandoned {
        /// The operation.
        op_id: realm::RealmOpId,
    },
    /// Carry a request to the realm's inbox (D154), in the order emitted; the host answers a refused one itself
    /// (`realm::RealmRequest::refused`).
    Realm {
        /// The request.
        request: realm::RealmRequest,
    },
}

/// The lines a session sent since the shard last took them: a reusable buffer the host's inbound queue swaps with the
/// shard's, so a warm session allocates nothing per packet (D30).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PacketBatch {
    text: String,
    ends: Vec<u32>,
}

impl PacketBatch {
    /// An empty batch.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            text: String::new(),
            ends: Vec::new(),
        }
    }

    /// Appends a line (a whole packet, header first, without the client's packet number).
    ///
    /// # Panics
    /// When the batch would hold 4 GiB of text (the host's queue limit is far below).
    pub fn push(&mut self, line: &str) {
        self.text.push_str(line);
        self.ends
            .push(u32::try_from(self.text.len()).expect("a packet batch holds less than 4 GiB"));
    }

    /// The lines, in the order sent.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        let mut start = 0;
        self.ends.iter().map(move |&end| {
            let end = end as usize;
            let line = self.text.get(start..end).unwrap_or_default();
            start = end;
            line
        })
    }

    /// How many lines.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    /// Whether it holds no line.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// The bytes of text it holds (what a queue limit counts).
    #[must_use]
    pub fn text_len(&self) -> usize {
        self.text.len()
    }

    /// Empties it, keeping its capacity.
    pub fn clear(&mut self) {
        self.text.clear();
        self.ends.clear();
    }
}

/// The sessions' inbound queues, as the shard reaches them: the host's (`runtime`) or the simulator's.
pub trait PacketQueues {
    /// Moves the lines `session` queued into `batch` (empty when given), typically by swapping buffers.
    fn take(&mut self, session: SessionId, batch: &mut PacketBatch);
}

/// No queues: every session has sent nothing. For hosts and tests that send no packets.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoPackets;

impl PacketQueues for NoPackets {
    fn take(&mut self, _: SessionId, _: &mut PacketBatch) {}
}
