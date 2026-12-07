//! [`StatSheet`] and what it holds (`docs/spec/stats/sheet.md` §1, §3).

use content::{AttackKind, Element, PointKind};
use effects::{
    Activation, Bucket, Condition, Effect, EffectKind, Inert, Op, RawBCard, SpecialId, Stacking, StatId, StateFlag,
    Verification,
};
use ids::{CardId, Class, EquipSlot, ItemInstanceId, ItemVnum, MonsterVnum, SkillVnum, TextKey};

use super::base::{ClassKinds, HitKind, class_kinds};
use super::caps::{bucket_bounds, stat_bounds};
use super::input::Holder;

/// What gave a contribution: what the owner's stats widget shows next to it.
///
/// Phase 5 adds buffs and passive skills, Phase 7 specialists and companions: each a new variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Source {
    /// The class and level base.
    Base {
        /// The class.
        class: Class,
        /// The level.
        level: u8,
    },
    /// A worn item.
    Item {
        /// The slot it is worn in.
        slot: EquipSlot,
        /// The instance.
        instance: ItemInstanceId,
        /// Its definition.
        vnum: ItemVnum,
        /// Which part of it.
        part: ItemPart,
    },
    /// A tattoo.
    Tattoo {
        /// Which of the two (0 or 1).
        index: u8,
        /// Its skill.
        skill: SkillVnum,
        /// Its level.
        level: u8,
        /// Which of the skill's effect slots (from 0).
        effect: u8,
    },
    /// A learned passive skill (task 5.6, `docs/spec/stats/sheet.md` §3).
    Passive {
        /// The skill.
        skill: SkillVnum,
        /// Which of the skill's effect slots (from 0).
        effect: u8,
    },
    /// A running buff (task 5.7, `docs/spec/combat/buffs.md` §3).
    Buff {
        /// The card.
        card: CardId,
        /// The level its values resolve with: its caster's.
        level: u8,
        /// Which of the card's slots (the effects, then the side effects; from 0).
        effect: u8,
    },
    /// The worn specialist card while transformed (task 6.3, D110; `docs/spec/stats/sheet.md` §3.7).
    Specialist {
        /// The card's instance.
        instance: ItemInstanceId,
        /// Its definition.
        vnum: ItemVnum,
        /// Which part of it.
        part: SpecialistPart,
    },
    /// A companion's base: its monster's numbers at its level (task 6.5, `docs/spec/companions/stats.md`).
    CompanionBase {
        /// Its monster.
        vnum: MonsterVnum,
        /// Its level.
        level: u8,
    },
    /// The family's attack and defence upgrade (task 8.5, `docs/spec/stats/sheet.md` §3.9).
    Family {
        /// Its percent.
        percent: u8,
    },
}

/// Which part of a transformed player's specialist card gave a contribution (D110).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpecialistPart {
    /// The definition's own numbers: its resistances and its speed.
    Definition,
    /// One of the definition's effect slots (from 0).
    Effect {
        /// The slot.
        index: u8,
    },
    /// The free points its level gives (`specialist.free_points`).
    Level,
    /// The free points its upgrade gives (`specialist.free_points`).
    Upgrade,
    /// What the effective level of a point kind gives by its effect table (attack's damage, defence's defences,
    /// element's rate, HP and MP's percent).
    Points {
        /// The kind.
        kind: PointKind,
    },
    /// A fixed bonus a point kind gives from an effective level on (`specialists.toml` `[bonuses]`).
    Bonus {
        /// The kind.
        kind: PointKind,
        /// The level the bonus starts at.
        level: u8,
    },
    /// One of the card's perfection values (D139), by its index in the card's order ([`PERFECTION_VALUES`]).
    Perfection {
        /// The value's index.
        value: u8,
    },
}

/// The names of a card's eight perfection values, in the card's order (`slinfo`'s, D145).
pub const PERFECTION_VALUES: [&str; 8] = [
    "attack", "defence", "element", "hp_mp", "fire", "water", "light", "shadow",
];

impl SpecialistPart {
    /// The stable name (the stats API).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Definition => "definition",
            Self::Effect { .. } => "effect",
            Self::Level => "level",
            Self::Upgrade => "upgrade",
            Self::Points { .. } => "points",
            Self::Bonus { .. } => "bonus",
            Self::Perfection { .. } => "perfection",
        }
    }
}

impl Source {
    /// The stable name of its kind (the stats API): `base`, `item`, `tattoo`, `passive`, `buff`, `specialist`, `companion`.
    #[must_use]
    pub const fn kind_name(self) -> &'static str {
        match self {
            Self::Base { .. } => "base",
            Self::Item { .. } => "item",
            Self::Tattoo { .. } => "tattoo",
            Self::Passive { .. } => "passive",
            Self::Buff { .. } => "buff",
            Self::Specialist { .. } => "specialist",
            Self::CompanionBase { .. } => "companion",
            Self::Family { .. } => "family",
        }
    }

    /// The slot of an item source.
    #[must_use]
    pub const fn slot(self) -> Option<EquipSlot> {
        match self {
            Self::Item { slot, .. } => Some(slot),
            Self::Base { .. }
            | Self::Tattoo { .. }
            | Self::Passive { .. }
            | Self::Buff { .. }
            | Self::Specialist { .. }
            | Self::CompanionBase { .. }
            | Self::Family { .. } => None,
        }
    }
}

/// Which part of a worn item gave a contribution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemPart {
    /// The definition's own numbers: damage, hit rate, critical values, defences, dodge, resistances, a fairy's
    /// element rate.
    Definition,
    /// One of the definition's effect slots (from 0).
    Effect {
        /// The slot.
        index: u8,
    },
    /// The rarity bonus rolled at creation.
    Rarity,
    /// The upgrade level.
    Upgrade,
    /// A shell line (from 0).
    Shell {
        /// The line.
        line: u8,
    },
    /// A carved rune line (from 0).
    Rune {
        /// The line.
        line: u8,
    },
    /// A cellon line (from 0).
    Cellon {
        /// The line.
        line: u8,
    },
    /// A fairy's element rate beyond its definition's.
    FairyRate,
    /// The resistances a glove and boot sum fused into it (D146).
    Sum,
}

impl ItemPart {
    /// The stable name (the stats API).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Definition => "definition",
            Self::Effect { .. } => "effect",
            Self::Rarity => "rarity",
            Self::Upgrade => "upgrade",
            Self::Shell { .. } => "shell",
            Self::Rune { .. } => "rune",
            Self::Cellon { .. } => "cellon",
            Self::FairyRate => "fairy_rate",
            Self::Sum => "sum",
        }
    }

    /// The effect slot or line number, if the part has one.
    #[must_use]
    pub const fn line(self) -> Option<u8> {
        match self {
            Self::Effect { index: line } | Self::Shell { line } | Self::Rune { line } | Self::Cellon { line } => {
                Some(line)
            }
            Self::Definition | Self::Rarity | Self::Upgrade | Self::FairyRate | Self::Sum => None,
        }
    }
}

macro_rules! profile_fields {
    ($( $(#[$doc:meta])* $variant:ident = $name:literal, )*) => {
        /// A number of the sheet's profiles that is not a stat: a weapon's own numbers, an upgrade, the HP, MP and
        /// speed bases. Contributions to these are what the window adds the stats to.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum ProfileField {
            $( $(#[$doc])* $variant, )*
        }

        impl ProfileField {
            /// Every field, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];
            /// The number of fields.
            pub const COUNT: usize = Self::ALL.len();

            /// The stable name (the stats API).
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $( Self::$variant => $name, )*
                }
            }

            /// The position in [`Self::ALL`].
            #[must_use]
            pub const fn index(self) -> usize {
                self as usize
            }
        }
    };
}

profile_fields! {
    /// The main weapon's least damage.
    MainMin = "main.weapon.min",
    /// The main weapon's most damage.
    MainMax = "main.weapon.max",
    /// The main weapon's hit rate.
    MainHit = "main.weapon.hit",
    /// The main weapon's critical chance.
    MainCritChance = "main.weapon.crit_chance",
    /// The main weapon's critical damage.
    MainCritDamage = "main.weapon.crit_damage",
    /// The main weapon's upgrade.
    MainUpgrade = "main.upgrade",
    /// The secondary weapon's least damage.
    SecondaryMin = "secondary.weapon.min",
    /// The secondary weapon's most damage.
    SecondaryMax = "secondary.weapon.max",
    /// The secondary weapon's hit rate.
    SecondaryHit = "secondary.weapon.hit",
    /// The secondary weapon's critical chance.
    SecondaryCritChance = "secondary.weapon.crit_chance",
    /// The secondary weapon's critical damage.
    SecondaryCritDamage = "secondary.weapon.crit_damage",
    /// The secondary weapon's upgrade.
    SecondaryUpgrade = "secondary.upgrade",
    /// The armour's upgrade.
    ArmorUpgrade = "armor.upgrade",
    /// The HP base of the class and level.
    HpBase = "hp.base",
    /// The MP base of the class and level.
    MpBase = "mp.base",
    /// The class's base speed (a companion's: its monster's).
    SpeedBase = "speed.base",
    /// A transformed player's HP percent from its card's HP and MP level (applied to the HP base first).
    HpSpecialistPct = "hp.specialist_pct",
    /// A transformed player's HP from its card's bonuses (added after its percent, before the other percents).
    HpSpecialist = "hp.specialist",
    /// A transformed player's MP percent from its card's HP and MP level (applied to the MP base first).
    MpSpecialistPct = "mp.specialist_pct",
    /// A transformed player's MP from its card's bonuses (added after its percent, before the other percents).
    MpSpecialist = "mp.specialist",
    /// The points a transformed player's card has to spend (before what it spent): its level's and its upgrade's.
    SpecialistFreePoints = "specialist.free_points",
    /// A companion's least damage before its weapon (its only attack: the main one).
    CompanionMin = "companion.min",
    /// A companion's most damage before its weapon.
    CompanionMax = "companion.max",
    /// A companion's hit rate before its weapon.
    CompanionHit = "companion.hit",
    /// A companion's critical chance before its weapon.
    CompanionCritChance = "companion.crit_chance",
    /// A companion's critical damage before its weapon.
    CompanionCritDamage = "companion.crit_damage",
}

/// What a contribution adds to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// A stat.
    Stat(StatId),
    /// A damage bucket.
    Bucket(Bucket),
    /// A profile number.
    Profile(ProfileField),
    /// A proc (listed in [`StatSheet::procs`]).
    Proc,
    /// A state.
    State(StateFlag),
    /// A mechanic with its own code (listed in [`StatSheet::specials`]).
    Special(SpecialId),
    /// An effect no source explains (listed in [`StatSheet::unknown`]).
    Unknown,
}

impl Target {
    /// The stable name: the stat's, bucket's or profile field's; `proc`, the state's, the special's, `unknown`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stat(stat) => stat.name(),
            Self::Bucket(bucket) => bucket.name(),
            Self::Profile(field) => field.name(),
            Self::Proc => "proc",
            Self::State(flag) => flag.name(),
            Self::Special(special) => special.name(),
            Self::Unknown => "unknown",
        }
    }
}

/// Where a contribution's text comes from ([`super::explain`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRef {
    /// A BCard: its sub-type's template for the sign of its stored value, filled with its values at `level`.
    BCard {
        /// The slot as stored.
        raw: RawBCard,
        /// The level its values resolve with.
        level: u8,
    },
    /// A shell or cellon line: its option's text in the client's constant strings, filled with the value.
    Line {
        /// The option's text.
        key: TextKey,
        /// The line's value.
        value: i32,
    },
    /// No client text: base values, an item's own numbers, its rarity and upgrade. Our own text.
    Ours,
}

/// One contribution: a source's value for a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Contribution {
    /// What gave it.
    pub source: Source,
    /// What it adds to.
    pub target: Target,
    /// The value, resolved with the holder's level (a proc's: its amount, or its chance when it has no amount).
    pub value: i32,
    /// When it counts; anything but [`Condition::None`] keeps it out of the totals.
    pub condition: Condition,
    /// Its text.
    pub text: TextRef,
    /// Its decode row's verification, for an effect; `None` for our own numbers (a base value, an item's own number).
    pub status: Option<Verification>,
}

/// A stat or bucket effect kept apart from the totals: conditional ([`StatSheet::conditional`]), or always on but
/// not added ([`StatSheet::apart`]: per-source chances and thresholds, R3/R4; factors, setters and caps).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    /// The stat or bucket.
    pub target: Target,
    /// Its value, resolved with the holder's level.
    pub value: i32,
    /// The effect, for its operation, stacking, condition and the numbers the condition reads.
    pub effect: Effect,
    /// Its contribution ([`StatSheet::contributions`]).
    pub contribution: u16,
}

impl Entry {
    /// How the value applies.
    #[must_use]
    pub const fn op(&self) -> Op {
        match self.effect.what {
            EffectKind::Stat { op, .. } | EffectKind::Damage { op, .. } => op,
            _ => Op::Add,
        }
    }
}

/// An effect that acts on an event, or a chance to do something: Phase 5 runs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcEntry {
    /// The effect (its activation, kind, condition and numbers).
    pub effect: Effect,
    /// Its chance in percent, resolved (100 when it has none).
    pub chance: i32,
    /// Its amount, resolved (0 when it has none).
    pub amount: i32,
    /// Its contribution.
    pub contribution: u16,
}

/// A mechanic with its own code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpecialEntry {
    /// The mechanic.
    pub special: SpecialId,
    /// The effect.
    pub effect: Effect,
    /// Its contribution.
    pub contribution: u16,
}

const _: () = assert!(StateFlag::COUNT <= 128, "the state set is 128 bits");

/// A set of [`StateFlag`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StateSet(u128);

impl StateSet {
    /// Whether it holds a flag.
    #[must_use]
    pub const fn contains(self, flag: StateFlag) -> bool {
        self.0 & (1 << flag.index()) != 0
    }

    /// Whether it is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Its flags, in declaration order.
    pub fn iter(self) -> impl Iterator<Item = StateFlag> {
        StateFlag::ALL.iter().copied().filter(move |&flag| self.contains(flag))
    }

    /// The set with `flag` added.
    #[must_use]
    pub const fn with(self, flag: StateFlag) -> Self {
        Self(self.0 | 1 << flag.index())
    }

    const fn insert(&mut self, flag: StateFlag) {
        self.0 |= 1 << flag.index();
    }
}

/// A weapon's own numbers: its definition's plus its rarity bonus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WeaponNumbers {
    /// The instance.
    pub instance: ItemInstanceId,
    /// Its definition.
    pub vnum: ItemVnum,
    /// Least damage.
    pub min: i32,
    /// Most damage.
    pub max: i32,
    /// Hit rate.
    pub hit: i32,
    /// Critical chance.
    pub crit_chance: i32,
    /// Critical damage.
    pub crit_damage: i32,
}

/// One of the character's two attacks, as the window shows it and the damage pipeline reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AttackProfile {
    /// The damage kind.
    pub kind: AttackKind,
    /// The hit rate it uses.
    pub hit_kind: HitKind,
    /// Its code in `sc`.
    pub code: u8,
    /// Least damage: the character's attack and the weapon's.
    pub min: i32,
    /// Most damage.
    pub max: i32,
    /// Hit rate.
    pub hit: i32,
    /// Critical chance.
    pub crit_chance: i32,
    /// Critical damage.
    pub crit_damage: i32,
    /// The weapon's upgrade (0 without a weapon).
    pub upgrade: u8,
    /// The weapon's own numbers, if one is worn.
    pub weapon: Option<WeaponNumbers>,
}

impl AttackProfile {
    /// The character's attack without the weapon (the damage research's `P`).
    #[must_use]
    pub fn attack(&self) -> i32 {
        self.min - self.weapon.map_or(0, |weapon| weapon.min)
    }
}

/// The armour's own numbers: its definition's plus its rarity bonus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArmourNumbers {
    /// The instance.
    pub instance: ItemInstanceId,
    /// Its definition.
    pub vnum: ItemVnum,
    /// Melee defence.
    pub melee: i32,
    /// Ranged defence.
    pub ranged: i32,
    /// Magic defence.
    pub magic: i32,
    /// Dodge.
    pub dodge: i32,
}

/// The defences as the window shows them and the damage pipeline reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DefenceProfile {
    /// Melee defence.
    pub melee: i32,
    /// Ranged defence.
    pub ranged: i32,
    /// Magic defence.
    pub magic: i32,
    /// Melee dodge.
    pub melee_dodge: i32,
    /// Ranged dodge.
    pub ranged_dodge: i32,
    /// The armour's upgrade.
    pub upgrade: u8,
    /// The armour's own numbers, if one is worn (the upgrade lead raises only these).
    pub armour: Option<ArmourNumbers>,
    /// Fire, water, light and shadow resistance.
    pub resistances: [i32; 4],
}

/// HP, MP and speed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Vitals {
    /// Maximum HP.
    pub hp_max: i32,
    /// Maximum MP.
    pub mp_max: i32,
    /// Movement speed (0–59).
    pub speed: u8,
}

/// A transformed player's card as its sheet holds it (D110): the card, its element, the points spent and the effective
/// level of each kind (after the sheet's `sp_points.*` stats and the cap).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpecialistProfile {
    /// The card's instance.
    pub instance: ItemInstanceId,
    /// Its definition.
    pub vnum: ItemVnum,
    /// Its element (the content's `specialist.element`).
    pub element: Element,
    /// The points spent, by kind (`PointKind::ALL` order).
    pub spent: [u16; 4],
    /// What the sheet's `sp_points.*` stats add to each kind's level.
    pub added: [i32; 4],
    /// The effective level of each kind: spent points turned into a level, plus `added`, within 0 and the cap.
    pub levels: [u16; 4],
    /// The highest effective level (by the card's upgrade).
    pub cap: u8,
}

/// The worn fairy's element and rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FairyProfile {
    /// The element.
    pub element: Element,
    /// The rate in percent: `element.fairy`'s total.
    pub rate: i32,
}

/// Shell values that count for their own weapon only, per weapon (main, secondary): flat weapon attack, critical
/// chance, critical damage.
type Local = [[i32; 3]; 2];

/// The weapon (0 main, 1 secondary) a source is a shell line of, if it is one.
const fn shell_weapon(source: Source) -> Option<u8> {
    match source {
        Source::Item {
            slot: EquipSlot::MainWeapon,
            part: ItemPart::Shell { .. },
            ..
        } => Some(0),
        Source::Item {
            slot: EquipSlot::SecondaryWeapon,
            part: ItemPart::Shell { .. },
            ..
        } => Some(1),
        _ => None,
    }
}

/// Words in the bitset marking which `Max` stats have seen a value.
const MAXED_WORDS: usize = StatId::COUNT.div_ceil(64);

/// A character's stat sheet. [`StatSheet::rebuild`] fills it; the accessors read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatSheet {
    pub(super) holder: Holder,
    totals: [i32; StatId::COUNT],
    buckets: [i32; Bucket::COUNT],
    profile: [i32; ProfileField::COUNT],
    /// Which `Max` stats have a value yet (one bit per [`StatId`]).
    maxed: [u64; MAXED_WORDS],
    local: Local,
    /// The always-on values of each weapon's shell lines, by weapon (0 main, 1 secondary): what a hit made with the
    /// other weapon leaves out ([`StatSheet::weapon_share`]).
    shells: Vec<(u8, Target, i32)>,
    /// Which weapons (bit 0 main, bit 1 secondary) have any shell-sourced contribution: summed, conditional, apart
    /// or highest-wins. A hit made with the other weapon must look for and leave those out.
    shell_weapons: u8,
    contributions: Vec<Contribution>,
    conditional: Vec<Entry>,
    apart: Vec<Entry>,
    procs: Vec<ProcEntry>,
    specials: Vec<SpecialEntry>,
    unknown: Vec<u16>,
    states: StateSet,
    pub(super) weapons: [Option<(ItemInstanceId, ItemVnum)>; 2],
    pub(super) armour: Option<(ItemInstanceId, ItemVnum, [i32; 4])>,
    pub(super) fairy: Option<Element>,
    pub(super) specialist: Option<SpecialistProfile>,
    /// Its two attacks' kinds: the class's, or a companion's one kind twice.
    pub(super) kinds: ClassKinds,
    main: AttackProfile,
    secondary: AttackProfile,
    defence: DefenceProfile,
    vitals: Vitals,
}

impl Default for StatSheet {
    fn default() -> Self {
        Self::new()
    }
}

/// An attack profile before any source.
const fn empty_attack(kind: AttackKind, hit_kind: HitKind, code: u8) -> AttackProfile {
    AttackProfile {
        kind,
        hit_kind,
        code,
        min: 0,
        max: 0,
        hit: 0,
        crit_chance: 0,
        crit_damage: 0,
        upgrade: 0,
        weapon: None,
    }
}

impl StatSheet {
    /// An empty sheet (an adventurer of level 1 with nothing). Its buffers grow on the first rebuild only.
    #[must_use]
    pub fn new() -> Self {
        let kinds = class_kinds(Class::Adventurer);
        Self {
            holder: Holder {
                class: Class::Adventurer,
                level: 1,
            },
            totals: [0; StatId::COUNT],
            buckets: [0; Bucket::COUNT],
            profile: [0; ProfileField::COUNT],
            maxed: [0; MAXED_WORDS],
            local: [[0; 3]; 2],
            shells: Vec::new(),
            shell_weapons: 0,
            contributions: Vec::new(),
            conditional: Vec::new(),
            apart: Vec::new(),
            procs: Vec::new(),
            specials: Vec::new(),
            unknown: Vec::new(),
            states: StateSet::default(),
            weapons: [None; 2],
            armour: None,
            fairy: None,
            specialist: None,
            kinds,
            main: empty_attack(kinds.main, kinds.main_hit, kinds.main_code),
            secondary: empty_attack(kinds.secondary, kinds.secondary_hit, kinds.secondary_code),
            defence: DefenceProfile::default(),
            vitals: Vitals::default(),
        }
    }

    /// Whose sheet it is.
    #[must_use]
    pub const fn holder(&self) -> Holder {
        self.holder
    }

    /// A stat's always-on total, within its stated bounds ([`stat_bounds`], rule R5).
    #[must_use]
    pub fn total(&self, stat: StatId) -> i32 {
        let raw = self.raw_total(stat);
        stat_bounds(stat).map_or(raw, |(low, high)| raw.clamp(low, high))
    }

    /// A stat's always-on total as summed, before its bounds.
    #[must_use]
    pub fn raw_total(&self, stat: StatId) -> i32 {
        self.totals.get(stat.index()).copied().unwrap_or(0)
    }

    /// A damage bucket's always-on sum (values of one bucket add, buckets of a stage's kinds multiply: R8), within
    /// its stated bounds ([`bucket_bounds`]).
    #[must_use]
    pub fn bucket(&self, bucket: Bucket) -> i32 {
        let raw = self.raw_bucket(bucket);
        bucket_bounds(bucket).map_or(raw, |(low, high)| raw.clamp(low, high))
    }

    /// A damage bucket's always-on sum before its bounds (`stats.get raw=yes` shows it as `uncapped`).
    #[must_use]
    pub fn raw_bucket(&self, bucket: Bucket) -> i32 {
        self.buckets.get(bucket.index()).copied().unwrap_or(0)
    }

    /// Direct slices of the always-on stat and bucket totals, for the combat pipeline.
    pub(crate) const fn raw_totals(&self) -> (&[i32; StatId::COUNT], &[i32; Bucket::COUNT]) {
        (&self.totals, &self.buckets)
    }

    /// Bitmask of weapons (bit 0 = main, bit 1 = secondary) with any shell-sourced contribution on this sheet
    /// (summed, conditional, apart or highest-wins).
    pub(crate) const fn weapon_shells_mask(&self) -> u8 {
        self.shell_weapons
    }

    /// A profile number's sum.
    #[must_use]
    pub fn profile(&self, field: ProfileField) -> i32 {
        self.profile.get(field.index()).copied().unwrap_or(0)
    }

    /// Every contribution, in build order: base, worn slots by slot code, tattoos.
    #[must_use]
    pub fn contributions(&self) -> &[Contribution] {
        &self.contributions
    }

    /// The contributions to one target, in build order.
    pub fn sources_of(&self, target: Target) -> impl Iterator<Item = &Contribution> {
        self.contributions
            .iter()
            .filter(move |contribution| contribution.target == target)
    }

    /// The stat and bucket effects with a condition: never in a total, the damage pipeline filters them by the hit.
    #[must_use]
    pub fn conditional(&self) -> &[Entry] {
        &self.conditional
    }

    /// The always-on stat and bucket effects that do not add: per-source chances and thresholds (R3, R4), factors,
    /// setters and caps.
    #[must_use]
    pub fn apart(&self) -> &[Entry] {
        &self.apart
    }

    /// The effects that act on an event or roll a chance.
    #[must_use]
    pub fn procs(&self) -> &[ProcEntry] {
        &self.procs
    }

    /// The mechanics with their own code.
    #[must_use]
    pub fn specials(&self) -> &[SpecialEntry] {
        &self.specials
    }

    /// The contributions whose effect no source explains, as indexes into [`Self::contributions`].
    #[must_use]
    pub fn unknown(&self) -> &[u16] {
        &self.unknown
    }

    /// The always-on states.
    #[must_use]
    pub const fn states(&self) -> StateSet {
        self.states
    }

    /// The main attack.
    #[must_use]
    pub const fn main(&self) -> &AttackProfile {
        &self.main
    }

    /// The secondary attack.
    #[must_use]
    pub const fn secondary(&self) -> &AttackProfile {
        &self.secondary
    }

    /// The defences.
    #[must_use]
    pub const fn defence(&self) -> &DefenceProfile {
        &self.defence
    }

    /// HP, MP and speed.
    #[must_use]
    pub const fn vitals(&self) -> &Vitals {
        &self.vitals
    }

    /// The worn fairy's element and rate.
    #[must_use]
    pub fn fairy(&self) -> Option<FairyProfile> {
        self.fairy.map(|element| FairyProfile {
            element,
            rate: self.total(StatId::ElementFairy),
        })
    }

    /// The card of a transformed player (D110); `None` untransformed.
    #[must_use]
    pub const fn specialist(&self) -> Option<&SpecialistProfile> {
        self.specialist.as_ref()
    }

    /// The element the holder attacks with and its rate (`element.fairy`'s total: the fairy's, the card's element
    /// level and bonuses). Transformed with a card of an element, the card's (D110: a fairy worn with it is of the
    /// same element or none, D113); else the fairy's; neutral without either.
    ///
    /// Source: reference server, the attacker's element (the fairy's) and rate (the fairy's, plus the card's element
    /// level and its bonuses while transformed); the card's element without a fairy is ours (plan D110).
    #[must_use]
    pub fn attack_element(&self) -> (Element, i32) {
        let card = self
            .specialist
            .map(|card| card.element)
            .filter(|element| *element != Element::Neutral);
        match card.or(self.fairy) {
            Some(element) => (element, self.total(StatId::ElementFairy)),
            None => (Element::Neutral, self.total(StatId::ElementFairy)),
        }
    }

    /// The bytes it holds on the heap (its lists' capacities).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.contributions.capacity() * size_of::<Contribution>()
            + (self.conditional.capacity() + self.apart.capacity()) * size_of::<Entry>()
            + self.procs.capacity() * size_of::<ProcEntry>()
            + self.specials.capacity() * size_of::<SpecialEntry>()
            + self.unknown.capacity() * size_of::<u16>()
    }

    /// Empties the sheet for `holder`, keeping its buffers.
    pub(super) fn clear(&mut self, holder: Holder) {
        let kinds = class_kinds(holder.class);
        self.holder = holder;
        self.totals = [0; StatId::COUNT];
        self.buckets = [0; Bucket::COUNT];
        self.profile = [0; ProfileField::COUNT];
        self.maxed = [0; MAXED_WORDS];
        self.local = [[0; 3]; 2];
        self.shells.clear();
        self.shell_weapons = 0;
        self.contributions.clear();
        self.conditional.clear();
        self.apart.clear();
        self.procs.clear();
        self.specials.clear();
        self.unknown.clear();
        self.states = StateSet::default();
        self.weapons = [None; 2];
        self.armour = None;
        self.fairy = None;
        self.specialist = None;
        self.kinds = kinds;
        self.main = empty_attack(kinds.main, kinds.main_hit, kinds.main_code);
        self.secondary = empty_attack(kinds.secondary, kinds.secondary_hit, kinds.secondary_code);
        self.defence = DefenceProfile::default();
        self.vitals = Vitals::default();
    }

    fn record(&mut self, contribution: Contribution) -> u16 {
        let index = u16::try_from(self.contributions.len()).unwrap_or(u16::MAX);
        if let Some(weapon) = shell_weapon(contribution.source) {
            self.shell_weapons |= 1u8 << weapon.min(1);
        }
        self.contributions.push(contribution);
        index
    }

    /// A number that is not an effect: a base value, an item's own number, its rarity bonus or upgrade. Zero adds
    /// nothing and is not recorded.
    pub(super) fn number(&mut self, source: Source, target: Target, value: i32) {
        if value == 0 {
            return;
        }
        self.record(Contribution {
            source,
            target,
            value,
            condition: Condition::None,
            text: TextRef::Ours,
            status: None,
        });
        match target {
            Target::Stat(stat) => self.add_stat(stat, value),
            Target::Profile(field) => {
                if let Some(sum) = self.profile.get_mut(field.index()) {
                    *sum = sum.saturating_add(value);
                }
            }
            Target::Bucket(bucket) => self.add_bucket(bucket, value),
            Target::Proc | Target::State(_) | Target::Special(_) | Target::Unknown => {}
        }
    }

    /// A decoded effect from `source`, resolved with the holder's level, sorted into the totals, the lists apart, the
    /// procs, the states, the specials or the unknown (`docs/spec/stats/sheet.md` §3).
    pub(super) fn effect(&mut self, source: Source, effect: &Effect, text: TextRef) {
        self.effect_at(source, effect, text, self.holder.level);
    }

    /// [`StatSheet::effect`], its values resolved with `level` (a buff's: its caster's level, plan §8.4).
    pub(super) fn effect_at(&mut self, source: Source, effect: &Effect, text: TextRef, level: u8) {
        let level = u16::from(level);
        let passive = matches!(effect.when, Activation::Passive);
        let amount = effect.args.amount().map_or(0, |value| value.resolve(level));
        let (target, value) = match effect.what {
            EffectKind::Stat { stat, value, .. } => (Target::Stat(stat), value.resolve(level)),
            EffectKind::Damage { bucket, value, .. } => (Target::Bucket(bucket), value.resolve(level)),
            EffectKind::Proc { chance, .. } => (
                Target::Proc,
                if effect.args.amount().is_some() {
                    amount
                } else {
                    chance.resolve(level)
                },
            ),
            EffectKind::State(flag) => (Target::State(flag), 0),
            EffectKind::Special(special) => (Target::Special(special), amount),
            EffectKind::Inert(Inert::Unknown) => (Target::Unknown, amount),
            // Markers, client-only and empty sub-types do nothing on the server.
            EffectKind::Inert(_) => return,
        };
        let contribution = self.record(Contribution {
            source,
            target,
            value,
            condition: effect.condition,
            text,
            status: Some(effect.status),
        });
        let entry = Entry {
            target,
            value,
            effect: *effect,
            contribution,
        };
        match effect.what {
            EffectKind::Stat { .. } | EffectKind::Damage { .. } if !passive => {
                self.proc(effect, value, contribution, level);
            }
            EffectKind::Stat { stat, op, .. } => {
                let highest = effect.stacking == Stacking::Max;
                self.fold(entry, op, |sheet| sheet.stat(stat, value, highest, source));
            }
            EffectKind::Damage { bucket, op, .. } => self.fold(entry, op, |sheet| sheet.damage(bucket, value, source)),
            EffectKind::Proc { .. } => self.proc(effect, amount, contribution, level),
            EffectKind::State(flag) => {
                if !passive {
                    self.proc(effect, 0, contribution, level);
                } else if effect.condition == Condition::None {
                    self.states.insert(flag);
                } else {
                    self.conditional.push(entry);
                }
            }
            EffectKind::Special(special) => self.specials.push(SpecialEntry {
                special,
                effect: *effect,
                contribution,
            }),
            EffectKind::Inert(_) => self.unknown.push(contribution),
        }
    }

    /// An always-on stat or bucket value: into the totals when it adds (R2) or is a highest-wins value, else apart.
    fn fold(&mut self, entry: Entry, op: Op, add: impl FnOnce(&mut Self)) {
        let stacking = entry.effect.stacking;
        if entry.effect.condition != Condition::None {
            self.conditional.push(entry);
        } else if op == Op::Add && matches!(stacking, Stacking::Sum | Stacking::Max) {
            add(self);
        } else {
            self.apart.push(entry);
        }
    }

    /// A stat's value: added (R2), or the highest of the sources when its row says so.
    fn stat(&mut self, stat: StatId, value: i32, highest: bool, source: Source) {
        let index = stat.index();
        if highest {
            let word = index / 64;
            let bit = 1u64 << (index % 64);
            let seen = self.maxed.get(word).is_some_and(|w| w & bit != 0);
            if let Some(total) = self.totals.get_mut(index) {
                *total = if seen { (*total).max(value) } else { value };
            }
            if let Some(w) = self.maxed.get_mut(word) {
                *w |= bit;
            }
        } else {
            self.add_stat(stat, value);
            self.add_shell(source, Target::Stat(stat), value);
        }
        let which = match stat {
            StatId::AttackFlatWeapon => 0,
            StatId::CritChance => 1,
            _ => return,
        };
        self.add_local(source, which, value);
    }

    fn damage(&mut self, bucket: Bucket, value: i32, source: Source) {
        self.add_bucket(bucket, value);
        self.add_shell(source, Target::Bucket(bucket), value);
        if bucket == Bucket::PhysicalCritDamage {
            self.add_local(source, 2, value);
        }
    }

    /// Shell lines on a weapon count for that weapon only (reference server: the window reads each weapon's own shell
    /// values).
    fn add_local(&mut self, source: Source, which: usize, value: i32) {
        let Some(weapon) = shell_weapon(source) else {
            return;
        };
        if let Some(sum) = self
            .local
            .get_mut(usize::from(weapon))
            .and_then(|local| local.get_mut(which))
        {
            *sum = sum.saturating_add(value);
        }
    }

    /// An always-on value of a weapon's shell line, kept by weapon.
    fn add_shell(&mut self, source: Source, target: Target, value: i32) {
        if let Some(weapon) = shell_weapon(source) {
            self.shells.push((weapon, target, value));
        }
    }

    /// The part of `target`'s always-on total that comes from the shell lines of `weapon` (0 main, 1 secondary): what
    /// a hit made with the other weapon leaves out (Phase 4: each weapon's shell counts for that weapon only).
    #[must_use]
    pub fn weapon_share(&self, target: Target, weapon: u8) -> i32 {
        self.shells
            .iter()
            .filter(|&&(of, at, _)| of == weapon && at == target)
            .fold(0, |sum, &(_, _, value)| sum.saturating_add(value))
    }

    /// The weapon (0 main, 1 secondary) whose shell line contribution `index` is, if it is one.
    #[must_use]
    pub fn contribution_weapon(&self, index: u16) -> Option<u8> {
        shell_weapon(self.contributions.get(usize::from(index))?.source)
    }

    fn add_stat(&mut self, stat: StatId, value: i32) {
        if let Some(total) = self.totals.get_mut(stat.index()) {
            *total = total.saturating_add(value);
        }
    }

    fn add_bucket(&mut self, bucket: Bucket, value: i32) {
        if let Some(sum) = self.buckets.get_mut(bucket.index()) {
            *sum = sum.saturating_add(value);
        }
    }

    fn proc(&mut self, effect: &Effect, amount: i32, contribution: u16, level: u16) {
        let chance = match effect.what {
            EffectKind::Proc { chance, .. } => chance.resolve(level),
            _ => 100,
        };
        self.procs.push(ProcEntry {
            effect: *effect,
            chance,
            amount,
            contribution,
        });
    }

    /// Computes the profiles from the totals and profile numbers (`docs/spec/stats/sheet.md` §4).
    pub(super) fn finish(&mut self) {
        let kinds = self.kinds;
        self.main = self.attack(&kinds, 0);
        self.secondary = self.attack(&kinds, 1);
        let total = |stat| self.total(stat);
        let resistance = |stat| total(StatId::ResistanceAll).saturating_add(total(stat));
        let defence = DefenceProfile {
            melee: total(StatId::DefenceFlatAll).saturating_add(total(StatId::DefenceFlatMelee)),
            ranged: total(StatId::DefenceFlatAll).saturating_add(total(StatId::DefenceFlatRanged)),
            magic: total(StatId::DefenceFlatAll).saturating_add(total(StatId::DefenceFlatMagic)),
            melee_dodge: total(StatId::DodgeFlatAll).saturating_add(total(StatId::DodgeFlatMelee)),
            ranged_dodge: total(StatId::DodgeFlatAll).saturating_add(total(StatId::DodgeFlatRanged)),
            upgrade: upgrade(self.profile(ProfileField::ArmorUpgrade)),
            armour: self
                .armour
                .map(|(instance, vnum, [melee, ranged, magic, dodge])| ArmourNumbers {
                    instance,
                    vnum,
                    melee,
                    ranged,
                    magic,
                    dodge,
                }),
            resistances: [
                resistance(StatId::ResistanceFire),
                resistance(StatId::ResistanceWater),
                resistance(StatId::ResistanceLight),
                resistance(StatId::ResistanceShadow),
            ],
        };
        // Reference server: the base times (1 + the percent), floored, then the flat values; never below 0.
        let scaled = |base: i32, pct: StatId, flat: StatId| {
            let base = i64::from(base) * (100 + i64::from(total(pct))) / 100;
            i32::try_from(base.saturating_add(i64::from(total(flat))).max(0)).unwrap_or(i32::MAX)
        };
        // Reference server: (base + flat) times (1 + the percent), cut toward zero, within 0 to 59.
        let speed = i64::from(
            self.profile(ProfileField::SpeedBase)
                .saturating_add(total(StatId::MoveSpeedFlat)),
        ) * (100 + i64::from(total(StatId::MoveSpeedPct)))
            / 100;
        // Reference server: while transformed, the base times (1 + the card's percent), floored, plus the card's
        // bonuses, before the other percents.
        let card = |base: i32, pct: ProfileField, flat: ProfileField| {
            let base = i64::from(base) * (100 + i64::from(self.profile(pct))) / 100;
            i32::try_from(base.saturating_add(i64::from(self.profile(flat)))).unwrap_or(i32::MAX)
        };
        let hp_base = card(
            self.profile(ProfileField::HpBase),
            ProfileField::HpSpecialistPct,
            ProfileField::HpSpecialist,
        );
        let mp_base = card(
            self.profile(ProfileField::MpBase),
            ProfileField::MpSpecialistPct,
            ProfileField::MpSpecialist,
        );
        let vitals = Vitals {
            hp_max: scaled(hp_base, StatId::HpMaxPct, StatId::HpMaxFlat),
            mp_max: scaled(mp_base, StatId::MpMaxPct, StatId::MpMaxFlat),
            speed: u8::try_from(speed.clamp(0, i64::from(MAX_SPEED))).unwrap_or(MAX_SPEED),
        };
        self.defence = defence;
        self.vitals = vitals;
    }

    /// Attack `which` (0 main, 1 secondary): the weapon's numbers, the class's flat attack and hit rate of the kind,
    /// critical values (none on the mage's main attack), shell values of that weapon only.
    fn attack(&self, kinds: &ClassKinds, which: usize) -> AttackProfile {
        use ProfileField as P;
        let (kind, hit_kind, code, fields) = if which == 0 {
            let fields = [
                P::MainMin,
                P::MainMax,
                P::MainHit,
                P::MainCritChance,
                P::MainCritDamage,
                P::MainUpgrade,
            ];
            (kinds.main, kinds.main_hit, kinds.main_code, fields)
        } else {
            let fields = [
                P::SecondaryMin,
                P::SecondaryMax,
                P::SecondaryHit,
                P::SecondaryCritChance,
                P::SecondaryCritDamage,
                P::SecondaryUpgrade,
            ];
            (kinds.secondary, kinds.secondary_hit, kinds.secondary_code, fields)
        };
        let [min, max, hit, crit_chance, crit_damage, upgrade_field] = fields.map(|field| self.profile(field));
        let total = |stat| self.total(stat);
        let own = self.local.get(which).copied().unwrap_or_default();
        let both = |at: usize| {
            self.local
                .iter()
                .map(|local| local.get(at).copied().unwrap_or(0))
                .fold(0i32, i32::saturating_add)
        };
        let shared = |sum: i32, at: usize| {
            sum.saturating_sub(both(at))
                .saturating_add(own.get(at).copied().unwrap_or(0))
        };
        let by_kind = match kind {
            AttackKind::Melee => total(StatId::AttackFlatMelee),
            AttackKind::Ranged => total(StatId::AttackFlatRanged),
            AttackKind::Magic => total(StatId::AttackFlatMagic),
        };
        let attack = total(StatId::AttackFlatAll)
            .saturating_add(by_kind)
            .saturating_add(shared(total(StatId::AttackFlatWeapon), 0));
        let hit_bonus = total(StatId::HitFlatAll).saturating_add(match hit_kind {
            HitKind::Melee => total(StatId::HitFlatMelee),
            HitKind::Ranged => total(StatId::HitFlatRanged),
            HitKind::Concentration => total(StatId::ConcentrationFlat),
        });
        // A companion's base numbers count for its one attack, the main one (0 for a character).
        let companion = |field: P| if which == 0 { self.profile(field) } else { 0 };
        let crits = hit_kind != HitKind::Concentration;
        let crit_chance_total = if crits {
            crit_chance
                .saturating_add(companion(P::CompanionCritChance))
                .saturating_add(shared(total(StatId::CritChance), 1))
        } else {
            0
        };
        let crit_damage_total = if crits {
            crit_damage
                .saturating_add(companion(P::CompanionCritDamage))
                .saturating_add(shared(self.bucket(Bucket::PhysicalCritDamage), 2))
        } else {
            0
        };
        AttackProfile {
            kind,
            hit_kind,
            code,
            min: min.saturating_add(companion(P::CompanionMin)).saturating_add(attack),
            max: max.saturating_add(companion(P::CompanionMax)).saturating_add(attack),
            hit: hit.saturating_add(companion(P::CompanionHit)).saturating_add(hit_bonus),
            crit_chance: crit_chance_total,
            crit_damage: crit_damage_total,
            upgrade: upgrade(upgrade_field),
            weapon: self
                .weapons
                .get(which)
                .copied()
                .flatten()
                .map(|(instance, vnum)| WeaponNumbers {
                    instance,
                    vnum,
                    min,
                    max,
                    hit,
                    crit_chance,
                    crit_damage,
                }),
        }
    }
}

/// The highest speed the client takes. Source: reference server, speed (capped at 59).
pub const MAX_SPEED: u8 = 59;

fn upgrade(sum: i32) -> u8 {
    u8::try_from(sum.clamp(0, i32::from(u8::MAX))).unwrap_or(u8::MAX)
}
