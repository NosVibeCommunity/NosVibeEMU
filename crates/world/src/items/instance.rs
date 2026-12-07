//! [`ItemInstance`]: one item a character owns, and the values it carries beyond its definition
//! (`docs/spec/items/instances.md`).

use content::{Element, ShellGrade};
use ids::{CellonOptionId, CharacterId, ItemInstanceId, ItemVnum, Rarity, RuneId, ShellOptionId, SkillVnum};

/// The highest upgrade of equipment (weapons and armour): +13, as the official game has it since Act 10.
///
/// Source: the official game (+11, +12 and +13 add 220 %, 245 % and 300 %: +11 read in game by the owner, 2026-12-06;
/// +12, +13 the Act 10 patch notes); the reference server
/// stops at +10, and the official game wins (`docs/plan/phase-4.md`, Sources).
pub const MAX_EQUIPMENT_UPGRADE: u8 = 13;

/// An item: its definition, how many, and the values this one carries. Live state holds the definition's number
/// only; a definition removed from the content leaves its instances inert, never gone (D67).
///
/// Its values are not checked against the definition here (that needs the content, and a definition may change
/// under a worn item): the rules that create and change instances do it (`docs/spec/items/instances.md` §2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemInstance {
    /// Its number: unique for audits, never reused.
    pub id: ItemInstanceId,
    /// Its definition.
    pub vnum: ItemVnum,
    /// How many: 1 for wearables, up to the definition's stack size otherwise. Never 0.
    pub amount: u16,
    /// Its rarity, −2 to 8.
    pub rarity: Rarity,
    /// Its upgrade, 0 to the definition's maximum ([`MAX_EQUIPMENT_UPGRADE`] for equipment).
    pub upgrade: u8,
    /// What its rarity added when it was made.
    pub bonus: RarityBonus,
    /// The character it is bound to, if any.
    pub bound: Option<CharacterId>,
    /// Its shell, rune, cellon and fairy lines, if it has any: boxed, since most items have none.
    pub lines: Option<Box<Lines>>,
    /// When it expires, if it is a timed item: stored and shown; expiry is Phase 6.
    pub expires_at: Option<WallTime>,
}

impl ItemInstance {
    /// An ordinary item: rarity 0, no upgrade, no bonus, lines, binding or expiry.
    #[must_use]
    pub const fn new(id: ItemInstanceId, vnum: ItemVnum, amount: u16) -> Self {
        Self {
            id,
            vnum,
            amount,
            rarity: Rarity::NORMAL,
            upgrade: 0,
            bonus: RarityBonus::NONE,
            bound: None,
            lines: None,
            expires_at: None,
        }
    }

    /// The rarity the inventory lists (`ivn`, `inv`): `-2` for a destroyed specialist card (the client's mark of a
    /// dead soul; council P7B U12), else its rarity.
    ///
    /// Source: reference server, the inventory add packet (a destroyed card's rarity is −2).
    #[must_use]
    pub fn listed_rarity(&self) -> i8 {
        if self
            .lines
            .as_deref()
            .and_then(|lines| lines.specialist)
            .is_some_and(|card| card.destroyed)
        {
            -2
        } else {
            self.rarity.get()
        }
    }

    /// The definition its numbers and tooltip come from: the item it was converted from (a partner's weapon or armour
    /// made from a player's, [`Lines::original`]), else its own. Its kind, look and pocket stay its own definition's.
    #[must_use]
    pub fn stats_vnum(&self) -> ItemVnum {
        self.lines
            .as_deref()
            .and_then(|lines| lines.original)
            .unwrap_or(self.vnum)
    }

    /// Whether `other` is the same kind of item with the same values, so the two may share one stack: the same
    /// definition, rarity, upgrade, bonus, binding and expiry, and neither has lines. Its number and amount do not
    /// count.
    #[must_use]
    pub fn stacks_with(&self, other: &Self) -> bool {
        self.vnum == other.vnum
            && self.rarity == other.rarity
            && self.upgrade == other.upgrade
            && self.bonus == other.bonus
            && self.bound == other.bound
            && self.expires_at == other.expires_at
            && self.lines.is_none()
            && other.lines.is_none()
    }

    /// A specialist card's progress: its lines' (`docs/spec/specialists/cards.md` §1), or a new card's when it has
    /// none (a card made by `$item`, the fixtures or the starting items, and every card stored before `items.lines`
    /// version 2). Whether the item is a card is the content's to say: this is only what it carries.
    #[must_use]
    pub fn specialist(&self) -> SpecialistProgress {
        self.lines
            .as_deref()
            .and_then(|lines| lines.specialist)
            .unwrap_or(SpecialistProgress::NEW)
    }

    /// Settles the destroyed mark of a specialist card stored by the earlier code, which marked a destroyed card with
    /// rarity −2 (the reference's mark): the card becomes destroyed in its progress (made when it has none) and its
    /// rarity normal, so every check reads the one flag (D138). Whether the item is a card is the caller's to say (the
    /// content's kind). Whether it changed.
    pub fn settle_destroyed_card(&mut self) -> bool {
        if self.rarity != Rarity::MIN {
            return false;
        }
        let mut progress = self.specialist();
        progress.destroyed = true;
        self.set_specialist(progress);
        self.rarity = Rarity::NORMAL;
        true
    }

    /// Sets a specialist card's progress (lines are made when it has none).
    pub fn set_specialist(&mut self, progress: SpecialistProgress) {
        self.lines.get_or_insert_with(Box::default).specialist = Some(progress);
    }

    /// A partner card's progress, or a new card's when it has none.
    #[must_use]
    pub fn partner(&self) -> PartnerProgress {
        self.lines
            .as_deref()
            .and_then(|lines| lines.partner)
            .unwrap_or(PartnerProgress::NEW)
    }

    /// Sets a partner card's progress (lines are made when it has none).
    pub fn set_partner(&mut self, progress: PartnerProgress) {
        self.lines.get_or_insert_with(Box::default).partner = Some(progress);
    }

    /// The bytes it holds on the heap: its lines.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.lines
            .as_deref()
            .map_or(0, |lines| size_of::<Lines>() + lines.heap_bytes())
    }
}

/// What an item's rarity added when it was made: `rules`' (the rarity roll that makes it lives there).
pub use rules::items::RarityBonus;

/// A point in wall-clock time as the database stores it: microseconds since the Unix epoch. The world never compares
/// it with a clock (it has none, `AGENTS.md` §1.6): it carries it from the database and back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WallTime(pub i64);

/// An item's lines: what the upgrade systems added (Phase 6 makes them; game masters set them by command until then).
///
/// Source: reference server, item instance (its equipment options: shell lines with their type, level and value,
/// carved rune lines, cellon lines; its shell rarity, carved rune upgrade and element rate).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    /// The shell applied to a weapon or armour.
    pub shell: Option<ShellLines>,
    /// The carved runes of a weapon or armour.
    pub runes: Option<RuneLines>,
    /// A jewel's cellon lines, in the order they were added.
    pub cellons: Box<[CellonLine]>,
    /// A fairy's element rate beyond its definition's, in percent.
    pub fairy_rate: Option<u16>,
    /// A player's specialist card's progress; `None` reads as [`SpecialistProgress::NEW`] (D106).
    pub specialist: Option<SpecialistProgress>,
    /// A partner's specialist card's progress; `None` reads as [`PartnerProgress::NEW`] (D106).
    pub partner: Option<PartnerProgress>,
    /// Equipment that rolled "fixed" in an upgrade: it is upgraded again only with the reinforcement amulet worn
    /// (D145, D146; `items.lines` version 3).
    pub fixed: bool,
    /// The uses left of an item with uses (the rarity amulets: D145, version 3); `None` reads as a new one's, the
    /// content's.
    pub charges: Option<u16>,
    /// The resistances a glove and boot sum fused into it, beyond its definition's: fire, water, light, shadow (D146,
    /// version 3).
    pub resistances: [i16; 4],
    /// The item a partner's weapon or armour was converted from: its numbers and tooltip are that item's, its type and
    /// look the partner template's (council P7B U10, version 3).
    pub original: Option<ItemVnum>,
}

impl Lines {
    /// Whether it holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shell.is_none()
            && self.runes.is_none()
            && self.cellons.is_empty()
            && self.fairy_rate.is_none()
            && self.specialist.is_none()
            && self.partner.is_none()
            && !self.fixed
            && self.charges.is_none()
            && self.resistances == [0; 4]
            && self.original.is_none()
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.shell.as_ref().map_or(0, |shell| size_of_val(&*shell.lines))
            + self.runes.as_ref().map_or(0, |runes| size_of_val(&*runes.lines))
            + size_of_val(&*self.cellons)
    }
}

/// A shell's lines: the shell's level, and each line's grade, option, value and upgrade weight; with the shell
/// upgrade's marks (D145, D148; `items.lines` version 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellLines {
    /// The shell's level.
    pub level: u16,
    /// Its lines, in order.
    pub lines: Box<[ShellLine]>,
    /// The line the shell upgrade last raised (its index in `lines`): what a downgrade and the solvent lower.
    pub last: Option<u8>,
    /// Whether the solvent was used since the last upgrade (once until the next one: client text 12747).
    pub solvent_used: bool,
}

impl ShellLines {
    /// A shell with these lines, never upgraded.
    #[must_use]
    pub const fn new(level: u16, lines: Box<[ShellLine]>) -> Self {
        Self {
            level,
            lines,
            last: None,
            solvent_used: false,
        }
    }
}

/// One shell line: each has its own grade (category), drawn per line (a shell mixes grades: a draw table names a
/// category per line), and shown with its own rank (`docs/spec/items/packets.md` §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShellLine {
    /// The grade its value was drawn (or set) at.
    pub grade: ShellGrade,
    /// The option (`upgrades/shells.toml`).
    pub option: ShellOptionId,
    /// Its value.
    pub value: i32,
    /// Its shell upgrade weight, 0 to 2: the sheet reads `value + weight × the option's upgrade bonus` (D148).
    pub weight: u8,
}

/// Carved runes: the carving level and the lines it gave, with the carving's marks (D145, D149; `items.lines`
/// version 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuneLines {
    /// The carved rune level, from 1.
    pub level: u8,
    /// Its lines, in order.
    pub lines: Box<[RuneLine]>,
    /// Whether a failed carving ruined the item (the anvil repairs it).
    pub ruined: bool,
    /// Whether the solvent was used (once).
    pub solvent_used: bool,
}

impl RuneLines {
    /// Runes at `level` with these lines, neither ruined nor dissolved.
    #[must_use]
    pub const fn new(level: u8, lines: Box<[RuneLine]>) -> Self {
        Self {
            level,
            lines,
            ruined: false,
            solvent_used: false,
        }
    }
}

/// One carved rune line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RuneLine {
    /// The rune (`upgrades/runes.toml`).
    pub rune: RuneId,
    /// The tier of its values (`RuneDef::at_tier`), from 1.
    pub tier: u8,
}

/// One cellon line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellonLine {
    /// The option (`upgrades/cellons.toml`).
    pub option: CellonOptionId,
    /// Its value.
    pub value: i32,
}

/// The lowest specialist card level: a new card's (the client shows no level 0).
///
/// Source: reference server, specialist card instance (its level starts at 1).
pub const MIN_SPECIALIST_LEVEL: u8 = 1;

/// The highest specialist card level.
///
/// Source: reference server, specialist experience (no experience is added at level 99).
pub const MAX_SPECIALIST_LEVEL: u8 = 99;

/// The kinds of specialist points, in the order of `sl 10` and `slinfo`.
///
/// Source: reference server, specialist point packet (`sl 10 <type> <unknown> <slot> <attack> <defence> <element>
/// <HP and MP>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PointKind {
    /// Attack.
    Attack = 0,
    /// Defence.
    Defence = 1,
    /// Element.
    Element = 2,
    /// HP and MP.
    HpMp = 3,
}

impl PointKind {
    /// Every kind, in order.
    pub const ALL: [Self; 4] = [Self::Attack, Self::Defence, Self::Element, Self::HpMp];
}

/// A player's specialist card's progress (D106): its level and experience, the points spent on each kind and its
/// wings; and Phase 7's values (D145, `items.lines` version 3): destroyed, perfection, the dragon gem's element and
/// the wings' look.
///
/// The points are `u16`, not `u8`: one kind may take every free point a card has (up to 79 × 3 for the level and 173
/// for +15, 410 in all: `docs/spec/specialists/cards.md` §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpecialistProgress {
    /// Its level, [`MIN_SPECIALIST_LEVEL`] to [`MAX_SPECIALIST_LEVEL`].
    pub level: u8,
    /// Its experience towards the next level.
    pub xp: u64,
    /// The points spent, by [`PointKind`].
    pub points: [u16; 4],
    /// Its wings' design; 0 for none.
    pub wings: u8,
    /// Whether a failed upgrade destroyed it: it stays in its pocket, cannot be worn, transformed into or upgraded,
    /// and is shown destroyed (D138: not the reference's rarity −2).
    pub destroyed: bool,
    /// Its perfection (D139).
    pub perfection: Perfection,
    /// The element the dragon gem gave a card at +20 (D139); `None` before.
    pub gem_element: Option<Element>,
    /// The look its wings are drawn with (the random, retro and mecha wings items: D139); 0 for its design's own.
    pub wings_look: u8,
}

impl SpecialistProgress {
    /// A new card: level 1, nothing spent, no wings, not destroyed, never perfected.
    pub const NEW: Self = Self {
        level: MIN_SPECIALIST_LEVEL,
        xp: 0,
        points: [0; 4],
        wings: 0,
        destroyed: false,
        perfection: Perfection::NONE,
        gem_element: None,
        wings_look: 0,
    };

    /// The wings design the card is drawn with: its look when a wings item set one, else its design's own (D139).
    #[must_use]
    pub const fn shown_wings(&self) -> u8 {
        if self.wings_look == 0 {
            self.wings
        } else {
            self.wings_look
        }
    }

    /// The element its dragon gem gave, as the content's code (0 for none).
    #[must_use]
    pub fn gem_code(&self) -> u8 {
        self.gem_element.map_or(0, |element| element as u8)
    }

    /// The points spent on `kind`.
    #[must_use]
    pub const fn spent(&self, kind: PointKind) -> u16 {
        self.points[kind as usize]
    }

    /// The points spent on every kind together.
    #[must_use]
    pub fn spent_total(&self) -> u32 {
        self.points.iter().map(|&points| u32::from(points)).sum()
    }
}

impl Default for SpecialistProgress {
    fn default() -> Self {
        Self::NEW
    }
}

/// The kinds of perfection values, in the order `slinfo` sends them (fields 36 to 43).
///
/// Source: reference server, specialist perfection (attack, defence, element, HP and MP, then the four resistances).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PerfectionKind {
    /// Attack.
    Attack = 0,
    /// Defence.
    Defence = 1,
    /// Element.
    Element = 2,
    /// HP and MP.
    HpMp = 3,
    /// Fire resistance.
    Fire = 4,
    /// Water resistance.
    Water = 5,
    /// Light resistance.
    Light = 6,
    /// Shadow resistance.
    Shadow = 7,
}

impl PerfectionKind {
    /// Every kind, in order.
    pub const ALL: [Self; 8] = [
        Self::Attack,
        Self::Defence,
        Self::Element,
        Self::HpMp,
        Self::Fire,
        Self::Water,
        Self::Light,
        Self::Shadow,
    ];
}

/// A card's perfection (D139): how many perfections succeeded and the value of each kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Perfection {
    /// The perfections that succeeded (fewer than 100).
    pub count: u8,
    /// The value of each kind, by [`PerfectionKind`] (none past 50).
    pub values: [u8; 8],
}

impl Perfection {
    /// Never perfected.
    pub const NONE: Self = Self {
        count: 0,
        values: [0; 8],
    };

    /// The value of `kind`.
    #[must_use]
    pub const fn of(&self, kind: PerfectionKind) -> u8 {
        self.values[kind as usize]
    }

    /// Whether it holds nothing.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }
}

/// The most skills a partner card learns.
///
/// Source: reference server, partner card skills (three slots).
pub const PARTNER_SKILL_SLOTS: usize = 3;

/// The highest agility of a partner card: a skill can be learned at it.
///
/// Source: reference server, partner skill learning (agility 100 needed).
pub const MAX_AGILITY: u8 = 100;

/// A skill a partner card learned, with its rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PartnerSkill {
    /// The skill.
    pub skill: SkillVnum,
    /// Its rank, 1 (F) to 7 (S).
    pub rank: u8,
}

/// A partner's specialist card's progress (D106): its agility and the skills learned in each slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PartnerProgress {
    /// Its agility, 0 to [`MAX_AGILITY`].
    pub agility: u8,
    /// The skill learned in each slot.
    pub skills: [Option<PartnerSkill>; PARTNER_SKILL_SLOTS],
}

impl PartnerProgress {
    /// A new card: no agility, no skills.
    pub const NEW: Self = Self {
        agility: 0,
        skills: [None; PARTNER_SKILL_SLOTS],
    };
}

impl Default for PartnerProgress {
    fn default() -> Self {
        Self::NEW
    }
}
