//! The `class` kind: per class, the constants of the base-stat formula (`classes.toml`; decision D63). Not in the
//! client: the reference server's values (its battle entity algorithms: per class, the growth of the attack, hit rate
//! and defence by kind, the values added to each, and the HP and MP modifiers). The formula itself is
//! `rules::stats::base` (task 4.6); base speed stays in `world.toml`.

use crate::kinds::names::{Name, Named};
use crate::problem::{Location, Problem, Reason};
use ids::Class;
use serde::{Deserialize, Serialize};

/// `classes.toml` as written.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClassesDoc {
    /// One entry per class.
    #[serde(default)]
    pub class: Vec<ClassDoc>,
}

/// A class's constants as written.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClassDoc {
    /// The class.
    pub class: Name<Class>,
    /// How fast the melee, ranged and magic values grow with the level, in tenths per level.
    #[serde(default)]
    pub growth: ByKind,
    /// Added to the attack of each kind.
    #[serde(default)]
    pub attack: ByKind,
    /// Added to the hit rate of melee and ranged attacks (`magic` is not read).
    #[serde(default)]
    pub hit_rate: ByKind,
    /// Added to the defence against each kind.
    #[serde(default)]
    pub defence: ByKind,
    /// Added to the dodge of melee and ranged attacks (`magic` is not read).
    #[serde(default)]
    pub dodge: ByKind,
    /// The class's modifier of the HP curve.
    #[serde(default)]
    pub hp: i32,
    /// The class's modifier of the MP curve.
    #[serde(default)]
    pub mp: i32,
}

/// A value per kind of attack.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct ByKind {
    /// Melee.
    #[serde(default)]
    pub melee: i32,
    /// Ranged.
    #[serde(default)]
    pub ranged: i32,
    /// Magic.
    #[serde(default)]
    pub magic: i32,
}

/// A class's constants, checked ([`crate::reload::ContentPart::BaseStats`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClassStats {
    /// The class.
    pub class: Class,
    /// Growth per level, in tenths.
    pub growth: ByKind,
    /// Added to attack.
    pub attack: ByKind,
    /// Added to hit rate.
    pub hit_rate: ByKind,
    /// Added to defence.
    pub defence: ByKind,
    /// Added to dodge.
    pub dodge: ByKind,
    /// HP curve modifier.
    pub hp: i32,
    /// MP curve modifier.
    pub mp: i32,
}

/// Every class's constants, in class order: empty when the content has no `classes.toml`, else one per class.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Classes {
    classes: Box<[ClassStats]>,
}

impl Classes {
    /// A class's constants.
    #[must_use]
    pub fn get(&self, class: Class) -> Option<&ClassStats> {
        self.classes.iter().find(|stats| stats.class == class)
    }

    /// Every class's, in class order.
    #[must_use]
    pub fn all(&self) -> &[ClassStats] {
        &self.classes
    }

    /// The document checked: every class once, none missing.
    pub(crate) fn check(doc: &ClassesDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut classes: Vec<ClassStats> = Vec::with_capacity(doc.class.len());
        for entry in &doc.class {
            let Name(class) = entry.class;
            if classes.iter().any(|known| known.class == class) {
                let reason = Reason::Duplicate {
                    kind: crate::reload::ContentKind::ClassStats,
                    id: u32::from(class.code()),
                };
                problems.push(Problem::new(location.field("class"), reason));
                continue;
            }
            classes.push(ClassStats {
                class,
                growth: entry.growth,
                attack: entry.attack,
                hit_rate: entry.hit_rate,
                defence: entry.defence,
                dodge: entry.dodge,
                hp: entry.hp,
                mp: entry.mp,
            });
        }
        for &class in <Class as Named>::ALL {
            if !classes.iter().any(|known| known.class == class) {
                problems.push(Problem::new(location.field("class"), Reason::MissingClass(class)));
            }
        }
        classes.sort_by_key(|stats| stats.class);
        (problems.len() == before).then(|| Self {
            classes: classes.into(),
        })
    }
}

impl Classes {
    /// The bytes it holds on the heap: one entry per class.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.classes)
    }
}
