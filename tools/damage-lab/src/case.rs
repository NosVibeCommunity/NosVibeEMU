//! An observation: the numbers of one hit we chose and what was seen (`docs/spec/combat/damage.md` §8), and the
//! hit context built from it for `rules::combat`.
//!
//! Observations never hold content rows (`AGENTS.md` rule 3): a monster is named by its vnum, and every number the hit
//! reads (level, race, defences, element) is written in the observation. Modifiers are written as the client stores
//! them (a BCard with its two values, a shell line) and decoded by `effects`, so the decode table's rows are what the
//! evidence checks.

use std::collections::BTreeMap;

use content::{AttackKind, Element};
use effects::{
    Activation, BCardId, CardBlock, CastType, Container, Effect, EffectKind, Op, RawBCard, ServerId, ShellOption, Sign,
    decode,
};
use rules::combat::{Attack, Defence, Fighter, FighterKind, HitContext, Plain, Race, Range, SkillUse};
use rules::stats::{Entry, ProcEntry, StateSet, Target};
use serde::{Deserialize, Serialize};

/// Where an observation comes from, strongest first (plan §4).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Measured in the game.
    Game,
    /// Numbers read from the game in a video.
    Video,
    /// A guide's or a forum's worked numbers.
    Wiki,
    /// The community damage calculator's answer.
    Calculator,
}

impl Source {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Video => "video",
            Self::Wiki => "wiki",
            Self::Calculator => "calculator",
        }
    }
}

/// One evidence file: its source and its observations.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceFile {
    /// Where every observation of the file comes from.
    pub source: Source,
    /// The reference: the video and its time, the guide, the calculator and the date.
    pub reference: String,
    /// The observations.
    #[serde(default, rename = "observation")]
    pub observations: Vec<Observation>,
}

/// One hit and what was seen of it.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// A short name, unique in its file.
    pub name: String,
    /// What it shows, and how its numbers were chosen.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Who hits.
    pub attacker: SideSpec,
    /// Who is hit.
    pub target: SideSpec,
    /// With what.
    pub skill: SkillSpec,
    /// The distance in cells.
    #[serde(default = "default_distance")]
    pub distance: u16,
    /// Which landing was seen.
    #[serde(default)]
    pub rolls: RollSpec,
    /// Calculator only: the form fields beyond those the lab builds from the hit (buffs, shells, fairy).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub form: BTreeMap<String, String>,
    /// Calculator only: which row of its answer this is (0 the plain hit; the next rows its procs).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub row: usize,
    /// What was seen: the least and the most damage.
    pub observed: Observed,
}

const fn default_distance() -> u16 {
    3
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero(value: &usize) -> bool {
    *value == 0
}

/// The least and the most damage seen.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    /// The least.
    pub min: i32,
    /// The most.
    pub max: i32,
}

/// Which landing an observation shows: a crit or not, its procs fired or not. Every damage roll is enumerated.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RollSpec {
    /// A crit.
    #[serde(default)]
    pub crit: bool,
    /// Every proc fired.
    #[serde(default)]
    pub procs: bool,
}

/// Player or monster.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KindSpec {
    /// A player.
    Player,
    /// A monster.
    Monster,
}

/// An element by name.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ElementSpec {
    /// None.
    #[default]
    Neutral,
    /// Fire.
    Fire,
    /// Water.
    Water,
    /// Light.
    Light,
    /// Shadow.
    Shadow,
}

impl ElementSpec {
    const fn element(self) -> Element {
        match self {
            Self::Neutral => Element::Neutral,
            Self::Fire => Element::Fire,
            Self::Water => Element::Water,
            Self::Light => Element::Light,
            Self::Shadow => Element::Shadow,
        }
    }
}

/// An attack kind by name.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttackSpec {
    /// Melee.
    Melee,
    /// Ranged.
    Ranged,
    /// Magic.
    Magic,
}

/// One side of the hit: the numbers the pipeline reads.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SideSpec {
    /// Player or monster.
    pub kind: KindSpec,
    /// A player's class (0 adventurer, 1 swordsman, 2 archer, 3 mage, 4 martial artist): the calculator's form only.
    #[serde(default)]
    pub class: u8,
    /// A monster's vnum: the calculator's form and the reader only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vnum: Option<u32>,
    /// The level.
    pub level: u8,
    /// The attack without the weapon (least, most), with every always-on flat attack.
    #[serde(default)]
    pub own: [i32; 2],
    /// The weapon's own damage (least, most), if one is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon: Option<[i32; 2]>,
    /// The weapon's upgrade (a monster's attack upgrade).
    #[serde(default)]
    pub upgrade: u8,
    /// Hit rate.
    #[serde(default)]
    pub hit: i32,
    /// Crit chance, percent.
    #[serde(default)]
    pub crit_chance: i32,
    /// Crit damage, percent.
    #[serde(default)]
    pub crit_damage: i32,
    /// A monster's race and sub-race.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub race: Option<[u8; 2]>,
    /// A boss.
    #[serde(default)]
    pub boss: bool,
    /// Defence against melee, ranged, magic.
    #[serde(default)]
    pub defence: [i32; 3],
    /// The armour's own defences (default: the defences).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub armour: Option<[i32; 3]>,
    /// The armour's upgrade (a monster's defence upgrade).
    #[serde(default)]
    pub defence_upgrade: u8,
    /// Dodge against melee and ranged.
    #[serde(default)]
    pub dodge: [i32; 2],
    /// Fire, water, light, shadow resistance.
    #[serde(default)]
    pub resistances: [i32; 4],
    /// Its element (a player's fairy).
    #[serde(default)]
    pub element: ElementSpec,
    /// Its element rate.
    #[serde(default)]
    pub element_rate: i32,
    /// Its modifiers, as the client stores them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectSpec>,
    /// A transformed player's specialist bar (rage, ...: D115), read by the `by.<bar>` conditions; none for anyone
    /// else. A transformed attacker's card is in its numbers (its sheet's attack, element and rate) and this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bar: Option<i32>,
}

/// The skill used.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkillSpec {
    /// Its vnum: the calculator's form only (`None`: a basic attack without a skill row).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vnum: Option<u32>,
    /// Its kind of attack.
    pub kind: AttackSpec,
    /// Its element.
    #[serde(default)]
    pub element: ElementSpec,
    /// A basic attack.
    #[serde(default)]
    pub basic: bool,
    /// A combo skill.
    #[serde(default)]
    pub combo: bool,
    /// Its own effects, as the client stores them (container: the skill).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectSpec>,
}

/// A modifier as the client stores it: a BCard slot (`bcard = "8.11"`, its two values, the container's cast type) or
/// a shell line (`shell = "damage_pct"`, its value).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSpec {
    /// The server id `type.sub` + 1 or 2 (`8.11`, `44.22`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bcard: Option<String>,
    /// The first value (its magnitude: the id's sign decides).
    #[serde(default)]
    pub first: i32,
    /// The second value.
    #[serde(default)]
    pub second: i32,
    /// The slot's cast type (a skill's, a worn item's).
    #[serde(default)]
    pub cast: u8,
    /// Where the slot sits on a side: `card` (a running buff, the default), `worn` (an item worn on the weapon
    /// side), `rune`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// A shell option's stable name (`damage_pct`, `vs_animal`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// A shell line's value.
    #[serde(default)]
    pub value: i32,
}

/// What a modifier refers to in the decode table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowRef {
    /// A BCard row.
    BCard(ServerId),
    /// A shell option.
    Shell(ShellOption),
}

/// A server id from its written form `type.sub` + 1 or 2.
pub fn server_id(text: &str) -> Result<ServerId, String> {
    let bad = || format!("`{text}` is not a server id (`type.sub1` or `type.sub2`)");
    let (kind, rest) = text.split_once('.').ok_or_else(bad)?;
    let kind: u8 = kind.parse().map_err(|_| bad())?;
    let (sub, sign) = rest.split_at(rest.len().saturating_sub(1));
    let sub: u8 = sub.parse().map_err(|_| bad())?;
    let sign = match sign {
        "1" => Sign::X1,
        "2" => Sign::X2,
        _ => return Err(bad()),
    };
    let bcard = BCardId::new(kind, sub).ok_or_else(bad)?;
    Ok(ServerId::new(bcard, sign))
}

impl EffectSpec {
    /// The decode table row it reads.
    pub fn row(&self) -> Result<RowRef, String> {
        match (&self.bcard, &self.shell) {
            (Some(id), None) => server_id(id).map(RowRef::BCard),
            (None, Some(name)) => ShellOption::from_name(name)
                .map(RowRef::Shell)
                .ok_or_else(|| format!("`{name}` is not a shell option")),
            _ => Err("an effect is a `bcard` or a `shell`, one of them".to_owned()),
        }
    }

    /// The effects it decodes to, in `default` unless it names its container.
    pub fn decode(&self, default: Container) -> Result<Vec<Effect>, String> {
        match self.row()? {
            RowRef::Shell(option) => Ok(effects::decode::shell::decode(option, self.value)
                .effects()
                .copied()
                .collect()),
            RowRef::BCard(id) => {
                let first = match id.sign() {
                    Sign::X1 => self.first.abs(),
                    Sign::X2 => -self.first.abs(),
                };
                let container = match self.container.as_deref() {
                    None => default,
                    Some("card") => card(),
                    Some("worn") => Container::Worn {
                        cast: CastType::from_code(self.cast),
                        side: effects::WornSide::Attack,
                    },
                    Some("rune") => Container::Rune,
                    Some(other) => return Err(format!("`{other}` is not a container (card, worn, rune)")),
                };
                let container = match container {
                    Container::Skill { .. } => Container::Skill {
                        cast: CastType::from_code(self.cast),
                    },
                    other => other,
                };
                let raw = RawBCard::flat(id.bcard(), first, self.second);
                decode(raw, container)
                    .map(|decoded| decoded.effects().copied().collect())
                    .map_err(|error| format!("{id}: {error:?}"))
            }
        }
    }
}

/// A running buff card's first block.
const fn card() -> Container {
    Container::Card {
        block: CardBlock::Effects,
        interval: 0,
    }
}

/// The plain layers and skill effects an observation's hit borrows.
pub struct Built {
    attacker: Plain,
    target: Plain,
    skill: Vec<Effect>,
}

/// Sorts decoded effects into a plain layer as a sheet would: always-on additions into the totals, conditional ones
/// apart for the pipeline to filter, procs by their trigger, the rest (factors, setters, caps) apart.
fn layer(specs: &[EffectSpec], level: u8) -> Result<Plain, String> {
    let mut plain = Plain::new();
    let level = u16::from(level);
    let mut contribution = 0u16;
    for spec in specs {
        for effect in spec.decode(card())? {
            let entry = |target: Target, value: i32| Entry {
                target,
                value,
                effect,
                contribution,
            };
            match (effect.when, effect.what) {
                (Activation::Trigger(_), EffectKind::Proc { chance, .. }) => plain.procs.push(ProcEntry {
                    effect,
                    chance: chance.resolve(level),
                    amount: effect.args.amount().map_or(0, |value| value.resolve(level)),
                    contribution,
                }),
                (Activation::Passive, EffectKind::Stat { stat, op, value }) => {
                    let value = value.resolve(level);
                    if op == Op::Add && effect.condition == effects::Condition::None {
                        plain = add_stat(plain, stat, value);
                    } else if op == Op::Add {
                        plain.conditional.push(entry(Target::Stat(stat), value));
                    } else {
                        plain.apart.push(entry(Target::Stat(stat), value));
                    }
                }
                (Activation::Passive, EffectKind::Damage { bucket, op, value }) => {
                    let value = value.resolve(level);
                    if op == Op::Add && effect.condition == effects::Condition::None {
                        let total = rules::combat::Layer::bucket(&plain, bucket);
                        plain = plain.bucket(bucket, total.saturating_add(value));
                    } else if op == Op::Add {
                        plain.conditional.push(entry(Target::Bucket(bucket), value));
                    } else {
                        plain.apart.push(entry(Target::Bucket(bucket), value));
                    }
                }
                (_, what) => return Err(format!("the lab does not place {what:?} ({:?})", effect.when)),
            }
            contribution += 1;
        }
    }
    Ok(plain)
}

fn add_stat(plain: Plain, stat: effects::StatId, value: i32) -> Plain {
    let total = rules::combat::Layer::stat(&plain, stat);
    plain.stat(stat, total.saturating_add(value))
}

impl Observation {
    /// The rows of the decode table its modifiers read.
    pub fn rows(&self) -> Result<Vec<RowRef>, String> {
        self.attacker
            .effects
            .iter()
            .chain(&self.target.effects)
            .chain(&self.skill.effects)
            .map(EffectSpec::row)
            .collect()
    }

    /// Decodes its modifiers.
    pub fn build(&self) -> Result<Built, String> {
        let skill = self
            .skill
            .effects
            .iter()
            .map(|spec| {
                spec.decode(Container::Skill {
                    cast: CastType::SelfCast,
                })
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect();
        Ok(Built {
            attacker: layer(&self.attacker.effects, self.attacker.level)?,
            target: layer(&self.target.effects, self.target.level)?,
            skill,
        })
    }

    /// The hit's context, borrowing what [`Observation::build`] decoded.
    #[must_use]
    pub fn context<'a>(&self, built: &'a Built) -> HitContext<'a> {
        HitContext {
            attacker: fighter(&self.attacker, &built.attacker),
            target: fighter(&self.target, &built.target),
            skill: SkillUse {
                skill: self
                    .skill
                    .vnum
                    .and_then(|vnum| u16::try_from(vnum).ok())
                    .map(ids::SkillVnum::new),
                kind: match self.skill.kind {
                    AttackSpec::Melee => AttackKind::Melee,
                    AttackSpec::Ranged => AttackKind::Ranged,
                    AttackSpec::Magic => AttackKind::Magic,
                },
                element: self.skill.element.element(),
                basic: self.skill.basic,
                combo: self.skill.combo,
                secondary: false,
                effects: &built.skill,
            },
            distance: self.distance,
        }
    }
}

fn fighter<'a>(side: &SideSpec, layer: &'a Plain) -> Fighter<'a> {
    let range = |[min, max]: [i32; 2]| Range { min, max };
    Fighter {
        kind: match side.kind {
            KindSpec::Player => FighterKind::Player,
            KindSpec::Monster => FighterKind::Monster,
        },
        level: side.level,
        race: side.race.map(|[race, sub]| Race { race, sub }),
        boss: side.boss,
        element: side.element.element(),
        element_rate: side.element_rate,
        attack: Attack {
            own: range(side.own),
            weapon: side.weapon.map(range),
            upgrade: side.upgrade,
            hit: side.hit,
            crit_chance: side.crit_chance,
            crit_damage: side.crit_damage,
        },
        defence: Defence {
            total: side.defence,
            armour: side.armour.unwrap_or(side.defence),
            upgrade: side.defence_upgrade,
            dodge: side.dodge,
            resistances: side.resistances,
        },
        hp: 1000,
        hp_max: 1000,
        buffs: 0,
        debuffs: 0,
        states: StateSet::default(),
        layers: [Some(layer), None],
        weapon: None,
        bar: side.bar,
    }
}
