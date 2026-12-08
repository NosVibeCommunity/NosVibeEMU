//! The `world` kind: one document of settings for the whole world (`world.toml`).
//!
//! Every value is required in the file, so nothing tunable hides in code; `docs/spec/content/format.md` gives the
//! reference server's value of each as the default to write.

use crate::grid::CellPos;
use crate::kinds::names::Name;
use ids::{Class, ItemVnum, MapId};
use serde::{Deserialize, Serialize};

/// The world settings document as written.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorldDoc {
    /// `[start]`: where new characters appear.
    pub start: StartDoc,
    /// `[safe]`: where players go when their map is lost.
    pub safe: PlaceDoc,
    /// `[base_speed]`: the speed of each class before items and buffs.
    pub base_speed: BaseSpeedDoc,
    /// `[walk]`: how far a walk may be from where the server expects the player.
    pub walk: WalkDoc,
    /// `[portals]`: taking portals.
    pub portals: PortalRulesDoc,
    /// `[maps]`: map instances.
    pub maps: MapsDoc,
    /// `[saves]`: periodic saves.
    pub saves: SavesDoc,
    /// `[economy]`: NPC reach, the gold limit, the shop tax and prices, durable answers (format 5,
    /// `docs/plan/phase-7.md` D132, D136, D140, D141).
    pub economy: EconomyDoc,
    /// `[[respawn]]`: where the dead of some maps revive, and how (`docs/spec/combat/death.md` §2); the dead of a map
    /// none lists revive at the start point.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub respawn: Vec<RespawnDoc>,
    /// `[[full_potion]]`: the potions that fill a pool instead of healing a number (council P7A N8; the client's item
    /// data has no field for it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub full_potion: Vec<FullPotion>,
    /// `[[chat_links]]`: the maps whose map chat reaches another map, in a colour (format 6, D160 of
    /// `docs/plan/phase-8.md`; the chat references hard-code NosVille 1 → Cylloan 228 in colour 30, and back in 31).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chat_links: Vec<ChatLink>,
}

/// `[[chat_links]]`: map chat said on `from` is also heard on `to`, as `say 1 <id> <color> <text>`: `{ from = 1, to =
/// 228, color = 30 }`. One way: the way back is its own row.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChatLink {
    /// The map the line is said on.
    pub from: u16,
    /// The map that also hears it.
    pub to: u16,
    /// The `say` colour its players see it in (the client's `ChatColor` code).
    pub color: u8,
}

/// `[[full_potion]]`: a potion that fills the HP, the MP or both to their maxima (`{ item = 1244, hp = true, mp = true
/// }`), besides any `heal` of its own.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FullPotion {
    /// The item.
    pub item: u32,
    /// Whether it fills the HP.
    #[serde(default)]
    pub hp: bool,
    /// Whether it fills the MP.
    #[serde(default)]
    pub mp: bool,
}

/// `[[respawn]]`: the save point of the maps it lists.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RespawnDoc {
    /// The maps whose dead revive here.
    pub maps: Vec<u16>,
    /// The map revived on.
    pub map: u16,
    /// Its column.
    pub x: u16,
    /// Its row.
    pub y: u16,
    /// How far from the cell, on each axis, a revived player may stand.
    #[serde(default)]
    pub radius: u8,
    /// Whether the dead of these maps are offered the revival dialog; without it they revive here after the dialog's
    /// delay.
    #[serde(default = "yes")]
    pub ask: bool,
    /// The HP and MP a player revived here gets, in percent of its maxima; 0 for 1 of each.
    #[serde(default)]
    pub percent: u8,
}

const fn yes() -> bool {
    true
}

/// `[start.skills]`: the skills new characters of each class start with (D89), by skill number.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StartSkillsDoc {
    /// An adventurer's.
    #[serde(default)]
    pub adventurer: Vec<u16>,
    /// A swordsman's.
    #[serde(default)]
    pub swordsman: Vec<u16>,
    /// An archer's.
    #[serde(default)]
    pub archer: Vec<u16>,
    /// A mage's.
    #[serde(default)]
    pub mage: Vec<u16>,
    /// A martial artist's.
    #[serde(default)]
    pub martial_artist: Vec<u16>,
}

impl StartSkillsDoc {
    /// A class's list.
    #[must_use]
    pub fn of(&self, class: Class) -> &[u16] {
        match class {
            Class::Adventurer => &self.adventurer,
            Class::Swordsman => &self.swordsman,
            Class::Archer => &self.archer,
            Class::Mage => &self.mage,
            Class::MartialArtist => &self.martial_artist,
        }
    }
}

/// A save point: where the dead of the maps it is listed for revive, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Respawn {
    /// The map and cell revived on.
    pub place: Place,
    /// How far from the cell, on each axis.
    pub radius: u8,
    /// Whether the revival dialog is offered.
    pub ask: bool,
    /// The HP and MP given, in percent of the maxima; 0 for 1 of each.
    pub percent: u8,
}

/// `[start]`.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StartDoc {
    /// The map.
    pub map: u16,
    /// The column of the centre.
    pub x: u16,
    /// The row of the centre.
    pub y: u16,
    /// How far from the centre, in cells on each axis, a new character may appear.
    pub radius: u8,
    /// `[[start.items]]`: what new characters get, per class (decision D77); none when absent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<StartItemDoc>,
    /// `[start.skills]`: the skills new characters get, per class; none when absent.
    #[serde(default)]
    pub skills: StartSkillsDoc,
}

/// `[[start.items]]`: an item a new character of a class gets.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StartItemDoc {
    /// The class whose new characters get it.
    pub class: Name<Class>,
    /// The item.
    pub item: u32,
    /// How many; 1 when absent.
    #[serde(default = "one")]
    pub amount: u16,
    /// Worn from the start (in its slot), else in its pocket.
    #[serde(default)]
    pub worn: bool,
}

const fn one() -> u16 {
    1
}

/// A map and a cell (`[safe]`).
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlaceDoc {
    /// The map.
    pub map: u16,
    /// The column.
    pub x: u16,
    /// The row.
    pub y: u16,
}

/// `[base_speed]`, one value per class.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BaseSpeedDoc {
    /// Adventurers.
    pub adventurer: u8,
    /// Swordsmen.
    pub swordsman: u8,
    /// Archers.
    pub archer: u8,
    /// Mages.
    pub mage: u8,
    /// Martial artists.
    pub martial_artist: u8,
}

/// `[walk]`: a walk is accepted when its target is at most `base_distance + speed × distance_per_10_speed / 10` cells
/// from the expected position (plus `vehicle_margin` on a vehicle).
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WalkDoc {
    /// Cells always allowed.
    pub base_distance: u16,
    /// Cells allowed per 10 points of speed.
    pub distance_per_10_speed: u16,
    /// Cells added on a vehicle.
    pub vehicle_margin: u16,
    /// How long one cell takes at speed 1, in milliseconds: a walk of `d` cells at speed `s` lasts
    /// `d × cell_ms_at_speed_1 / s`.
    pub cell_ms_at_speed_1: u32,
}

/// `[portals]`.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PortalRulesDoc {
    /// How long after a map change a portal may be taken again, in milliseconds.
    pub cooldown_ms: u32,
    /// How far from a portal, in cells on each axis, a player may take it.
    pub reach: u8,
}

/// `[maps]`.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MapsDoc {
    /// How long a map instance stays after its last player left, in seconds.
    pub idle_seconds: u32,
}

/// `[saves]`.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SavesDoc {
    /// How often a player in the world is saved, in seconds.
    pub interval_seconds: u32,
}

/// `[economy]`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EconomyDoc {
    /// How far from an NPC a player may talk to it, use its shop or its windows: octile distance in cells, truncated
    /// (reference server: 5, its NPC shop's buy check; D132).
    pub npc_reach: u8,
    /// The most gold a character holds (reference server: 1,000,000,000; D136, D140).
    pub max_gold: u64,
    /// A sale's unit price is the item's price divided by this, at least 1 (reference server: 20; D136).
    pub sell_divisor: u32,
    /// How long after a failed durable save it is sent again, in milliseconds (D141: 10,000).
    pub durable_retry_ms: u32,
    /// The shop tax by dignity (D136): the first row whose `dignity` the character's is at or below sets the percent
    /// of the price paid; none, 100 %.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tax: Vec<TaxDoc>,
}

/// A row of `[[economy.tax]]`: `{ dignity = -200, percent = 110 }`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TaxDoc {
    /// Applies at this dignity and below.
    pub dignity: i32,
    /// The percent of the price paid (above 100 a tax).
    pub percent: u16,
}

/// The economy settings, checked ([`EconomyDoc`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Economy {
    /// NPC reach in cells.
    pub npc_reach: u8,
    /// The gold limit.
    pub max_gold: u64,
    /// The sale divisor, above 0.
    pub sell_divisor: u32,
    /// The durable save retry, in milliseconds, above 0.
    pub durable_retry_ms: u32,
    /// The tax rows, by falling dignity.
    tax: Box<[TaxDoc]>,
}

impl Economy {
    /// The settings of a checked document (tax rows sorted by falling dignity).
    #[must_use]
    pub fn new(doc: &EconomyDoc) -> Self {
        let mut tax = doc.tax.clone();
        tax.sort_by_key(|row| core::cmp::Reverse(row.dignity));
        Self {
            npc_reach: doc.npc_reach,
            max_gold: doc.max_gold,
            sell_divisor: doc.sell_divisor,
            durable_retry_ms: doc.durable_retry_ms,
            tax: tax.into(),
        }
    }

    /// The percent of the price a character of `dignity` pays: the lowest row at or above its dignity, else 100.
    #[must_use]
    pub fn tax_percent(&self, dignity: i32) -> u16 {
        self.tax
            .iter()
            .rev()
            .find(|row| dignity <= row.dignity)
            .map_or(100, |row| row.percent)
    }

    /// The tax rows, by falling dignity.
    #[must_use]
    pub fn tax(&self) -> &[TaxDoc] {
        &self.tax
    }
}

/// Where new characters appear: a centre cell and a radius around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartPoint {
    /// The map.
    pub map: MapId,
    /// The centre, walkable.
    pub cell: CellPos,
    /// How far from the centre, in cells on each axis.
    pub radius: u8,
}

/// An item a new character of a class gets (decision D77).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartItem {
    /// The class.
    pub class: Class,
    /// The item.
    pub item: ItemVnum,
    /// How many, at least 1 and at most the item's stack.
    pub amount: u16,
    /// Worn from the start: a worn item, one per slot and class.
    pub worn: bool,
}

/// A map and a walkable cell of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The map.
    pub map: MapId,
    /// The cell, walkable.
    pub cell: CellPos,
}

/// The walk tolerances (see [`WalkDoc`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkRules {
    /// Cells always allowed.
    pub base_distance: u16,
    /// Cells allowed per 10 points of speed.
    pub distance_per_10_speed: u16,
    /// Cells added on a vehicle.
    pub vehicle_margin: u16,
    /// How long one cell takes at speed 1, in milliseconds; above zero.
    pub cell_ms_at_speed_1: u32,
}

/// The world settings. Not `Clone`: readers borrow them from the version.
///
/// Two parts of the content (`docs/spec/content/reload.md` §2): the base speeds
/// ([`crate::reload::ContentPart::BaseSpeed`]) and every other setting
/// ([`crate::reload::ContentPart::WorldSettings`]). Compared whole inside the crate only: a reader outside compares the
/// part a view gives it ([`WorldSettingsRef`]).
pub struct WorldSettings {
    start: StartPoint,
    start_items: Box<[StartItem]>,
    safe: Place,
    base_speed: BaseSpeedDoc,
    walk: WalkRules,
    portal_cooldown_ms: u32,
    portal_reach: u8,
    map_idle_seconds: u32,
    save_interval_seconds: u32,
    start_skills: Box<[(Class, ids::SkillVnum)]>,
    respawns: Box<[(MapId, Respawn)]>,
    economy: Economy,
    full_potions: Box<[FullPotion]>,
    /// The chat links, sorted by the map they start from.
    chat_links: Box<[ChatLink]>,
}

impl core::fmt::Debug for WorldSettings {
    /// Every setting but the base speeds: those are another part, read through a view that declares it.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("WorldSettings")
            .field("start", &self.start)
            .field("start_items", &self.start_items)
            .field("safe", &self.safe)
            .field("walk", &self.walk)
            .field("portal_cooldown_ms", &self.portal_cooldown_ms)
            .field("portal_reach", &self.portal_reach)
            .field("map_idle_seconds", &self.map_idle_seconds)
            .field("save_interval_seconds", &self.save_interval_seconds)
            .field("start_skills", &self.start_skills)
            .field("respawns", &self.respawns)
            .field("economy", &self.economy)
            .field("full_potions", &self.full_potions)
            .field("chat_links", &self.chat_links)
            .finish_non_exhaustive()
    }
}

impl crate::table::Same for WorldSettings {
    fn same(&self, other: &Self) -> bool {
        self.same_but_base_speed(other) && self.base_speed == other.base_speed
    }
}

/// The world settings but the base speeds ([`crate::reload::ContentPart::WorldSettings`]), as a view gives them
/// (`content::View::world`): two compare equal when those settings are, whatever the base speeds, and its debug text
/// shows nothing else. Borrowed from the version for one step.
#[derive(Clone, Copy)]
pub struct WorldSettingsRef<'c>(&'c WorldSettings);

impl<'c> WorldSettingsRef<'c> {
    pub const fn new(world: &'c WorldSettings) -> Self {
        Self(world)
    }

    /// Where new characters appear.
    #[must_use]
    pub const fn start(self) -> StartPoint {
        self.0.start
    }

    /// What new characters of a class get, in the file's order.
    pub fn start_items(self, class: Class) -> impl Iterator<Item = StartItem> + 'c {
        self.0.start_items(class)
    }

    /// Where players go when their map is lost (a removed map, a map instance that failed).
    #[must_use]
    pub const fn safe(self) -> Place {
        self.0.safe
    }

    /// The walk tolerances.
    #[must_use]
    pub const fn walk(self) -> WalkRules {
        self.0.walk
    }

    /// How long after a map change a portal may be taken again, in milliseconds.
    #[must_use]
    pub const fn portal_cooldown_ms(self) -> u32 {
        self.0.portal_cooldown_ms
    }

    /// How far from a portal, in cells on each axis, a player may take it.
    #[must_use]
    pub const fn portal_reach(self) -> u8 {
        self.0.portal_reach
    }

    /// How long a map instance stays after its last player left, in seconds.
    #[must_use]
    pub const fn map_idle_seconds(self) -> u32 {
        self.0.map_idle_seconds
    }

    /// How often a player in the world is saved, in seconds; above zero.
    #[must_use]
    pub const fn save_interval_seconds(self) -> u32 {
        self.0.save_interval_seconds
    }

    /// The skills new characters of a class start with, in the file's order.
    pub fn start_skills(self, class: Class) -> impl Iterator<Item = ids::SkillVnum> + 'c {
        self.0.start_skills(class)
    }

    /// The save point of `map`'s dead ([`WorldSettings::respawn`]).
    #[must_use]
    pub fn respawn(self, map: MapId) -> Respawn {
        self.0.respawn(map)
    }

    /// The economy settings (`[economy]`).
    #[must_use]
    pub const fn economy(self) -> &'c Economy {
        &self.0.economy
    }

    /// The pools a potion fills ([`WorldSettings::full_potion`]).
    #[must_use]
    pub fn full_potion(self, item: ItemVnum) -> Option<FullPotion> {
        self.0.full_potion(item)
    }

    /// The maps map chat on `map` reaches, with their colour ([`WorldSettings::chat_links`]).
    pub fn chat_links(self, map: MapId) -> impl Iterator<Item = (MapId, u8)> + 'c {
        self.0.chat_links(map)
    }
}

impl PartialEq for WorldSettingsRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_but_base_speed(other.0)
    }
}

impl Eq for WorldSettingsRef<'_> {}

impl core::fmt::Debug for WorldSettingsRef<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The settings' own debug text leaves the base speeds out.
        self.0.fmt(f)
    }
}

/// Every world setting, the base speeds included, as text: what the world settings' digest hashes.
pub struct AllSettings<'a>(pub &'a WorldSettings);

impl core::fmt::Debug for AllSettings<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let world = self.0;
        f.debug_struct("WorldSettings")
            .field("start", &world.start)
            .field("start_items", &world.start_items)
            .field("safe", &world.safe)
            .field("base_speed", &world.base_speed)
            .field("walk", &world.walk)
            .field("portal_cooldown_ms", &world.portal_cooldown_ms)
            .field("portal_reach", &world.portal_reach)
            .field("map_idle_seconds", &world.map_idle_seconds)
            .field("save_interval_seconds", &world.save_interval_seconds)
            .field("start_skills", &world.start_skills)
            .field("respawns", &world.respawns)
            .field("economy", &world.economy)
            .field("full_potions", &world.full_potions)
            .field("chat_links", &world.chat_links)
            .finish()
    }
}

impl WorldSettings {
    /// The settings of a checked document.
    pub fn new(doc: &WorldDoc) -> Self {
        let speed = &doc.base_speed;
        Self {
            start: StartPoint {
                map: MapId::new(doc.start.map),
                cell: CellPos::new(doc.start.x, doc.start.y),
                radius: doc.start.radius,
            },
            start_items: doc
                .start
                .items
                .iter()
                .map(|item| StartItem {
                    class: item.class.0,
                    item: ItemVnum::new(item.item),
                    amount: item.amount,
                    worn: item.worn,
                })
                .collect(),
            safe: Place {
                map: MapId::new(doc.safe.map),
                cell: CellPos::new(doc.safe.x, doc.safe.y),
            },
            base_speed: BaseSpeedDoc {
                adventurer: speed.adventurer,
                swordsman: speed.swordsman,
                archer: speed.archer,
                mage: speed.mage,
                martial_artist: speed.martial_artist,
            },
            walk: WalkRules {
                base_distance: doc.walk.base_distance,
                distance_per_10_speed: doc.walk.distance_per_10_speed,
                vehicle_margin: doc.walk.vehicle_margin,
                cell_ms_at_speed_1: doc.walk.cell_ms_at_speed_1,
            },
            portal_cooldown_ms: doc.portals.cooldown_ms,
            portal_reach: doc.portals.reach,
            map_idle_seconds: doc.maps.idle_seconds,
            save_interval_seconds: doc.saves.interval_seconds,
            start_skills: [
                Class::Adventurer,
                Class::Swordsman,
                Class::Archer,
                Class::Mage,
                Class::MartialArtist,
            ]
            .iter()
            .flat_map(|&class| {
                doc.start
                    .skills
                    .of(class)
                    .iter()
                    .map(move |&skill| (class, ids::SkillVnum::new(skill)))
            })
            .collect(),
            respawns: {
                let mut respawns: Vec<(MapId, Respawn)> = doc
                    .respawn
                    .iter()
                    .flat_map(|respawn| {
                        let point = Respawn {
                            place: Place {
                                map: MapId::new(respawn.map),
                                cell: CellPos::new(respawn.x, respawn.y),
                            },
                            radius: respawn.radius,
                            ask: respawn.ask,
                            percent: respawn.percent,
                        };
                        respawn.maps.iter().map(move |&map| (MapId::new(map), point))
                    })
                    .collect();
                // A map listed twice is refused by the check; the first listed wins here.
                respawns.sort_by_key(|(map, _)| *map);
                respawns.dedup_by_key(|(map, _)| *map);
                respawns.into()
            },
            economy: Economy::new(&doc.economy),
            full_potions: {
                let mut full: Vec<FullPotion> = doc.full_potion.clone();
                full.sort_by_key(|potion| potion.item);
                full.into()
            },
            chat_links: {
                let mut links = doc.chat_links.clone();
                links.sort_by_key(|link| (link.from, link.to));
                links.into()
            },
        }
    }

    /// Where new characters appear.
    #[must_use]
    pub const fn start(&self) -> StartPoint {
        self.start
    }

    /// Where players go when their map is lost (a removed map, a map instance that failed).
    #[must_use]
    pub const fn safe(&self) -> Place {
        self.safe
    }

    /// What new characters of a class get, in the file's order.
    pub fn start_items(&self, class: Class) -> impl Iterator<Item = StartItem> + '_ {
        self.start_items.iter().copied().filter(move |item| item.class == class)
    }

    /// The skills new characters of a class start with, in the file's order.
    pub fn start_skills(&self, class: Class) -> impl Iterator<Item = ids::SkillVnum> + '_ {
        self.start_skills
            .iter()
            .filter(move |(of, _)| *of == class)
            .map(|(_, skill)| *skill)
    }

    /// The save point of `map`'s dead: the one a `[[respawn]]` lists it in, else the start point with the dialog and 1
    /// HP and MP.
    #[must_use]
    pub fn respawn(&self, map: MapId) -> Respawn {
        let listed = self
            .respawns
            .binary_search_by_key(&map, |(of, _)| *of)
            .ok()
            .and_then(|at| self.respawns.get(at));
        match listed {
            Some((_, respawn)) => *respawn,
            None => Respawn {
                place: Place {
                    map: self.start.map,
                    cell: self.start.cell,
                },
                radius: self.start.radius,
                ask: true,
                percent: 0,
            },
        }
    }

    /// A class's speed before items and buffs; above zero. Readers outside the crate reach it through a view
    /// (`content::View::base_speed`), which needs the base speeds declared.
    #[must_use]
    pub fn base_speed(&self, class: Class) -> u8 {
        let speed = &self.base_speed;
        match class {
            Class::Adventurer => speed.adventurer,
            Class::Swordsman => speed.swordsman,
            Class::Archer => speed.archer,
            Class::Mage => speed.mage,
            Class::MartialArtist => speed.martial_artist,
        }
    }

    /// Whether every setting but the base speeds is the same.
    pub fn same_but_base_speed(&self, other: &Self) -> bool {
        self.start == other.start
            && self.start_items == other.start_items
            && self.safe == other.safe
            && self.walk == other.walk
            && self.portal_cooldown_ms == other.portal_cooldown_ms
            && self.portal_reach == other.portal_reach
            && self.map_idle_seconds == other.map_idle_seconds
            && self.save_interval_seconds == other.save_interval_seconds
            && self.start_skills == other.start_skills
            && self.respawns == other.respawns
            && self.economy == other.economy
            && self.full_potions == other.full_potions
            && self.chat_links == other.chat_links
    }

    /// The pools a potion fills to their maxima (`[[full_potion]]`), if it is one.
    #[must_use]
    pub fn full_potion(&self, item: ItemVnum) -> Option<FullPotion> {
        self.full_potions
            .binary_search_by_key(&item.get(), |potion| potion.item)
            .ok()
            .and_then(|at| self.full_potions.get(at).copied())
    }

    /// The maps map chat on `map` reaches besides itself, with the colour their players see it in
    /// (`[[chat_links]]`), by map.
    pub fn chat_links(&self, map: MapId) -> impl Iterator<Item = (MapId, u8)> + '_ {
        let start = self.chat_links.partition_point(|link| link.from < map.get());
        self.chat_links
            .get(start..)
            .unwrap_or_default()
            .iter()
            .take_while(move |link| link.from == map.get())
            .map(|link| (MapId::new(link.to), link.color))
    }

    /// The economy settings (`[economy]`).
    #[must_use]
    pub const fn economy(&self) -> &Economy {
        &self.economy
    }

    /// The walk tolerances.
    #[must_use]
    pub const fn walk(&self) -> WalkRules {
        self.walk
    }

    /// How long after a map change a portal may be taken again, in milliseconds.
    #[must_use]
    pub const fn portal_cooldown_ms(&self) -> u32 {
        self.portal_cooldown_ms
    }

    /// How far from a portal, in cells on each axis, a player may take it.
    #[must_use]
    pub const fn portal_reach(&self) -> u8 {
        self.portal_reach
    }

    /// How long a map instance stays after its last player left, in seconds.
    #[must_use]
    pub const fn map_idle_seconds(&self) -> u32 {
        self.map_idle_seconds
    }

    /// How often a player in the world is saved, in seconds; above zero.
    #[must_use]
    pub const fn save_interval_seconds(&self) -> u32 {
        self.save_interval_seconds
    }
}
