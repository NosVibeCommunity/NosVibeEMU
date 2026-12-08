//! [`Interaction`]: what a player is in the middle of with the server, boxed on its row (`Player::interaction`, D133,
//! D141): the answer of a durable action held until the save that holds its outcome is stored, and the outcomes a
//! game master forced for its next attempts (D143), and the window the server last opened for it (D133,
//! `docs/spec/npcs/windows.md`). Never saved: a held answer's state is in the snapshot it waits for
//! (`docs/spec/economy/durability.md`); a window is the client's and closes with the session.

use crate::NpcKey;
use crate::time::GameTime;
use content::ContentVersion;
use ids::{CharacterId, ItemInstanceId, ItemVnum, Pocket};
use std::collections::VecDeque;

/// The answer of a durable action (D141): the packets a handler wrote through `Ctx::hold`, packed for the player's
/// session, released to its output once a save at or above `version` is stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldAnswer {
    /// The packets, written in the player's codepage and packed, as its output would take them.
    pub(crate) bytes: Vec<u8>,
    /// The first save that holds the outcome: `None` until the engine sent it at the end of the step; a retry keeps it
    /// (every later snapshot holds the outcome too).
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

/// What a window the server opened lets the player do next (D133): the request that opens one sets it, the next
/// replaces it, leaving the map clears it. Each request it allows checks it at use, with the NPC still in reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowKind {
    /// An NPC's shop, listed at `tab` (`shopping`, `n_inv`).
    Shop {
        /// The tab listed.
        tab: u8,
        /// The dignity tax percent the tab was listed with: a buy under another one lists the tab again (PR #18 F5).
        tax: u16,
    },
    /// A window an NPC's dialog opened with `wopen <code>`: 1 the upgrade window (`n_run 2`), 3 the jewellery window
    /// (`n_run 10`), 27 the crafting list (`n_run 14`), or the code an `n_run 12` button names (7 rarity, 8 sum, 9
    /// specialist upgrade, 41 perfection, ...).
    Npc {
        /// The window's `wopen` code.
        code: u8,
    },
    /// A window an item opened (a producer item's crafting list, `wopen 28`; a scroll's window): the item must still be
    /// at its place when the window is used.
    Item {
        /// The window's `wopen` code.
        code: u8,
        /// The item's pocket.
        pocket: Pocket,
        /// The item's slot.
        slot: u8,
    },
    /// NosBazaar (`wopen 32`, D167): opened at its NPC (`n_run 60`, the NPC in [`OpenWindow::npc`]) or anywhere with a
    /// NosMerchant Medal (`c_skill`). Its requests' throttles are kept here: what they allow is a window's.
    Bazaar {
        /// Whether a medal was in force when it opened.
        medal: bool,
        /// When each kind of throttled request was last made, in game milliseconds (0: none), one stamp per kind so
        /// one never holds another back (review R1-6): see [`BAZAAR_THROTTLES`].
        throttles: [u64; BAZAAR_THROTTLES],
    },
}

/// How many kinds of NosBazaar requests have a throttle of their own ([`WindowKind::Bazaar`]): in this order, a search
/// (`c_blist`), one's own listings (`c_slist`), a listing (`c_reg`), a purchase (`c_buy`), a price change (`c_mod`
/// confirmed).
pub const BAZAAR_THROTTLES: usize = 5;

/// The window open for a player (D133): what it is, the NPC whose dialog opened it (`None` for an item's window), the
/// content version it was opened under (a shop listing older than the shop's content is listed again), and in a
/// crafting window the recipe whose materials were shown last, with the version they were shown under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpenWindow {
    /// The window.
    pub window: WindowKind,
    /// The NPC it belongs to.
    pub npc: Option<NpcKey>,
    /// The content version it was opened (or listed) under.
    pub version: ContentVersion,
    /// A crafting window's recipe (by the item it makes) whose materials were shown last, and the content version they
    /// were shown under: after a reload only that recipe is made unshown (PR #18 F9). `None` elsewhere.
    pub shown: Option<(ItemVnum, ContentVersion)>,
}

/// An item a player put into a trade: where it is, which item it was when listed, and how many of it (D166). The
/// trade moves it only if that slot still holds that item (`docs/spec/trade/exchange.md` §5): a swap after the other
/// side saw the window closes the trade instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TradeItem {
    /// Its pocket.
    pub pocket: Pocket,
    /// Its slot.
    pub slot: u8,
    /// The item listed there.
    pub item: ItemInstanceId,
    /// How many of it.
    pub amount: u16,
}

/// A player's side of a trade (D157, D166): whom it trades with, what it put in, and how far it got. Here, in the boxed
/// interaction, so a player who trades nothing pays nothing on its row; task 8.7's `systems/trade` keeps it, `eqinfo 5`
/// reads it through the world.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TradeSide {
    /// The other player.
    pub partner: Option<CharacterId>,
    /// The items put in (at most 10, `exc_list`), in the order listed.
    pub items: Vec<TradeItem>,
    /// The gold put in.
    pub gold: u64,
    /// Whether its list is sent (locked until confirmed or cancelled).
    pub registered: bool,
    /// Whether it confirmed.
    pub confirmed: bool,
}

/// What a player is in the middle of with the server (see the module documentation). The row keeps it boxed and only
/// while something is in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interaction {
    /// The answer held until its save is stored.
    pub(crate) held: Option<HeldAnswer>,
    /// The forced outcomes of its next attempts, in order, each with how many attempts take it.
    pub(crate) forced: VecDeque<(ForcedOutcome, u16)>,
    /// The window open, if any.
    pub(crate) window: Option<OpenWindow>,
    /// When it last used a recovery potion, while the next one waits (`docs/spec/items/use.md`): here rather than on
    /// the always-allocated fight state, so a player who uses none pays nothing.
    pub(crate) potion: Option<GameTime>,
    /// The trade it is in, if any (D157).
    pub(crate) trade: Option<TradeSide>,
}

impl Interaction {
    /// Whether nothing is in it (the row drops the box then).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held.is_none()
            && self.forced.is_empty()
            && self.window.is_none()
            && self.potion.is_none()
            && self.trade.is_none()
    }

    /// The trade it is in, if any.
    #[must_use]
    pub const fn trade(&self) -> Option<&TradeSide> {
        self.trade.as_ref()
    }

    /// An interaction holding only `trade` (a recording's restore puts the rest in with its setters).
    #[must_use]
    pub fn with_trade(mut self, trade: Option<TradeSide>) -> Self {
        self.trade = trade;
        self
    }

    /// The window open, if any.
    #[must_use]
    pub const fn window(&self) -> Option<&OpenWindow> {
        self.window.as_ref()
    }

    /// When the last recovery potion was used, while the next one may still wait.
    #[must_use]
    pub const fn potion(&self) -> Option<GameTime> {
        self.potion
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
            + self
                .trade
                .as_ref()
                .map_or(0, |trade| trade.items.capacity() * size_of::<TradeItem>())
    }
}
