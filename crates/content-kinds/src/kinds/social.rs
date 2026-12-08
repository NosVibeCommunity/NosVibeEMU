//! The `social rules` kind: chat, groups, friends and blacklist, and notes (`social.toml`; decision D168 of
//! `docs/plan/phase-8.md`). Server data the client does not hold: written by hand once from the reference servers'
//! code and the client's texts (D69's rule: then ours). The rules that read them live in the chat, groups, friends
//! and mail systems; each value's meaning and source is in `docs/spec/content/format.md` §2, "social".
//!
//! When the content has no `social.toml` the rules are [`SocialRules::default`]: the official values this module's
//! documents list (the same as the content's file), with [`SocialRules::is_present`] false.

use crate::kinds::cost::check_range;
use crate::problem::{Location, Problem, Reason};
use ids::ItemVnum;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most members a group takes: the leader and two members (research 1 §2: every reference and the client's
/// `pinit` with two member bars; D161).
pub const MAX_GROUP_MEMBERS: u8 = 3;

/// The longest chat line a setting may allow, in characters (the client's chat input; a bound on what the server
/// cuts and keeps, not an official number).
pub const MAX_CHAT_CHARS: u16 = 1_000;

/// The longest timeout or cooldown a setting may hold: a day, in milliseconds.
pub const MAX_SOCIAL_MS: u32 = 86_400_000;

/// `social.toml` as written: every section and value required. Its default is the official values (the content's
/// `social.toml`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SocialRulesDoc {
    /// `[chat]`.
    pub chat: ChatRules,
    /// `[group]`.
    pub group: GroupRules,
    /// `[friends]`.
    pub friends: FriendRules,
    /// `[notes]`.
    pub notes: NoteRules,
}

/// Who hears a realm-wide line (a speaker, hero chat): every channel, or the sender's only (owner question 3).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ChatScope {
    /// Every channel of the realm (the recommendation of owner question 3).
    #[default]
    Realm,
    /// The sender's channel only (what both chat references do: single-channel servers).
    Channel,
}

/// `[chat]`: how long each player-authored line may be, and the speakers (research 1 §1.12, §1.7).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChatRules {
    /// Map chat (`say`), cut to this many characters (chat references: 60).
    pub say_max_chars: u16,
    /// A whisper (`/Name text`) (60).
    pub whisper_max_chars: u16,
    /// Group chat (`;text`) (60; the references do not cut it: a defect, D160).
    pub group_max_chars: u16,
    /// Family chat (`:text`) (60).
    pub family_max_chars: u16,
    /// Friend chat (`btk`) (60).
    pub friend_max_chars: u16,
    /// Hero chat (`hero`) (60).
    pub hero_max_chars: u16,
    /// A speaker's line, its header included (120).
    pub speaker_max_chars: u16,
    /// How long after a speaker the same character may use another, in milliseconds (20,000).
    pub speaker_cooldown_ms: u32,
    /// Who hears a speaker (`realm`).
    pub speaker_scope: ChatScope,
    /// Who hears hero chat (`realm`).
    pub hero_scope: ChatScope,
    /// The speaker items, in the order one is spent (the limited 10028 before 2173: research 1 §1.7).
    pub speaker_items: Vec<u32>,
}

impl Default for ChatRules {
    fn default() -> Self {
        Self {
            say_max_chars: 60,
            whisper_max_chars: 60,
            group_max_chars: 60,
            family_max_chars: 60,
            friend_max_chars: 60,
            hero_max_chars: 60,
            speaker_max_chars: 120,
            speaker_cooldown_ms: 20_000,
            speaker_scope: ChatScope::Realm,
            hero_scope: ChatScope::Realm,
            speaker_items: vec![10_028, 2_173],
        }
    }
}

/// `[group]`: parties (research 1 §2, D161).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GroupRules {
    /// How long an invitation waits for an answer, in milliseconds (60,000; the references never expire one: a defect).
    pub invite_timeout_ms: u32,
    /// The most members, the leader included: 2 to [`MAX_GROUP_MEMBERS`] (3).
    pub max_members: u8,
    /// How long a drop shared `ByOrder` (or `Everyone`) is the owner's (or the group's) alone, in milliseconds (30,000).
    pub drop_owner_lock_ms: u32,
}

impl Default for GroupRules {
    fn default() -> Self {
        Self {
            invite_timeout_ms: 60_000,
            max_members: MAX_GROUP_MEMBERS,
            drop_owner_lock_ms: 30_000,
        }
    }
}

/// `[friends]`: the friend list and the blacklist (research 1 §3, D162).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FriendRules {
    /// The most friends (50).
    pub max_friends: u16,
    /// The most blacklisted characters (50; the references have no limit: a defect).
    pub max_blacklist: u16,
}

impl Default for FriendRules {
    fn default() -> Self {
        Self {
            max_friends: 50,
            max_blacklist: 50,
        }
    }
}

/// `[notes]`: players' text mail (`pst`; research 2 §2.1, D165).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NoteRules {
    /// A note's title, at most this many characters (30).
    pub title_max_chars: u16,
    /// A note's body (200).
    pub body_max_chars: u16,
    /// How long after a note the same character may send another, in milliseconds (5,000; 0: no wait).
    pub send_cooldown_ms: u32,
    /// The most notes a character keeps received (50).
    pub max_inbox: u16,
    /// The most notes a character keeps sent (50; one reference counts the sender's only: a defect).
    pub max_outbox: u16,
    /// Whether a note from a character the receiver blacklists is refused (true; owner question 7).
    pub block_blacklisted: bool,
}

impl Default for NoteRules {
    fn default() -> Self {
        Self {
            title_max_chars: 30,
            body_max_chars: 200,
            send_cooldown_ms: 5_000,
            max_inbox: 50,
            max_outbox: 50,
            block_blacklisted: true,
        }
    }
}

/// The social rules, checked ([`crate::reload::ContentPart::SocialRules`]). The official values when the content has no
/// `social.toml` ([`SocialRules::is_present`] false).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SocialRules {
    present: bool,
    doc: SocialRulesDoc,
}

impl SocialRules {
    /// Whether the content has `social.toml`.
    #[must_use]
    pub const fn is_present(&self) -> bool {
        self.present
    }

    /// The document, as checked.
    #[must_use]
    pub const fn doc(&self) -> &SocialRulesDoc {
        &self.doc
    }

    /// `[chat]`.
    #[must_use]
    pub const fn chat(&self) -> &ChatRules {
        &self.doc.chat
    }

    /// `[group]`.
    #[must_use]
    pub const fn group(&self) -> &GroupRules {
        &self.doc.group
    }

    /// `[friends]`.
    #[must_use]
    pub const fn friends(&self) -> &FriendRules {
        &self.doc.friends
    }

    /// `[notes]`.
    #[must_use]
    pub const fn notes(&self) -> &NoteRules {
        &self.doc.notes
    }

    /// The speaker items, in the order one is spent.
    pub fn speaker_items(&self) -> impl Iterator<Item = ItemVnum> + '_ {
        self.doc.chat.speaker_items.iter().map(|&item| ItemVnum::new(item))
    }

    /// Every item the rules name, with its field (the whole-content check).
    pub fn items(&self) -> impl Iterator<Item = (&'static str, u32)> + '_ {
        self.doc
            .chat
            .speaker_items
            .iter()
            .map(|&item| ("chat.speaker_items", item))
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.doc.chat.speaker_items.capacity() * size_of::<u32>()
    }

    /// The document checked: every length 1 to [`MAX_CHAT_CHARS`], the speaker cooldown, the invitation timeout and
    /// the drop lock 1 ms to [`MAX_SOCIAL_MS`] (the note cooldown 0 to it), a group of 2 to [`MAX_GROUP_MEMBERS`],
    /// every list limit above 0, at least one speaker item and each once.
    pub fn check(doc: &SocialRulesDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let chat = &doc.chat;
        let notes = &doc.notes;
        for (field, chars) in [
            ("chat.say_max_chars", chat.say_max_chars),
            ("chat.whisper_max_chars", chat.whisper_max_chars),
            ("chat.group_max_chars", chat.group_max_chars),
            ("chat.family_max_chars", chat.family_max_chars),
            ("chat.friend_max_chars", chat.friend_max_chars),
            ("chat.hero_max_chars", chat.hero_max_chars),
            ("chat.speaker_max_chars", chat.speaker_max_chars),
            ("notes.title_max_chars", notes.title_max_chars),
            ("notes.body_max_chars", notes.body_max_chars),
        ] {
            positive_within(i64::from(chars), i64::from(MAX_CHAT_CHARS), location, field, problems);
        }
        for (field, ms) in [
            ("chat.speaker_cooldown_ms", chat.speaker_cooldown_ms),
            ("group.invite_timeout_ms", doc.group.invite_timeout_ms),
            ("group.drop_owner_lock_ms", doc.group.drop_owner_lock_ms),
        ] {
            positive_within(i64::from(ms), i64::from(MAX_SOCIAL_MS), location, field, problems);
        }
        check_range(
            i64::from(notes.send_cooldown_ms),
            0,
            i64::from(MAX_SOCIAL_MS),
            &location.field("notes.send_cooldown_ms"),
            problems,
        );
        check_range(
            i64::from(doc.group.max_members),
            2,
            i64::from(MAX_GROUP_MEMBERS),
            &location.field("group.max_members"),
            problems,
        );
        for (field, limit) in [
            ("friends.max_friends", doc.friends.max_friends),
            ("friends.max_blacklist", doc.friends.max_blacklist),
            ("notes.max_inbox", notes.max_inbox),
            ("notes.max_outbox", notes.max_outbox),
        ] {
            if limit == 0 {
                problems.push(Problem::new(location.field(field), Reason::Zero));
            }
        }
        let at = location.field("chat.speaker_items");
        if chat.speaker_items.is_empty() {
            problems.push(Problem::new(at.clone(), Reason::Missing));
        }
        let mut seen = BTreeSet::new();
        for &item in &chat.speaker_items {
            if !seen.insert(item) {
                problems.push(Problem::new(at.clone(), Reason::DuplicateName(format!("item {item}"))));
            }
        }
        (problems.len() == before).then(|| Self {
            present: true,
            doc: doc.clone(),
        })
    }
}

/// A value above 0 (`Zero`) and at most `most` (`OutOfRange`).
pub(crate) fn positive_within(
    value: i64,
    most: i64,
    location: &Location,
    field: &'static str,
    problems: &mut Vec<Problem>,
) {
    if value == 0 {
        problems.push(Problem::new(location.field(field), Reason::Zero));
    } else {
        check_range(value, 1, most, &location.field(field), problems);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(doc: &SocialRulesDoc) -> Vec<Problem> {
        let mut problems = Vec::new();
        SocialRules::check(doc, &Location::file("social.toml"), &mut problems);
        problems
    }

    #[test]
    fn the_official_values_pass() {
        assert!(check(&SocialRulesDoc::default()).is_empty());
    }

    #[test]
    fn limits_must_be_above_zero_and_a_group_two_to_three() {
        let mut doc = SocialRulesDoc::default();
        doc.chat.say_max_chars = 0;
        doc.friends.max_blacklist = 0;
        doc.group.max_members = 4;
        doc.chat.speaker_items = vec![2173, 2173];
        let fields: Vec<_> = check(&doc).iter().map(|p| p.location.field).collect();
        assert_eq!(
            fields,
            [
                Some("chat.say_max_chars"),
                Some("group.max_members"),
                Some("friends.max_blacklist"),
                Some("chat.speaker_items"),
            ]
        );
    }
}
