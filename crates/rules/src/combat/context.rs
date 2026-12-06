//! [`HitContext`]: everything one hit reads, borrowed (`docs/spec/combat/damage.md` §1).
//!
//! The combat system builds it from the world (a player's [`StatSheet`], a monster's shared sheet and its buff
//! overlay, the skill used, the distance); the rules never touch the world. A side's modifiers come in up to two
//! [`Layer`]s that add: a player's sheet alone, or a monster's shared sheet and its overlay.

use content::{AttackKind, Element};
use effects::{Bucket, Effect, StatId};
use ids::SkillVnum;

use crate::stats::{AttackProfile, Contribution, DefenceProfile, Entry, ProcEntry, StatSheet, StateSet, Target};

/// One layer of a side's modifiers: a player's whole sheet, a monster's shared sheet, its buff overlay.
///
/// Values are the layer's own, before any bound: the pipeline adds the layers of a side, then bounds the sum.
/// Entries and procs name their contribution by its index in [`Layer::contributions`].
pub trait Layer {
    /// A stat's always-on total, unbounded.
    fn stat(&self, stat: StatId) -> i32;
    /// A damage bucket's always-on sum, unbounded.
    fn bucket(&self, bucket: Bucket) -> i32;
    /// The stat and bucket effects with a condition (the pipeline keeps those the hit meets).
    fn conditional(&self) -> &[Entry];
    /// The always-on effects that do not add: factors (×N), setters, caps.
    fn apart(&self) -> &[Entry];
    /// The effects that act on an event or roll a chance.
    fn procs(&self) -> &[ProcEntry];
    /// Every contribution, for the trace's sources and texts.
    fn contributions(&self) -> &[Contribution];
    /// The always-on states.
    fn states(&self) -> StateSet;
    /// The part of `target`'s always-on total that comes from the shell of `weapon` (0 main, 1 secondary).
    fn weapon_share(&self, _target: Target, _weapon: u8) -> i32 {
        0
    }
    /// The weapon whose shell contribution `index` comes from, if it does.
    fn contribution_weapon(&self, _index: u16) -> Option<u8> {
        None
    }
    /// Direct slices of the always-on stat and bucket totals when backed by dense arrays.
    fn dense_totals(&self) -> Option<(&[i32; StatId::COUNT], &[i32; Bucket::COUNT])> {
        None
    }
    /// Bitmask of weapons (bit 0 = main, bit 1 = secondary) whose shell contributions live on this layer. The default
    /// says both, so a layer that cannot prove otherwise keeps the other weapon's lines out.
    fn weapon_shells_mask(&self) -> u8 {
        0b11
    }
}

impl Layer for StatSheet {
    fn stat(&self, stat: StatId) -> i32 {
        self.raw_total(stat)
    }

    fn bucket(&self, bucket: Bucket) -> i32 {
        self.raw_bucket(bucket)
    }

    fn conditional(&self) -> &[Entry] {
        StatSheet::conditional(self)
    }

    fn apart(&self) -> &[Entry] {
        StatSheet::apart(self)
    }

    fn procs(&self) -> &[ProcEntry] {
        StatSheet::procs(self)
    }

    fn contributions(&self) -> &[Contribution] {
        StatSheet::contributions(self)
    }

    fn states(&self) -> StateSet {
        StatSheet::states(self)
    }

    fn weapon_share(&self, target: Target, weapon: u8) -> i32 {
        StatSheet::weapon_share(self, target, weapon)
    }

    fn contribution_weapon(&self, index: u16) -> Option<u8> {
        StatSheet::contribution_weapon(self, index)
    }

    fn dense_totals(&self) -> Option<(&[i32; StatId::COUNT], &[i32; Bucket::COUNT])> {
        Some(StatSheet::raw_totals(self))
    }

    fn weapon_shells_mask(&self) -> u8 {
        StatSheet::weapon_shells_mask(self)
    }
}

/// A layer of plain numbers and lists, without a sheet behind it: tests, the lab's observations, a monster's
/// overlay before task 5.2's. Its contributions list is empty, so a trace names its modifiers by index only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plain {
    stats: [i32; StatId::COUNT],
    buckets: [i32; Bucket::COUNT],
    /// Conditional entries.
    pub conditional: Vec<Entry>,
    /// Entries apart from the totals (factors, setters, caps).
    pub apart: Vec<Entry>,
    /// Procs.
    pub procs: Vec<ProcEntry>,
    /// States.
    pub states: StateSet,
}

impl Default for Plain {
    fn default() -> Self {
        Self {
            stats: [0; StatId::COUNT],
            buckets: [0; Bucket::COUNT],
            conditional: Vec::new(),
            apart: Vec::new(),
            procs: Vec::new(),
            states: StateSet::default(),
        }
    }
}

impl Plain {
    /// An empty layer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets a stat's total.
    #[must_use]
    pub fn stat(mut self, stat: StatId, value: i32) -> Self {
        if let Some(total) = self.stats.get_mut(stat.index()) {
            *total = value;
        }
        self
    }

    /// Sets a bucket's total.
    #[must_use]
    pub fn bucket(mut self, bucket: Bucket, value: i32) -> Self {
        if let Some(total) = self.buckets.get_mut(bucket.index()) {
            *total = value;
        }
        self
    }
}

impl Layer for Plain {
    fn stat(&self, stat: StatId) -> i32 {
        self.stats.get(stat.index()).copied().unwrap_or(0)
    }

    fn bucket(&self, bucket: Bucket) -> i32 {
        self.buckets.get(bucket.index()).copied().unwrap_or(0)
    }

    fn conditional(&self) -> &[Entry] {
        &self.conditional
    }

    fn apart(&self) -> &[Entry] {
        &self.apart
    }

    fn procs(&self) -> &[ProcEntry] {
        &self.procs
    }

    fn contributions(&self) -> &[Contribution] {
        &[]
    }

    fn states(&self) -> StateSet {
        self.states
    }

    fn dense_totals(&self) -> Option<(&[i32; StatId::COUNT], &[i32; Bucket::COUNT])> {
        Some((&self.stats, &self.buckets))
    }
}

/// What a side of a hit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FighterKind {
    /// A player character.
    Player,
    /// A monster (or an NPC that fights).
    Monster,
    /// A player's companion on a map: a pet or a partner (D120). It fights monsters only.
    Mate,
}

/// A monster's race and sub-race, the client's codes (`content::Race`; catalogue §4.6: race × 10 + sub-race).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Race {
    /// The race.
    pub race: u8,
    /// The sub-race.
    pub sub: u8,
}

impl Race {
    /// The code effects name a race by: race × 10 + sub-race.
    #[must_use]
    pub const fn code(self) -> u16 {
        self.race as u16 * 10 + self.sub as u16
    }
}

/// A damage range: least and most, inclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Range {
    /// Least.
    pub min: i32,
    /// Most.
    pub max: i32,
}

/// The attack a side hits with: the numbers the base, the upgrade lead and the crit read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Attack {
    /// The damage without the weapon: a player's attack (the research's `P`, its least and most), or a monster's
    /// whole damage. It holds every always-on flat attack of the layers (the sheet's profile does): the pipeline adds
    /// only conditional, procced and skill flat attack to it.
    pub own: Range,
    /// The weapon's own damage (definition and rarity), if one is used. Without one the upgrade lead and the crit
    /// midpoint act on [`Attack::own`].
    pub weapon: Option<Range>,
    /// The weapon's upgrade, or a monster's attack upgrade.
    pub upgrade: u8,
    /// Hit rate.
    pub hit: i32,
    /// Critical chance, percent.
    pub crit_chance: i32,
    /// Critical damage, percent.
    pub crit_damage: i32,
}

impl Attack {
    /// A player's attack from its sheet's profile of the weapon used (`docs/spec/stats/sheet.md` §4.1).
    #[must_use]
    pub fn from_profile(profile: &AttackProfile) -> Self {
        let weapon = profile.weapon.map(|weapon| Range {
            min: weapon.min,
            max: weapon.max,
        });
        let (weapon_min, weapon_max) = weapon.map_or((0, 0), |range| (range.min, range.max));
        Self {
            own: Range {
                min: profile.min.saturating_sub(weapon_min),
                max: profile.max.saturating_sub(weapon_max),
            },
            weapon,
            upgrade: profile.upgrade,
            hit: profile.hit,
            crit_chance: profile.crit_chance,
            crit_damage: profile.crit_damage,
        }
    }
}

/// The defences a side is hit against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Defence {
    /// Defence against melee, ranged and magic attacks: everything on the sheet.
    pub total: [i32; 3],
    /// The armour's own defences (definition and rarity), the part the upgrade lead raises; a monster's own defences.
    pub armour: [i32; 3],
    /// The armour's upgrade, or a monster's defence upgrade.
    pub upgrade: u8,
    /// Dodge against melee and ranged attacks (magic is never dodged).
    pub dodge: [i32; 2],
    /// Fire, water, light and shadow resistance, percent.
    pub resistances: [i32; 4],
}

impl Defence {
    /// A player's defences from its sheet's profile.
    #[must_use]
    pub fn from_profile(profile: &DefenceProfile) -> Self {
        let armour = profile
            .armour
            .map_or([0; 3], |armour| [armour.melee, armour.ranged, armour.magic]);
        Self {
            total: [profile.melee, profile.ranged, profile.magic],
            armour,
            upgrade: profile.upgrade,
            dodge: [profile.melee_dodge, profile.ranged_dodge],
            resistances: profile.resistances,
        }
    }

    /// The defence against an attack kind.
    #[must_use]
    pub const fn against(&self, kind: AttackKind) -> i32 {
        self.total[kind_index(kind)]
    }

    /// The armour's own defence against an attack kind.
    #[must_use]
    pub const fn armour_against(&self, kind: AttackKind) -> i32 {
        self.armour[kind_index(kind)]
    }

    /// The dodge against an attack kind (0 for magic: never dodged).
    #[must_use]
    pub const fn dodge_against(&self, kind: AttackKind) -> i32 {
        match kind {
            AttackKind::Melee => self.dodge[0],
            AttackKind::Ranged => self.dodge[1],
            AttackKind::Magic => 0,
        }
    }

    /// The resistance to an element (0 for neutral).
    #[must_use]
    pub const fn resistance(&self, element: Element) -> i32 {
        match element_index(element) {
            Some(index) => self.resistances[index],
            None => 0,
        }
    }
}

/// The index of an attack kind in the per-kind arrays: melee, ranged, magic.
#[must_use]
pub const fn kind_index(kind: AttackKind) -> usize {
    match kind {
        AttackKind::Melee => 0,
        AttackKind::Ranged => 1,
        AttackKind::Magic => 2,
    }
}

/// The index of an element in the per-element arrays (fire, water, light, shadow); `None` for neutral.
#[must_use]
pub const fn element_index(element: Element) -> Option<usize> {
    match element {
        Element::Neutral => None,
        Element::Fire => Some(0),
        Element::Water => Some(1),
        Element::Light => Some(2),
        Element::Shadow => Some(3),
    }
}

/// One side of a hit: the attacker or the target.
#[derive(Clone, Copy)]
pub struct Fighter<'a> {
    /// Player or monster.
    pub kind: FighterKind,
    /// Its level.
    pub level: u8,
    /// A monster's race (`None` for a player).
    pub race: Option<Race>,
    /// A boss (shell "damage to big monsters").
    pub boss: bool,
    /// Its element: a player's worn fairy's, a monster's own (neutral: none).
    pub element: Element,
    /// Its element rate, percent: the fairy's (`element.fairy`), a monster's.
    pub element_rate: i32,
    /// The attack it hits with (read on the attacking side).
    pub attack: Attack,
    /// Its defences (read on the target side).
    pub defence: Defence,
    /// Its HP now.
    pub hp: i32,
    /// Its maximum HP.
    pub hp_max: i32,
    /// Good effects on it (conditions "per buff").
    pub buffs: u8,
    /// Bad effects on it (conditions "per debuff").
    pub debuffs: u8,
    /// Its states beyond its layers' (hidden, knocked down, ...: the running buffs' states).
    pub states: StateSet,
    /// Its modifiers: up to two layers that add.
    pub layers: [Option<&'a dyn Layer>; 2],
    /// The weapon a player hits with (0 main, 1 secondary): its layers' values from the other weapon's shell are left
    /// out of its attacks. `None`: nothing is left out (a monster).
    pub weapon: Option<u8>,
    /// A transformed player's specialist bar (rage, heat, ...: D115); `None` for anyone else. The `by.<bar>`
    /// conditions read it.
    pub bar: Option<i32>,
}

impl<'a> Fighter<'a> {
    /// A player from its sheet, attacking with `attack` (the sheet's main or secondary profile), at `hp` of `hp_max`.
    /// Element and rate are the sheet's ([`StatSheet::attack_element`]: the worn fairy's, a transformed player's
    /// card's); counts of effects and running states are left empty. It hits with its main weapon (`weapon`: set 1
    /// for the secondary profile).
    #[must_use]
    pub fn player(sheet: &'a StatSheet, attack: &AttackProfile, hp: i32) -> Self {
        let (element, element_rate) = sheet.attack_element();
        Self {
            kind: FighterKind::Player,
            level: sheet.holder().level,
            race: None,
            boss: false,
            element,
            element_rate,
            attack: Attack::from_profile(attack),
            defence: Defence::from_profile(sheet.defence()),
            hp,
            hp_max: sheet.vitals().hp_max,
            buffs: 0,
            debuffs: 0,
            states: StateSet::default(),
            layers: [Some(sheet), None],
            weapon: Some(0),
            bar: None,
        }
    }

    /// A companion from its sheet (D120): its one attack (`main`, its monster's kind), its defences, its element and
    /// rate ([`StatSheet::attack_element`]: a transformed partner's card's, else its monster's), its level (its
    /// morale's level: reference server), at `hp` of the sheet's maximum. Not a monster for the race and boss
    /// conditions (`race` `None`).
    #[must_use]
    pub fn mate(sheet: &'a StatSheet, level: u8, hp: i32) -> Self {
        Self {
            kind: FighterKind::Mate,
            level,
            ..Self::player(sheet, sheet.main(), hp)
        }
    }

    /// The layers it has, in order.
    pub fn layers(&self) -> impl Iterator<Item = (u8, &'a dyn Layer)> + use<'a> {
        let layers = self.layers;
        (0u8..)
            .zip(layers)
            .filter_map(|(index, layer)| layer.map(|layer| (index, layer)))
    }

    /// Its HP share in percent (0 to 100; 0 without a maximum).
    #[must_use]
    pub fn hp_pct(&self) -> i32 {
        if self.hp_max <= 0 {
            return 0;
        }
        let pct = i64::from(self.hp.max(0)) * 100 / i64::from(self.hp_max);
        i32::try_from(pct.min(100)).unwrap_or(100)
    }
}

/// The skill a hit uses.
#[derive(Clone, Copy, Debug)]
pub struct SkillUse<'a> {
    /// The skill (`None`: a monster's basic attack without a skill row).
    pub skill: Option<SkillVnum>,
    /// Its kind of attack.
    pub kind: AttackKind,
    /// Its element.
    pub element: Element,
    /// A basic attack.
    pub basic: bool,
    /// A combo skill.
    pub combo: bool,
    /// Used with the secondary weapon (conditions "main weapon only", "secondary weapon only").
    pub secondary: bool,
    /// Its own effects for this cast, decoded (flat attack 3.x, buckets, procs on the target): the attacker's level
    /// resolves them.
    pub effects: &'a [Effect],
}

/// Whether a hit is between players (PvP) or not (PvE).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Player against monster, or monster against player.
    Pve,
    /// Player against player (no map allows it in Phase 5, D91).
    Pvp,
}

/// Which way a hit goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// A player hits a monster: hidden defence (research §4.1).
    PlayerToMonster,
    /// A monster hits a player: the monster's level bonus after everything (research §4.2).
    MonsterToPlayer,
    /// A player hits a player: the PvP stages (research §4.3).
    PlayerToPlayer,
    /// A monster hits a monster: no level correction.
    MonsterToMonster,
    /// A companion hits a monster: the player → monster stages with the companion's numbers, its morale its level;
    /// the hidden defence when the `mate_hidden_defence` switch holds (D120, `Assumed`).
    MateToMonster,
    /// A monster hits a companion: the monster → player stages, the monster's level bonus included (D120).
    MonsterToMate,
}

/// Everything one hit reads.
#[derive(Clone, Copy)]
pub struct HitContext<'a> {
    /// Who hits.
    pub attacker: Fighter<'a>,
    /// Who is hit.
    pub target: Fighter<'a>,
    /// With what.
    pub skill: SkillUse<'a>,
    /// The distance between them, in cells.
    pub distance: u16,
}

impl HitContext<'_> {
    /// Which way the hit goes.
    #[must_use]
    pub const fn direction(&self) -> Direction {
        match (self.attacker.kind, self.target.kind) {
            (FighterKind::Player, FighterKind::Monster) => Direction::PlayerToMonster,
            (FighterKind::Monster, FighterKind::Player) => Direction::MonsterToPlayer,
            (FighterKind::Monster, FighterKind::Monster) => Direction::MonsterToMonster,
            (FighterKind::Mate, FighterKind::Monster) => Direction::MateToMonster,
            (FighterKind::Monster, FighterKind::Mate) => Direction::MonsterToMate,
            // Players and companions never fight each other (D120: no PvP); were they to, the PvP stages apply.
            (FighterKind::Player | FighterKind::Mate, FighterKind::Player | FighterKind::Mate) => {
                Direction::PlayerToPlayer
            }
        }
    }

    /// PvP or PvE.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        match self.direction() {
            Direction::PlayerToPlayer => Mode::Pvp,
            _ => Mode::Pve,
        }
    }
}
