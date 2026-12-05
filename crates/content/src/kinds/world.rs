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
            .finish_non_exhaustive()
    }
}

impl crate::table::Same for WorldSettings {
    fn same(&self, other: &Self) -> bool {
        self.same_but_base_speed(other) && self.base_speed == other.base_speed
    }
}

/// The world settings but the base speeds ([`crate::reload::ContentPart::WorldSettings`]), as a view gives them
/// ([`crate::View::world`]): two compare equal when those settings are, whatever the base speeds, and its debug text
/// shows nothing else. Borrowed from the version for one step.
#[derive(Clone, Copy)]
pub struct WorldSettingsRef<'c>(&'c WorldSettings);

impl<'c> WorldSettingsRef<'c> {
    pub(crate) const fn new(world: &'c WorldSettings) -> Self {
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
pub(crate) struct AllSettings<'a>(pub(crate) &'a WorldSettings);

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
            .finish()
    }
}

impl WorldSettings {
    /// The settings of a checked document.
    pub(crate) fn new(doc: &WorldDoc) -> Self {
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

    /// A class's speed before items and buffs; above zero. Readers outside the crate reach it through a view
    /// ([`crate::View::base_speed`]), which needs the base speeds declared.
    #[must_use]
    pub(crate) fn base_speed(&self, class: Class) -> u8 {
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
    pub(crate) fn same_but_base_speed(&self, other: &Self) -> bool {
        self.start == other.start
            && self.start_items == other.start_items
            && self.safe == other.safe
            && self.walk == other.walk
            && self.portal_cooldown_ms == other.portal_cooldown_ms
            && self.portal_reach == other.portal_reach
            && self.map_idle_seconds == other.map_idle_seconds
            && self.save_interval_seconds == other.save_interval_seconds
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
