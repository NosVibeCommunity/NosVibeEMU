//! A character's companions: its pets and partners ([`Companion`], `docs/spec/companions/entities.md` §1, D117).
//!
//! The records live on their owner ([`crate::Player::companions`]); they are the only copy of what is saved (level,
//! experience, loyalty, HP, MP, name, team). A team member standing on a map is a [`crate::Mate`] of the owner's
//! instance that names its record ([`CompanionRef`]) and copies none of it. A companion outside the team is in the
//! kennel: a record with no place (Miniland is a later phase, owner question 2).

use crate::entity::MateKey;
use core::fmt;
use ids::MonsterVnum;

/// Whether a companion is a pet or a partner. The codes are the client's (`MateType`: `pst`, `pinit`, `in 2`'s kind
/// plus one).
///
/// Source: reference server, mate type enum (partner 0, pet 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CompanionKind {
    /// `0`: a partner (wears equipment and a partner card, `sc_n`).
    Partner,
    /// `1`: a pet (`sc_p`).
    Pet,
}

impl CompanionKind {
    /// Both kinds, in code order.
    pub const ALL: [Self; 2] = [Self::Partner, Self::Pet];

    /// The client's code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Partner => 0,
            Self::Pet => 1,
        }
    }

    /// The kind of a client code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Partner),
            1 => Some(Self::Pet),
            _ => None,
        }
    }

    /// Its name in commands and recordings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Partner => "partner",
            Self::Pet => "pet",
        }
    }

    /// The kind of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "partner" => Some(Self::Partner),
            "pet" => Some(Self::Pet),
            _ => None,
        }
    }

    /// The most slots of the kind a character may ever have: the storage bound (`mates.slot`). The slots a character
    /// has are its [`MateLimits`].
    ///
    /// Source: reference server, the slot expansions (pets in pages of ten, nine pages; partners up to twelve); ours:
    /// the partner bound keeps the partner places within `items.place` (`200 + slot × 8 + part`, migration 0005).
    #[must_use]
    pub const fn max_slots(self) -> u8 {
        match self {
            Self::Partner => 32,
            Self::Pet => 90,
        }
    }
}

/// A companion of a character: its kind and its slot among the companions of that kind (the client's pet slot: per
/// kind, from 0). Stable for the companion's life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CompanionRef {
    /// Pet or partner.
    pub kind: CompanionKind,
    /// Its slot among its kind.
    pub slot: u8,
}

impl CompanionRef {
    /// The companion of `kind` in `slot`.
    #[must_use]
    pub const fn new(kind: CompanionKind, slot: u8) -> Self {
        Self { kind, slot }
    }

    /// The partner in `slot`.
    #[must_use]
    pub const fn partner(slot: u8) -> Self {
        Self::new(CompanionKind::Partner, slot)
    }

    /// The pet in `slot`.
    #[must_use]
    pub const fn pet(slot: u8) -> Self {
        Self::new(CompanionKind::Pet, slot)
    }
}

impl fmt::Display for CompanionRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.kind.name(), self.slot)
    }
}

/// How many pets and partners a character may own (`characters.extra`: `max_pets`, `max_partners`).
///
/// Source: reference server, a new character's values (10 pets, 3 partners).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MateLimits {
    /// Pets.
    pub pets: u8,
    /// Partners.
    pub partners: u8,
}

impl MateLimits {
    /// A new character's.
    pub const NEW: Self = Self { pets: 10, partners: 3 };

    /// The slots of `kind`, never above the storage bound ([`CompanionKind::max_slots`]).
    #[must_use]
    pub fn of(self, kind: CompanionKind) -> u8 {
        let limit = match kind {
            CompanionKind::Partner => self.partners,
            CompanionKind::Pet => self.pets,
        };
        limit.min(kind.max_slots())
    }
}

/// Whether a character's fallen pets and partners come back by a saver (`characters.extra` options
/// `pet_auto_revive`, `partner_auto_revive`; `docs/spec/companions/combat.md` §4).
///
/// Source: reference server, the character's options (both on for a new character).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AutoRevive {
    /// Its pets.
    pub pets: bool,
    /// Its partners.
    pub partners: bool,
}

impl AutoRevive {
    /// A new character's: both on.
    pub const NEW: Self = Self {
        pets: true,
        partners: true,
    };

    /// The option of `kind`.
    #[must_use]
    pub const fn of(self, kind: CompanionKind) -> bool {
        match kind {
            CompanionKind::Partner => self.partners,
            CompanionKind::Pet => self.pets,
        }
    }
}

impl Default for AutoRevive {
    fn default() -> Self {
        Self::NEW
    }
}

impl Default for MateLimits {
    fn default() -> Self {
        Self::NEW
    }
}

/// A companion's record: everything saved of it, and the [`crate::Mate`] it stands as while on a map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Companion {
    /// Its kind and slot: the key of its list ([`Companion::at`]).
    at: CompanionRef,
    /// Its monster definition.
    pub vnum: MonsterVnum,
    /// Its level (1 to the content's highest, never above its owner's when it joins the team).
    pub level: u8,
    /// Experience towards its next level.
    pub xp: u64,
    /// Loyalty (0 to the content's most).
    pub loyalty: u16,
    /// Hit points.
    pub hp: u32,
    /// Mana points.
    pub mp: u32,
    /// The name its owner gave it; `None`: its definition's.
    pub name: Option<Box<str>>,
    /// Whether it is in its owner's team (it follows it on maps); else it is in the kennel.
    pub in_team: bool,
    /// The look it wears instead of its own (a skin's morph), 0 for none.
    pub skin: u16,
    /// What it has only while its owner plays: a partner's card state, its skills' cooldowns (never saved; the
    /// recorder keeps it).
    pub live: CompanionLive,
    /// The entity it stands as on its owner's map; `None` in the kennel, while its owner is between maps, or dead and
    /// gone from the map. Never saved: kept by [`crate::World::spawn_mate`] and [`crate::World::remove_mate`].
    pub(crate) mate: Option<MateKey>,
}

impl Companion {
    /// A record as saved: not on a map.
    #[must_use]
    #[expect(clippy::too_many_arguments, reason = "the saved fields, as the database holds them")]
    pub fn new(
        at: CompanionRef,
        vnum: MonsterVnum,
        level: u8,
        xp: u64,
        loyalty: u16,
        (hp, mp): (u32, u32),
        name: Option<Box<str>>,
        in_team: bool,
        skin: u16,
    ) -> Self {
        Self {
            at,
            vnum,
            level,
            xp,
            loyalty,
            hp,
            mp,
            name,
            in_team,
            skin,
            live: CompanionLive::NEW,
            mate: None,
        }
    }

    /// Its kind and slot.
    #[must_use]
    pub const fn at(&self) -> CompanionRef {
        self.at
    }

    /// The entity it stands as on its owner's map, if any (a key that misses once the entity is gone).
    #[must_use]
    pub const fn mate(&self) -> Option<MateKey> {
        self.mate
    }

    /// Whether it is a partner.
    #[must_use]
    pub const fn is_partner(&self) -> bool {
        matches!(self.at.kind, CompanionKind::Partner)
    }

    /// Whether it is alive (HP above 0).
    #[must_use]
    pub const fn is_alive(&self) -> bool {
        self.hp > 0
    }

    /// The bytes it holds on the heap: its name.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.name.as_ref().map_or(0, |name| name.len())
    }
}

/// How many skills a companion uses by slot: a partner card's three (a pet's one skill is slot 0).
pub const COMPANION_SKILLS: usize = 3;

/// A bar a companion's owner waits through (`pdelay`), then confirms: transforming with the partner's card, or
/// learning a card skill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompanionBar {
    /// `psl 0`: the partner transforms (or turns back) when the client confirms after the bar.
    Transform {
        /// When the bar is over.
        ready_at: crate::GameTime,
    },
    /// `ps_op`: the partner learns the card skill of `slot` when the client confirms after the bar.
    Learn {
        /// The card skill slot (0 to 2).
        slot: u8,
        /// When the bar is over.
        ready_at: crate::GameTime,
    },
}

impl CompanionBar {
    /// When the bar is over.
    #[must_use]
    pub const fn ready_at(self) -> crate::GameTime {
        match self {
            Self::Transform { ready_at } | Self::Learn { ready_at, .. } => ready_at,
        }
    }
}

/// What a companion has only while its owner plays (task 6.5): never saved (a login starts untransformed, D107's rule
/// for partners), kept across its owner's map changes, held by the recorder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CompanionLive {
    /// A partner transformed with its card (`psl`).
    pub transformed: bool,
    /// The bar its owner waits through, if any.
    pub bar: Option<CompanionBar>,
    /// After turning back, its card may not be used again before this.
    pub card_ready_at: Option<crate::GameTime>,
    /// When each skill slot may be used again (a partner's card skills; a pet's skill in slot 0).
    pub skill_ready_at: [Option<crate::GameTime>; COMPANION_SKILLS],
    /// A dead team member's revival by a saver (task 6.6): when it comes back and with what share of its maxima.
    pub revival: Option<MateRevival>,
}

/// A dead team member's revival by a saver (`docs/spec/companions/combat.md` §4): it comes back next to its owner
/// at `at` with `percent` of its HP and MP maxima.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MateRevival {
    /// When it comes back.
    pub at: crate::GameTime,
    /// The percent of its maxima it comes back with.
    pub percent: u8,
}

impl CompanionLive {
    /// A companion as it is loaded: untransformed, nothing waiting.
    pub const NEW: Self = Self {
        transformed: false,
        bar: None,
        card_ready_at: None,
        skill_ready_at: [None; COMPANION_SKILLS],
        revival: None,
    };
}

/// Why a companion cannot be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompanionError {
    /// Every slot of its kind is taken.
    Full,
    /// The slot is taken.
    SlotTaken,
    /// The slot is at or above the owner's limit of its kind.
    NoSuchSlot,
    /// No companion in that slot.
    Missing,
    /// A companion of the kind is in the team already (at most one pet and one partner).
    TeamTaken,
}

impl fmt::Display for CompanionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Full => "every slot of its kind is taken",
            Self::SlotTaken => "the slot is taken",
            Self::NoSuchSlot => "the slot is beyond the character's limit",
            Self::Missing => "no companion in that slot",
            Self::TeamTaken => "a companion of its kind is in the team already",
        })
    }
}

impl std::error::Error for CompanionError {}

/// A team order waiting for its bar (`n_run 4`'s send back and summon: the bar of `delay`, then the client's second
/// `n_run`): which companion, which order, and when the bar is over. Never saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TeamDelay {
    /// The companion.
    pub companion: CompanionRef,
    /// `true`: it joins the team; `false`: it goes back to the kennel.
    pub summon: bool,
    /// When the bar is over.
    pub ready_at: crate::GameTime,
}

/// A character's companions, sorted by kind then slot (a fixed order; the client's window lists them by slot).
///
/// Invariants kept by its functions: one record per slot of a kind, at most one pet and one partner in the team.
/// The values of a record ([`Companions::get_mut`]) are the systems' to change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Companions {
    list: Vec<Companion>,
    /// A team order waiting for its bar (the companions system's); `None` without one.
    pub delay: Option<TeamDelay>,
}

impl Companions {
    /// The companions of saved records, in kind and slot order. A second record of one slot is dropped, and so is the
    /// team mark of a second team member of one kind (the database's constraints refuse both: an edited recording).
    #[must_use]
    pub fn restore(records: impl IntoIterator<Item = Companion>) -> Self {
        let mut companions = Self::default();
        for mut record in records {
            record.mate = None;
            if record.in_team && companions.team(record.at.kind).is_some() {
                record.in_team = false;
            }
            if let Err(at) = companions.index(record.at) {
                companions.list.insert(at, record);
            }
        }
        companions
    }

    fn index(&self, at: CompanionRef) -> Result<usize, usize> {
        self.list.binary_search_by_key(&at, |companion| companion.at)
    }

    /// Every companion, by kind then slot.
    #[must_use]
    pub fn all(&self) -> &[Companion] {
        &self.list
    }

    /// Every companion of `kind`, by slot.
    pub fn of_kind(&self, kind: CompanionKind) -> impl Iterator<Item = &Companion> {
        self.list.iter().filter(move |companion| companion.at.kind == kind)
    }

    /// How many companions of `kind` there are.
    #[must_use]
    pub fn count(&self, kind: CompanionKind) -> usize {
        self.of_kind(kind).count()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The companion of a slot.
    #[must_use]
    pub fn get(&self, at: CompanionRef) -> Option<&Companion> {
        self.index(at).ok().and_then(|index| self.list.get(index))
    }

    /// The companion of a slot, to change its values (not its slot: [`Companion::at`] is the key).
    pub fn get_mut(&mut self, at: CompanionRef) -> Option<&mut Companion> {
        let index = self.index(at).ok()?;
        self.list.get_mut(index)
    }

    /// The team member of `kind`, if any.
    #[must_use]
    pub fn team(&self, kind: CompanionKind) -> Option<&Companion> {
        self.of_kind(kind).find(|companion| companion.in_team)
    }

    /// The team members, partner first (the reference server's order: by kind).
    pub fn team_members(&self) -> impl Iterator<Item = &Companion> {
        CompanionKind::ALL.into_iter().filter_map(|kind| self.team(kind))
    }

    /// The companion standing as `mate`, if any.
    #[must_use]
    pub fn by_mate(&self, mate: MateKey) -> Option<&Companion> {
        self.list.iter().find(|companion| companion.mate == Some(mate))
    }

    /// The lowest free slot of `kind` below `limits`, if any.
    ///
    /// Source: reference server, the free mate slot (the first slot of the kind with no mate, below the maximum).
    #[must_use]
    pub fn free_slot(&self, kind: CompanionKind, limits: MateLimits) -> Option<u8> {
        (0..limits.of(kind)).find(|&slot| self.get(CompanionRef::new(kind, slot)).is_none())
    }

    /// Adds a companion in its slot (not on a map, whatever its record says).
    ///
    /// # Errors
    /// [`CompanionError::NoSuchSlot`] at or above `limits`; [`CompanionError::SlotTaken`];
    /// [`CompanionError::TeamTaken`] when it is in the team and another of its kind is.
    pub fn insert(&mut self, mut companion: Companion, limits: MateLimits) -> Result<(), CompanionError> {
        if companion.at.slot >= limits.of(companion.at.kind) {
            return Err(CompanionError::NoSuchSlot);
        }
        if companion.in_team && self.team(companion.at.kind).is_some() {
            return Err(CompanionError::TeamTaken);
        }
        let at = self.index(companion.at).err().ok_or(CompanionError::SlotTaken)?;
        companion.mate = None;
        self.list.insert(at, companion);
        Ok(())
    }

    /// Takes a companion out (its entity, if any, is the caller's to remove first).
    pub fn remove(&mut self, at: CompanionRef) -> Option<Companion> {
        let index = self.index(at).ok()?;
        Some(self.list.remove(index))
    }

    /// Puts a companion in the team or takes it out of it.
    ///
    /// # Errors
    /// [`CompanionError::Missing`]; [`CompanionError::TeamTaken`] when another of its kind is in the team.
    pub fn set_team(&mut self, at: CompanionRef, in_team: bool) -> Result<(), CompanionError> {
        if in_team && self.team(at.kind).is_some_and(|member| member.at != at) {
            return Err(CompanionError::TeamTaken);
        }
        let companion = self.get_mut(at).ok_or(CompanionError::Missing)?;
        companion.in_team = in_team;
        Ok(())
    }

    /// The records as a save writes them: not on a map.
    #[must_use]
    pub fn records(&self) -> Vec<Companion> {
        self.list
            .iter()
            .map(|companion| Companion {
                mate: None,
                ..companion.clone()
            })
            .collect()
    }

    pub(crate) fn set_mate(&mut self, at: CompanionRef, mate: Option<MateKey>) {
        if let Some(companion) = self.get_mut(at) {
            companion.mate = mate;
        }
    }

    /// The bytes it holds on the heap: its list and the names.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.list.capacity() * size_of::<Companion>() + self.list.iter().map(Companion::heap_bytes).sum::<usize>()
    }
}
