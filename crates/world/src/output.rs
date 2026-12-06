//! Per-session output buffers and audiences: what a step sends, collected until the host flushes it.

use crate::instance::MapInstanceId;
use crate::player::{PlayerKey, SessionId};
use proto::Codepage;

/// Who a packet goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    /// One player.
    Player(PlayerKey),
    /// Every player of a map instance (the audience of this phase, D19), and of its linked instance
    /// ([`crate::World::linked_instance`]: the base instance of the linked map on the same channel).
    Map(MapInstanceId),
    /// Every player of a map instance and of its linked instance but one (the one who acted).
    MapExcept(MapInstanceId, PlayerKey),
    /// Every player of a map instance, never those of its linked instance: what differs across the link (the `in`
    /// a linked map's players get, `docs/spec/world/visibility.md` §2), or what belongs to the instance alone.
    Instance(MapInstanceId),
    /// Every player of a map instance but one, never those of its linked instance.
    InstanceExcept(MapInstanceId, PlayerKey),
    /// Every player of the shard.
    Shard,
    /// Every player of the shard but one (the one who acted: an upgrade's shout, whose own copy waits in its held
    /// answer).
    ShardExcept(PlayerKey),
}

/// The most bytes one session may collect in one step before it is cut off: a step that produces more for one client
/// is a bug or a flood, and the client could not read it in time anyway. The host disconnects such a session.
pub const OUTPUT_LIMIT: usize = 256 * 1024;

/// The capacity a session's buffer keeps after a quiet step; a buffer a burst grew beyond it shrinks back at the first
/// flush of less than a quarter of it, or at the first flush that finds it empty, at most
/// [`OUTPUT_SHRINKS_PER_FLUSH`] per flush (the rest in the next ones), so an idle session holds little and a busy one
/// does not reallocate every step.
pub const OUTPUT_KEEP: usize = 4 * 1024;

/// The most grown buffers one flush shrinks back to [`OUTPUT_KEEP`], idle and quiet alike: after a burst grew hundreds
/// of them, the rest wait listed for the next flushes instead of reallocating in one step.
pub const OUTPUT_SHRINKS_PER_FLUSH: usize = 8;

/// One session's output for the host, after a step.
#[derive(Debug)]
pub struct Flushed<'a> {
    /// The session.
    pub session: SessionId,
    /// The session's codepage (the text of its packets is in it).
    pub codepage: Codepage,
    /// Packed server packets, ready for the connection's queue: whole packets only.
    pub bytes: &'a [u8],
    /// Whether output was dropped because the session reached [`OUTPUT_LIMIT`] in this step.
    pub overflowed: bool,
}

/// A session's output buffer.
#[derive(Debug, Default)]
pub(crate) struct Output {
    pub(crate) bytes: Vec<u8>,
    pub(crate) overflowed: bool,
    /// Whether the world lists it as grown beyond [`OUTPUT_KEEP`], to shrink once the session goes quiet.
    pub(crate) listed: bool,
}

impl Output {
    /// Appends `bytes`; whether the buffer was empty before (so the session joins the pending list).
    pub(crate) fn push(&mut self, bytes: &[u8]) -> bool {
        let was_empty = self.bytes.is_empty() && !self.overflowed;
        if self.bytes.len() + bytes.len() > OUTPUT_LIMIT {
            self.overflowed = true;
        } else {
            self.bytes.extend_from_slice(bytes);
        }
        was_empty
    }

    /// Empties the buffer after a flush; whether it must now be listed as grown (it kept a burst's capacity and was
    /// not listed yet). When `shrink_budget` is non-zero and the step was quiet, shrinks immediately and decrements
    /// the budget (shared with the idle buffers of the same flush); otherwise leaves it listed so a crowded map does
    /// not reallocate hundreds of buffers in one flush.
    pub(crate) fn clear(&mut self, shrink_budget: &mut usize) -> bool {
        let quiet = self.bytes.len() < OUTPUT_KEEP / 4;
        self.bytes.clear();
        self.overflowed = false;
        if quiet && self.bytes.capacity() > OUTPUT_KEEP && *shrink_budget > 0 {
            *shrink_budget -= 1;
            self.shrink();
            return false;
        }
        let list = self.bytes.capacity() > OUTPUT_KEEP && !self.listed;
        self.listed |= list;
        list
    }

    /// Whether nothing was written to it since the last flush.
    pub(crate) fn is_idle(&self) -> bool {
        self.bytes.is_empty() && !self.overflowed
    }

    /// Gives back the capacity beyond [`OUTPUT_KEEP`].
    pub(crate) fn shrink(&mut self) {
        if self.bytes.capacity() > OUTPUT_KEEP {
            self.bytes.shrink_to(OUTPUT_KEEP);
        }
        self.listed = false;
    }
}

/// The codepages, in a fixed order: a broadcast writes its text once per codepage present in its audience.
pub(crate) const CODEPAGES: [Codepage; 4] = [
    Codepage::Windows1250,
    Codepage::Windows1251,
    Codepage::Windows1252,
    Codepage::Windows1254,
];

/// Whether `codepage` is `CODEPAGES[index]`; a codepage added to `proto` fails to compile here until it is listed.
pub(crate) const fn codepage_index(codepage: Codepage) -> usize {
    match codepage {
        Codepage::Windows1250 => 0,
        Codepage::Windows1251 => 1,
        Codepage::Windows1252 => 2,
        Codepage::Windows1254 => 3,
    }
}
