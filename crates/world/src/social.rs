//! The shard's social side tables (D157, `docs/spec/realm/coordinator.md` §6): what Phase 8's social systems keep per
//! player of this shard **off** the player row, so `player_entity_bytes` stays within its 640 bytes:
//!
//! - [`Invitations`]: pending invitations (group, friend, family, trade) with their expiry, keyed by who invited whom
//!   for what;
//! - [`Groups`]: the channel-local parties (`systems/groups`, task 8.4; `docs/spec/social/groups.md`);
//! - the social cache ([`SocialCache`]): each player's blacklist and family summary as the realm gave them at entry
//!   (the shard checks a whisper, an invitation or a trade against them without asking the realm), dropped at exit.
//!
//! Every table is a fixed-order map (`AGENTS.md` §1.6). They count in `World::heap_bytes`, and per player in
//! `World::social_bytes` (the `social_bytes_per_player` budget, `docs/spec/toolkit/budgets.md`).

use crate::player::PlayerKey;
use crate::time::GameTime;
use ids::{CharacterId, FamilyId};
use std::collections::{BTreeMap, BTreeSet};

/// What an invitation is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InviteKind {
    /// To join a group (`pjoin`).
    Group,
    /// To be friends (`fins`).
    Friend,
    /// To join a family (`%Familyinvite`).
    Family,
    /// To trade (`req_exc`).
    Trade,
}

/// Pending invitations of the shard's players: who invited whom, for what, until when (D161: an invitation expires,
/// and goes when either side leaves). Each pair and kind is one invitation; a new one replaces it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Invitations {
    pending: BTreeMap<(CharacterId, CharacterId, InviteKind), GameTime>,
}

impl Invitations {
    /// `from` invites `to` for `kind` until `expires` (an earlier one of the same pair and kind is replaced).
    pub fn invite(&mut self, from: CharacterId, to: CharacterId, kind: InviteKind, expires: GameTime) {
        self.pending.insert((from, to, kind), expires);
    }

    /// Whether `from` invited `to` for `kind` and the invitation has not expired at `now`.
    #[must_use]
    pub fn is_pending(&self, from: CharacterId, to: CharacterId, kind: InviteKind, now: GameTime) -> bool {
        self.pending
            .get(&(from, to, kind))
            .is_some_and(|&expires| expires > now)
    }

    /// Takes `from`'s invitation of `to` for `kind`: whether it was there and had not expired at `now` (an expired one
    /// is taken all the same).
    pub fn take(&mut self, from: CharacterId, to: CharacterId, kind: InviteKind, now: GameTime) -> bool {
        self.pending
            .remove(&(from, to, kind))
            .is_some_and(|expires| expires > now)
    }

    /// Drops every invitation that expired at `now`; how many.
    pub fn expire(&mut self, now: GameTime) -> usize {
        let before = self.pending.len();
        self.pending.retain(|_, &mut expires| expires > now);
        before - self.pending.len()
    }

    /// Drops every outgoing invitation `from` made for `kind`; how many.
    pub fn cancel_outgoing(&mut self, from: CharacterId, kind: InviteKind) -> usize {
        let before = self.pending.len();
        self.pending.retain(|&(sender, _, k), _| !(sender == from && k == kind));
        before - self.pending.len()
    }

    /// Drops every invitation `character` made or got (it left the world); how many.
    pub fn drop_character(&mut self, character: CharacterId) -> usize {
        let before = self.pending.len();
        self.pending
            .retain(|&(from, to, _), _| from != character && to != character);
        before - self.pending.len()
    }

    /// How many are pending.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether none is pending.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// How many involve `character`, either way.
    #[must_use]
    pub fn count_of(&self, character: CharacterId) -> usize {
        self.pending
            .keys()
            .filter(|&&(from, to, _)| from == character || to == character)
            .count()
    }

    /// Every pending invitation, in order (for recorder snapshots).
    pub fn iter(&self) -> impl Iterator<Item = (CharacterId, CharacterId, InviteKind, GameTime)> + '_ {
        self.pending
            .iter()
            .map(|(&(from, to, kind), &expires)| (from, to, kind, expires))
    }
}

/// A group's number on its shard, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupId(u32);

impl GroupId {
    /// The number with this value.
    #[must_use]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// How a group shares its drops (`gop 8`, D161).
///
/// Source: reference server, the group sharing type (`ByOrder` 0, `Everyone` 1; a new group shares by order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sharing {
    /// Each drop goes to the next member in turn (of those on the kill's map instance).
    #[default]
    ByOrder,
    /// Each drop is the killer's, and any member may pick it up during the owner's time.
    Everyone,
}

/// A party: its members in join order (the first is the leader, D161), its sharing mode (`gop 8`) and its turn for
/// the next drop shared by order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// The members, in join order: the first leads.
    pub members: Vec<PlayerKey>,
    /// How its drops are shared.
    pub sharing: Sharing,
    /// The place in `members` whose turn it is for the next drop shared by order.
    pub turn: u8,
}

impl Group {
    /// Its leader: the first member in join order.
    #[must_use]
    pub fn leader(&self) -> Option<PlayerKey> {
        self.members.first().copied()
    }

    /// Whether it holds `max` members or more.
    #[must_use]
    pub fn is_full(&self, max: u8) -> bool {
        self.members.len() >= usize::from(max)
    }

    /// The place of `member` in join order, from 0.
    #[must_use]
    pub fn place(&self, member: PlayerKey) -> Option<usize> {
        self.members.iter().position(|&m| m == member)
    }
}

/// The shard's groups (channel-local: every member stands on this shard, D161), and each member's group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Groups {
    groups: BTreeMap<GroupId, Group>,
    of: BTreeMap<PlayerKey, GroupId>,
    next: u32,
}

impl Groups {
    /// Forms a group of `members` (in join order; a member already in a group is left out); its number, or `None`
    /// when fewer than two members are free.
    pub fn form(&mut self, members: &[PlayerKey]) -> Option<GroupId> {
        let free: Vec<PlayerKey> = members.iter().copied().filter(|m| !self.of.contains_key(m)).collect();
        if free.len() < 2 {
            return None;
        }
        self.next += 1;
        let id = GroupId(self.next);
        for &member in &free {
            self.of.insert(member, id);
        }
        self.groups.insert(
            id,
            Group {
                members: free,
                sharing: Sharing::ByOrder,
                turn: 0,
            },
        );
        Some(id)
    }

    /// Adds `member` to `group` (last in join order); whether it joined (not when it is in a group, or the group is
    /// gone).
    pub fn join(&mut self, group: GroupId, member: PlayerKey) -> bool {
        if self.of.contains_key(&member) {
            return false;
        }
        let Some(found) = self.groups.get_mut(&group) else {
            return false;
        };
        found.members.push(member);
        self.of.insert(member, group);
        true
    }

    /// Takes `member` out of its group: the group's number, and whether the group disbanded (one member left, who
    /// is out of it too).
    pub fn leave(&mut self, member: PlayerKey) -> Option<(GroupId, bool)> {
        let id = self.of.remove(&member)?;
        let group = self.groups.get_mut(&id)?;
        if let Some(place) = group.members.iter().position(|&m| m == member) {
            group.members.remove(place);
            // The turn stays on the member it pointed to (the one after a member before it that left).
            if usize::from(group.turn) > place {
                group.turn -= 1;
            }
        }
        if group.members.len() < 2 {
            for rest in core::mem::take(&mut group.members) {
                self.of.remove(&rest);
            }
            self.groups.remove(&id);
            return Some((id, true));
        }
        Some((id, false))
    }

    /// A group.
    #[must_use]
    pub fn get(&self, id: GroupId) -> Option<&Group> {
        self.groups.get(&id)
    }

    /// A group, to change its sharing mode (its members change through [`Groups::join`] and [`Groups::leave`]).
    pub fn sharing_mut(&mut self, id: GroupId) -> Option<&mut Sharing> {
        self.groups.get_mut(&id).map(|group| &mut group.sharing)
    }

    /// The next member in turn for a drop shared by order: from the group's turn on, in join order and round, the
    /// first member `eligible` accepts (one standing on the kill's map instance, D161); the turn then passes to the
    /// member after it. `None` when the group is gone or no member is eligible (the turn stays).
    pub fn next_in_turn(&mut self, id: GroupId, eligible: impl Fn(PlayerKey) -> bool) -> Option<PlayerKey> {
        let group = self.groups.get_mut(&id)?;
        let count = group.members.len();
        if count == 0 {
            return None;
        }
        let start = usize::from(group.turn) % count;
        let (place, member) = (0..count)
            .map(|step| (start + step) % count)
            .filter_map(|place| group.members.get(place).map(|&member| (place, member)))
            .find(|&(_, member)| eligible(member))?;
        group.turn = u8::try_from((place + 1) % count).unwrap_or(0);
        Some(member)
    }

    /// Every group, by number.
    pub fn iter(&self) -> impl Iterator<Item = (GroupId, &Group)> + '_ {
        self.groups.iter().map(|(&id, group)| (id, group))
    }

    /// The group of a player.
    #[must_use]
    pub fn of(&self, member: PlayerKey) -> Option<GroupId> {
        self.of.get(&member).copied()
    }

    /// How many groups.
    #[must_use]
    pub fn len(&self) -> usize {
        self.groups.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// The last group ID allocated (the next formed group gets `next_id() + 1`, for recorder snapshots).
    #[must_use]
    pub const fn next_id(&self) -> u32 {
        self.next
    }

    /// Restores the last group ID allocated (for recorder snapshots).
    pub fn set_next_id(&mut self, next: u32) {
        self.next = next;
    }
}

/// What the shard knows of a player's family to draw it (`in`, `c_info`, `gidx`) and feed its stat sheet, its
/// potions and Salim's shop, as the realm gave it (at entry and at every change; task 8.5). The bonuses are what the
/// upgrades give by the content (`families.toml`), worked out by the families system when the realm's card comes and
/// again when the family rules are reloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FamilySummary {
    /// The family.
    pub id: FamilyId,
    /// Its name.
    pub name: Box<str>,
    /// Its level.
    pub level: u8,
    /// The member's rank (the client's authority code).
    pub rank: u8,
    /// Its faction (1 angel, 2 demon; 0 none): the member's own (D163).
    pub faction: u8,
    /// The member's warehouse right (0 none, 1 put, 2 put and withdraw).
    pub warehouse: u8,
    /// The upgrades bought, by item.
    pub upgrades: Box<[u32]>,
    /// The attack and defence upgrade's percent (members and their companions).
    pub attack_defence: u8,
    /// The potion upgrade's percent.
    pub potion: u8,
    /// The members the family takes.
    pub capacity: u16,
    /// The warehouse's slots (0: none).
    pub stash: u16,
}

impl FamilySummary {
    /// A summary with no upgrades and no bonuses.
    #[must_use]
    pub fn new(id: FamilyId, name: &str, level: u8, rank: u8) -> Self {
        Self {
            id,
            name: name.into(),
            level,
            rank,
            faction: 0,
            warehouse: 0,
            upgrades: Box::new([]),
            attack_defence: 0,
            potion: 0,
            capacity: 0,
            stash: 0,
        }
    }
}

/// A player's social cache: whom it blacklisted, and its family, from the realm at entry (D157).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SocialCache {
    /// The characters it blacklisted.
    pub blacklist: BTreeSet<CharacterId>,
    /// Whether the realm has delivered this player's saved blacklist yet (fail-closed until `true`).
    pub blacklist_ready: bool,
    /// Its family, if any.
    pub family: Option<FamilySummary>,
    /// When it last used a speaker (the chat system's cooldown, `social.toml` `speaker_cooldown_ms`).
    pub last_speaker: Option<GameTime>,
}

impl SocialCache {
    /// Its family's attack and defence percent (0 outside a family): what the stat sheets of the player and its
    /// companions add (task 8.5).
    #[must_use]
    pub fn family_percent(&self) -> u8 {
        self.family.as_ref().map_or(0, |family| family.attack_defence)
    }

    /// The bytes it holds on the heap: the blacklist's entries (B-tree nodes estimated per entry) and the family's
    /// name (the summary itself is inline).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.blacklist.len() * size_of::<CharacterId>()
            + self
                .family
                .as_ref()
                .map_or(0, |family| family.name.len() + size_of_val(&*family.upgrades))
    }
}

/// The three side tables (see the module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SocialTables {
    /// Pending invitations.
    pub invitations: Invitations,
    /// Groups.
    pub groups: Groups,
    cache: BTreeMap<PlayerKey, SocialCache>,
}

impl SocialTables {
    /// A player's social cache, if the realm gave one.
    #[must_use]
    pub fn cache(&self, player: PlayerKey) -> Option<&SocialCache> {
        self.cache.get(&player)
    }

    /// A player's social cache, to fill (made empty when it has none).
    pub fn cache_mut(&mut self, player: PlayerKey) -> &mut SocialCache {
        self.cache.entry(player).or_default()
    }

    /// Whether the realm has delivered `player`'s saved blacklist yet.
    #[must_use]
    pub fn blacklist_ready(&self, player: PlayerKey) -> bool {
        self.cache.get(&player).is_some_and(|cache| cache.blacklist_ready)
    }

    /// Whether `player` blacklisted `other` (by its cache; `false` without one).
    #[must_use]
    pub fn blacklists(&self, player: PlayerKey, other: CharacterId) -> bool {
        self.cache
            .get(&player)
            .is_some_and(|cache| cache.blacklist.contains(&other))
    }

    /// Drops what the tables hold of a player leaving the world: its cache, its invitations either way; it leaves its
    /// group (task 8.4 tells the others).
    pub fn drop_player(&mut self, player: PlayerKey, character: CharacterId) {
        self.cache.remove(&player);
        self.invitations.drop_character(character);
        self.groups.leave(player);
    }

    /// What the tables hold of one player, in bytes: its cache entry, its share of the invitations it is in, and its
    /// group membership (`social_bytes_per_player`).
    #[must_use]
    pub fn player_bytes(&self, player: PlayerKey, character: CharacterId) -> usize {
        let cache = self
            .cache
            .get(&player)
            .map_or(0, |cache| size_of::<(PlayerKey, SocialCache)>() + cache.heap_bytes());
        let invitations =
            self.invitations.count_of(character) * size_of::<((CharacterId, CharacterId, InviteKind), GameTime)>();
        let group = if self.groups.of(player).is_some() {
            size_of::<(PlayerKey, GroupId)>() + size_of::<PlayerKey>()
        } else {
            0
        };
        cache + invitations + group
    }

    /// The bytes they hold on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.cache
            .values()
            .map(|cache| size_of::<(PlayerKey, SocialCache)>() + cache.heap_bytes())
            .sum::<usize>()
            + self.invitations.len() * size_of::<((CharacterId, CharacterId, InviteKind), GameTime)>()
            + self
                .groups
                .groups
                .values()
                .map(|group| size_of::<(GroupId, Group)>() + group.members.capacity() * size_of::<PlayerKey>())
                .sum::<usize>()
            + self.groups.of.len() * size_of::<(PlayerKey, GroupId)>()
    }
}
