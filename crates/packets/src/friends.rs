//! Friends and the blacklist (D162, `docs/spec/social/friends.md`): the friend requests (`fins`), deleting a friend
//! (`fdel`), blacklisting (`blins`, `bldel`), friend chat (`btk` and `talk`), and the lists the client draws (`finit`,
//! `blinit`, `finfo`). The invitation's question is the shared `dlg` ([`crate::ui::Dialog`]).
//!
//! Source: reference servers, the relation packets (`fins`, `fdel`, `blins`, `bldel`, `btk`), the friend list and
//! blacklist generators (`finit`, `blinit`), the friend online-status generator (`finfo`) and the friend message
//! generator (`talk`); the relation type enum.

use std::borrow::Cow;

use ids::CharacterId;
use proto::{DecodeError, Field, Reader, Writer};
use proto_derive::Packet;

use crate::chat::ChatText;

/// What a `fins` asks.
///
/// Source: reference servers, the friend request packet's type (`1` invite, `2` accept, `0` refuse).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FriendRequestKind {
    /// `0`: the invitation is refused.
    Refuse = 0,
    /// `1`: invite the character.
    Invite = 1,
    /// `2`: the invitation is accepted.
    Accept = 2,
}

/// `fins <kind> <character>`, client to server: a friend invitation, or the answer to one (the `dlg` buttons send it).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "fins")]
pub struct FriendInsert {
    /// What it asks.
    pub kind: FriendRequestKind,
    /// The other character.
    #[packet(as = u64)]
    pub character: CharacterId,
}

/// `fdel <character>`, client to server: delete a friend.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "fdel")]
pub struct FriendDelete {
    /// The friend.
    #[packet(as = u64)]
    pub character: CharacterId,
}

/// `blins <character>`, client to server: put a character on the blacklist.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "blins")]
pub struct BlacklistInsert {
    /// The character.
    #[packet(as = u64)]
    pub character: CharacterId,
}

/// `bldel <character>`, client to server: take a character off the blacklist.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "bldel")]
pub struct BlacklistDelete {
    /// The character.
    #[packet(as = u64)]
    pub character: CharacterId,
}

/// `btk <character> <text>`, client to server: a line of friend chat (the messenger window).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "btk")]
pub struct FriendMessage<'a> {
    /// The friend.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// What the player typed.
    pub message: ChatText<'a>,
}

/// `talk <sender> <text>`, server to client: a friend's line of friend chat.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "talk")]
pub struct FriendTalk<'a> {
    /// The friend who wrote it.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// The line.
    pub message: ChatText<'a>,
}

/// A relation's code in `finit` (the friend list shows friends and spouses; the blacklist is `blinit`).
///
/// Source: reference servers, the character relation type enum (`0` friend, `2` hidden spouse, `5` spouse; `-1`
/// blocked is never in `finit`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FriendKind {
    /// `0`: a friend.
    Friend = 0,
    /// `2`: a spouse not shown as one.
    HiddenSpouse = 2,
    /// `5`: a spouse.
    Spouse = 5,
}

/// One entry of `finit`: `<character>|<kind>|<online>|<name>`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct FriendEntry<'a> {
    /// The friend.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// Friend or spouse.
    pub kind: FriendKind,
    /// Whether it is online, on any channel.
    pub online: bool,
    /// Its name, as it is now.
    pub name: &'a str,
}

/// One entry of `blinit`: `<character>|<name>`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct BlacklistEntry<'a> {
    /// The character.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// Its name, as it is now.
    pub name: &'a str,
}

/// Entries one after the other, separated by spaces (none: nothing, and the line ends at its header).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entries<'a, T: Clone>(pub Cow<'a, [T]>);

impl<'a, T: Field<'a> + Clone> Field<'a> for Entries<'a, T> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, entry) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            entry.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut entries = Vec::new();
        while !r.is_at_end() {
            entries.push(T::decode(r)?);
        }
        Ok(Self(Cow::Owned(entries)))
    }
}

/// `finit[ <entry>…]`, server to client: the whole friend list (sent at every entry into the world, empty too, and
/// after every change).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "finit")]
pub struct FriendList<'a> {
    /// The friends and spouses.
    pub entries: Option<Entries<'a, FriendEntry<'a>>>,
}

/// `blinit[ <entry>…]`, server to client: the whole blacklist (sent at every entry into the world, empty too, and
/// after every change).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "blinit")]
pub struct Blacklist<'a> {
    /// The characters blacklisted.
    pub entries: Option<Entries<'a, BlacklistEntry<'a>>>,
}

/// `finfo <character>.<online>.<name>`, server to client: a friend came online or went offline.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "finfo")]
pub struct FriendStatus<'a> {
    /// The friend and its state.
    pub status: FriendState<'a>,
}

/// `<character>.<online>.<name>`: [`FriendStatus`]'s one field.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct FriendState<'a> {
    /// The friend.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// Whether it is online now.
    pub online: bool,
    /// Its name.
    pub name: &'a str,
}
