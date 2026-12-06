//! The `monster` kind: every monster and NPC of the client, mates included (`monsters/<nn>.toml`, `[[monster]]`;
//! `docs/spec/content/format.md` §2). Data only in Phase 4: placing, AI and drops are Phase 5 (D75).

use crate::kinds::effect::{MonsterEffectDoc, Slot, slot};
use crate::kinds::item::{AttackKind, Crit, ElementDoc, Resistances, Unknown, unknown};
use crate::problem::{Location, Problem, Reason};
use crate::table::{Definition, Same};
use effects::{CastType, Container, Coverage};
use ids::{MonsterVnum, SkillVnum};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The slots of each effect row (`monster.dat`): `basic_effects` 1–10 (odd when the monster attacks, even when it is
/// attacked), `card_effects` 1–4 (the first on its first attack, the others when it dies), `mode_effects` 1–5 (when
/// its mode starts). Source: reference server, monster definition and its monster reader.
pub const MONSTER_SLOTS: [(&str, u8); 3] = [("basic_effects", 10), ("card_effects", 4), ("mode_effects", 5)];
/// The most skills a monster has.
pub const MONSTER_SKILLS: usize = 5;

/// A monster document as written.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MonsterDoc {
    /// Its number (`MonsterVnum`).
    pub id: u32,
    /// Its name: a key of `texts/<lang>/monster.txt`.
    pub name: u32,
    /// Its level.
    #[serde(default)]
    pub level: u8,
    /// Its race and sub-race, the client's codes.
    #[serde(default)]
    pub race: Race,
    /// Its element.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<ElementDoc>,
    /// Its resistances.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resistances: Option<Resistances>,
    /// HP added to what its level and race give.
    #[serde(default)]
    pub hp: i32,
    /// MP added.
    #[serde(default)]
    pub mp: i32,
    /// Experience added to what its level gives (can be negative).
    #[serde(default)]
    pub xp: i32,
    /// Job experience added (can be negative).
    #[serde(default)]
    pub job_xp: i32,
    /// Its speed.
    #[serde(default)]
    pub speed: u8,
    /// Its attack.
    #[serde(default)]
    pub attack: MonsterAttack,
    /// Its defence.
    #[serde(default)]
    pub defence: MonsterDefence,
    /// The skills it uses, each with its chance.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<MonsterSkillDoc>,
    /// BCards of the client's `BASIC` row, by slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub basic_effects: Vec<MonsterEffectDoc>,
    /// BCards of the `CARD` row, by slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub card_effects: Vec<MonsterEffectDoc>,
    /// BCards of its mode, by slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mode_effects: Vec<MonsterEffectDoc>,
    /// Its AI settings, by the names `docs/spec/content/import.md` gives them (notice range, hostility, respawn,
    /// mode thresholds ...): Phase 5 reads them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ai: BTreeMap<String, i64>,
    /// The client's values no source explains, by row.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unknown: BTreeMap<String, Vec<i64>>,
}

/// A race and sub-race, the client's codes.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Race {
    /// The race.
    #[serde(default)]
    pub race: u8,
    /// The sub-race.
    #[serde(default)]
    pub sub: u8,
}

/// A monster's attack.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct MonsterAttack {
    /// The kind of its basic attack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<AttackKind>,
    /// The weapon level its damage is computed at.
    #[serde(default)]
    pub level: u8,
    /// Its attack upgrade.
    #[serde(default)]
    pub upgrade: u8,
    /// Damage added to the least and to the most damage the level gives (not a range: the first may be the larger).
    #[serde(default)]
    pub damage: [i32; 2],
    /// Hit rate added.
    #[serde(default)]
    pub hit_rate: i32,
    /// Critical hits added.
    #[serde(default)]
    pub crit: Crit,
    /// The range of its basic attack, in cells.
    #[serde(default)]
    pub range: u8,
    /// The cooldown of its basic attack, as the client stores it.
    #[serde(default)]
    pub cooldown: u16,
}

/// A monster's defence.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct MonsterDefence {
    /// The armour level its defence is computed at.
    #[serde(default)]
    pub level: u8,
    /// Its defence upgrade.
    #[serde(default)]
    pub upgrade: u8,
    /// Defences and dodge added.
    #[serde(default)]
    pub added: AddedDefence,
}

/// Defences and dodge added to what a monster's level gives: signed, as the client stores them.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct AddedDefence {
    /// Against melee attacks.
    #[serde(default)]
    pub melee: i32,
    /// Against ranged attacks.
    #[serde(default)]
    pub ranged: i32,
    /// Against magic.
    #[serde(default)]
    pub magic: i32,
    /// Dodge.
    #[serde(default)]
    pub dodge: i32,
}

/// A skill a monster uses, as written.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct MonsterSkillDoc {
    /// The skill.
    pub skill: u16,
    /// Its chance, as the client stores it.
    #[serde(default)]
    pub chance: u16,
}

/// A skill a monster uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MonsterSkill {
    /// The skill.
    pub skill: SkillVnum,
    /// Its chance, as the client stores it.
    pub chance: u16,
}

/// A monster's BCard: its row, its slot and the decoded slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonsterEffect {
    /// The row: 0 `basic_effects`, 1 `card_effects`, 2 `mode_effects` ([`MONSTER_SLOTS`]).
    pub row: u8,
    /// Its slot in the row, from 1.
    pub slot: u8,
    /// The BCard and what it decodes to.
    pub effect: Slot,
}

/// A monster or NPC definition. Not `Clone`: live state holds its [`MonsterVnum`].
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MonsterDef {
    /// Its number.
    pub id: MonsterVnum,
    /// Its name: a key of the monster text table.
    pub name: u32,
    /// Its level.
    pub level: u8,
    /// Its race.
    pub race: Race,
    /// Its element.
    pub element: Option<ElementDoc>,
    /// Its resistances.
    pub resistances: Resistances,
    /// HP added.
    pub hp: i32,
    /// MP added.
    pub mp: i32,
    /// Experience added.
    pub xp: i32,
    /// Job experience added.
    pub job_xp: i32,
    /// Speed.
    pub speed: u8,
    /// Attack.
    pub attack: MonsterAttack,
    /// Defence.
    pub defence: MonsterDefence,
    /// Skills with their chances.
    pub skills: Box<[MonsterSkill]>,
    /// Every BCard, by row then slot.
    pub effects: Box<[MonsterEffect]>,
    /// AI settings, by name.
    pub ai: Box<[(Box<str>, i64)]>,
    /// The client's values no source explains, by row.
    pub unknown: Unknown,
}

/// The `ai` rows the server reads whose value it computes with, the field a refusal names, and the range taken
/// (`docs/spec/content/format.md` §5). `hostility` and `behaviour` are compared and masked only: any value is taken.
///
/// - `basic_cast_time`: tenths of a second, up to a minute (the client's own: 1–90).
/// - `basic_hit_chance`: the AI attacks when a draw of 0–99 falls under it × 20, so 5 is always (the client's: 1–5).
/// - `notice_range`: cells, up to 1,000 (the client's own most).
/// - `respawn_time`: tenths of a second, up to a day (the client's: 10–72,000).
pub const AI_ROWS: [(&str, &str, i64, i64); 4] = [
    ("basic_cast_time", "ai.basic_cast_time", 0, 600),
    ("basic_hit_chance", "ai.basic_hit_chance", 0, 5),
    ("notice_range", "ai.notice_range", 0, 1_000),
    ("respawn_time", "ai.respawn_time", 0, 864_000),
];

impl MonsterDef {
    /// The definition of a document, or its problems (`docs/spec/content/format.md` §3, monsters; the skills it names
    /// are checked with the whole candidate).
    pub fn check(
        doc: &MonsterDoc,
        location: &Location,
        coverage: &mut Coverage,
        problems: &mut Vec<Problem>,
    ) -> Option<Self> {
        let before = problems.len();
        // `attack.damage` is what is added to the least and the most damage the level gives, not a range: the
        // client's own monsters add more to the least than to the most (87 of them).
        if doc.skills.len() > MONSTER_SKILLS {
            let reason = Reason::TooMany { most: MONSTER_SKILLS };
            problems.push(Problem::new(location.field("skills"), reason));
        }
        // The `ai` rows the server reads, each in the range it supports, so the AI's arithmetic never overflows
        // (`format.md` §5). The others are kept as written.
        for &(name, field, least, most) in &AI_ROWS {
            if let Some(&value) = doc.ai.get(name)
                && !(least..=most).contains(&value)
            {
                let reason = Reason::OutOfRange { value, least, most };
                problems.push(Problem::new(location.field(field), reason));
            }
        }
        let mut effects = Vec::new();
        let rows = [&doc.basic_effects, &doc.card_effects, &doc.mode_effects];
        for ((row, (field, slots)), docs) in (0u8..).zip(MONSTER_SLOTS).zip(rows) {
            let mut seen = Vec::with_capacity(docs.len());
            for effect in docs {
                if effect.slot == 0 || effect.slot > slots || seen.contains(&effect.slot) {
                    let reason = Reason::Slot {
                        slot: effect.slot,
                        most: slots,
                    };
                    problems.push(Problem::new(location.field(field), reason));
                    continue;
                }
                seen.push(effect.slot);
                let cast = CastType::from_code(effect.cast);
                let container = match row {
                    0 => Container::MonsterBasic {
                        slot: effect.slot,
                        cast,
                    },
                    1 => Container::MonsterCard {
                        slot: effect.slot,
                        cast,
                    },
                    _ => Container::MonsterMode { cast },
                };
                let written = (
                    effect.bcard.as_str(),
                    effect.first,
                    effect.second,
                    effect.scale,
                    effect.second_scale,
                );
                if let Some(decoded) = slot(written, effect.cast, container, location, field, coverage, problems) {
                    effects.push(MonsterEffect {
                        row,
                        slot: effect.slot,
                        effect: decoded,
                    });
                }
            }
        }
        if problems.len() != before {
            return None;
        }
        effects.sort_by_key(|effect| (effect.row, effect.slot));
        Some(Self {
            id: MonsterVnum::new(doc.id),
            name: doc.name,
            level: doc.level,
            race: doc.race,
            element: doc.element,
            resistances: doc.resistances.unwrap_or_default(),
            hp: doc.hp,
            mp: doc.mp,
            xp: doc.xp,
            job_xp: doc.job_xp,
            speed: doc.speed,
            attack: doc.attack,
            defence: doc.defence,
            skills: doc
                .skills
                .iter()
                .map(|skill| MonsterSkill {
                    skill: SkillVnum::new(skill.skill),
                    chance: skill.chance,
                })
                .collect(),
            effects: effects.into(),
            ai: doc
                .ai
                .iter()
                .map(|(name, value)| (name.as_str().into(), *value))
                .collect(),
            unknown: unknown(&doc.unknown),
        })
    }
}

impl crate::chunk::HeapBytes for MonsterDef {
    fn heap_bytes(&self) -> usize {
        size_of_val(&*self.skills)
            + size_of_val(&*self.effects)
            + size_of_val(&*self.ai)
            + self.ai.iter().map(|(name, _)| name.len()).sum::<usize>()
            + crate::chunk::unknown_bytes(&self.unknown)
    }
}

impl Definition for MonsterDef {
    type Id = MonsterVnum;

    fn id(&self) -> MonsterVnum {
        self.id
    }
}

impl Same for MonsterDef {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

/// A file of monster documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonsterFile {
    #[serde(default)]
    pub monster: Vec<toml::Spanned<MonsterDoc>>,
}
