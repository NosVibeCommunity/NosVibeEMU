//! What the client sends about families (research 2 §1.3). The `%` commands and family chat (`:`) are glued lines the
//! system splits itself (`game_api::glued_body`).
//!
//! Source: reference servers, the family packet handlers (`glmk`, `glrm`, `gjoin`, `gleave`, `glist`, `fauth`, `fmg`,
//! `fhis_cts`, `today_cts`, `frank_cts`, `f_deposit`, `f_withdraw`, `f_repos`, `f_stash_end`, `fslog_cts`).

use ids::CharacterId;
use proto_derive::Packet;

/// `glmk <name>`: found a family named `name` (the answer to `inbox #glmk^ 14 1 191`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "glmk")]
pub struct FamilyCreate<'a> {
    /// The name typed.
    pub name: &'a str,
}

/// `glrm [1]`: disband the family (the answer to `qna #glrm^1`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "glrm")]
pub struct FamilyDisband {
    /// `1` when answered yes.
    pub confirmed: Option<u8>,
}

/// What a `gjoin` answers.
///
/// Source: reference servers, `FamilyJoinType` (PreAccepted 0, Rejected 1, Accepted 2).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FamilyJoinKind {
    /// `0`: yes to the first question (the second follows).
    PreAccepted = 0,
    /// `1`: no.
    Rejected = 1,
    /// `2`: yes to the second question.
    Accepted = 2,
}

/// `gjoin <kind> <inviter>`: an answer to a family invitation.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "gjoin")]
pub struct FamilyJoin {
    /// What it answers.
    pub kind: FamilyJoinKind,
    /// Who invited.
    #[packet(as = u64)]
    pub inviter: CharacterId,
}

/// `gleave`: leave the family (the answer to `qna #gleave`).
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "gleave")]
pub struct FamilyLeave;

/// `glist <unused> <kind>`: a family window's lines (`0` the members, `2` the information line).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "glist")]
pub struct FamilyListRequest {
    /// Unused.
    pub unused: u8,
    /// Which lines.
    pub kind: u8,
}

/// `fauth <rank> <action> <value>`: a right of keepers (2) or members (3).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "fauth")]
pub struct FamilyRightsRequest {
    /// Keepers or members.
    pub rank: u8,
    /// The action, numbered by rank.
    pub action: u8,
    /// Its value.
    pub value: u8,
}

/// `fmg <authority> <target> [confirmed]`: a member's rank from the family window.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "fmg")]
pub struct FamilyManage {
    /// The new rank.
    pub authority: u8,
    /// The member.
    #[packet(as = u64)]
    pub target: CharacterId,
    /// `1` when the head answered yes to handing the family over.
    pub confirmed: Option<u8>,
}

/// `fhis_cts`: the family history.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "fhis_cts")]
pub struct FamilyHistoryRequest;

/// `today_cts`: open the quote of the day.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "today_cts")]
pub struct TodayRequest;

/// `frank_cts <kind>`: the family ranking (ignored: D169).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "frank_cts")]
pub struct FamilyRankingRequest {
    /// Which ranking.
    pub kind: u8,
}

/// `f_deposit <pocket> <slot> <amount> <to> [unknown]`: put an item into the family warehouse.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "f_deposit")]
pub struct StashDeposit {
    /// The inventory pocket.
    pub pocket: u8,
    /// Its slot.
    pub slot: u8,
    /// How many.
    pub amount: u16,
    /// The warehouse slot.
    pub to: u16,
    /// A trailing field the client may send.
    pub unknown: Option<u8>,
}

/// `f_withdraw <slot> <amount> [unknown]`: take an item out of the family warehouse.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "f_withdraw")]
pub struct StashWithdraw {
    /// The warehouse slot.
    pub slot: u16,
    /// How many.
    pub amount: u16,
    /// A trailing field the client may send.
    pub unknown: Option<u8>,
}

/// `f_repos <from> <amount> <to> [unknown]`: move, split, merge or swap inside the warehouse.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "f_repos")]
pub struct StashMove {
    /// The slot it leaves.
    pub from: u16,
    /// How many.
    pub amount: u16,
    /// The slot it goes to.
    pub to: u16,
    /// A trailing field the client may send.
    pub unknown: Option<u8>,
}

/// `f_stash_end`: the warehouse window closed.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "f_stash_end")]
pub struct StashEnd;

/// `fslog_cts`: the warehouse history.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "fslog_cts")]
pub struct StashHistoryRequest;
