//! The `drop` kind: what monsters drop (`drops/monsters/<nn>.toml`, `[[monster]]`, by the monster's vnum in files of
//! 1,000) and what any monster of a map drops (`drops/maps.toml`, `[[drop]]`); `docs/spec/content/format.md` §2,
//! decisions D80 and D100 of `docs/plan/phase-5.md`. Each file writes its chance unit (`chance_in`): a chance is
//! `chance` in `chance_in`. How drops are rolled (rates, the level penalty, gold) is `progression.toml`'s and the
//! rewards system's; this kind holds the lists.

use crate::chunk::HeapBytes;
use crate::digest::Fnv1a;
use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use crate::table::{Definition, Same};
use core::fmt::Write as _;
use effects::Coverage;
use ids::{ItemVnum, MapId, MonsterVnum};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// One drop as written: an item, its chance in the file's `chance_in`, how many.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DropDoc {
    /// The item.
    pub item: u32,
    /// Its chance, in the file's `chance_in` (1 to `chance_in`).
    pub chance: u32,
    /// How many drop at once (at least 1).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub amount: u32,
}

const fn one() -> u32 {
    1
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_one(value: &u32) -> bool {
    *value == 1
}

/// A monster's drop list as written.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MonsterDropsDoc {
    /// The monster's vnum.
    pub id: u32,
    /// Its drops, in the order written.
    #[serde(default)]
    pub drops: Vec<DropDoc>,
}

/// A file of monster drop lists as read: its chance unit and its lists.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonsterDropsFile {
    pub chance_in: u32,
    #[serde(default)]
    pub monster: Vec<toml::Spanned<MonsterDropsDoc>>,
}

/// One drop, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Drop {
    /// The item.
    pub item: ItemVnum,
    /// Its chance, in [`Drop::chance_in`].
    pub chance: u32,
    /// The chance's unit: the chance is `chance / chance_in` (its file's).
    pub chance_in: u32,
    /// How many.
    pub amount: u32,
}

impl Drop {
    /// The drop of a document, or `None` with its problems: a chance of 1 to `chance_in`, an amount of 1 or more. The
    /// item is the whole candidate's check.
    fn check(
        doc: &DropDoc,
        chance_in: u32,
        at: &Location,
        [chance, amount]: [&'static str; 2],
        problems: &mut Vec<Problem>,
    ) -> Option<Self> {
        let before = problems.len();
        if !(1..=chance_in).contains(&doc.chance) {
            let reason = Reason::OutOfRange {
                value: i64::from(doc.chance),
                least: 1,
                most: i64::from(chance_in),
            };
            problems.push(Problem::new(at.field(chance), reason));
        }
        if doc.amount == 0 {
            problems.push(Problem::new(at.field(amount), Reason::Zero));
        }
        (problems.len() == before).then_some(Self {
            item: ItemVnum::new(doc.item),
            chance: doc.chance,
            chance_in,
            amount: doc.amount,
        })
    }
}

/// A monster's drops, checked ([`crate::reload::ContentPart::Drops`]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MonsterDrops {
    /// The monster.
    pub monster: MonsterVnum,
    /// Its drops, in the order written (each rolled on its own).
    pub drops: Box<[Drop]>,
}

impl MonsterDrops {
    /// A list checked alone (the monster and the items are the whole candidate's checks).
    pub fn check(
        doc: &MonsterDropsDoc,
        chance_in: u32,
        location: &Location,
        _coverage: &mut Coverage,
        problems: &mut Vec<Problem>,
    ) -> Option<Self> {
        let before = problems.len();
        let fields = ["drops.chance", "drops.amount"];
        let drops: Vec<Drop> = doc
            .drops
            .iter()
            .filter_map(|drop| Drop::check(drop, chance_in, location, fields, problems))
            .collect();
        (problems.len() == before).then(|| Self {
            monster: MonsterVnum::new(doc.id),
            drops: drops.into(),
        })
    }
}

impl Definition for MonsterDrops {
    type Id = MonsterVnum;

    fn id(&self) -> MonsterVnum {
        self.monster
    }
}

impl Same for MonsterDrops {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

impl HeapBytes for MonsterDrops {
    fn heap_bytes(&self) -> usize {
        size_of_val(&*self.drops)
    }
}

/// A map drop as written: dropped by any monster killed on one of its maps.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MapDropDoc {
    /// Its number, unique in the file (the diff keys on it).
    pub id: u32,
    /// The item.
    pub item: u32,
    /// Its chance, in the file's `chance_in`.
    pub chance: u32,
    /// How many.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub amount: u32,
    /// The maps it drops on.
    pub maps: Vec<u16>,
}

/// `drops/maps.toml` as written: its chance unit and its drops.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MapDropsDoc {
    /// The unit of every chance of the file.
    pub chance_in: u32,
    /// Its drops.
    #[serde(default)]
    pub drop: Vec<MapDropDoc>,
}

/// A map drop, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MapDropDef {
    /// Its number.
    pub id: u32,
    /// The drop.
    pub drop: Drop,
    /// Its maps, sorted, each once.
    pub maps: Box<[MapId]>,
}

/// Every map drop ([`crate::reload::ContentPart::Drops`]), in ID order, and per map the drops it has.
#[derive(Debug, PartialEq, Eq)]
pub struct MapDrops {
    drops: Box<[MapDropDef]>,
    /// Every (map, drop position) pair, sorted.
    by_map: Box<[(MapId, u32)]>,
    digest: u64,
}

impl MapDrops {
    /// Every map drop, in ID order.
    #[must_use]
    pub fn all(&self) -> &[MapDropDef] {
        &self.drops
    }

    /// The drops of a map, in ID order.
    pub fn on(&self, map: MapId) -> impl Iterator<Item = &MapDropDef> + '_ {
        let from = self.by_map.partition_point(|&(at, _)| at < map);
        self.by_map
            .get(from..)
            .unwrap_or_default()
            .iter()
            .take_while(move |&&(at, _)| at == map)
            .filter_map(|&(_, index)| usize::try_from(index).ok().and_then(|index| self.drops.get(index)))
    }

    pub const fn digest(&self) -> u64 {
        self.digest
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.drops)
            + self.drops.iter().map(|drop| size_of_val(&*drop.maps)).sum::<usize>()
            + size_of_val(&*self.by_map)
    }

    /// The document checked alone: a unit above 0, each ID once, each drop's chance and amount, maps listed once
    /// each and at least one. The items and maps are the whole candidate's checks.
    pub fn check(doc: &MapDropsDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        if doc.chance_in == 0 {
            problems.push(Problem::new(location.field("chance_in"), Reason::Zero));
            return None;
        }
        let mut seen = BTreeSet::new();
        let mut drops: Vec<MapDropDef> = Vec::with_capacity(doc.drop.len());
        for entry in &doc.drop {
            if !seen.insert(entry.id) {
                let reason = Reason::Duplicate {
                    kind: ContentKind::Drop,
                    id: entry.id,
                };
                problems.push(Problem::new(location.field("drop.id"), reason));
                continue;
            }
            let doc_drop = DropDoc {
                item: entry.item,
                chance: entry.chance,
                amount: entry.amount,
            };
            let mut maps: Vec<MapId> = entry.maps.iter().copied().map(MapId::new).collect();
            maps.sort_unstable();
            let listed = maps.len();
            maps.dedup();
            if maps.is_empty() || maps.len() != listed {
                problems.push(Problem::new(location.field("drop.maps"), Reason::MapList(entry.id)));
            }
            let fields = ["drop.chance", "drop.amount"];
            if let Some(drop) = Drop::check(&doc_drop, doc.chance_in, location, fields, problems) {
                drops.push(MapDropDef {
                    id: entry.id,
                    drop,
                    maps: maps.into(),
                });
            }
        }
        if problems.len() != before {
            return None;
        }
        drops.sort_by_key(|drop| drop.id);
        let mut by_map: Vec<(MapId, u32)> = Vec::new();
        for (index, drop) in drops.iter().enumerate() {
            let index = u32::try_from(index).unwrap_or(u32::MAX);
            by_map.extend(drop.maps.iter().map(|&map| (map, index)));
        }
        by_map.sort_unstable();
        let digest = map_drops_digest(&drops);
        Some(Self {
            drops: drops.into(),
            by_map: by_map.into(),
            digest,
        })
    }
}

/// The digest of a map drops table: of its drops only, so an absent file and an empty one (the same table) have the
/// same, whether a reload shared one with the other or a fresh load built it.
fn map_drops_digest(drops: &[MapDropDef]) -> u64 {
    let mut digest = Fnv1a::new();
    let _ = write!(digest, "map drops {drops:?}");
    digest.finish()
}

/// No map drop (no `drops/maps.toml`), with the digest an empty file has.
impl Default for MapDrops {
    fn default() -> Self {
        Self {
            drops: Box::default(),
            by_map: Box::default(),
            digest: map_drops_digest(&[]),
        }
    }
}

impl Same for MapDrops {
    fn same(&self, other: &Self) -> bool {
        self.drops == other.drops
    }
}
