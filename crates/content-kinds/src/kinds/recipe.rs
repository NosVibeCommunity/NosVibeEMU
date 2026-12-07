//! The `recipe` kind: what crafting makes and from what (`recipes.toml`; decision D137 of `docs/plan/phase-7.md`).
//! A recipe makes an amount of an item from materials, at an NPC placement, at every NPC of a vnum, or with a producer
//! item. Server data the client does not hold: converted once from the reference data (D69's rule), then ours.

use crate::kinds::cost::{Material, check_materials};
use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use ids::{ItemVnum, MonsterVnum, SpawnId};
use serde::{Deserialize, Serialize};

/// `recipes.toml` as written.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RecipesDoc {
    /// The recipes.
    #[serde(default)]
    pub recipe: Vec<RecipeDoc>,
}

/// `[[recipe]]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RecipeDoc {
    /// Its number, unique: the source of its item events (`craft <id>`).
    pub id: u32,
    /// The item it makes.
    pub item: u32,
    /// How many, above 0 (1 when absent).
    #[serde(default = "one")]
    pub amount: u16,
    /// The rarity a heroic result takes (0 when absent; the reference's random 0–9 is out of the item range).
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub rarity: i8,
    /// Made at this NPC placement (`[[npc]] id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npc: Option<u32>,
    /// Made at every NPC of this vnum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npc_vnum: Option<u32>,
    /// Made with this producer item (its use opens the list).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub producer_item: Option<u32>,
    /// What it spends.
    pub materials: Vec<Material>,
}

const fn one() -> u16 {
    1
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero_i8(value: &i8) -> bool {
    *value == 0
}

/// Where a recipe is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Producer {
    /// At one NPC placement.
    Npc(SpawnId),
    /// At every NPC of a vnum.
    NpcVnum(MonsterVnum),
    /// With a producer item.
    Item(ItemVnum),
}

/// A recipe, checked.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecipeDef {
    /// Its number.
    pub id: u32,
    /// The item it makes.
    pub item: ItemVnum,
    /// How many.
    pub amount: u16,
    /// The rarity a heroic result takes.
    pub rarity: i8,
    /// Where it is made.
    pub producer: Producer,
    /// What it spends.
    pub materials: Box<[Material]>,
}

/// The recipes of a version ([`crate::reload::ContentPart::Recipes`]), by number, with the index by producer.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Recipes {
    recipes: Box<[RecipeDef]>,
    /// (producer, recipe position), sorted.
    by_producer: Box<[(Producer, u32)]>,
}

impl Recipes {
    /// A recipe.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&RecipeDef> {
        self.recipes
            .binary_search_by_key(&id, |recipe| recipe.id)
            .ok()
            .and_then(|at| self.recipes.get(at))
    }

    /// Every recipe, by number.
    #[must_use]
    pub fn all(&self) -> &[RecipeDef] {
        &self.recipes
    }

    /// The recipes of a producer, by number.
    pub fn of(&self, producer: Producer) -> impl Iterator<Item = &RecipeDef> {
        let from = self.by_producer.partition_point(|&(of, _)| of < producer);
        self.by_producer[from..]
            .iter()
            .take_while(move |&&(of, _)| of == producer)
            .filter_map(|&(_, at)| self.recipes.get(usize::try_from(at).ok()?))
    }

    /// The recipe of a producer that makes an item (the first by number).
    #[must_use]
    pub fn making(&self, producer: Producer, item: ItemVnum) -> Option<&RecipeDef> {
        self.of(producer).find(|recipe| recipe.item == item)
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.recipes)
            + size_of_val(&*self.by_producer)
            + self
                .recipes
                .iter()
                .map(|recipe| size_of_val(&*recipe.materials))
                .sum::<usize>()
    }

    /// The document checked: each number once; one producer each; an amount above 0; a material at least, each
    /// amount above 0 and each item once. The items and placements are the whole candidate's checks.
    pub fn check(doc: &RecipesDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut recipes = Vec::with_capacity(doc.recipe.len());
        for recipe in &doc.recipe {
            let producers = [
                recipe.npc.map(|npc| Producer::Npc(SpawnId::npc(npc))),
                recipe.npc_vnum.map(|vnum| Producer::NpcVnum(MonsterVnum::new(vnum))),
                recipe.producer_item.map(|item| Producer::Item(ItemVnum::new(item))),
            ];
            let mut given = producers.into_iter().flatten();
            let (Some(producer), None) = (given.next(), given.next()) else {
                problems.push(Problem::new(location.field("recipe.npc"), Reason::Missing));
                continue;
            };
            if recipe.amount == 0 {
                problems.push(Problem::new(location.field("recipe.amount"), Reason::Zero));
            }
            // A rarity the items take (council P7A N12): -2 to 8.
            if ids::Rarity::new(recipe.rarity).is_none() {
                let reason = Reason::OutOfRange {
                    value: i64::from(recipe.rarity),
                    least: i64::from(ids::Rarity::MIN.get()),
                    most: i64::from(ids::Rarity::MAX.get()),
                };
                problems.push(Problem::new(location.field("recipe.rarity"), reason));
            }
            if recipe.materials.is_empty() {
                problems.push(Problem::new(location.field("recipe.materials"), Reason::Missing));
            }
            check_materials(&recipe.materials, &location.field("recipe.materials"), problems);
            recipes.push(RecipeDef {
                id: recipe.id,
                item: ItemVnum::new(recipe.item),
                amount: recipe.amount,
                rarity: recipe.rarity,
                producer,
                materials: recipe.materials.as_slice().into(),
            });
        }
        recipes.sort_by_key(|recipe| recipe.id);
        for pair in recipes.windows(2) {
            if let [a, b] = pair
                && a.id == b.id
            {
                let reason = Reason::Duplicate {
                    kind: ContentKind::Recipe,
                    id: a.id,
                };
                problems.push(Problem::new(location.field("recipe.id"), reason));
            }
        }
        let mut by_producer: Vec<(Producer, u32)> = (0u32..)
            .zip(&recipes)
            .map(|(at, recipe)| (recipe.producer, at))
            .collect();
        by_producer.sort_unstable();
        (problems.len() == before).then(|| Self {
            recipes: recipes.into(),
            by_producer: by_producer.into(),
        })
    }
}
