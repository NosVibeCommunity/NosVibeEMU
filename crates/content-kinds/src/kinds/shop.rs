//! The `shop` kind: what NPCs sell (`shops/<map>.toml`, one file per map, keyed by the NPC placement like
//! `spawns/`; decisions D135 and D136 of `docs/plan/phase-7.md`). An item shop lists items by tab, a skill shop
//! skills by tab. Server data the client does not hold: converted once from the reference data (D69's rule), then
//! ours. Each file is checked alone when it is read; the placements, items and skills it names are checked with the
//! whole candidate.

use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use ids::{ItemVnum, MapId, SkillVnum, SpawnId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The lowest and highest rarity a shop row may give (the item rarities, −2 to 8).
pub const SHOP_RARITY: [i8; 2] = [-2, 8];

/// A file of shops as written: the shops of one map's NPCs.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShopFileDoc {
    /// The shops.
    #[serde(default)]
    pub shop: Vec<ShopDoc>,
}

/// `[[shop]]`: the shop of one NPC placement.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShopDoc {
    /// The NPC placement's number (`spawns/<map>.toml` `[[npc]] id`, of this file's map).
    pub npc: u32,
    /// The shop's name, shown on its sign.
    pub name: String,
    /// The menu kind the client opens (`shop 2 <id> 1 <menu> …`; 1 a skill shop in the reference data).
    #[serde(default)]
    pub menu: u8,
    /// The sign's look (the client's `shoptype.dat`).
    #[serde(default)]
    pub sign: u8,
    /// Its tabs, each items or skills; every tab of a shop is of one kind.
    #[serde(default)]
    pub tab: Vec<ShopTabDoc>,
}

/// `[[shop.tab]]`: a tab of a shop.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShopTabDoc {
    /// The tab's number (`shopping <tab>`; for skills, 0 all classes, else the class tab).
    #[serde(default)]
    pub tab: u8,
    /// The items it sells, in listing order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ShopItemDoc>,
    /// The skills it teaches, in listing order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<u16>,
}

/// An item row: `{ item = 1, rarity = 1, upgrade = 2, price = 500 }`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShopItemDoc {
    /// The item.
    pub item: u32,
    /// The rarity it is sold with.
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub rarity: i8,
    /// The upgrade it is sold with.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub upgrade: u8,
    /// The design it is sold with.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub design: u8,
    /// Its price, when it is not the item's own (`price`; in reputation for an item priced in reputation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<u64>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero_i8(value: &i8) -> bool {
    *value == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero_u8(value: &u8) -> bool {
    *value == 0
}

/// An item a shop sells, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShopItem {
    /// Its tab.
    pub tab: u8,
    /// Its slot in the listing (`n_inv` and `buy`): rows are numbered across the shop's tabs in file order
    /// (reference server's shop loader).
    pub slot: u16,
    /// The item.
    pub item: ItemVnum,
    /// The rarity it is sold with.
    pub rarity: i8,
    /// The upgrade it is sold with.
    pub upgrade: u8,
    /// The design it is sold with.
    pub design: u8,
    /// Its price when not the item's own.
    pub price: Option<u64>,
}

/// A skill a shop teaches, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShopSkill {
    /// Its tab.
    pub tab: u8,
    /// Its position in its tab (reference server: numbered per tab).
    pub slot: u16,
    /// The skill.
    pub skill: SkillVnum,
}

/// A shop, checked: an item shop or a skill shop.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShopDef {
    /// The NPC placement.
    pub npc: SpawnId,
    /// The name on its sign.
    pub name: Box<str>,
    /// The menu kind.
    pub menu: u8,
    /// The sign's look.
    pub sign: u8,
    /// Its items, by slot (empty for a skill shop).
    pub items: Box<[ShopItem]>,
    /// Its skills, by tab and slot (empty for an item shop).
    pub skills: Box<[ShopSkill]>,
}

impl ShopDef {
    /// Whether it teaches skills (else it sells items).
    #[must_use]
    pub fn is_skill_shop(&self) -> bool {
        !self.skills.is_empty()
    }

    /// The items of a tab, by slot.
    pub fn items_on(&self, tab: u8) -> impl Iterator<Item = &ShopItem> {
        self.items.iter().filter(move |row| row.tab == tab)
    }

    /// The item row at a listing slot.
    #[must_use]
    pub fn item_at(&self, slot: u16) -> Option<&ShopItem> {
        self.items
            .binary_search_by_key(&slot, |row| row.slot)
            .ok()
            .and_then(|at| self.items.get(at))
    }

    /// The skills of a tab, by slot.
    pub fn skills_on(&self, tab: u8) -> impl Iterator<Item = &ShopSkill> {
        self.skills.iter().filter(move |row| row.tab == tab)
    }

    /// The row teaching a skill, if the shop teaches it.
    #[must_use]
    pub fn skill(&self, skill: SkillVnum) -> Option<&ShopSkill> {
        self.skills.iter().find(|row| row.skill == skill)
    }

    /// Whether the shop has the tab.
    #[must_use]
    pub fn has_tab(&self, tab: u8) -> bool {
        self.items.iter().any(|row| row.tab == tab) || self.skills.iter().any(|row| row.tab == tab)
    }

    fn heap_bytes(&self) -> usize {
        self.name.len() + size_of_val(&*self.items) + size_of_val(&*self.skills)
    }
}

/// The shops of one map: one file, checked alone.
#[derive(Debug, PartialEq, Eq)]
pub struct MapShops {
    /// The file.
    pub path: Arc<str>,
    map: MapId,
    /// By NPC placement.
    shops: Box<[ShopDef]>,
}

impl MapShops {
    /// The map.
    #[must_use]
    pub const fn map(&self) -> MapId {
        self.map
    }

    /// Its shops, by NPC placement.
    #[must_use]
    pub fn shops(&self) -> &[ShopDef] {
        &self.shops
    }

    /// The shop of an NPC placement of this map.
    #[must_use]
    pub fn get(&self, npc: SpawnId) -> Option<&ShopDef> {
        self.shops
            .binary_search_by_key(&npc, |shop| shop.npc)
            .ok()
            .and_then(|at| self.shops.get(at))
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.path.len() + size_of_val(&*self.shops) + self.shops.iter().map(ShopDef::heap_bytes).sum::<usize>()
    }

    /// A file checked alone: each placement once; each tab once, of items or of skills, every tab of a shop of one
    /// kind, a shop with a row; rarities within [`SHOP_RARITY`]; a price above 0.
    pub fn read(path: &str, map: MapId, doc: &ShopFileDoc, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let location = Location::file(path);
        let mut seen = BTreeSet::new();
        let mut shops = Vec::with_capacity(doc.shop.len());
        for shop in &doc.shop {
            if !seen.insert(shop.npc) {
                let reason = Reason::Duplicate {
                    kind: ContentKind::Shop,
                    id: shop.npc,
                };
                problems.push(Problem::new(location.field("shop.npc"), reason));
                continue;
            }
            if let Some(shop) = read_shop(shop, &location, problems) {
                shops.push(shop);
            }
        }
        shops.sort_by_key(|shop| shop.npc);
        (problems.len() == before).then(|| Self {
            path: Arc::from(path),
            map,
            shops: shops.into(),
        })
    }
}

fn read_shop(shop: &ShopDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<ShopDef> {
    let before = problems.len();
    let mut tabs = BTreeSet::new();
    let (mut items, mut skills) = (Vec::new(), Vec::new());
    for tab in &shop.tab {
        if !tabs.insert(tab.tab) {
            problems.push(Problem::new(
                location.field("shop.tab.tab"),
                Reason::DuplicateName(format!("tab {} of npc {}", tab.tab, shop.npc)),
            ));
        }
        if tab.items.is_empty() == tab.skills.is_empty() {
            problems.push(Problem::new(location.field("shop.tab"), Reason::Missing));
            continue;
        }
        for row in &tab.items {
            if !(SHOP_RARITY[0]..=SHOP_RARITY[1]).contains(&row.rarity) {
                problems.push(Problem::new(
                    location.field("shop.tab.items.rarity"),
                    Reason::OutOfRange {
                        value: i64::from(row.rarity),
                        least: i64::from(SHOP_RARITY[0]),
                        most: i64::from(SHOP_RARITY[1]),
                    },
                ));
            }
            if row.price == Some(0) {
                problems.push(Problem::new(location.field("shop.tab.items.price"), Reason::Zero));
            }
            items.push(ShopItem {
                tab: tab.tab,
                slot: u16::try_from(items.len()).unwrap_or(u16::MAX),
                item: ItemVnum::new(row.item),
                rarity: row.rarity,
                upgrade: row.upgrade,
                design: row.design,
                price: row.price,
            });
        }
        for (slot, &skill) in (0u16..).zip(&tab.skills) {
            skills.push(ShopSkill {
                tab: tab.tab,
                slot,
                skill: SkillVnum::new(skill),
            });
        }
    }
    if items.is_empty() && skills.is_empty() {
        problems.push(Problem::new(location.field("shop.tab"), Reason::Missing));
    }
    if !items.is_empty() && !skills.is_empty() {
        problems.push(Problem::new(
            location.field("shop.tab"),
            Reason::DuplicateName(format!("items and skills in the shop of npc {}", shop.npc)),
        ));
    }
    skills.sort_by_key(|row| (row.tab, row.slot));
    (problems.len() == before).then(|| ShopDef {
        npc: SpawnId::npc(shop.npc),
        name: shop.name.as_str().into(),
        menu: shop.menu,
        sign: shop.sign,
        items: items.into(),
        skills: skills.into(),
    })
}

/// The shops of a version ([`crate::reload::ContentPart::Shops`]): every map's file, by map.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Shops {
    files: Box<[Arc<MapShops>]>,
    /// (NPC placement, file position), sorted.
    by_npc: Box<[(SpawnId, u32)]>,
}

impl Shops {
    /// The shops of the files read (one per map; a map read twice keeps the first).
    #[must_use]
    pub fn new(mut files: Vec<Arc<MapShops>>) -> Self {
        files.sort_by_key(|file| file.map);
        files.dedup_by_key(|file| file.map);
        let mut by_npc: Vec<(SpawnId, u32)> = (0u32..)
            .zip(&files)
            .flat_map(|(at, file)| file.shops.iter().map(move |shop| (shop.npc, at)))
            .collect();
        by_npc.sort_unstable();
        Self {
            files: files.into(),
            by_npc: by_npc.into(),
        }
    }

    /// The shop of an NPC placement, with its map.
    #[must_use]
    pub fn get(&self, npc: SpawnId) -> Option<(MapId, &ShopDef)> {
        let at = self.by_npc.binary_search_by_key(&npc, |&(of, _)| of).ok()?;
        let &(_, file) = self.by_npc.get(at)?;
        let file = self.files.get(usize::try_from(file).ok()?)?;
        Some((file.map, file.get(npc)?))
    }

    /// The shops of a map.
    #[must_use]
    pub fn on(&self, map: MapId) -> Option<&MapShops> {
        self.files
            .binary_search_by_key(&map, |file| file.map)
            .ok()
            .and_then(|at| self.files.get(at))
            .map(|file| &**file)
    }

    /// Every map's file, by map.
    #[must_use]
    pub fn files(&self) -> &[Arc<MapShops>] {
        &self.files
    }

    /// Every shop with its map, by map then placement.
    pub fn iter(&self) -> impl Iterator<Item = (MapId, &ShopDef)> {
        self.files
            .iter()
            .flat_map(|file| file.shops.iter().map(|shop| (file.map, shop)))
    }

    /// How many shops.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_npc.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_npc.is_empty()
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.files)
            + size_of_val(&*self.by_npc)
            + self
                .files
                .iter()
                .map(|file| size_of::<MapShops>() + file.heap_bytes())
                .sum::<usize>()
    }
}
