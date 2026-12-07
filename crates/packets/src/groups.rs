//! Groups (parties, D161; `docs/spec/social/groups.md`): the client's requests (`pjoin`, `pleave`), the group tags a
//! map sees (`pidx`), a member's bar (`pst 1`), the member entries of the party list (`pinit`, whose line is
//! [`crate::companions::PartyList`]) and group chat (`spk 1 <id> 3`).

use std::borrow::Cow;

use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};
use proto_derive::Packet;

use crate::chat::ChatText;
use crate::companions::{PartyMate, PstBuff};
use crate::entity::EntityRef;

/// What a `pjoin` asks, by the client's code (there is no code 2).
///
/// Source: reference server, the group request type enumeration (identical in every reference).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum GroupRequest {
    /// `0`: asks to join the target (handled as an invitation).
    Requested = 0,
    /// `1`: invites the target.
    Invited = 1,
    /// `3`: accepts the target's invitation (the dialog's Yes).
    Accepted = 3,
    /// `4`: declines the target's invitation (the dialog's No).
    Declined = 4,
    /// `5`: shares one's return point with the group (not loot sharing).
    Sharing = 5,
    /// `6`: accepts the target's return point.
    AcceptedShare = 6,
    /// `7`: declines the target's return point.
    DeclinedShare = 7,
}

/// `pjoin <type> <character>`, client to server: a group request about another character.
///
/// Source: reference server, the `pjoin` packet (its request type and the character's ID).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pjoin")]
pub struct GroupJoin {
    /// What it asks.
    pub kind: GroupRequest,
    /// The character it is about.
    pub target: u64,
}

/// `pleave`, client to server: the player leaves its group.
///
/// Source: reference server, the header-only `pleave` packet.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "pleave")]
pub struct GroupLeave;

/// The members of a `pidx`: `1.<character>` each, separated by spaces.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupTags<'a>(pub Cow<'a, [u64]>);

impl<'a> Field<'a> for GroupTags<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, &character) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            w.push_str("1.");
            w.push_u64(character);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let invalid = DecodeError::new(DecodeErrorKind::InvalidValue);
        let mut members = Vec::new();
        while let Some(token) = r.peek() {
            r.token()?;
            let id = token.strip_prefix("1.").ok_or(invalid)?;
            members.push(id.parse().map_err(|_| invalid)?);
        }
        if members.is_empty() {
            return Err(invalid);
        }
        Ok(Self(Cow::Owned(members)))
    }
}

/// `pidx <group> 1.<character>...`, server to a map: the group tags drawn over the members' heads; `pidx -1 1.<id>`
/// for a player in no group.
///
/// Source: reference server, the `pidx` generator (the group's number and each member in join order; `-1` and the
/// player alone outside a group), broadcast to the map on a join, a leave and a map join.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "pidx")]
pub struct GroupIndex<'a> {
    /// The group's number, `-1` for none.
    pub group: i64,
    /// Its members, in join order (the player alone for none).
    pub members: GroupTags<'a>,
}

/// The buffs of a member's `pst 1`: each `<card>.<caster level>`, separated by spaces (none: the field is left out).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberBuffs<'a>(pub Cow<'a, [PstBuff]>);

impl<'a> Field<'a> for MemberBuffs<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, buff) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            buff.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut buffs = Vec::new();
        while r.peek().is_some() {
            buffs.push(PstBuff::decode(r)?);
        }
        Ok(Self(Cow::Owned(buffs)))
    }
}

/// `pst 1 <character> <slot> <hp %> <mp %> <hp> <mp> <class> <gender> <morph>[ <card>.<caster level>]...`, server to
/// a member: another member's bar in the party window.
///
/// Source: reference server, the party bar generator (`pst 1`, the member's group slot, HP and MP in percent and in
/// points, class, gender, the morph while transformed else 0, then ` <card>.<caster level>` per buff), sent every
/// second to each member for each other member.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "pst")]
pub struct GroupMemberStatus<'a> {
    /// `1 <character>`.
    pub member: EntityRef,
    /// Its group slot (its place in join order + [`GROUP_SLOT_OFFSET`]).
    pub slot: u8,
    /// HP in percent.
    pub hp_percent: u8,
    /// MP in percent.
    pub mp_percent: u8,
    /// HP.
    pub hp: u32,
    /// MP.
    pub mp: u32,
    /// Its class's code.
    pub class: u8,
    /// Its gender's code.
    pub gender: u8,
    /// Its morph while transformed, else `0`.
    pub morph: u16,
    /// Its running buffs (`None` for none).
    pub buffs: Option<MemberBuffs<'a>>,
}

/// The group slots before the members': the pet's and the partner's (a member's slot is its place in join order + 3).
///
/// Source: reference server, the group slot index ("offset of mates": the members from 3).
pub const GROUP_SLOT_OFFSET: u8 = 3;

/// A member's entry in `pinit`: `1|<character>|<slot>|<level>|<name>|<group>|<gender>|<class>|<morph>|<hero>|0`, every
/// member, the player included, with the real group number (the 11-field layout, D161; `groups.md` Q1).
///
/// Source: reference servers, the party list's member entry (two of the three references: self included, the group's
/// number, 11 fields; the third's newer client: self excluded, `-1`, 13 fields).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct PartyMember<'a> {
    /// `1`.
    pub entity_kind: u8,
    /// The member's character.
    pub character: u64,
    /// Its group slot.
    pub slot: u8,
    /// Its level.
    pub level: u8,
    /// Its name.
    pub name: &'a str,
    /// The group's number.
    pub group: i64,
    /// Its gender's code.
    pub gender: u8,
    /// Its class's code.
    pub class: u8,
    /// Its morph while transformed, else `0`.
    pub morph: u16,
    /// Its hero level.
    pub hero_level: u8,
    /// Always `0`.
    pub unknown_10: u8,
}

/// An entry of `pinit`: a team member (mates first) or a group member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyEntry<'a> {
    /// A pet or partner of the player's team.
    Mate(PartyMate<'a>),
    /// A member of the player's group.
    Member(PartyMember<'a>),
}

impl<'a> Field<'a> for PartyEntry<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        match self {
            Self::Mate(mate) => mate.encode(w),
            Self::Member(member) => member.encode(w),
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let token = r.peek().ok_or(DecodeError::new(DecodeErrorKind::UnexpectedEnd))?;
        if token.starts_with("1|") {
            PartyMember::decode(r).map(Self::Member)
        } else {
            PartyMate::decode(r).map(Self::Mate)
        }
    }
}

/// The entries of `pinit`, separated by spaces.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartyEntries<'a>(pub Cow<'a, [PartyEntry<'a>]>);

impl<'a> Field<'a> for PartyEntries<'a> {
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
        while r.peek().is_some() {
            entries.push(PartyEntry::decode(r)?);
        }
        Ok(Self(Cow::Owned(entries)))
    }
}

/// `spk 1 <character> 3 <name> <text>`, server to every member (the sender too): a group chat line.
///
/// Source: reference server, the group chat handler (`spk` with speak type 3, the sender's ID and name).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "spk")]
pub struct GroupSpeak<'a> {
    /// `1 <character>`: the sender.
    pub speaker: EntityRef,
    /// The speak type: [`GROUP_SPEAK`].
    pub kind: u8,
    /// The sender's name.
    pub name: &'a str,
    /// The line.
    pub message: ChatText<'a>,
}

/// The speak type of a group chat line.
///
/// Source: reference server, the speak type enumeration (`Group` = 3).
pub const GROUP_SPEAK: u8 = 3;
