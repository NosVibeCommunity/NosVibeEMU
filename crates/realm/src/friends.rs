//! Friends and blacklist (D162, `docs/spec/social/friends.md`): the relations of the characters, as the realm keeps
//! them, and the decisions on them.
//!
//! - A character's relations are read from the store at its first entry into the world since the realm started
//!   ([`crate::RealmOutbound::Load`], answered [`crate::RealmInbound::Loaded`] after every write queued before it), and
//!   kept from then on: the realm's copy is the truth, every change written behind it. A character never loaded is
//!   only written (a friend it lost, a blacklist row): its copy is read, whole, at its first entry.
//! - The names the realm knows: of every character online since it started and of every loaded relation, read with
//!   the relation (never a stale copy).
//! - While a character's load is in flight its relations are *loading*: every change made to them meanwhile is applied
//!   and kept, and replayed on the rows read when they arrive (the read may predate the change's write), so a change
//!   made during the load is never lost. Until the load arrives, what depends on its blacklist fails closed: no
//!   whisper reaches it, no speaker, no friend invitation (`docs/spec/social/friends.md` §3).
//! - A friend invitation the realm let through is kept until it is answered or either side leaves the world: an answer
//!   to one no longer kept (its inviter logged out meanwhile) makes no friendship.
//! - [`decide`] answers a friends request; [`entered`] and [`left`] push the lists and the online status.

use crate::directory::Directory;
use crate::msg::{
    FriendLine, FriendNotice, FriendsAnswer, FriendsRequest, LoadedRelation, RealmAnswer, RealmOutbound, RealmWrite,
    RelationChange, RelationType,
};
use ids::CharacterId;
use std::collections::{BTreeMap, BTreeSet};

/// The option bit of a character that blocks friend requests (`gop 2`, stored inverted: `world::Social::options`).
///
/// Source: reference servers, the character option enum (friend request blocked is option 2).
pub const FRIEND_REQUEST_BLOCKED: u32 = 1 << 1;

/// The relations the realm knows, by character then related character, which characters' relations are loaded (or
/// loading, with the changes made meanwhile), the friend invitations pending, and the names it knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Relations {
    of: BTreeMap<CharacterId, BTreeMap<CharacterId, RelationType>>,
    loaded: BTreeSet<CharacterId>,
    loading: BTreeMap<CharacterId, Vec<RelationChange>>,
    invitations: BTreeSet<(CharacterId, CharacterId)>,
    names: BTreeMap<CharacterId, Box<str>>,
}

impl Relations {
    /// Applies one change.
    pub fn apply(&mut self, change: RelationChange) {
        match change.relation {
            Some(relation) => {
                self.of
                    .entry(change.character)
                    .or_default()
                    .insert(change.related, relation);
            }
            None => {
                if let Some(related) = self.of.get_mut(&change.character) {
                    related.remove(&change.related);
                    if related.is_empty() {
                        self.of.remove(&change.character);
                    }
                }
            }
        }
    }

    /// Applies a change to the copy of a loaded character (one never loaded is read whole at its entry); for one whose
    /// load is in flight it is also kept, to be replayed on the rows read.
    fn apply_loaded(&mut self, change: RelationChange) {
        if self.loaded.contains(&change.character) {
            self.apply(change);
        } else if self.loading.contains_key(&change.character) {
            self.apply_stored(change);
        }
    }

    /// Applies a change written with a character's save (a reservation made final): to every copy, and kept for a
    /// character whose load is in flight, to be replayed on the rows read.
    pub fn apply_stored(&mut self, change: RelationChange) {
        self.apply(change);
        if let Some(pending) = self.loading.get_mut(&change.character) {
            pending.push(change);
        }
    }

    /// The relation of `character` to `related`, if any.
    #[must_use]
    pub fn get(&self, character: CharacterId, related: CharacterId) -> Option<RelationType> {
        self.of.get(&character)?.get(&related).copied()
    }

    /// Every relation of `character`, by related character.
    pub fn of(&self, character: CharacterId) -> impl Iterator<Item = (CharacterId, RelationType)> + '_ {
        self.of
            .get(&character)
            .into_iter()
            .flat_map(|related| related.iter().map(|(&c, &r)| (c, r)))
    }

    /// The friends of `character` (friends and spouses, hidden or not), by character.
    pub fn friends_of(&self, character: CharacterId) -> impl Iterator<Item = CharacterId> + '_ {
        self.of(character)
            .filter(|&(_, relation)| relation != RelationType::Blacklisted)
            .map(|(related, _)| related)
    }

    /// Whether `character` blacklists `other`.
    #[must_use]
    pub fn blacklists(&self, character: CharacterId, other: CharacterId) -> bool {
        self.get(character, other) == Some(RelationType::Blacklisted)
    }

    /// How many relations of `character` are of a kind (`friend`: friends and spouses; else the blacklist).
    fn count(&self, character: CharacterId, friend: bool) -> usize {
        self.of(character)
            .filter(|&(_, relation)| (relation != RelationType::Blacklisted) == friend)
            .count()
    }

    /// Every relation, in order (the recorder's snapshot).
    pub fn iter(&self) -> impl Iterator<Item = RelationChange> + '_ {
        self.of.iter().flat_map(|(&character, related)| {
            related.iter().map(move |(&related, &relation)| RelationChange {
                character,
                related,
                relation: Some(relation),
            })
        })
    }

    /// Whether `character`'s relations are loaded.
    #[must_use]
    pub fn is_loaded(&self, character: CharacterId) -> bool {
        self.loaded.contains(&character)
    }

    /// The characters whose relations are loaded, in order.
    pub fn loaded(&self) -> impl Iterator<Item = CharacterId> + '_ {
        self.loaded.iter().copied()
    }

    /// Marks `character`'s relations loaded (a recording's state).
    pub fn mark_loaded(&mut self, character: CharacterId) {
        self.loaded.insert(character);
    }

    /// Whether `character`'s load is in flight (asked, not answered yet).
    #[must_use]
    pub fn is_loading(&self, character: CharacterId) -> bool {
        self.loading.contains_key(&character)
    }

    /// Marks `character`'s load in flight; `false` when it is loaded or loading already (nothing to ask).
    pub fn start_loading(&mut self, character: CharacterId) -> bool {
        if self.loaded.contains(&character) || self.loading.contains_key(&character) {
            return false;
        }
        self.loading.insert(character, Vec::new());
        true
    }

    /// The characters whose load is in flight, each with the changes made meanwhile, in order (the recorder's
    /// snapshot).
    pub fn loading(&self) -> impl Iterator<Item = (CharacterId, &[RelationChange])> + '_ {
        self.loading.iter().map(|(&c, changes)| (c, changes.as_slice()))
    }

    /// Puts back a load in flight with a change made meanwhile, if any (a recording's state).
    pub fn restore_loading(&mut self, character: CharacterId, change: Option<RelationChange>) {
        let pending = self.loading.entry(character).or_default();
        pending.extend(change);
    }

    /// Takes `character`'s relations as stored: its copy replaced, the names learnt, then the changes made while the
    /// load was in flight applied again (the read may predate their writes). A second load of the same character is
    /// ignored (the realm's copy is newer than any read).
    pub fn load(&mut self, character: CharacterId, relations: &[LoadedRelation]) -> bool {
        if !self.loaded.insert(character) {
            return false;
        }
        self.of.remove(&character);
        for relation in relations {
            self.apply(RelationChange {
                character,
                related: relation.related,
                relation: Some(relation.relation),
            });
            self.learn(relation.related, &relation.name);
        }
        for change in self.loading.remove(&character).unwrap_or_default() {
            self.apply(change);
        }
        true
    }

    /// Marks `character`'s in-flight load as failed: kept unloaded (fail-closed) so a later login retries reading from
    /// the database rather than caching an empty list.
    pub fn load_failed(&mut self, character: CharacterId) {
        self.loading.remove(&character);
    }

    /// Purges a deleted character from cached names, loaded/loading relations in both directions, and pending
    /// invitations; returns every other character whose cached relation list changed.
    pub fn forget_deleted(&mut self, character: CharacterId) -> Vec<CharacterId> {
        self.names.remove(&character);
        self.loaded.remove(&character);
        self.loading.remove(&character);
        self.of.remove(&character);
        self.drop_invitations(character);
        for (&owner, pending) in &mut self.loading {
            pending.retain(|change| change.character != character && change.related != character);
            pending.push(RelationChange {
                character: owner,
                related: character,
                relation: None,
            });
        }
        let mut affected = Vec::new();
        let mut empty = Vec::new();
        for (&owner, related) in &mut self.of {
            if related.remove(&character).is_some() {
                affected.push(owner);
                if related.is_empty() {
                    empty.push(owner);
                }
            }
        }
        for owner in empty {
            self.of.remove(&owner);
        }
        affected
    }

    /// Keeps a friend invitation the realm let through.
    pub fn invite(&mut self, inviter: CharacterId, invitee: CharacterId) {
        self.invitations.insert((inviter, invitee));
    }

    /// Takes a pending friend invitation; whether it was kept.
    pub fn take_invitation(&mut self, inviter: CharacterId, invitee: CharacterId) -> bool {
        self.invitations.remove(&(inviter, invitee))
    }

    /// Drops every pending friend invitation `character` is in (it left the world).
    pub fn drop_invitations(&mut self, character: CharacterId) {
        self.invitations
            .retain(|&(inviter, invitee)| inviter != character && invitee != character);
    }

    /// The pending friend invitations, `(inviter, invitee)` in order (the recorder's snapshot).
    pub fn invitations(&self) -> impl Iterator<Item = (CharacterId, CharacterId)> + '_ {
        self.invitations.iter().copied()
    }

    /// The name of a character, if known.
    #[must_use]
    pub fn name(&self, character: CharacterId) -> Option<&str> {
        self.names.get(&character).map(AsRef::as_ref)
    }

    /// Learns a character's name (it entered, or a relation names it).
    pub fn learn(&mut self, character: CharacterId, name: &str) {
        if self.names.get(&character).is_none_or(|known| **known != *name) {
            self.names.insert(character, name.into());
        }
    }

    /// Every name known, by character (the recorder's snapshot).
    pub fn names(&self) -> impl Iterator<Item = (CharacterId, &str)> + '_ {
        self.names.iter().map(|(&c, name)| (c, &**name))
    }
}

/// Where the friends decisions go: the answers by character (the realm routes each to the shard of its character)
/// and the writes.
#[derive(Debug, Default)]
pub struct Decided {
    /// Answers for characters online, in order.
    pub answers: Vec<FriendsAnswer>,
    /// Writes, in order.
    pub writes: Vec<RealmWrite>,
}

impl Decided {
    fn notice(&mut self, to: CharacterId, notice: FriendNotice) {
        self.answers.push(FriendsAnswer::Notice { to, notice });
    }
}

/// A character's lists now ([`FriendsAnswer::Lists`]): the online flag of each friend from the directory, each name
/// as known.
#[must_use]
pub fn lists(relations: &Relations, directory: &Directory, character: CharacterId) -> FriendsAnswer {
    let mut friends = Vec::new();
    let mut blacklist = Vec::new();
    for (related, relation) in relations.of(character) {
        let name: Box<str> = directory
            .get(related)
            .map(|entry| entry.profile.name.clone())
            .or_else(|| relations.name(related).map(Box::from))
            .unwrap_or_else(|| Box::from("-"));
        if relation == RelationType::Blacklisted {
            blacklist.push((related, name));
        } else {
            friends.push(FriendLine {
                character: related,
                relation,
                online: directory.get(related).is_some(),
                name,
            });
        }
    }
    FriendsAnswer::Lists {
        character,
        friends: friends.into_boxed_slice(),
        blacklist: blacklist.into_boxed_slice(),
    }
}

/// The online status of `character` for its online friends (D162: on every channel).
fn status(relations: &Relations, directory: &Directory, character: CharacterId, online: bool) -> Option<FriendsAnswer> {
    let to: Vec<CharacterId> = relations
        .friends_of(character)
        .filter(|&friend| directory.get(friend).is_some())
        .collect();
    let name = directory
        .get(character)
        .map(|entry| entry.profile.name.clone())
        .or_else(|| relations.name(character).map(Box::from))?;
    (!to.is_empty()).then(|| FriendsAnswer::Status {
        to: to.into_boxed_slice(),
        friend: character,
        name,
        online,
    })
}

/// `character` entered the world (`first`: it was not online before; a takeover is not a new arrival): its lists, and
/// its online status to its friends, once its relations are loaded; else the load is asked first.
pub fn entered(
    relations: &mut Relations,
    directory: &Directory,
    character: CharacterId,
    first: bool,
    out: &mut Vec<RealmOutbound>,
    answers: &mut Vec<FriendsAnswer>,
) {
    if let Some(entry) = directory.get(character) {
        relations.learn(character, &entry.profile.name);
    }
    if !relations.is_loaded(character) {
        // Asked once: a takeover while the load is in flight waits for the same answer.
        if relations.start_loading(character) {
            out.push(RealmOutbound::Load(character));
        }
        return;
    }
    arrived(relations, directory, character, first, answers);
}

/// The lists and the online status of a character whose relations are loaded.
fn arrived(
    relations: &Relations,
    directory: &Directory,
    character: CharacterId,
    first: bool,
    answers: &mut Vec<FriendsAnswer>,
) {
    answers.push(lists(relations, directory, character));
    if first && let Some(status) = status(relations, directory, character, true) {
        answers.push(status);
    }
}

/// `character`'s relations were read: taken, and if it is online its lists and status pushed (D162: always, empty
/// too).
pub fn loaded(
    relations: &mut Relations,
    directory: &Directory,
    character: CharacterId,
    read: &[LoadedRelation],
    answers: &mut Vec<FriendsAnswer>,
) {
    if relations.load(character, read) && directory.get(character).is_some() {
        arrived(relations, directory, character, true, answers);
    }
}

/// Reading `character`'s relations failed after retries: clear the in-flight marker without caching empty lists so
/// blacklists stay fail-closed and a later entry retries.
pub fn load_failed(relations: &mut Relations, character: CharacterId) {
    relations.load_failed(character);
}

/// `character` was deleted on the character screen: purge it from every cached social list and refresh affected online
/// characters so deleted characters stop occupying friend/blacklist slots.
pub fn character_deleted(
    relations: &mut Relations,
    directory: &Directory,
    character: CharacterId,
    answers: &mut Vec<FriendsAnswer>,
) {
    for owner in relations.forget_deleted(character) {
        if directory.get(owner).is_some() {
            answers.push(lists(relations, directory, owner));
        }
    }
}

/// `character` left the world: the friend invitations it is in are dropped, and its friends online told.
pub fn left(
    relations: &mut Relations,
    directory: &Directory,
    character: CharacterId,
    answers: &mut Vec<FriendsAnswer>,
) {
    relations.drop_invitations(character);
    if let Some(status) = status(relations, directory, character, false) {
        answers.push(status);
    }
}

/// The two rows of a friendship (`relation`: set, or `None` to clear), written together.
fn both(a: CharacterId, b: CharacterId, relation: Option<RelationType>) -> [RelationChange; 2] {
    [
        RelationChange {
            character: a,
            related: b,
            relation,
        },
        RelationChange {
            character: b,
            related: a,
            relation,
        },
    ]
}

/// Whether two characters are friends (or spouses) by `a`'s relations.
fn are_friends(relations: &Relations, a: CharacterId, b: CharacterId) -> bool {
    relations
        .get(a, b)
        .is_some_and(|relation| relation != RelationType::Blacklisted)
}

/// The checks an invitation and its acceptance share (reference servers' order, the refuse not among them: D162).
/// `answering`: `from` accepts `to`'s invitation, so `to`'s friend request block is not checked (it blocks the requests
/// it receives, never the answers to its own).
fn may_befriend(
    relations: &Relations,
    directory: &Directory,
    from: CharacterId,
    to: CharacterId,
    max: u16,
    answering: bool,
) -> Result<(), FriendNotice> {
    let max = usize::from(max);
    if relations.count(from, true) >= max {
        return Err(FriendNotice::ListFull);
    }
    if relations.blacklists(from, to) {
        return Err(FriendNotice::Blocking);
    }
    if are_friends(relations, from, to) {
        let name = directory
            .get(to)
            .map(|entry| entry.profile.name.clone())
            .or_else(|| relations.name(to).map(Box::from))
            .unwrap_or_default();
        return Err(FriendNotice::AlreadyFriend(name));
    }
    if !answering
        && directory
            .get(to)
            .is_some_and(|entry| entry.profile.options & FRIEND_REQUEST_BLOCKED != 0)
    {
        return Err(FriendNotice::RequestBlocked);
    }
    if relations.count(to, true) >= max {
        return Err(FriendNotice::TargetListFull);
    }
    if relations.blacklists(to, from) {
        return Err(FriendNotice::Blocked);
    }
    Ok(())
}

/// Decides a friends request (see the module documentation): what to tell whom, and what to write.
pub fn decide(relations: &mut Relations, directory: &Directory, request: &FriendsRequest, decided: &mut Decided) {
    match *request {
        FriendsRequest::Invite { from, to, max_friends } => {
            // The invited must be online (its shard keeps the invitation), and both loaded; never oneself.
            if from == to || directory.get(to).is_none() || !relations.is_loaded(from) || !relations.is_loaded(to) {
                return;
            }
            match may_befriend(relations, directory, from, to, max_friends, false) {
                Err(notice) => decided.notice(from, notice),
                Ok(()) => {
                    let Some(name) = directory.get(from).map(|entry| entry.profile.name.clone()) else {
                        return;
                    };
                    relations.invite(from, to);
                    decided.answers.push(FriendsAnswer::Invited {
                        invitee: to,
                        inviter: from,
                        name,
                    });
                }
            }
        }
        FriendsRequest::Answer {
            inviter,
            invitee,
            accept,
            max_friends,
        } => {
            // The invitation the realm let through, still kept: an inviter who left meanwhile took it with it.
            let invited = relations.take_invitation(inviter, invitee);
            if !accept {
                decided.notice(inviter, FriendNotice::Refused);
                return;
            }
            if !invited
                || directory.get(inviter).is_none()
                || !relations.is_loaded(inviter)
                || !relations.is_loaded(invitee)
                || inviter == invitee
            {
                return;
            }
            if let Err(notice) = may_befriend(relations, directory, invitee, inviter, max_friends, true) {
                decided.notice(invitee, notice);
                return;
            }
            let rows = both(inviter, invitee, Some(RelationType::Friend));
            for change in rows {
                relations.apply_loaded(change);
            }
            decided.writes.push(RealmWrite::Relations(Box::new(rows)));
            for character in [inviter, invitee] {
                decided.notice(character, FriendNotice::Added);
                decided.answers.push(lists(relations, directory, character));
            }
        }
        FriendsRequest::Delete { from, friend } => {
            // Only a friend: a spouse is not deleted here (the seam), anything else is no friend.
            if relations.get(from, friend) != Some(RelationType::Friend) {
                return;
            }
            let rows = both(from, friend, None);
            for change in rows {
                relations.apply_loaded(change);
            }
            decided.writes.push(RealmWrite::Relations(Box::new(rows)));
            decided.notice(from, FriendNotice::Deleted);
            decided.answers.push(lists(relations, directory, from));
            if directory.get(friend).is_some() && relations.is_loaded(friend) {
                decided.answers.push(lists(relations, directory, friend));
            }
        }
        FriendsRequest::Block {
            from,
            target,
            max_blacklist,
        } => {
            if from == target || !relations.is_loaded(from) {
                return;
            }
            // A character the realm never saw (no name known) is not blacklisted: its name could not be shown.
            let Some(name) = directory
                .get(target)
                .map(|entry| entry.profile.name.clone())
                .or_else(|| relations.name(target).map(Box::from))
            else {
                return;
            };
            // Friends and spouses first leave the friend list; one family's members do not blacklist each other.
            if relations.get(from, target).is_some() {
                return;
            }
            let family = |character| directory.get(character).and_then(|entry| entry.profile.family);
            if family(from).is_some() && family(from) == family(target) {
                return;
            }
            if relations.count(from, false) >= usize::from(max_blacklist) {
                decided.notice(from, FriendNotice::BlacklistFull);
                return;
            }
            let change = RelationChange {
                character: from,
                related: target,
                relation: Some(RelationType::Blacklisted),
            };
            relations.apply_loaded(change);
            relations.learn(target, &name);
            decided.writes.push(RealmWrite::Relations(Box::new([change])));
            decided.answers.push(lists(relations, directory, from));
            decided.notice(from, FriendNotice::BlacklistAdded(name));
        }
        FriendsRequest::Unblock { from, target } => {
            if !relations.blacklists(from, target) {
                return;
            }
            let change = RelationChange {
                character: from,
                related: target,
                relation: None,
            };
            relations.apply_loaded(change);
            decided.writes.push(RealmWrite::Relations(Box::new([change])));
            decided.answers.push(lists(relations, directory, from));
            decided.notice(from, FriendNotice::BlacklistDeleted);
        }
        FriendsRequest::Talk { from, to, ref text } => {
            if !are_friends(relations, from, to) {
                decided.notice(from, FriendNotice::NotFriend);
            } else if directory.get(to).is_none() {
                decided.notice(from, FriendNotice::NotConnected);
            } else {
                decided.answers.push(FriendsAnswer::Talk {
                    to,
                    from,
                    text: text.clone(),
                });
            }
        }
    }
}

/// The realm's answer for a friends decision, to the shard of its character (none when it is offline: nothing waits).
#[must_use]
pub fn route(directory: &Directory, answer: FriendsAnswer) -> Vec<(u16, RealmAnswer)> {
    if let FriendsAnswer::Status {
        to,
        friend,
        name,
        online,
    } = answer
    {
        let mut by_shard: BTreeMap<u16, Vec<CharacterId>> = BTreeMap::new();
        for character in to {
            if let Some(entry) = directory.get(character) {
                by_shard.entry(entry.shard).or_default().push(character);
            }
        }
        return by_shard
            .into_iter()
            .map(|(shard, to)| {
                (
                    shard,
                    RealmAnswer::Friends(FriendsAnswer::Status {
                        to: to.into_boxed_slice(),
                        friend,
                        name: name.clone(),
                        online,
                    }),
                )
            })
            .collect();
    }
    answer
        .character()
        .and_then(|character| directory.get(character))
        .map(|entry| (entry.shard, RealmAnswer::Friends(answer)))
        .into_iter()
        .collect()
}
