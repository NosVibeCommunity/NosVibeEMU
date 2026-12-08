//! The realm's recording (`docs/spec/toolkit/recorder.md`, format 14's realm part): its state when the recording
//! started (the directory, the relations with the loads in flight and the friend invitations pending, the
//! reservations), then every inbox message with its time and what the realm did after it. The realm is deterministic
//! given its inbox, so a replay feeds the messages to a realm restored from the state and compares what it does
//! ([`RealmRecording::replay`]); live nondeterminism is only in the order messages arrive from the shards' threads,
//! which the recording keeps.

use crate::bazaar::Bazaar;
use crate::directory::Directory;
use crate::families::Families;
use crate::friends::Relations;
use crate::mail::{self, Mail};
use crate::msg::{RealmInbound, RealmOpId, RealmOutbound, Tick};
use crate::realm::Realm;
use crate::reservations::{Reservation, Reservations};
use crate::text;
use core::fmt::Write as _;

/// The first word of a realm recording file.
pub const REALM_MAGIC: &str = "nosvibe-realm-recording";

/// The version of the realm's recording format (the shards' is `shard::record::FORMAT_VERSION`; both are 14 from Phase
/// 8 on).
pub const REALM_FORMAT_VERSION: u32 = 14;

/// The most events a realm recording keeps; beyond, it is cut (and says so).
pub const REALM_RECORDING_LIMIT: usize = 1_000_000;

/// One event of a realm recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RealmEvent {
    /// A message handled at a time.
    Inbound(Tick, RealmInbound),
    /// What the realm did after it, as debug text (compared as is by a replay).
    Outbound(Box<str>),
}

/// A finished realm recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealmRecording {
    directory: Directory,
    relations: Relations,
    families: Families,
    reservations: Reservations,
    mail: Mail,
    bazaar: Bazaar,
    start: Tick,
    events: Vec<RealmEvent>,
    truncated: bool,
}

/// The recording that runs.
#[derive(Debug)]
pub(crate) struct RealmRecorder {
    recording: RealmRecording,
}

impl RealmRecorder {
    pub(crate) fn new(realm: &Realm) -> Self {
        Self {
            recording: RealmRecording {
                directory: realm.directory().clone(),
                relations: realm.relations().clone(),
                families: realm.families().clone(),
                reservations: realm.reservations().clone(),
                mail: realm.mail().clone(),
                bazaar: realm.bazaar().clone(),
                start: realm.now(),
                events: Vec::new(),
                truncated: false,
            },
        }
    }

    fn push(&mut self, event: RealmEvent) {
        if self.recording.events.len() >= REALM_RECORDING_LIMIT {
            self.recording.truncated = true;
        } else {
            self.recording.events.push(event);
        }
    }

    pub(crate) fn inbound(&mut self, at: Tick, message: &RealmInbound) {
        self.push(RealmEvent::Inbound(at, message.clone()));
    }

    pub(crate) fn outbound(&mut self, out: &[RealmOutbound]) {
        for message in out {
            self.push(RealmEvent::Outbound(format!("{message:?}").into_boxed_str()));
        }
    }

    pub(crate) fn finish(self) -> RealmRecording {
        self.recording
    }
}

/// Where a replay first did something else than the recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealmDivergence {
    /// The index of the event in the recording.
    pub event: usize,
    /// What the recording says.
    pub recorded: String,
    /// What the replay did (empty when it did nothing there).
    pub replayed: String,
}

impl RealmRecording {
    /// Its events.
    #[must_use]
    pub fn events(&self) -> &[RealmEvent] {
        &self.events
    }

    /// Whether it was cut at [`REALM_RECORDING_LIMIT`].
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Feeds the recorded messages to a realm restored from the recorded state and compares what it does, event by
    /// event.
    ///
    /// # Errors
    /// The first [`RealmDivergence`].
    pub fn replay(&self) -> Result<(), RealmDivergence> {
        let mut realm = Realm::restored(
            self.directory.clone(),
            self.relations.clone(),
            self.families.clone(),
            self.reservations.clone(),
            self.mail.clone(),
            self.bazaar.clone(),
            self.start,
        );
        let mut expected: Vec<String> = Vec::new();
        let mut at = 0;
        for (index, event) in self.events.iter().enumerate() {
            match event {
                RealmEvent::Inbound(time, message) => {
                    if let Some(recorded) = expected.first() {
                        return Err(RealmDivergence {
                            event: index,
                            recorded: String::new(),
                            replayed: recorded.clone(),
                        });
                    }
                    expected = realm
                        .handle(message.clone(), *time)
                        .iter()
                        .map(|out| format!("{out:?}"))
                        .collect();
                    at = 0;
                }
                RealmEvent::Outbound(recorded) => {
                    let replayed = expected.get(at).cloned().unwrap_or_default();
                    if replayed != **recorded {
                        return Err(RealmDivergence {
                            event: index,
                            recorded: recorded.to_string(),
                            replayed,
                        });
                    }
                    at += 1;
                    if at == expected.len() {
                        expected.clear();
                        at = 0;
                    }
                }
            }
        }
        match expected.get(at) {
            Some(extra) if !self.truncated => Err(RealmDivergence {
                event: self.events.len(),
                recorded: String::new(),
                replayed: extra.clone(),
            }),
            _ => Ok(()),
        }
    }

    /// The recording as text: a header line, the state, the events, `end`.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{REALM_MAGIC} {REALM_FORMAT_VERSION}\nstart at={} truncated={}",
            self.start.0,
            u8::from(self.truncated)
        );
        for (character, entry) in self.directory.iter() {
            let _ = writeln!(
                out,
                "online character={} shard={} profile={}",
                character.get(),
                entry.shard,
                text::profile_text(&entry.profile)
            );
        }
        for change in self.relations.iter() {
            let _ = writeln!(out, "relation {}", text::relation_text(&change));
        }
        for character in self.relations.loaded() {
            let _ = writeln!(out, "loaded {}", character.get());
        }
        for (character, pending) in self.relations.loading() {
            let _ = writeln!(out, "loading {}", character.get());
            for change in pending {
                let _ = writeln!(out, "pending {}", text::relation_text(change));
            }
        }
        for (inviter, invitee) in self.relations.invitations() {
            let _ = writeln!(out, "invitation {} {}", inviter.get(), invitee.get());
        }
        for (character, name) in self.relations.names() {
            let _ = writeln!(out, "name {} {}", character.get(), text::escape(name));
        }
        for family in self.families.iter() {
            let _ = writeln!(out, "family {}", crate::wire::to_word(&family.loaded()));
        }
        let _ = writeln!(out, "family_next {}", self.families.next_id());
        let (invitations, left) = self.families.memory();
        for ((inviter, invitee), invitation) in invitations {
            let _ = writeln!(
                out,
                "family_invitation {} {} {} {}",
                inviter.get(),
                invitee.get(),
                invitation.family.get(),
                invitation.capacity
            );
        }
        for (character, at) in left {
            let _ = writeln!(out, "family_left {} {at}", character.get());
        }
        for (family, name) in self.families.disbanding() {
            let _ = writeln!(out, "family_disbanding {} {name}", family.get());
        }
        for listing in self.bazaar.iter() {
            let _ = writeln!(out, "listing {}", text::listing_text(listing));
        }
        let _ = writeln!(out, "next_op {}", self.reservations.last());
        for (id, r) in self.reservations.iter() {
            let _ = writeln!(
                out,
                "reservation op={} shard={} character={} attempts={} since={} {}",
                id.0,
                r.shard,
                r.character.get(),
                r.attempts,
                r.since.0,
                text::op_text(&r.op)
            );
        }
        for line in mail::state_text(&self.mail) {
            let _ = writeln!(out, "{line}");
        }
        for event in &self.events {
            let _ = match event {
                RealmEvent::Inbound(at, message) => writeln!(out, "@{} {}", at.0, text::inbound_text(message)),
                RealmEvent::Outbound(debug) => writeln!(out, "< {}", text::escape(debug)),
            };
        }
        out.push_str("end\n");
        out
    }

    /// A recording as [`RealmRecording::to_text`] writes it.
    ///
    /// # Errors
    /// The number (from 1) of the first line that does not read.
    pub fn from_text(text: &str) -> Result<Self, usize> {
        let mut lines = text.lines().enumerate().map(|(n, line)| (n + 1, line));
        let mut next = || lines.next().ok_or(0usize);
        let (n, header) = next()?;
        if header != format!("{REALM_MAGIC} {REALM_FORMAT_VERSION}") {
            return Err(n);
        }
        let (n, start) = next()?;
        let mut words = start.split(' ');
        let (Some("start"), Some(at), Some(truncated)) = (words.next(), words.next(), words.next()) else {
            return Err(n);
        };
        let start = at.strip_prefix("at=").and_then(|at| at.parse().ok()).ok_or(n)?;
        let truncated = truncated == "truncated=1";
        let mut recording = Self {
            directory: Directory::default(),
            relations: Relations::default(),
            families: Families::default(),
            reservations: Reservations::default(),
            mail: Mail::default(),
            bazaar: Bazaar::default(),
            start: Tick(start),
            events: Vec::new(),
            truncated,
        };
        let mut next_op = 0;
        let mut families = Vec::new();
        let mut family_next = 0;
        let mut invitations = Vec::new();
        let mut left = Vec::new();
        let mut disbanding = Vec::new();
        loop {
            let (n, line) = next().map_err(|_| text.lines().count())?;
            if line == "end" {
                recording.families.restore(core::mem::take(&mut families), family_next);
                recording.families.restore_memory(invitations, left);
                for (family, name) in disbanding {
                    recording.families.restore_disbanding(family, name);
                }
                return Ok(recording);
            }
            let read = (|| -> Option<()> {
                if let Some(rest) = line.strip_prefix("online ") {
                    let mut f = rest.split(' ');
                    let character = f.next()?.strip_prefix("character=")?.parse().ok()?;
                    let shard = f.next()?.strip_prefix("shard=")?.parse().ok()?;
                    let profile = text::profile_of(f.next()?.strip_prefix("profile=")?)?;
                    recording
                        .directory
                        .entered(shard, ids::CharacterId::new(character), profile);
                } else if let Some(rest) = line.strip_prefix("relation ") {
                    recording.relations.apply(text::relation_of(rest)?);
                } else if let Some(rest) = line.strip_prefix("loaded ") {
                    recording
                        .relations
                        .mark_loaded(ids::CharacterId::new(rest.parse().ok()?));
                } else if let Some(rest) = line.strip_prefix("loading ") {
                    recording
                        .relations
                        .restore_loading(ids::CharacterId::new(rest.parse().ok()?), None);
                } else if let Some(rest) = line.strip_prefix("pending ") {
                    let change = text::relation_of(rest)?;
                    recording.relations.restore_loading(change.character, Some(change));
                } else if let Some(rest) = line.strip_prefix("invitation ") {
                    let (inviter, invitee) = rest.split_once(' ')?;
                    recording.relations.invite(
                        ids::CharacterId::new(inviter.parse().ok()?),
                        ids::CharacterId::new(invitee.parse().ok()?),
                    );
                } else if let Some(rest) = line.strip_prefix("name ") {
                    let (character, name) = rest.split_once(' ')?;
                    recording
                        .relations
                        .learn(ids::CharacterId::new(character.parse().ok()?), &text::unescape(name)?);
                } else if let Some(rest) = line.strip_prefix("family ") {
                    families.push(crate::wire::of_word(rest)?);
                } else if let Some(rest) = line.strip_prefix("family_next ") {
                    family_next = rest.parse().ok()?;
                } else if let Some(rest) = line.strip_prefix("family_invitation ") {
                    let mut f = rest.split(' ');
                    let inviter = ids::CharacterId::new(f.next()?.parse().ok()?);
                    let invitee = ids::CharacterId::new(f.next()?.parse().ok()?);
                    let family = ids::FamilyId::new(f.next()?.parse().ok()?);
                    // Format 14's first writers wrote no capacity (0: the answer's limits decide).
                    let capacity = f.next().map_or(Some(0), |w| w.parse().ok())?;
                    invitations.push(((inviter, invitee), crate::families::Invitation { family, capacity }));
                } else if let Some(rest) = line.strip_prefix("family_left ") {
                    let (character, at) = rest.split_once(' ')?;
                    left.push((ids::CharacterId::new(character.parse().ok()?), at.parse().ok()?));
                } else if let Some(rest) = line.strip_prefix("family_disbanding ") {
                    // Format 14's first writers wrote none.
                    let (family, name) = rest.split_once(' ')?;
                    disbanding.push((ids::FamilyId::new(family.parse().ok()?), name));
                } else if let Some(rest) = line.strip_prefix("listing ") {
                    recording.bazaar.insert(text::listing_of(rest)?);
                } else if let Some(rest) = line.strip_prefix("next_op ") {
                    next_op = rest.parse().ok()?;
                    recording.reservations.set_last(next_op);
                } else if let Some(rest) = line.strip_prefix("reservation ") {
                    let words: Vec<&str> = rest.split(' ').collect();
                    let (fields, op) = words.split_at(5.min(words.len()));
                    let field = |key: &str| -> Option<u64> {
                        fields
                            .iter()
                            .find_map(|word| word.strip_prefix(key)?.strip_prefix('='))?
                            .parse()
                            .ok()
                    };
                    let line = format!("reserved character=0 op_id=0 {}", op.join(" "));
                    let crate::msg::RealmAnswer::Reserved { op, .. } = text::answer_of(&line)? else {
                        return None;
                    };
                    recording.reservations.restore(
                        RealmOpId(field("op")?),
                        Reservation {
                            shard: u16::try_from(field("shard")?).ok()?,
                            character: ids::CharacterId::new(field("character")?),
                            op,
                            attempts: u32::try_from(field("attempts")?).ok()?,
                            since: Tick(field("since")?),
                        },
                        next_op,
                    );
                } else if line.starts_with("mail_") {
                    mail::state_of(&mut recording.mail, line)?;
                } else if let Some(rest) = line.strip_prefix('@') {
                    let (at, message) = rest.split_once(' ')?;
                    recording
                        .events
                        .push(RealmEvent::Inbound(Tick(at.parse().ok()?), text::inbound_of(message)?));
                } else {
                    let rest = line.strip_prefix("< ")?;
                    recording
                        .events
                        .push(RealmEvent::Outbound(text::unescape(rest)?.into_boxed_str()));
                }
                Some(())
            })();
            read.ok_or(n)?;
        }
    }
}
