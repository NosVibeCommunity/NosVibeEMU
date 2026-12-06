//! [`Interaction`]: what a player is in the middle of with the server, boxed on its row (`Player::interaction`, D133,
//! D141): the answer of a durable action held until the save that holds its outcome is stored, and the outcomes a
//! game master forced for its next attempts (D143). Task 7.3 adds the open window here. Never saved: a held answer's
//! state is in the snapshot it waits for (`docs/spec/economy/durability.md`).

use std::collections::VecDeque;

/// The answer of a durable action (D141): the packets a handler wrote through `Ctx::hold`, packed for the player's
/// session, released to its output once a save at or above `version` is stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldAnswer {
    /// The packets, written in the player's codepage and packed, as its output would take them.
    pub(crate) bytes: Vec<u8>,
    /// The save that holds the outcome: `None` until the engine sent it at the end of the step.
    pub(crate) version: Option<u64>,
    /// Whether a save of it failed (the player was told once; the engine sends it again until it is stored).
    pub(crate) delayed: bool,
}

impl HeldAnswer {
    /// A held answer as a recording restores it.
    #[must_use]
    pub const fn restore(bytes: Vec<u8>, version: Option<u64>, delayed: bool) -> Self {
        Self {
            bytes,
            version,
            delayed,
        }
    }

    /// The packed packets.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The save it waits for, once sent.
    #[must_use]
    pub const fn version(&self) -> Option<u64> {
        self.version
    }

    /// Whether a save of it failed.
    #[must_use]
    pub const fn is_delayed(&self) -> bool {
        self.delayed
    }
}

/// An outcome a game master forces for a player's next attempt (`upgrade.force`, development only, D143): the
/// attempt takes it without drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ForcedOutcome {
    /// It succeeds.
    Success,
    /// It fails (what a failure does is the system's rule).
    Fail,
    /// Equipment: it becomes fixed.
    Fixed,
    /// It destroys the item.
    Destroy,
    /// It ruins the item (rune carving).
    Ruin,
    /// It lowers the item (tattoos, the shell upgrade).
    Downgrade,
    /// A draw takes this value.
    Value(u32),
}

impl ForcedOutcome {
    /// The outcome of its name (`success`, ..., or a number for a draw).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "success" => Self::Success,
            "fail" => Self::Fail,
            "fixed" => Self::Fixed,
            "destroy" => Self::Destroy,
            "ruin" => Self::Ruin,
            "downgrade" => Self::Downgrade,
            number => Self::Value(number.parse().ok()?),
        })
    }

    /// Its name, as [`ForcedOutcome::parse`] reads it (a draw's value as its number).
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Success => "success".into(),
            Self::Fail => "fail".into(),
            Self::Fixed => "fixed".into(),
            Self::Destroy => "destroy".into(),
            Self::Ruin => "ruin".into(),
            Self::Downgrade => "downgrade".into(),
            Self::Value(value) => value.to_string(),
        }
    }
}

/// The most attempts one `upgrade.force` call forces.
pub const MAX_FORCED: u16 = 1000;

/// What a player is in the middle of with the server (see the module documentation). The row keeps it boxed and only
/// while something is in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interaction {
    /// The answer held until its save is stored.
    pub(crate) held: Option<HeldAnswer>,
    /// The forced outcomes of its next attempts, in order, each with how many attempts take it.
    pub(crate) forced: VecDeque<(ForcedOutcome, u16)>,
}

impl Interaction {
    /// Whether nothing is in it (the row drops the box then).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held.is_none() && self.forced.is_empty()
    }

    /// The held answer, if any.
    #[must_use]
    pub const fn held(&self) -> Option<&HeldAnswer> {
        self.held.as_ref()
    }

    /// The forced outcomes, in order, with their counts.
    pub fn forced(&self) -> impl ExactSizeIterator<Item = (ForcedOutcome, u16)> + '_ {
        self.forced.iter().copied()
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.held.as_ref().map_or(0, |held| held.bytes.capacity())
            + self.forced.capacity() * size_of::<(ForcedOutcome, u16)>()
    }
}
