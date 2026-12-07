//! What the family window and the map draw of families (research 2 §1.4).
//!
//! Source: reference servers, the family packet generators (`gidx`, `ginfo`, `gmbr`, `gmsg`, `gexp`, `gcon`, `ghis`,
//! `fhis_stc`, `fclear`, `today_stc`, `fmi`, `fmp`), the family creation prompt (`inbox #glmk^ 14 1 191`) and the
//! family shop's listing (`n_inv 2 <npc> 0 <vnum>|<state>|<index>…`).

use super::{List, Word};
use crate::monsters::NpcTag;
use ids::CharacterId;
use proto::{DecodeError, DecodeErrorKind, Field, Reader, Rest, Writer};
use proto_derive::Packet;

/// A family as `gidx` names it: `<family>.-1`, or `-1` for none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FamilyTag(pub Option<u64>);

impl Field<'_> for FamilyTag {
    fn encode(&self, w: &mut Writer<'_>) {
        match self.0 {
            Some(id) => {
                id.encode(w);
                w.push_str(".-1");
            }
            None => w.push_str("-1"),
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let token = r.token()?;
        if token == "-1" {
            return Ok(Self(None));
        }
        let id = token
            .strip_suffix(".-1")
            .and_then(|id| id.parse().ok())
            .ok_or(DecodeError::new(DecodeErrorKind::InvalidValue))?;
        Ok(Self(Some(id)))
    }
}

/// `gidx 1 <character> <family>.-1 <name>(<rank>) <level> 0|0|0`, or `gidx 1 <character> -1 - 0` without a family: a
/// player's family as the map shows it (to the whole map).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "gidx")]
pub struct FamilyIndex<'a> {
    /// Always `1` (a player).
    pub kind: u8,
    /// The player.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// Its family.
    pub family: FamilyTag,
    /// `<name>(<rank>)`, or `-`.
    pub name: &'a str,
    /// The family's level (`0` without one).
    pub level: u8,
    /// `0|0|0` with a family (unknown; the references write it so).
    pub unknown: Option<&'a str>,
}

/// `ginfo`: the player is in no family (the window clears its information line).
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "ginfo")]
pub struct FamilyInfoNone;

/// `ginfo <name> <head> <gender> <level> <xp in level> <level span> <members> <capacity> <authority> <keeper invite>
/// <keeper notice> <keeper shout> <keeper history> <keeper warehouse> <member history> <member warehouse> [<notice>]`:
/// the family window's information line; the notice last, its spaces as `^`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "ginfo")]
pub struct FamilyInfoLine<'a> {
    /// The family's name.
    pub name: &'a str,
    /// The head's name.
    pub head: &'a str,
    /// The gender the head shows.
    pub head_gender: u8,
    /// The level.
    pub level: u8,
    /// The family experience within the level.
    pub experience: u64,
    /// The level's span (the experience from it to the next; the level's own least at the highest).
    pub span: u64,
    /// How many members.
    pub members: u16,
    /// How many it takes.
    pub capacity: u16,
    /// The player's rank.
    pub authority: u8,
    /// Keepers may invite.
    pub keeper_invite: bool,
    /// Keepers may set the notice.
    pub keeper_notice: bool,
    /// Keepers may shout.
    pub keeper_shout: bool,
    /// Keepers may read the warehouse history.
    pub keeper_history: bool,
    /// Keepers' warehouse right.
    pub keeper_warehouse: u8,
    /// Members may read the warehouse history.
    pub member_history: bool,
    /// Members' warehouse right.
    pub member_warehouse: u8,
    /// The notice, its spaces as `^`; none when empty.
    pub notice: Option<Rest<'a>>,
}

/// A join time as `gmbr` writes it: `yyMMddHH`, eight digits (the references' format with no stray `)`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JoinStamp(pub u32);

impl Field<'_> for JoinStamp {
    fn encode(&self, w: &mut Writer<'_>) {
        let mut text = [b'0'; 8];
        let mut value = self.0;
        for digit in text.iter_mut().rev() {
            *digit = b'0' + u8::try_from(value % 10).unwrap_or(0);
            value /= 10;
        }
        w.push_str(core::str::from_utf8(&text).unwrap_or("00000000"));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let token = r.token()?;
        if token.len() != 8 {
            return Err(DecodeError::new(DecodeErrorKind::InvalidValue));
        }
        token
            .parse()
            .map(Self)
            .map_err(|_| DecodeError::new(DecodeErrorKind::InvalidValue))
    }
}

/// One member of `gmbr`: `<character>|<joined yyMMddHH>|<name>|<level>|<class>|<authority>|<title>|<online>|<hero
/// level>|<hours offline, -1 online>`.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct MemberEntry<'a> {
    /// The member.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// When it joined.
    pub joined: JoinStamp,
    /// Its name.
    pub name: &'a str,
    /// Its level.
    pub level: u8,
    /// Its class's code.
    pub class: u8,
    /// Its rank.
    pub authority: u8,
    /// Its title.
    pub title: u8,
    /// Online.
    pub online: bool,
    /// Its hero level.
    pub hero_level: u8,
    /// Hours since it was online (`-1` online).
    pub hours_offline: i64,
}

/// `gmbr 0 <member>…`: the members, by join time (`gmbr 0` for none).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "gmbr")]
pub struct FamilyMembers<'a> {
    /// Always `0`.
    pub kind: u8,
    /// The members.
    pub members: Option<List<MemberEntry<'a>>>,
}

/// One member's quote of the day in `gmsg`: `<character>|<quote>`.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct MessageEntry {
    /// The member.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// Its quote, as one field.
    pub message: Word,
}

/// `gmsg <member>…`: the members' quotes of the day.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "gmsg")]
pub struct FamilyMessages {
    /// The members with a quote.
    pub entries: Option<List<MessageEntry>>,
}

/// One member's family experience in `gexp`: `<character>|<experience>`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct ExperienceEntry {
    /// The member.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// The family experience it brought.
    pub experience: u64,
}

/// `gexp <member>…`: the family experience each member brought.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "gexp")]
pub struct FamilyExperience {
    /// The members.
    pub entries: Option<List<ExperienceEntry>>,
}

/// `<character>|<online>`: [`FamilyConnection`]'s one field.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct ConnectionState {
    /// The member.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// Online now.
    pub online: bool,
}

/// `gcon <character>|<online>`: a member came online or went offline.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "gcon")]
pub struct FamilyConnection {
    /// The member and its state.
    pub state: ConnectionState,
}

/// The most history entries one `ghis` carries; the rest follow in more `ghis` lines (without the leading `0`).
///
/// Source: reference servers, the family history generator (55 per packet).
pub const HISTORY_CHUNK: usize = 55;

/// `ghis 0 <entry>…`: the first (or only) line of the family history, newest first; each entry `<kind>|<fields>|<hours
/// ago>`, written by the system as one field.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "ghis")]
pub struct FamilyHistory {
    /// Always `0`.
    pub kind: u8,
    /// The entries.
    pub entries: Option<List<Word>>,
}

/// `ghis <entry>…`: a later line of the family history.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "ghis")]
pub struct FamilyHistoryMore {
    /// The entries.
    pub entries: List<Word>,
}

/// `fhis_stc`: the family history changed (the client asks again with `fhis_cts`).
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "fhis_stc")]
pub struct FamilyHistoryChanged;

/// `fclear`: the family window clears (left, dismissed, disbanded).
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "fclear")]
pub struct FamilyClear;

/// `today_stc`: the quote of the day's input opens.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "today_stc")]
pub struct TodayOpen;

/// `fmi`: the family's missions and achievements (none yet: Phase 10–11, D169).
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "fmi")]
pub struct FamilyMissions;

/// One upgrade of `fmp`: `<vnum>|<state>` (0 passive).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct UpgradeEntry {
    /// The upgrade's item.
    pub vnum: u32,
    /// `0` passive, `1` activatable, `2` used today.
    pub state: u8,
}

/// `fmp <upgrade>…`: the highest upgrade owned of each kind.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "fmp")]
pub struct FamilyUpgrades {
    /// The upgrades.
    pub entries: Option<List<UpgradeEntry>>,
}

/// `inbox #glmk^ 14 1 191`: the family name's input (Mimi Mentor's founding button).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "inbox")]
pub struct FamilyNamePrompt<'a> {
    /// What the input sends back: `#glmk^`.
    pub answer: &'a str,
    /// `14` (the input's kind).
    pub kind: u8,
    /// `1`.
    pub unknown: u8,
    /// `191` (its text).
    pub text: u16,
}

impl FamilyNamePrompt<'static> {
    /// The founding prompt as the references send it.
    pub const FOUNDING: Self = Self {
        answer: "#glmk^",
        kind: 14,
        unknown: 1,
        text: 191,
    };
}

/// One row of the family shop: `<vnum>|<state>|<index>` (state 0 available, 1 owned, 2 requirements not met).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct FamilyShopRow {
    /// The upgrade's item.
    pub vnum: u32,
    /// Its state.
    pub state: u8,
    /// Its place in the list.
    pub index: u16,
}

/// `n_inv 2 <npc> 0 <row>…`: the family shop's list (Salim, a shop of menu 5).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "n_inv")]
pub struct FamilyShopList {
    /// `2` (an NPC).
    pub kind: NpcTag,
    /// The NPC.
    pub npc: u64,
    /// `0`.
    pub unknown: u8,
    /// The rows.
    pub rows: Option<List<FamilyShopRow>>,
}
