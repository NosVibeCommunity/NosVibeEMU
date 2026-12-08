//! Families (task 8.5, D163, D164; `docs/spec/families/families.md`, `docs/spec/families/warehouse.md`): every family,
//! loaded from the store at the realm's start ([`Families::load`]), and every decision on one, serialized here so no
//! check runs on a stale copy: ranks and their limits, the rights, membership (one family per character, the
//! capacity, the rejoin cooldown), the history, family experience and levels, upgrades and the warehouse.
//!
//! - Non-economic changes are decided and applied at once, their rows written behind (`RealmOutbound::Persist`).
//! - Founding, buying an upgrade and every warehouse action are durable operations (D156): decided here, reserved
//!   (one per family at a time: its key is the family; founding's is one key for all, so names and numbers never
//!   collide), saved with the acting character (`SaveWith`, the family's version checked), applied here when stored
//!   ([`Families::finalize`]).
//! - A character who leaves a family (or whose family is disbanded) is remembered with the time ([`Families::left_at`]):
//!   the cooldown is checked against it and against the time its own save carries, and its shard is told at its next
//!   entry when it was offline.

use crate::directory::Directory;
use crate::family_msg::{
    Authority, FamiliesAnswer, FamiliesRequest, FamilyCard, FamilyInfo, FamilyLimits, FamilyLog, FamilyNotice,
    FamilyOp, FamilyRefusal, FamilyRights, FamilyRow, FamilyWindow, FamilyWrite, LoadedFamilies, LoadedFamily, Member,
    StashAction, StashItem, StashLog, StashPlan, StashSlot, WAREHOUSE_PUT, WAREHOUSE_WITHDRAW, Wall, log_kind,
};
use crate::friends::Relations;
use crate::msg::{RealmOp, ShardIndex};
use ids::{CharacterId, FamilyId, ItemInstanceId};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// The option bit of a character that blocks family invitations (`gop 3`, stored inverted: `world::Social::options`).
///
/// Source: reference servers, the character option enum (family request blocked is option 3).
pub const FAMILY_REQUEST_BLOCKED: u32 = 1 << 2;

/// The most of one item a warehouse slot holds.
///
/// Source: reference servers, the family warehouse deposit and move (amounts up to 9999, stacks merged to 9999).
pub const MAX_STACK: u16 = 9_999;

/// The newest history entries the realm keeps of each family at most (whatever `families.toml` asks, the windows show
/// no more): what the store reads at the start.
pub const LOAD_LOGS: usize = 200;

/// A family as the realm keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Family {
    /// Its number.
    pub id: FamilyId,
    /// Its name.
    pub name: Box<str>,
    /// Its level.
    pub level: u8,
    /// Its experience.
    pub experience: u64,
    /// Its faction (1 angel, 2 demon).
    pub faction: u8,
    /// The gender the head shows.
    pub head_gender: u8,
    /// Its notice.
    pub notice: Box<str>,
    /// The rights.
    pub rights: FamilyRights,
    /// The version of its economic rows.
    pub version: u64,
    /// Its upgrades, by item.
    pub upgrades: BTreeSet<u32>,
    /// Its members, by character.
    pub members: BTreeMap<CharacterId, Member>,
    /// Its warehouse, by slot.
    pub stash: BTreeMap<u16, StashItem>,
    /// Its history, oldest first.
    pub logs: VecDeque<FamilyLog>,
    /// Its warehouse history, oldest first.
    pub stash_logs: VecDeque<StashLog>,
}

impl Family {
    /// A family of its stored rows.
    #[must_use]
    pub fn of(loaded: LoadedFamily) -> Self {
        let LoadedFamily {
            row,
            stash,
            logs,
            stash_logs,
        } = loaded;
        Self {
            id: row.id,
            name: row.name,
            level: row.level.max(1),
            experience: row.experience,
            faction: row.faction,
            head_gender: row.head_gender,
            notice: row.notice,
            rights: row.rights,
            version: row.version,
            upgrades: row.upgrades.iter().copied().collect(),
            members: row.members.into_vec().into_iter().map(|m| (m.character, m)).collect(),
            stash: stash
                .into_iter()
                .filter_map(|slot| Some((slot.slot, slot.item?)))
                .collect(),
            logs: logs.into_iter().collect(),
            stash_logs: stash_logs.into_iter().collect(),
        }
    }

    /// Its rows, as stored and recorded.
    #[must_use]
    pub fn row(&self) -> FamilyRow {
        FamilyRow {
            id: self.id,
            name: self.name.clone(),
            level: self.level,
            experience: self.experience,
            faction: self.faction,
            head_gender: self.head_gender,
            notice: self.notice.clone(),
            rights: self.rights,
            version: self.version,
            upgrades: self.upgrades.iter().copied().collect(),
            members: self.members.values().cloned().collect(),
        }
    }

    /// The family as loaded (the recorder's snapshot).
    #[must_use]
    pub fn loaded(&self) -> LoadedFamily {
        LoadedFamily {
            row: self.row(),
            stash: self
                .stash
                .iter()
                .map(|(&slot, item)| StashSlot {
                    slot,
                    item: Some(item.clone()),
                })
                .collect(),
            logs: self.logs.iter().cloned().collect(),
            stash_logs: self.stash_logs.iter().cloned().collect(),
        }
    }

    /// The head, if any.
    #[must_use]
    pub fn head(&self) -> Option<&Member> {
        self.members.values().find(|m| m.authority == Authority::Head)
    }

    /// A member by name, without case.
    #[must_use]
    pub fn member_named(&self, name: &str) -> Option<&Member> {
        self.members.values().find(|m| m.name.eq_ignore_ascii_case(name))
    }

    /// How many deputies, `except` not counted.
    #[must_use]
    pub fn deputies_except(&self, except: CharacterId) -> usize {
        self.members
            .values()
            .filter(|m| m.authority == Authority::Deputy && m.character != except)
            .count()
    }

    /// The card a member's shard caches.
    #[must_use]
    pub fn card(&self, authority: Authority) -> FamilyCard {
        FamilyCard {
            id: self.id,
            name: self.name.clone(),
            level: self.level,
            faction: self.faction,
            authority,
            upgrades: self.upgrades.iter().copied().collect(),
            warehouse: self.rights.warehouse(authority),
        }
    }

    /// The window's information line.
    #[must_use]
    pub fn info(&self) -> FamilyInfo {
        FamilyInfo {
            name: self.name.clone(),
            head: self.head().map_or_else(|| Box::from("-"), |m| m.name.clone()),
            head_gender: self.head_gender,
            level: self.level,
            experience: self.experience,
            members: u16::try_from(self.members.len()).unwrap_or(u16::MAX),
            rights: self.rights,
            notice: self.notice.clone(),
        }
    }

    /// The family's own row as a write-behind write.
    #[must_use]
    pub fn family_write(&self) -> FamilyWrite {
        FamilyWrite::Family {
            family: self.id,
            level: self.level,
            experience: self.experience,
            faction: self.faction,
            head_gender: self.head_gender,
            notice: self.notice.clone(),
            rights: self.rights,
        }
    }

    /// Several members' rows in one write, in the order given.
    fn members_write(&self, characters: &[CharacterId]) -> FamilyWrite {
        FamilyWrite::Members {
            family: self.id,
            members: characters.iter().filter_map(|c| self.members.get(c).cloned()).collect(),
        }
    }

    fn member_write(&self, character: CharacterId) -> FamilyWrite {
        FamilyWrite::Member {
            family: self.id,
            character,
            member: self.members.get(&character).cloned(),
        }
    }
}

/// Every family and what the realm remembers between them (see the module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Families {
    families: BTreeMap<FamilyId, Family>,
    by_name: BTreeMap<Box<str>, FamilyId>,
    member_of: BTreeMap<CharacterId, FamilyId>,
    next_id: u64,
    /// Invitations the realm let through: (inviter, invited) → the family and the members it took when the
    /// invitation was sent (its members upgrade's value, from the inviter's shard).
    invitations: BTreeMap<(CharacterId, CharacterId), Invitation>,
    /// When characters left a family since the realm started.
    left: BTreeMap<CharacterId, Wall>,
    /// The folded names of families disbanded whose `Disband` row is not stored yet: held (a founding with one is
    /// refused, the name taken) until the write-behind says it stored it ([`Families::disbanded`]), so a founding
    /// never meets the old row in the store's unique name index and parks its founder's save (PR #21 review).
    disbanding: BTreeMap<FamilyId, Box<str>>,
}

/// A family's name as the index keeps it (the database's `LOWER(name)`: ASCII names, `^[a-zA-Z0-9_\-\*]+$`).
#[must_use]
pub fn fold(name: &str) -> Box<str> {
    name.to_ascii_lowercase().into_boxed_str()
}

/// Whether `name` is a family name the client allows: `min`–`max` characters of `[a-zA-Z0-9_-*]`.
///
/// Source: reference servers, the family name check (`^[a-zA-Z0-9_\-\*]*$`, 3 to 20 characters).
#[must_use]
pub fn name_allowed(name: &str, min: u8, max: u8) -> bool {
    let chars = name.chars().count();
    chars >= usize::from(min)
        && chars <= usize::from(max)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'*'))
}

/// The family level of `experience` with the level table `levels` (each level's least experience, from level 1).
#[must_use]
pub fn level_of(levels: &[u64], experience: u64) -> u8 {
    let reached = levels.partition_point(|&least| least <= experience);
    u8::try_from(reached.max(1)).unwrap_or(u8::MAX)
}

/// A pending family invitation: the family, and the members it took when it was sent (`0`: unknown, the answer's own
/// limits decide).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Invitation {
    /// The family.
    pub family: FamilyId,
    /// Its capacity when the invitation was sent.
    pub capacity: u16,
}

/// The pending family invitations, `((inviter, invited), invitation)`, in order.
pub type Invitations = Vec<((CharacterId, CharacterId), Invitation)>;

/// What a decision gives: answers for characters (the realm routes each to its shard), rows to write behind, and the
/// durable operation to reserve, if any.
#[derive(Debug, Default)]
pub struct Decided {
    /// Answers, in order.
    pub answers: Vec<FamiliesAnswer>,
    /// Rows to write behind, in order.
    pub writes: Vec<FamilyWrite>,
    /// The operation to reserve for the requester.
    pub reserve: Option<(CharacterId, RealmOp)>,
}

impl Decided {
    fn refuse(&mut self, to: CharacterId, why: FamilyRefusal) {
        self.answers.push(FamiliesAnswer::Refused { to, why });
    }

    fn notice(&mut self, to: Vec<CharacterId>, notice: FamilyNotice) {
        if !to.is_empty() {
            self.answers.push(FamiliesAnswer::Notice {
                to: to.into_boxed_slice(),
                notice,
            });
        }
    }
}

/// What a decision reads besides the families.
pub struct Seen<'a> {
    /// Who is online.
    pub directory: &'a Directory,
    /// The relations (blacklists).
    pub relations: &'a Relations,
    /// Whether a family's (or the founding's) durable operation is reserved: the key's id.
    pub reserved: &'a dyn Fn(u64) -> bool,
    /// The characters of a founding reserved now.
    pub founding: &'a BTreeSet<CharacterId>,
}

impl Families {
    /// The families of the store (the realm's start).
    pub fn load(&mut self, loaded: LoadedFamilies) {
        self.families.clear();
        self.by_name.clear();
        self.member_of.clear();
        for family in loaded.families {
            self.insert(Family::of(family));
        }
        self.next_id = loaded
            .next_id
            .max(self.families.keys().next_back().map_or(0, |id| id.get() + 1));
    }

    fn insert(&mut self, family: Family) {
        self.by_name.insert(fold(&family.name), family.id);
        for &character in family.members.keys() {
            self.member_of.insert(character, family.id);
        }
        self.families.insert(family.id, family);
    }

    /// A family.
    #[must_use]
    pub fn get(&self, id: FamilyId) -> Option<&Family> {
        self.families.get(&id)
    }

    /// A family by name, without case.
    #[must_use]
    pub fn by_name(&self, name: &str) -> Option<&Family> {
        self.families.get(self.by_name.get(&fold(name))?)
    }

    /// Every family, by number.
    pub fn iter(&self) -> impl Iterator<Item = &Family> + '_ {
        self.families.values()
    }

    /// The family of a character.
    #[must_use]
    pub fn of(&self, character: CharacterId) -> Option<&Family> {
        self.families.get(self.member_of.get(&character)?)
    }

    /// How many families.
    #[must_use]
    pub fn len(&self) -> usize {
        self.families.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.families.is_empty()
    }

    /// When a character left a family, as the realm saw it.
    #[must_use]
    pub fn left_at(&self, character: CharacterId) -> Option<Wall> {
        self.left.get(&character).copied()
    }

    /// The number the next family takes.
    #[must_use]
    pub const fn next_id(&self) -> u64 {
        self.next_id
    }

    /// The pending invitations, the leaves remembered (the recorder's snapshot).
    pub fn memory(&self) -> (Invitations, Vec<(CharacterId, Wall)>) {
        (
            self.invitations.iter().map(|(&k, &v)| (k, v)).collect(),
            self.left.iter().map(|(&k, &v)| (k, v)).collect(),
        )
    }

    /// The names held by disbandings not stored yet (the recorder's snapshot).
    pub fn disbanding(&self) -> impl Iterator<Item = (FamilyId, &str)> + '_ {
        self.disbanding.iter().map(|(&id, name)| (id, &**name))
    }

    /// Holds `name` for the disbanding of `family` not stored yet (a recording's state).
    pub fn restore_disbanding(&mut self, family: FamilyId, name: &str) {
        self.disbanding.insert(family, fold(name));
    }

    /// The write-behind stored `family`'s disbanding: its name may be founded again.
    pub fn disbanded(&mut self, family: FamilyId) {
        self.disbanding.remove(&family);
    }

    /// Puts back the pending invitations and the leaves remembered (a recording's state).
    pub fn restore_memory(&mut self, invitations: Invitations, left: Vec<(CharacterId, Wall)>) {
        self.invitations = invitations.into_iter().collect();
        self.left = left.into_iter().collect();
    }

    /// Whether `name` is a family's, or a disbanded family's whose row the store still holds.
    fn name_held(&self, name: &str) -> bool {
        let folded = fold(name);
        self.by_name.contains_key(&folded) || self.disbanding.values().any(|held| *held == folded)
    }

    fn members_online(&self, directory: &Directory, family: &Family) -> Vec<CharacterId> {
        let _ = self;
        family
            .members
            .keys()
            .copied()
            .filter(|&c| directory.get(c).is_some())
            .collect()
    }

    fn cooldown_over(&self, character: CharacterId, left: Option<Wall>, limits: &FamilyLimits, wall: Wall) -> bool {
        let last = left.max(self.left.get(&character).copied());
        last.is_none_or(|at| wall.saturating_sub(at) >= limits.cooldown)
    }

    /// The window's lines for every member online: `ginfo` and the members.
    fn refresh(&self, directory: &Directory, family: &Family, wall: Wall, decided: &mut Decided) {
        let online = self.members_online(directory, family);
        if online.is_empty() {
            return;
        }
        decided.answers.push(FamiliesAnswer::Info {
            to: online
                .iter()
                .filter_map(|c| Some((*c, family.members.get(c)?.authority)))
                .collect(),
            info: family.info(),
        });
        decided.answers.push(FamiliesAnswer::Members {
            to: online.into_boxed_slice(),
            members: members_lines(directory, family),
            wall,
        });
    }

    /// Each online member's card (a change of what the shards cache).
    fn cards(&self, directory: &Directory, family: &Family, decided: &mut Decided) {
        for c in self.members_online(directory, family) {
            if let Some(member) = family.members.get(&c) {
                decided.answers.push(FamiliesAnswer::State {
                    character: c,
                    card: Some(family.card(member.authority)),
                    left: None,
                    cleared: false,
                    notice: None,
                });
            }
        }
    }

    fn log(&mut self, id: FamilyId, entry: FamilyLog, limits: &FamilyLimits, decided: &mut Decided) {
        let Some(family) = self.families.get_mut(&id) else {
            return;
        };
        family.logs.push_back(entry.clone());
        let keep = usize::from(limits.max_logs.max(1)).min(LOAD_LOGS);
        while family.logs.len() > keep {
            family.logs.pop_front();
        }
        decided.writes.push(FamilyWrite::Log {
            family: id,
            log: entry,
            max_logs: limits.max_logs.max(1),
        });
    }

    /// Takes `character` out of its family (left or dismissed) at `wall`.
    fn remove_member(&mut self, character: CharacterId, wall: Wall, decided: &mut Decided) -> Option<FamilyId> {
        let id = self.member_of.remove(&character)?;
        let family = self.families.get_mut(&id)?;
        family.members.remove(&character);
        self.left.insert(character, wall);
        decided.writes.push(FamilyWrite::Member {
            family: id,
            character,
            member: None,
        });
        decided.answers.push(FamiliesAnswer::State {
            character,
            card: None,
            left: Some(wall),
            cleared: true,
            notice: None,
        });
        Some(id)
    }

    /// Answers a request.
    #[expect(clippy::too_many_lines, reason = "one arm per request, each short")]
    pub fn decide(&mut self, seen: &Seen<'_>, request: &FamiliesRequest, decided: &mut Decided) {
        match request {
            FamiliesRequest::Online {
                character,
                online,
                wall,
            } => self.online(seen.directory, *character, *online, *wall, decided),
            FamiliesRequest::Create {
                founder,
                name,
                deputies,
                faction,
                fee,
                left,
                limits,
                wall,
            } => self.create(
                seen, *founder, name, deputies, *faction, *fee, left, limits, *wall, decided,
            ),
            FamiliesRequest::Disband { character, wall } => self.disband(seen, *character, *wall, decided),
            FamiliesRequest::Invite {
                character,
                name,
                limits,
                ..
            } => self.invite(seen, *character, name, limits, decided),
            FamiliesRequest::Answer {
                character,
                inviter,
                accept,
                left,
                limits,
                wall,
            } => self.answer(seen, *character, *inviter, *accept, *left, limits, *wall, decided),
            FamiliesRequest::Leave {
                character,
                limits,
                wall,
            } => {
                let Some(family) = self.of(*character) else {
                    decided.refuse(*character, FamilyRefusal::NoFamily);
                    return;
                };
                if family.members.get(character).map(|m| m.authority) == Some(Authority::Head) {
                    decided.refuse(*character, FamilyRefusal::HeadCannotLeave);
                    return;
                }
                let name = family
                    .members
                    .get(character)
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                self.member_gone(seen, *character, name, false, limits, *wall, decided);
            }
            FamiliesRequest::Dismiss {
                character,
                name,
                limits,
                wall,
            } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                let Some(target) = family.member_named(name) else {
                    decided.refuse(*character, FamilyRefusal::NotFound);
                    return;
                };
                if target.authority == Authority::Head {
                    decided.refuse(*character, FamilyRefusal::HeadCannotLeave);
                    return;
                }
                if !actor.authority.is_manager() || target.authority <= actor.authority {
                    decided.refuse(*character, FamilyRefusal::NotAllowed);
                    return;
                }
                let (target, name) = (target.character, target.name.clone());
                self.member_gone(seen, target, name, true, limits, *wall, decided);
            }
            FamiliesRequest::Rank {
                character,
                target,
                authority,
                confirmed,
                limits,
                wall,
            } => self.rank(
                seen, *character, *target, *authority, *confirmed, limits, *wall, decided,
            ),
            FamiliesRequest::RankByName {
                character,
                name,
                authority,
                limits,
                wall,
            } => {
                let Some(target) = self
                    .of(*character)
                    .and_then(|f| f.member_named(name))
                    .map(|m| m.character)
                else {
                    decided.refuse(*character, FamilyRefusal::NotFound);
                    return;
                };
                self.rank(seen, *character, target, *authority, false, limits, *wall, decided);
            }
            FamiliesRequest::Swap {
                character,
                old,
                new,
                limits,
                wall,
            } => self.swap(seen, *character, old, new, limits, *wall, decided),
            FamiliesRequest::Rights {
                character,
                rank,
                action,
                value,
                limits,
                wall,
            } => self.rights(seen, *character, *rank, *action, *value, limits, *wall, decided),
            FamiliesRequest::Notice { character, text } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                if !family.rights.may_notice(actor.authority) {
                    decided.refuse(*character, FamilyRefusal::NotAllowed);
                    return;
                }
                let id = family.id;
                let Some(family) = self.families.get_mut(&id) else {
                    return;
                };
                family.notice = text.clone();
                decided.writes.push(family.family_write());
                let family = &self.families[&id];
                self.refresh(seen.directory, family, 0, decided);
                let online = self.members_online(seen.directory, family);
                decided.notice(online, FamilyNotice::NoticeChanged);
            }
            FamiliesRequest::Shout { character, text } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                if !family.rights.may_shout(actor.authority) {
                    decided.refuse(*character, FamilyRefusal::NotAllowed);
                    return;
                }
                let to = self.members_online(seen.directory, family);
                decided.answers.push(FamiliesAnswer::Shout {
                    to: to.into_boxed_slice(),
                    name: actor.name.clone(),
                    text: text.clone(),
                });
            }
            FamiliesRequest::Chat { character, text } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                let Some(channel) = seen.directory.get(*character).map(|e| e.profile.channel) else {
                    return;
                };
                let to = self.members_online(seen.directory, family);
                decided.answers.push(FamiliesAnswer::Chat {
                    to: to.into_boxed_slice(),
                    from: *character,
                    name: actor.name.clone(),
                    channel,
                    text: text.clone(),
                });
            }
            FamiliesRequest::TodayAsk { character, day } => {
                let Some((_, actor)) = self.actor(*character, decided) else {
                    return;
                };
                if actor.daily_message_day == *day && !actor.daily_message.is_empty() {
                    decided.refuse(*character, FamilyRefusal::TodayDone);
                } else {
                    decided.answers.push(FamiliesAnswer::TodayOpen { to: *character });
                }
            }
            FamiliesRequest::Today {
                character,
                text,
                day,
                limits,
                wall,
            } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                if actor.daily_message_day == *day && !actor.daily_message.is_empty() {
                    decided.refuse(*character, FamilyRefusal::TodayDone);
                    return;
                }
                let (id, name) = (family.id, actor.name.clone());
                if let Some(member) = self.families.get_mut(&id).and_then(|f| f.members.get_mut(character)) {
                    member.daily_message = text.clone();
                    member.daily_message_day = *day;
                }
                decided.writes.push(self.families[&id].member_write(*character));
                self.log(
                    id,
                    FamilyLog {
                        kind: log_kind::DAILY_MESSAGE,
                        actor: name,
                        args: [text.clone(), Box::from(""), Box::from("")],
                        at: *wall,
                    },
                    limits,
                    decided,
                );
                let family = &self.families[&id];
                self.refresh(seen.directory, family, *wall, decided);
                self.history_changed(seen.directory, family, decided);
                decided.notice(vec![*character], FamilyNotice::TodayWritten);
            }
            FamiliesRequest::Title { character, name, title } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                let Some(target) = family.member_named(name).map(|m| m.character) else {
                    decided.refuse(*character, FamilyRefusal::NotFound);
                    return;
                };
                // The head only (reference servers: every `%Title` handler checks the head).
                if actor.authority != Authority::Head || *title > 23 {
                    decided.refuse(*character, FamilyRefusal::NotAllowed);
                    return;
                }
                let id = family.id;
                if let Some(member) = self.families.get_mut(&id).and_then(|f| f.members.get_mut(&target)) {
                    member.title = *title;
                }
                decided.writes.push(self.families[&id].member_write(target));
                self.refresh(seen.directory, &self.families[&id], 0, decided);
            }
            FamiliesRequest::Gender { character, gender } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                if actor.authority != Authority::Head || *gender > 1 {
                    decided.refuse(*character, FamilyRefusal::NotAllowed);
                    return;
                }
                let id = family.id;
                if let Some(family) = self.families.get_mut(&id) {
                    family.head_gender = *gender;
                    decided.writes.push(family.family_write());
                }
                // To the family only (the references' `%Gender` reached the whole channel: a defect).
                self.refresh(seen.directory, &self.families[&id], 0, decided);
            }
            FamiliesRequest::Window {
                character,
                window,
                wall,
            } => self.window(seen.directory, *character, *window, *wall, decided),
            FamiliesRequest::Progressed {
                character,
                level,
                hero_level,
                level_awards,
                hero_awards,
                levels,
                limits,
                wall,
            } => {
                let Some(id) = self.member_of.get(character).copied() else {
                    return;
                };
                let Some(member) = self.families.get_mut(&id).and_then(|f| f.members.get_mut(character)) else {
                    return;
                };
                let (was_level, was_hero, name) = (member.level, member.hero_level, member.name.clone());
                member.level = *level;
                member.hero_level = *hero_level;
                // Every level passed since the one the realm knew gives what it gives (a jump of several levels at once
                // misses none of them).
                let mut gained = Vec::new();
                for &(reached, award) in level_awards
                    .iter()
                    .filter(|(l, _)| (was_level + 1..=*level).contains(l))
                {
                    if award > 0 {
                        gained.push((u64::from(award), log_kind::LEVEL_UP, reached.to_string()));
                    }
                }
                for &(reached, award) in hero_awards
                    .iter()
                    .filter(|(l, _)| (was_hero + 1..=*hero_level).contains(l))
                {
                    if award > 0 {
                        gained.push((u64::from(award), log_kind::HERO_LEVEL_UP, reached.to_string()));
                    }
                }
                decided.writes.push(self.families[&id].member_write(*character));
                for (award, kind, value) in gained {
                    self.log(
                        id,
                        FamilyLog {
                            kind,
                            actor: name.clone(),
                            args: [value.into_boxed_str(), Box::from(""), Box::from("")],
                            at: *wall,
                        },
                        limits,
                        decided,
                    );
                    self.experience(
                        seen.directory,
                        id,
                        Some(*character),
                        award,
                        levels,
                        limits,
                        *wall,
                        decided,
                    );
                }
            }
            FamiliesRequest::Upgraded {
                character,
                vnum,
                upgrade,
                limits,
                wall,
            } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                let (id, name) = (family.id, actor.name.clone());
                self.log(
                    id,
                    FamilyLog {
                        kind: log_kind::ITEM_UPGRADED,
                        actor: name,
                        args: [
                            vnum.to_string().into_boxed_str(),
                            upgrade.to_string().into_boxed_str(),
                            Box::from(""),
                        ],
                        at: *wall,
                    },
                    limits,
                    decided,
                );
                self.history_changed(seen.directory, &self.families[&id], decided);
            }
            FamiliesRequest::Experience {
                character,
                family,
                amount,
                levels,
                limits,
                wall,
            } => {
                let Some(id) = self.by_name(family).map(|f| f.id) else {
                    decided.refuse(*character, FamilyRefusal::NotFound);
                    return;
                };
                let name = seen
                    .directory
                    .get(*character)
                    .map_or_else(|| Box::from("-"), |e| e.profile.name.clone());
                self.log(
                    id,
                    FamilyLog {
                        kind: log_kind::FAMILY_XP,
                        actor: name,
                        args: [amount.to_string().into_boxed_str(), Box::from(""), Box::from("")],
                        at: *wall,
                    },
                    limits,
                    decided,
                );
                self.experience(seen.directory, id, None, *amount, levels, limits, *wall, decided);
            }
            FamiliesRequest::Buy {
                character,
                vnum,
                price,
                min_level,
                requires,
            } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                let why = if actor.authority != Authority::Head {
                    Some(FamilyRefusal::NotAllowed)
                } else if family.upgrades.contains(vnum) {
                    Some(FamilyRefusal::UpgradeOwned)
                } else if family.level < *min_level {
                    Some(FamilyRefusal::LevelTooLow)
                } else if requires.is_some_and(|r| !family.upgrades.contains(&r)) {
                    Some(FamilyRefusal::UpgradeMissing)
                } else if (seen.reserved)(family.id.get()) {
                    Some(FamilyRefusal::Busy)
                } else {
                    None
                };
                if let Some(why) = why {
                    decided.refuse(*character, why);
                    return;
                }
                decided.reserve = Some((
                    *character,
                    RealmOp::Family(Box::new(FamilyOp::Buy {
                        family: family.id,
                        version: family.version,
                        vnum: *vnum,
                        price: *price,
                    })),
                ));
            }
            FamiliesRequest::StashOpen { character, capacity } => {
                let Some((family, actor)) = self.actor(*character, decided) else {
                    return;
                };
                if *capacity == 0 {
                    decided.refuse(*character, FamilyRefusal::NoWarehouse);
                } else if family.rights.warehouse(actor.authority) < WAREHOUSE_PUT {
                    decided.refuse(*character, FamilyRefusal::NotAllowed);
                } else {
                    decided.answers.push(FamiliesAnswer::Stash {
                        to: *character,
                        capacity: *capacity,
                        items: family
                            .stash
                            .iter()
                            .map(|(&slot, item)| StashSlot {
                                slot,
                                item: Some(item.clone()),
                            })
                            .collect(),
                    });
                }
            }
            FamiliesRequest::Stash {
                character,
                action,
                capacity,
                fresh,
                limits,
                wall,
            } => self.stash(seen, *character, action, *capacity, *fresh, limits, *wall, decided),
            FamiliesRequest::ClearCooldown { character } => {
                self.left.remove(character);
            }
        }
    }

    /// The requester's family and its member row; refused [`FamilyRefusal::NoFamily`] when it has none.
    fn actor(&self, character: CharacterId, decided: &mut Decided) -> Option<(&Family, &Member)> {
        let found = self
            .of(character)
            .and_then(|family| Some((family, family.members.get(&character)?)));
        if found.is_none() {
            decided.refuse(character, FamilyRefusal::NoFamily);
        }
        found
    }

    fn history_changed(&self, directory: &Directory, family: &Family, decided: &mut Decided) {
        let to = self.members_online(directory, family);
        if !to.is_empty() {
            decided.answers.push(FamiliesAnswer::HistoryChanged {
                to: to.into_boxed_slice(),
            });
        }
    }

    fn online(
        &mut self,
        directory: &Directory,
        character: CharacterId,
        online: bool,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let Some(id) = self.member_of.get(&character).copied() else {
            if online {
                decided.answers.push(FamiliesAnswer::State {
                    character,
                    card: None,
                    left: self.left.get(&character).copied(),
                    cleared: false,
                    notice: None,
                });
            }
            return;
        };
        let Some(family) = self.families.get_mut(&id) else {
            return;
        };
        let Some(member) = family.members.get_mut(&character) else {
            return;
        };
        if online && let Some(entry) = directory.get(character) {
            member.name = entry.profile.name.clone();
            member.level = member.level.max(entry.profile.level);
            member.hero_level = member.hero_level.max(entry.profile.hero_level);
            member.class = entry.profile.class.code();
            member.gender = entry.profile.gender.code();
        }
        member.last_online_at = wall;
        let (name, authority) = (member.name.clone(), member.authority);
        decided.writes.push(family.member_write(character));
        let family = &self.families[&id];
        if online {
            decided.answers.push(FamiliesAnswer::State {
                character,
                card: Some(family.card(authority)),
                left: None,
                cleared: false,
                notice: (!family.notice.is_empty()).then(|| family.notice.clone()),
            });
            // Its window's lines (the references send them at every login).
            decided.answers.push(FamiliesAnswer::Info {
                to: Box::new([(character, authority)]),
                info: family.info(),
            });
            decided.answers.push(FamiliesAnswer::Members {
                to: Box::new([character]),
                members: members_lines(directory, family),
                wall,
            });
        }
        let to: Vec<CharacterId> = self
            .members_online(directory, family)
            .into_iter()
            .filter(|&c| c != character)
            .collect();
        if !to.is_empty() {
            decided.answers.push(FamiliesAnswer::Online {
                to: to.into_boxed_slice(),
                character,
                name,
                authority,
                online,
            });
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the request's fields")]
    fn create(
        &self,
        seen: &Seen<'_>,
        founder: CharacterId,
        name: &str,
        deputies: &[CharacterId],
        faction: u8,
        fee: u64,
        left: &[Option<Wall>],
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let all: Vec<CharacterId> = core::iter::once(founder).chain(deputies.iter().copied()).collect();
        let why = if self.member_of.contains_key(&founder) {
            Some(FamilyRefusal::InFamily)
        } else if deputies.iter().any(|c| self.member_of.contains_key(c)) {
            Some(FamilyRefusal::MemberInFamily)
        } else if all.iter().any(|c| seen.founding.contains(c)) || (seen.reserved)(0) {
            Some(FamilyRefusal::Busy)
        } else if all
            .iter()
            .enumerate()
            .any(|(n, &c)| !self.cooldown_over(c, left.get(n).copied().flatten(), limits, wall))
        {
            Some(FamilyRefusal::Cooldown)
        } else if self.name_held(name) {
            Some(FamilyRefusal::NameTaken)
        } else if all.iter().any(|&c| seen.directory.get(c).is_none()) {
            Some(FamilyRefusal::NotFound)
        } else {
            None
        };
        if let Some(why) = why {
            decided.refuse(founder, why);
            return;
        }
        let members: Box<[Member]> = all
            .iter()
            .filter_map(|&c| {
                let profile = &seen.directory.get(c)?.profile;
                Some(Member {
                    character: c,
                    name: profile.name.clone(),
                    authority: if c == founder {
                        Authority::Head
                    } else {
                        Authority::Deputy
                    },
                    title: 0,
                    level: profile.level,
                    hero_level: profile.hero_level,
                    class: profile.class.code(),
                    gender: profile.gender.code(),
                    daily_message: Box::from(""),
                    daily_message_day: 0,
                    experience: 0,
                    joined_at: wall,
                    last_online_at: wall,
                })
            })
            .collect();
        let head_gender = members.first().map_or(0, |m| m.gender);
        let row = FamilyRow {
            id: FamilyId::new(self.next_id.max(1)),
            name: name.into(),
            level: 1,
            experience: 0,
            faction,
            head_gender,
            notice: Box::from(""),
            rights: FamilyRights::default(),
            version: 1,
            upgrades: Box::new([]),
            members,
        };
        decided.reserve = Some((
            founder,
            RealmOp::Family(Box::new(FamilyOp::Create {
                family: Box::new(row),
                fee,
            })),
        ));
    }

    fn disband(&mut self, seen: &Seen<'_>, character: CharacterId, wall: Wall, decided: &mut Decided) {
        let Some((family, actor)) = self.actor(character, decided) else {
            return;
        };
        let why = if actor.authority != Authority::Head {
            Some(FamilyRefusal::NotAllowed)
        } else if !family.stash.is_empty() {
            // Not in the references (they orphan the warehouse's items): no item may be lost with the family (D163).
            Some(FamilyRefusal::WarehouseNotEmpty)
        } else if (seen.reserved)(family.id.get()) {
            Some(FamilyRefusal::Busy)
        } else {
            None
        };
        if let Some(why) = why {
            decided.refuse(character, why);
            return;
        }
        let id = family.id;
        let Some(family) = self.families.remove(&id) else {
            return;
        };
        let folded = fold(&family.name);
        self.by_name.remove(&folded);
        self.disbanding.insert(id, folded);
        self.invitations.retain(|_, invitation| invitation.family != id);
        let members: Vec<CharacterId> = family.members.keys().copied().collect();
        let online: Vec<CharacterId> = members
            .iter()
            .copied()
            .filter(|&c| seen.directory.get(c).is_some())
            .collect();
        for &member in &members {
            self.member_of.remove(&member);
            self.left.insert(member, wall);
            decided.answers.push(FamiliesAnswer::State {
                character: member,
                card: None,
                left: Some(wall),
                cleared: true,
                notice: None,
            });
        }
        decided.writes.push(FamilyWrite::Disband { family: id, at: wall });
        decided.notice(online, FamilyNotice::Disbanded);
    }

    fn invite(
        &mut self,
        seen: &Seen<'_>,
        character: CharacterId,
        name: &str,
        limits: &FamilyLimits,
        decided: &mut Decided,
    ) {
        let Some((family, actor)) = self.actor(character, decided) else {
            return;
        };
        if !family.rights.may_invite(actor.authority) {
            decided.refuse(character, FamilyRefusal::NotAllowed);
            return;
        }
        let Some((target, entry)) = seen.directory.by_name(name) else {
            decided.refuse(character, FamilyRefusal::NotFound);
            return;
        };
        if target == character {
            return;
        }
        let why = if self.member_of.contains_key(&target) || seen.founding.contains(&target) {
            Some(FamilyRefusal::InFamily)
        } else if entry.profile.options & FAMILY_REQUEST_BLOCKED != 0 {
            Some(FamilyRefusal::Blocked)
        } else if let Some(why) = blacklist_refusal(seen, character, target) {
            Some(why)
        } else if family.members.len() >= usize::from(limits.capacity) {
            Some(FamilyRefusal::Full)
        } else {
            None
        };
        if let Some(why) = why {
            decided.refuse(character, why);
            return;
        }
        let (id, family_name, inviter_name, target_name) = (
            family.id,
            family.name.clone(),
            actor.name.clone(),
            entry.profile.name.clone(),
        );
        self.invitations.insert(
            (character, target),
            Invitation {
                family: id,
                capacity: limits.capacity,
            },
        );
        decided.answers.push(FamiliesAnswer::Invited {
            to: target,
            inviter: character,
            inviter_name,
            family: family_name,
        });
        decided.notice(vec![character], FamilyNotice::InviteSent { name: target_name });
    }

    #[expect(clippy::too_many_arguments, reason = "the request's fields")]
    fn answer(
        &mut self,
        seen: &Seen<'_>,
        character: CharacterId,
        inviter: CharacterId,
        accept: bool,
        left: Option<Wall>,
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let Some(invitation) = self.invitations.remove(&(inviter, character)) else {
            return;
        };
        let id = invitation.family;
        let Some(entry) = seen.directory.get(character) else {
            return;
        };
        let name = entry.profile.name.clone();
        if !accept {
            decided.notice(vec![inviter], FamilyNotice::InviteRefused { name });
            return;
        }
        let Some(family) = self.families.get(&id) else {
            decided.refuse(character, FamilyRefusal::NotFound);
            return;
        };
        // The family's capacity when the invitation was sent (the inviter's shard knows its members upgrade; the
        // answer's limits carry the base only), never less than the answer's.
        let capacity = invitation.capacity.max(limits.capacity);
        // Everything the invitation was checked against is checked again (R1-10): the inviter is still a member allowed
        // to invite, the invited character does not block invitations now, no blacklist came between them.
        let may_invite = family
            .members
            .get(&inviter)
            .is_some_and(|m| family.rights.may_invite(m.authority));
        let why = if self.member_of.contains_key(&character) || seen.founding.contains(&character) {
            Some(FamilyRefusal::InFamily)
        } else if !may_invite {
            Some(FamilyRefusal::NotAllowed)
        } else if entry.profile.options & FAMILY_REQUEST_BLOCKED != 0 {
            Some(FamilyRefusal::Blocked)
        } else if let Some(why) = blacklist_refusal(seen, inviter, character) {
            Some(why)
        } else if family.members.len() >= usize::from(capacity) {
            Some(FamilyRefusal::Full)
        } else if !self.cooldown_over(character, left, limits, wall) {
            Some(FamilyRefusal::Cooldown)
        } else {
            None
        };
        if let Some(why) = why {
            decided.refuse(character, why);
            return;
        }
        let inviter_name = family
            .members
            .get(&inviter)
            .map_or_else(|| Box::from("-"), |m| m.name.clone());
        let member = Member {
            character,
            name: name.clone(),
            authority: Authority::Member,
            title: 0,
            level: entry.profile.level,
            hero_level: entry.profile.hero_level,
            class: entry.profile.class.code(),
            gender: entry.profile.gender.code(),
            daily_message: Box::from(""),
            daily_message_day: 0,
            experience: 0,
            joined_at: wall,
            last_online_at: wall,
        };
        let Some(family) = self.families.get_mut(&id) else {
            return;
        };
        family.members.insert(character, member);
        self.member_of.insert(character, id);
        self.left.remove(&character);
        decided.writes.push(self.families[&id].member_write(character));
        self.log(
            id,
            FamilyLog {
                kind: log_kind::MEMBER_JOIN,
                actor: inviter_name,
                args: [name.clone(), Box::from(""), Box::from("")],
                at: wall,
            },
            limits,
            decided,
        );
        let family = &self.families[&id];
        decided.answers.push(FamiliesAnswer::State {
            character,
            card: Some(family.card(Authority::Member)),
            left: None,
            cleared: false,
            notice: None,
        });
        self.refresh(seen.directory, family, wall, decided);
        self.history_changed(seen.directory, family, decided);
        let online = self.members_online(seen.directory, family);
        decided.notice(online, FamilyNotice::Joined { name });
    }

    /// A member left (or was dismissed: `dismissed`).
    #[expect(clippy::too_many_arguments, reason = "the request's fields")]
    fn member_gone(
        &mut self,
        seen: &Seen<'_>,
        character: CharacterId,
        name: Box<str>,
        dismissed: bool,
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let Some(id) = self.remove_member(character, wall, decided) else {
            return;
        };
        self.log(
            id,
            FamilyLog {
                kind: log_kind::MEMBER_LEAVE,
                actor: name.clone(),
                args: [Box::from(""), Box::from(""), Box::from("")],
                at: wall,
            },
            limits,
            decided,
        );
        let Some(family) = self.families.get(&id) else {
            return;
        };
        self.refresh(seen.directory, family, wall, decided);
        self.history_changed(seen.directory, family, decided);
        let mut told = self.members_online(seen.directory, family);
        if seen.directory.get(character).is_some() {
            told.push(character);
        }
        let notice = if dismissed {
            FamilyNotice::Dismissed { name }
        } else {
            FamilyNotice::Left { name }
        };
        decided.notice(told, notice);
    }

    #[expect(clippy::too_many_arguments, reason = "the request's fields")]
    fn rank(
        &mut self,
        seen: &Seen<'_>,
        character: CharacterId,
        target: CharacterId,
        authority: Authority,
        confirmed: bool,
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let Some((family, actor)) = self.actor(character, decided) else {
            return;
        };
        let Some(member) = family.members.get(&target) else {
            decided.refuse(character, FamilyRefusal::NotFound);
            return;
        };
        if target == character || member.authority == authority {
            return;
        }
        let id = family.id;
        if authority == Authority::Head {
            // Only the head hands the family over, to a deputy (reference servers; open question Q3 of the spec).
            if actor.authority != Authority::Head || member.authority != Authority::Deputy {
                decided.refuse(character, FamilyRefusal::NotAllowed);
                return;
            }
            if !confirmed {
                decided.answers.push(FamiliesAnswer::ConfirmHead {
                    to: character,
                    target,
                    name: member.name.clone(),
                });
                return;
            }
            let (actor_name, target_name) = (actor.name.clone(), member.name.clone());
            let Some(family) = self.families.get_mut(&id) else {
                return;
            };
            if let Some(m) = family.members.get_mut(&target) {
                m.authority = Authority::Head;
            }
            if let Some(m) = family.members.get_mut(&character) {
                m.authority = Authority::Deputy;
            }
            // Both rows in one write, the old head's first: the store never holds two heads (R1-3).
            decided.writes.push(family.members_write(&[character, target]));
            self.rank_changed(
                seen,
                id,
                actor_name,
                target_name,
                Authority::Head,
                limits,
                wall,
                decided,
            );
            return;
        }
        // A manager changes a lower rank to a rank below its own; only the head names deputies.
        let allowed = actor.authority.is_manager()
            && member.authority > actor.authority
            && authority > actor.authority
            && (authority != Authority::Deputy || actor.authority == Authority::Head);
        if !allowed {
            decided.refuse(character, FamilyRefusal::NotAllowed);
            return;
        }
        if authority == Authority::Deputy && family.deputies_except(target) >= usize::from(limits.max_deputies) {
            decided.refuse(character, FamilyRefusal::TooManyDeputies);
            return;
        }
        let (actor_name, target_name) = (actor.name.clone(), member.name.clone());
        let Some(family) = self.families.get_mut(&id) else {
            return;
        };
        if let Some(m) = family.members.get_mut(&target) {
            m.authority = authority;
        }
        decided.writes.push(family.member_write(target));
        self.rank_changed(seen, id, actor_name, target_name, authority, limits, wall, decided);
    }

    #[expect(clippy::too_many_arguments, reason = "what the history line and the windows need")]
    fn rank_changed(
        &mut self,
        seen: &Seen<'_>,
        id: FamilyId,
        actor: Box<str>,
        target: Box<str>,
        authority: Authority,
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        self.log(
            id,
            FamilyLog {
                kind: log_kind::AUTHORITY_CHANGED,
                actor,
                args: [
                    authority.code().to_string().into_boxed_str(),
                    target.clone(),
                    Box::from(""),
                ],
                at: wall,
            },
            limits,
            decided,
        );
        let family = &self.families[&id];
        self.cards(seen.directory, family, decided);
        self.refresh(seen.directory, family, wall, decided);
        self.history_changed(seen.directory, family, decided);
        let online = self.members_online(seen.directory, family);
        decided.notice(
            online,
            FamilyNotice::RankChanged {
                name: target,
                authority,
            },
        );
    }

    #[expect(clippy::too_many_arguments, reason = "the request's fields")]
    fn swap(
        &mut self,
        seen: &Seen<'_>,
        character: CharacterId,
        old: &str,
        new: &str,
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let Some((family, actor)) = self.actor(character, decided) else {
            return;
        };
        let (Some(a), Some(b)) = (family.member_named(old), family.member_named(new)) else {
            decided.refuse(character, FamilyRefusal::NotFound);
            return;
        };
        if actor.authority != Authority::Head || a.authority != Authority::Deputy || b.authority == Authority::Head {
            decided.refuse(character, FamilyRefusal::NotAllowed);
            return;
        }
        let (id, ac, bc, ar, br) = (family.id, a.character, b.character, a.authority, b.authority);
        let (actor_name, new_name) = (actor.name.clone(), b.name.clone());
        let Some(family) = self.families.get_mut(&id) else {
            return;
        };
        if let Some(m) = family.members.get_mut(&ac) {
            m.authority = br;
        }
        if let Some(m) = family.members.get_mut(&bc) {
            m.authority = ar;
        }
        // Both rows in one write (R1-3).
        decided.writes.push(family.members_write(&[ac, bc]));
        self.rank_changed(seen, id, actor_name, new_name, Authority::Deputy, limits, wall, decided);
    }

    #[expect(clippy::too_many_arguments, reason = "the request's fields")]
    fn rights(
        &mut self,
        seen: &Seen<'_>,
        character: CharacterId,
        rank: u8,
        action: u8,
        value: u8,
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let Some((family, actor)) = self.actor(character, decided) else {
            return;
        };
        if !actor.authority.is_manager() {
            decided.refuse(character, FamilyRefusal::NotAllowed);
            return;
        }
        let mut rights = family.rights;
        let flag = value != 0;
        // Source: reference servers, the settings change: keepers 0 invite, 1 notice, 2 shout, 3 history, 4 warehouse;
        // members 0 history, 1 warehouse (research 2 §1.5). A flag is 0 or 1; a warehouse right 0 to 2.
        let fits = match (rank, action) {
            (2, 0..=3) | (3, 0) => value <= 1,
            (2, 4) | (3, 1) => value <= WAREHOUSE_WITHDRAW,
            _ => false,
        };
        if !fits {
            decided.refuse(character, FamilyRefusal::NotAllowed);
            return;
        }
        match (rank, action) {
            (2, 0) => rights.keeper_invite = flag,
            (2, 1) => rights.keeper_notice = flag,
            (2, 2) => rights.keeper_shout = flag,
            (2, 3) => rights.keeper_history = flag,
            (2, _) => rights.keeper_warehouse = value,
            (3, 0) => rights.member_history = flag,
            _ => rights.member_warehouse = value,
        }
        let (id, name) = (family.id, actor.name.clone());
        let Some(family) = self.families.get_mut(&id) else {
            return;
        };
        family.rights = rights;
        decided.writes.push(family.family_write());
        self.log(
            id,
            FamilyLog {
                kind: log_kind::RIGHT_CHANGED,
                actor: name,
                args: [
                    rank.to_string().into_boxed_str(),
                    right_logged(rank, action).to_string().into_boxed_str(),
                    value.to_string().into_boxed_str(),
                ],
                at: wall,
            },
            limits,
            decided,
        );
        let family = &self.families[&id];
        self.cards(seen.directory, family, decided);
        self.refresh(seen.directory, family, wall, decided);
        self.history_changed(seen.directory, family, decided);
        let online = self.members_online(seen.directory, family);
        decided.notice(online, FamilyNotice::RightsChanged);
    }

    fn window(
        &self,
        directory: &Directory,
        character: CharacterId,
        window: FamilyWindow,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let Some((family, actor)) = self.actor(character, decided) else {
            return;
        };
        match window {
            FamilyWindow::Members => decided.answers.push(FamiliesAnswer::Members {
                to: Box::new([character]),
                members: members_lines(directory, family),
                wall,
            }),
            FamilyWindow::Info => decided.answers.push(FamiliesAnswer::Info {
                to: Box::new([(character, actor.authority)]),
                info: family.info(),
            }),
            FamilyWindow::History => decided.answers.push(FamiliesAnswer::History {
                to: character,
                logs: family.logs.iter().rev().cloned().collect(),
                wall,
            }),
            FamilyWindow::StashHistory => {
                if family.rights.may_read_history(actor.authority) {
                    decided.answers.push(FamiliesAnswer::StashHistory {
                        to: character,
                        logs: family.stash_logs.iter().rev().cloned().collect(),
                        wall,
                    });
                } else {
                    decided.refuse(character, FamilyRefusal::NotAllowed);
                }
            }
            FamilyWindow::MemberList => decided.answers.push(FamiliesAnswer::MemberList {
                to: character,
                members: family
                    .members
                    .values()
                    .map(|m| (m.name.clone(), m.authority, directory.get(m.character).is_some()))
                    .collect(),
            }),
        }
    }

    /// Family experience for `id` (and its member `member`): the family's level from the table, a level-up logged and
    /// told.
    #[expect(clippy::too_many_arguments, reason = "what the award needs")]
    fn experience(
        &mut self,
        directory: &Directory,
        id: FamilyId,
        member: Option<CharacterId>,
        amount: u64,
        levels: &[u64],
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let Some(family) = self.families.get_mut(&id) else {
            return;
        };
        family.experience = family.experience.saturating_add(amount);
        if let Some(m) = member.and_then(|c| family.members.get_mut(&c)) {
            m.experience = m.experience.saturating_add(amount);
        }
        if let Some(c) = member {
            decided.writes.push(family.member_write(c));
        }
        let level = level_of(levels, family.experience).max(family.level);
        let up = level > family.level;
        family.level = level;
        decided.writes.push(family.family_write());
        if up {
            self.log(
                id,
                FamilyLog {
                    kind: log_kind::FAMILY_LEVEL_UP,
                    actor: Box::from("-"),
                    args: [level.to_string().into_boxed_str(), Box::from(""), Box::from("")],
                    at: wall,
                },
                limits,
                decided,
            );
        }
        let family = &self.families[&id];
        if up {
            self.cards(directory, family, decided);
            let online = self.members_online(directory, family);
            decided.notice(online, FamilyNotice::LevelUp { level });
        }
        self.refresh(directory, family, wall, decided);
        self.history_changed(directory, family, decided);
    }

    #[expect(clippy::too_many_arguments, reason = "the request's fields")]
    fn stash(
        &self,
        seen: &Seen<'_>,
        character: CharacterId,
        action: &StashAction,
        capacity: u16,
        fresh: [u64; 2],
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        let Some((family, actor)) = self.actor(character, decided) else {
            return;
        };
        let right = family.rights.warehouse(actor.authority);
        let needed = match action {
            StashAction::Deposit { .. } | StashAction::Move { .. } => WAREHOUSE_PUT,
            StashAction::Withdraw { .. } => WAREHOUSE_WITHDRAW,
        };
        if capacity == 0 {
            decided.refuse(character, FamilyRefusal::NoWarehouse);
            return;
        }
        if right < needed {
            decided.refuse(character, FamilyRefusal::NotAllowed);
            return;
        }
        if (seen.reserved)(family.id.get()) {
            decided.refuse(character, FamilyRefusal::Busy);
            return;
        }
        let Some(mut plan) = plan(&family.stash, action, capacity, fresh) else {
            decided.refuse(character, FamilyRefusal::StashSlot);
            return;
        };
        plan.max_logs = limits.max_stash_logs.max(1);
        plan.log = match action {
            StashAction::Deposit { item, .. } => Some(StashLog {
                withdraw: false,
                actor: actor.name.clone(),
                vnum: item.vnum,
                amount: u32::from(item.amount),
                at: wall,
            }),
            StashAction::Withdraw { .. } => plan.taken.as_ref().map(|taken| StashLog {
                withdraw: true,
                actor: actor.name.clone(),
                vnum: taken.vnum,
                amount: u32::from(taken.amount),
                at: wall,
            }),
            StashAction::Move { .. } => None,
        };
        decided.reserve = Some((
            character,
            RealmOp::Family(Box::new(FamilyOp::Stash {
                family: family.id,
                version: family.version,
                plan: Box::new(plan),
            })),
        ));
    }

    /// A stored operation's effect on the families (its rows are written already, with the character's save); what
    /// the members are told.
    pub fn finalize(&mut self, directory: &Directory, op: &FamilyOp, actor: CharacterId, decided: &mut Decided) {
        match op {
            FamilyOp::Create { family, .. } => {
                let row = (**family).clone();
                let id = row.id;
                let name = row.name.clone();
                self.next_id = self.next_id.max(id.get() + 1);
                for m in &row.members {
                    self.left.remove(&m.character);
                }
                self.insert(Family::of(LoadedFamily {
                    row,
                    stash: Vec::new(),
                    logs: Vec::new(),
                    stash_logs: Vec::new(),
                }));
                let family = &self.families[&id];
                self.cards(directory, family, decided);
                self.refresh(directory, family, 0, decided);
                let online = self.members_online(directory, family);
                decided.notice(online, FamilyNotice::Founded { name });
            }
            FamilyOp::Buy { family, vnum, .. } => {
                let Some(found) = self.families.get_mut(family) else {
                    return;
                };
                found.version += 1;
                found.upgrades.insert(*vnum);
                let found = &self.families[family];
                self.cards(directory, found, decided);
                self.refresh(directory, found, 0, decided);
                let online = self.members_online(directory, found);
                decided.notice(online, FamilyNotice::UpgradeBought { vnum: *vnum });
            }
            FamilyOp::Stash { family, plan, .. } => {
                let Some(found) = self.families.get_mut(family) else {
                    return;
                };
                found.version += 1;
                for slot in &plan.after {
                    match &slot.item {
                        Some(item) => {
                            found.stash.insert(slot.slot, item.clone());
                        }
                        None => {
                            found.stash.remove(&slot.slot);
                        }
                    }
                }
                if let Some(log) = &plan.log {
                    found.stash_logs.push_back(log.clone());
                    while found.stash_logs.len() > usize::from(plan.max_logs.max(1)) {
                        found.stash_logs.pop_front();
                    }
                }
                // The acting member's shard showed the slots with its held answer (`f_stash`): nothing to add.
                let _ = actor;
            }
        }
    }

    /// A character was deleted on the character screen at `wall` (R1-2): its invitations go, and it leaves its family
    /// as a member who left would (its row deleted, a history line, the members online told), with no rejoin cooldown
    /// remembered. The character screen refuses to delete a family's head; should one be deleted all the same (it was
    /// made head while its deletion ran), the family is not left without one: its first deputy (else its first member)
    /// by join time becomes the head.
    pub fn character_deleted(
        &mut self,
        directory: &Directory,
        character: CharacterId,
        limits: &FamilyLimits,
        wall: Wall,
        decided: &mut Decided,
    ) {
        self.invitations
            .retain(|&(inviter, invited), _| inviter != character && invited != character);
        self.left.remove(&character);
        let Some(id) = self.member_of.remove(&character) else {
            return;
        };
        let Some(family) = self.families.get_mut(&id) else {
            return;
        };
        let Some(gone) = family.members.remove(&character) else {
            return;
        };
        let successor = if gone.authority == Authority::Head {
            let by_join = |m: &&Member| (m.joined_at, m.character);
            let deputy = family
                .members
                .values()
                .filter(|m| m.authority == Authority::Deputy)
                .min_by_key(by_join);
            deputy
                .or_else(|| family.members.values().min_by_key(by_join))
                .map(|m| m.character)
        } else {
            None
        };
        decided.writes.push(FamilyWrite::Member {
            family: id,
            character,
            member: None,
        });
        let mut successor_name = None;
        if let Some(next) = successor
            && let Some(m) = family.members.get_mut(&next)
        {
            m.authority = Authority::Head;
            successor_name = Some(m.name.clone());
            decided.writes.push(family.member_write(next));
        }
        let name = gone.name;
        self.log(
            id,
            FamilyLog {
                kind: log_kind::MEMBER_LEAVE,
                actor: name.clone(),
                args: [Box::from(""), Box::from(""), Box::from("")],
                at: wall,
            },
            limits,
            decided,
        );
        if let Some(next) = successor_name {
            self.log(
                id,
                FamilyLog {
                    kind: log_kind::AUTHORITY_CHANGED,
                    actor: name.clone(),
                    args: [Authority::Head.code().to_string().into_boxed_str(), next, Box::from("")],
                    at: wall,
                },
                limits,
                decided,
            );
        }
        let Some(family) = self.families.get(&id) else {
            return;
        };
        if successor.is_some() {
            self.cards(directory, family, decided);
        }
        self.refresh(directory, family, wall, decided);
        self.history_changed(directory, family, decided);
        let online = self.members_online(directory, family);
        decided.notice(online, FamilyNotice::Left { name });
    }

    /// Whether `character` is the head of a family (the character screen refuses to delete it: R1-2).
    #[must_use]
    pub fn is_head(&self, character: CharacterId) -> bool {
        self.of(character)
            .and_then(|f| f.members.get(&character))
            .is_some_and(|m| m.authority == Authority::Head)
    }

    /// Replaces the families with a recording's (the recorder's restore).
    pub fn restore(&mut self, families: Vec<LoadedFamily>, next_id: u64) {
        self.load(LoadedFamilies { families, next_id });
    }
}

/// Why a blacklist stops a family invitation between `a` and `b`, if one does: either blacklists the other, or the
/// realm has not read either's relations yet (it cannot tell: refused, try again; R1-10).
fn blacklist_refusal(seen: &Seen<'_>, a: CharacterId, b: CharacterId) -> Option<FamilyRefusal> {
    if !seen.relations.is_loaded(a) || !seen.relations.is_loaded(b) {
        Some(FamilyRefusal::Busy)
    } else if seen.relations.blacklists(a, b) || seen.relations.blacklists(b, a) {
        Some(FamilyRefusal::Blacklisted)
    } else {
        None
    }
}

/// The right a `fauth` change is logged as (`ghis` 8's second value): the keepers' actions 0..4 as 1 invite, 2 notice,
/// 3 shout, 4 warehouse history, 5 warehouse; the members' actions 0, 1 (their warehouse history and warehouse) as the
/// same 4 and 5.
///
/// Source: reference servers, the settings change's family log (the members' actions offset to the keepers' numbers).
#[must_use]
pub const fn right_logged(rank: u8, action: u8) -> u8 {
    if rank == 3 { action + 4 } else { action + 1 }
}

/// The members' lines with whether each is online, by join time then character. An online member's class is the
/// directory's (a class changed since it came online shows at once: PR #21 review); an offline one's is the last
/// known.
fn members_lines(directory: &Directory, family: &Family) -> Box<[(Member, bool)]> {
    let mut lines: Vec<(Member, bool)> = family
        .members
        .values()
        .map(|m| match directory.get(m.character) {
            Some(entry) => (
                Member {
                    class: entry.profile.class.code(),
                    ..m.clone()
                },
                true,
            ),
            None => (m.clone(), false),
        })
        .collect();
    lines.sort_by_key(|(m, _)| (m.joined_at, m.character));
    lines.into_boxed_slice()
}

/// The plan of a warehouse action on `stash` (D164, `docs/spec/families/warehouse.md` §3): `None` when it does not fit.
/// `fresh[0]` numbers a part split off, `fresh[1]` is the transfer's reference (the `ref` of the `sent` event of a
/// deposit into an empty slot).
///
/// An item keeps its number and its reference wherever it goes in the warehouse; a part split off (a move, a
/// withdrawal) takes the new number and no reference (it was never sent: the character who takes it logs it
/// `created`). A whole stack that came with a transfer (a reference) is never merged away, since its `sent` would
/// lose its pair: merged onto a stack without one, it takes that stack's place; onto another with one, the move is
/// refused (open question Q4 of the spec).
#[must_use]
pub fn plan(
    stash: &BTreeMap<u16, StashItem>,
    action: &StashAction,
    capacity: u16,
    fresh: [u64; 2],
) -> Option<StashPlan> {
    let reference = fresh[1];
    let split_id = ItemInstanceId::new(fresh[0]);
    let slot_of = |slot: u16| StashSlot {
        slot,
        item: stash.get(&slot).cloned(),
    };
    let fits = |slot: u16| slot < capacity;
    let merges = |a: &StashItem, b: &StashItem, amount: u16| {
        a.stacks_with(b) && b.amount.checked_add(amount).is_some_and(|sum| sum <= MAX_STACK)
    };
    let mut planned = StashPlan {
        action: action.clone(),
        before: Box::new([]),
        after: Box::new([]),
        taken: None,
        reference,
        log: None,
        max_logs: 1,
    };
    match action {
        StashAction::Deposit { item, slot, .. } => {
            if !fits(*slot) || item.amount == 0 || item.amount > MAX_STACK {
                return None;
            }
            let after = match stash.get(slot) {
                None => StashItem {
                    reference,
                    ..item.clone()
                },
                // Merged into the stack there (the character's item is used up into it).
                Some(there) if merges(item, there, item.amount) => StashItem {
                    amount: there.amount + item.amount,
                    ..there.clone()
                },
                Some(_) => return None,
            };
            planned.before = Box::new([slot_of(*slot)]);
            planned.after = Box::new([StashSlot {
                slot: *slot,
                item: Some(after),
            }]);
        }
        StashAction::Withdraw { slot, amount } => {
            let there = stash.get(slot)?;
            if *amount == 0 || *amount > there.amount {
                return None;
            }
            let whole = *amount == there.amount;
            planned.taken = Some(if whole {
                there.clone()
            } else {
                StashItem {
                    id: split_id,
                    amount: *amount,
                    reference: 0,
                    ..there.clone()
                }
            });
            planned.before = Box::new([slot_of(*slot)]);
            planned.after = Box::new([StashSlot {
                slot: *slot,
                item: (!whole).then(|| StashItem {
                    amount: there.amount - amount,
                    ..there.clone()
                }),
            }]);
        }
        StashAction::Move { from, amount, to } => {
            if from == to || !fits(*from) || !fits(*to) {
                return None;
            }
            let moving = stash.get(from)?;
            if *amount == 0 || *amount > moving.amount {
                return None;
            }
            let rest = moving.amount - amount;
            let kept = (rest > 0).then(|| StashItem {
                amount: rest,
                ..moving.clone()
            });
            let (from_after, to_after) = match stash.get(to) {
                None if rest == 0 => (None, Some(moving.clone())),
                None => (
                    kept,
                    Some(StashItem {
                        id: split_id,
                        amount: *amount,
                        reference: 0,
                        ..moving.clone()
                    }),
                ),
                Some(there) if merges(moving, there, *amount) => {
                    let sum = there.amount + amount;
                    if rest > 0 || moving.reference == 0 {
                        (
                            kept,
                            Some(StashItem {
                                amount: sum,
                                ..there.clone()
                            }),
                        )
                    } else if there.reference == 0 {
                        (
                            None,
                            Some(StashItem {
                                amount: sum,
                                ..moving.clone()
                            }),
                        )
                    } else {
                        return None;
                    }
                }
                Some(there) if rest == 0 => (Some(there.clone()), Some(moving.clone())),
                Some(_) => return None,
            };
            planned.before = Box::new([slot_of(*from), slot_of(*to)]);
            planned.after = Box::new([
                StashSlot {
                    slot: *from,
                    item: from_after,
                },
                StashSlot {
                    slot: *to,
                    item: to_after,
                },
            ]);
        }
    }
    Some(planned)
}

/// The characters of every founding reserved now (the `seen.founding` of a decision): none of them joins or founds
/// another family meanwhile.
#[must_use]
pub fn founding_of<'a>(ops: impl Iterator<Item = &'a RealmOp>) -> BTreeSet<CharacterId> {
    ops.filter_map(|op| match op {
        RealmOp::Family(op) => match &**op {
            FamilyOp::Create { family, .. } => Some(family.members.iter().map(|m| m.character)),
            FamilyOp::Buy { .. } | FamilyOp::Stash { .. } => None,
        },
        RealmOp::Probe { .. } | RealmOp::MailParcel(_) | RealmOp::Bazaar(_) => None,
    })
    .flatten()
    .collect()
}

/// Routes family answers to the shards of their characters: one answer per shard with its characters on it.
#[must_use]
pub fn route(directory: &Directory, answer: &FamiliesAnswer) -> Vec<(ShardIndex, FamiliesAnswer)> {
    let mut shards: Vec<ShardIndex> = answer
        .receivers()
        .into_iter()
        .filter_map(|c| directory.get(c).map(|e| e.shard))
        .collect();
    shards.sort_unstable();
    shards.dedup();
    shards
        .into_iter()
        .filter_map(|shard| {
            answer
                .only(&|c| directory.get(c).is_some_and(|e| e.shard == shard))
                .map(|a| (shard, a))
        })
        .collect()
}
