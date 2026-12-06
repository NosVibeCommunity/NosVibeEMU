//! The `skill` kind: every skill of the client, whole (`skills/<nn>.toml`, `[[skill]]`; `docs/spec/content/format.md`
//! §2): costs, targets, ranges, cooldowns, cast times, BCards with their cast type, combos and area cells. Tattoos are
//! skills; Phase 5 uses the rest.

use crate::kinds::effect::{EffectDoc, Slot, slot};
use crate::kinds::item::{Element, Unknown, unknown};
use crate::problem::{Location, Problem, Reason};
use crate::table::{Definition, Same};
use effects::{CastType, Container, Coverage};
use ids::SkillVnum;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most BCards a skill has. Source: reference server, skill definition (up to 5 effects).
pub const SKILL_EFFECTS: usize = 5;

/// A skill document as written.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SkillDoc {
    /// Its number (`SkillVnum`).
    pub id: u16,
    /// Its name: a key of `texts/<lang>/skill.txt`.
    pub name: u32,
    /// The lines of its description: keys of the same table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub description: Vec<u32>,
    /// What it is.
    #[serde(default)]
    pub kind: SkillKind,
    /// The number packets use for it (`cast_id`).
    #[serde(default)]
    pub cast_id: u16,
    /// The class it belongs to, the client's code (above 31: specialist classes).
    #[serde(default)]
    pub class: u8,
    /// The kind of its attack.
    #[serde(default)]
    pub attack: SkillAttack,
    /// Its element.
    #[serde(default)]
    pub element: Element,
    /// What it is aimed at.
    #[serde(default)]
    pub target: SkillTarget,
    /// Who it hits.
    #[serde(default)]
    pub hit: SkillHit,
    /// Who it affects.
    #[serde(default)]
    pub affects: SkillAffects,
    /// Its range in cells.
    #[serde(default)]
    pub range: u8,
    /// Its area in cells.
    #[serde(default)]
    pub area: u16,
    /// Its cast time, as the client stores it.
    #[serde(default)]
    pub cast_time: u16,
    /// Its cooldown, as the client stores it.
    #[serde(default)]
    pub cooldown: u16,
    /// Its MP cost.
    #[serde(default)]
    pub mp_cost: u16,
    /// Its job point cost.
    #[serde(default)]
    pub cp_cost: u8,
    /// What learning it costs in gold.
    #[serde(default)]
    pub price: u32,
    /// The level needed to learn it.
    #[serde(default)]
    pub level: u8,
    /// The level needed per class (an adventurer's skills).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_levels: Option<ClassLevels>,
    /// Used with the secondary weapon.
    #[serde(default)]
    pub secondary_weapon: bool,
    /// An upgrade's base skill: required for an upgrade, refused for another kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_of: Option<u16>,
    /// The client's upgrade type (it ties partner specialist skills to their card's morph).
    #[serde(default)]
    pub upgrade_type: u16,
    /// A player specialist skill's specialist level: the card level it opens at (server data, written once by the
    /// importer; decision D111 of `docs/plan/phase-6.md`). 0 for every other skill.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub specialist_level: u8,
    /// A passive skill's bonus to attack, defence, hit rate and dodge (the client stores it where an upgrade stores its
    /// base skill).
    #[serde(default)]
    pub passive_bonus: i32,
    /// The speed of a dash.
    #[serde(default)]
    pub dash_speed: u16,
    /// Its cost in gold beyond `price` (the client's special cost).
    #[serde(default)]
    pub special_cost: u32,
    /// Its icon (-1, the client's none, on some).
    #[serde(default)]
    pub icon: i32,
    /// The effect and the animation shown when it is cast, then when it hits (-1: none).
    #[serde(default)]
    pub cast_effect: i32,
    /// See `cast_effect`.
    #[serde(default)]
    pub cast_animation: i32,
    /// See `cast_effect`.
    #[serde(default)]
    pub hit_effect: i32,
    /// See `cast_effect`.
    #[serde(default)]
    pub hit_animation: i32,
    /// Its combo steps, at most 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub combos: Vec<Combo>,
    /// The cells of its area, relative to the caster.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<Cell>,
    /// Its BCards, at most 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectDoc>,
    /// The client's values no source explains, by row.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unknown: BTreeMap<String, Vec<i64>>,
}

/// What a skill is. Source: reference server, skill type enum.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SkillKind {
    /// `0`: passive.
    #[default]
    Passive,
    /// `1`: a player's.
    Player,
    /// `2`: an upgrade of another skill.
    Upgrade,
    /// `3`: an action or emote.
    ActionOrEmote,
    /// `4`: a monster's.
    Monster,
    /// `5`: a partner's.
    Partner,
}

/// The kind of a skill's attack. Source: reference server, skill attack type enum.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SkillAttack {
    /// `0`.
    #[default]
    Melee,
    /// `1`.
    Ranged,
    /// `2`.
    Magic,
    /// `3`.
    Other,
    /// `4`.
    Charge,
    /// `5`: moves its user.
    Dash,
}

/// What a skill is aimed at. Source: reference server, skill target enum.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SkillTarget {
    /// `0`: a target.
    #[default]
    Target,
    /// `1`: its user.
    #[serde(rename = "self")]
    User,
    /// `2`: its user or a target.
    SelfOrTarget,
    /// `3`: no target.
    NonTarget,
}

/// Who a skill hits. Source: reference server, skill hit type enum.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SkillHit {
    /// `0`.
    #[default]
    TargetOnly,
    /// `1`.
    EnemiesInArea,
    /// `2`.
    AlliesInArea,
    /// `3`.
    SpecialArea,
    /// `4`.
    PlayerAndMates,
    /// `5`.
    SpecialZone,
}

/// Who a skill affects. Source: reference server, skill affected entities enum.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SkillAffects {
    /// `0`.
    #[default]
    Enemies,
    /// `1`.
    DebuffForEnemies,
    /// `2`.
    BuffForAllies,
    /// `3`.
    None,
}

/// The level needed per class.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct ClassLevels {
    /// Adventurer.
    #[serde(default)]
    pub adventurer: u8,
    /// Swordsman.
    #[serde(default)]
    pub swordsman: u8,
    /// Archer.
    #[serde(default)]
    pub archer: u8,
    /// Mage.
    #[serde(default)]
    pub mage: u8,
}

/// A combo step.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Combo {
    /// The hit it is.
    #[serde(default)]
    pub hit: u8,
    /// Its animation.
    #[serde(default)]
    pub animation: u16,
    /// Its effect.
    #[serde(default)]
    pub effect: u16,
}

/// A cell of a skill's area.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    /// Its column, relative.
    pub x: i8,
    /// Its row, relative.
    pub y: i8,
    /// The client's flag of the cell.
    #[serde(default)]
    pub flag: u8,
}

/// A skill definition. Not `Clone`: live state holds its [`SkillVnum`].
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SkillDef {
    /// Its number.
    pub id: SkillVnum,
    /// Its name: a key of the skill text table.
    pub name: u32,
    /// Its description lines.
    pub description: Box<[u32]>,
    /// What it is.
    pub kind: SkillKind,
    /// Its cast ID.
    pub cast_id: u16,
    /// Its class code.
    pub class: u8,
    /// Its kind of attack.
    pub attack: SkillAttack,
    /// Its element.
    pub element: Element,
    /// What it is aimed at.
    pub target: SkillTarget,
    /// Who it hits.
    pub hit: SkillHit,
    /// Who it affects.
    pub affects: SkillAffects,
    /// Range.
    pub range: u8,
    /// Area.
    pub area: u16,
    /// Cast time as stored.
    pub cast_time: u16,
    /// Cooldown as stored.
    pub cooldown: u16,
    /// MP cost.
    pub mp_cost: u16,
    /// Job point cost.
    pub cp_cost: u8,
    /// Price.
    pub price: u32,
    /// The level needed.
    pub level: u8,
    /// The level needed per class.
    pub class_levels: Option<ClassLevels>,
    /// Used with the secondary weapon.
    pub secondary_weapon: bool,
    /// An upgrade's base skill.
    pub upgrade_of: Option<SkillVnum>,
    /// The upgrade type.
    pub upgrade_type: u16,
    /// The card level a specialist skill opens at.
    pub specialist_level: u8,
    /// A passive skill's bonus.
    pub passive_bonus: i32,
    /// Dash speed.
    pub dash_speed: u16,
    /// Cost in gold beyond the price.
    pub special_cost: u32,
    /// Icon.
    pub icon: i32,
    /// Effect shown when cast.
    pub cast_effect: i32,
    /// Animation when cast.
    pub cast_animation: i32,
    /// Effect shown when it hits.
    pub hit_effect: i32,
    /// Animation when it hits.
    pub hit_animation: i32,
    /// Combo steps.
    pub combos: Box<[Combo]>,
    /// Area cells.
    pub cells: Box<[Cell]>,
    /// Its BCards, decoded for a skill (an upgrade's for a skill upgrade).
    pub effects: Box<[Slot]>,
    /// The client's values no source explains.
    pub unknown: Unknown,
}

impl SkillDef {
    /// The definition of a document, or its problems (the skill it upgrades and what its slots name are checked with
    /// the whole candidate).
    pub fn check(
        doc: &SkillDoc,
        location: &Location,
        coverage: &mut Coverage,
        problems: &mut Vec<Problem>,
    ) -> Option<Self> {
        let before = problems.len();
        match (doc.kind == SkillKind::Upgrade, doc.upgrade_of.is_some()) {
            (true, false) => problems.push(Problem::new(location.field("upgrade_of"), Reason::Missing)),
            (false, true) => problems.push(Problem::new(location.field("upgrade_of"), Reason::NotForSkill)),
            _ => {}
        }
        for (field, count, most) in [
            ("effects", doc.effects.len(), SKILL_EFFECTS),
            ("combos", doc.combos.len(), 5),
        ] {
            if count > most {
                problems.push(Problem::new(location.field(field), Reason::TooMany { most }));
            }
        }
        let mut effects = Vec::with_capacity(doc.effects.len());
        for effect in &doc.effects {
            let cast = CastType::from_code(effect.cast);
            let container = if doc.kind == SkillKind::Upgrade {
                Container::SkillUpgrade { cast }
            } else {
                Container::Skill { cast }
            };
            let raw = (
                effect.bcard.as_str(),
                effect.first,
                effect.second,
                effect.scale,
                effect.second_scale,
            );
            if let Some(decoded) = slot(raw, effect.cast, container, location, "effects", coverage, problems) {
                effects.push(decoded);
            }
        }
        if problems.len() != before {
            return None;
        }
        Some(Self {
            id: SkillVnum::new(doc.id),
            name: doc.name,
            description: doc.description.as_slice().into(),
            kind: doc.kind,
            cast_id: doc.cast_id,
            class: doc.class,
            attack: doc.attack,
            element: doc.element,
            target: doc.target,
            hit: doc.hit,
            affects: doc.affects,
            range: doc.range,
            area: doc.area,
            cast_time: doc.cast_time,
            cooldown: doc.cooldown,
            mp_cost: doc.mp_cost,
            cp_cost: doc.cp_cost,
            price: doc.price,
            level: doc.level,
            class_levels: doc.class_levels,
            secondary_weapon: doc.secondary_weapon,
            upgrade_of: doc.upgrade_of.map(SkillVnum::new),
            upgrade_type: doc.upgrade_type,
            specialist_level: doc.specialist_level,
            passive_bonus: doc.passive_bonus,
            dash_speed: doc.dash_speed,
            special_cost: doc.special_cost,
            icon: doc.icon,
            cast_effect: doc.cast_effect,
            cast_animation: doc.cast_animation,
            hit_effect: doc.hit_effect,
            hit_animation: doc.hit_animation,
            combos: doc.combos.as_slice().into(),
            cells: doc.cells.as_slice().into(),
            effects: effects.into(),
            unknown: unknown(&doc.unknown),
        })
    }
}

impl crate::chunk::HeapBytes for SkillDef {
    fn heap_bytes(&self) -> usize {
        size_of_val(&*self.description)
            + size_of_val(&*self.combos)
            + size_of_val(&*self.cells)
            + size_of_val(&*self.effects)
            + crate::chunk::unknown_bytes(&self.unknown)
    }
}

impl Definition for SkillDef {
    type Id = SkillVnum;

    fn id(&self) -> SkillVnum {
        self.id
    }
}

impl Same for SkillDef {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

/// A file of skill documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillFile {
    #[serde(default)]
    pub skill: Vec<toml::Spanned<SkillDoc>>,
}

const fn is_zero(value: &u8) -> bool {
    *value == 0
}
