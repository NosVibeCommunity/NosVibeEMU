//! [`Diff`]: what changed between two versions, per part, with the maps each part touches
//! (`docs/spec/content/reload.md` §2). Made by [`crate::prepare`] from the comparison of the tables; it is the dry run's
//! content section, `importer diff`'s output and the reconcilers' input.

use crate::kinds::map::MapDef;
use crate::kinds::portal::PortalDef;
use crate::kinds::world::WorldSettings;
use crate::reload::ContentPart;
use crate::table::{Definition, Table};
use crate::version::Content;
use core::fmt;
use ids::{Class, MapId, PortalId};
use std::sync::Arc;

/// Every class, in code order.
const CLASSES: [Class; 5] = [
    Class::Adventurer,
    Class::Swordsman,
    Class::Archer,
    Class::Mage,
    Class::MartialArtist,
];

/// The IDs a part added, removed and changed, each list in ID order.
#[derive(Debug, PartialEq, Eq)]
pub struct Changes<I> {
    added: Box<[I]>,
    removed: Box<[I]>,
    changed: Box<[I]>,
}

impl<I> Changes<I> {
    fn none() -> Self {
        Self {
            added: Box::new([]),
            removed: Box::new([]),
            changed: Box::new([]),
        }
    }

    /// The IDs only the new version defines.
    #[must_use]
    pub fn added(&self) -> &[I] {
        &self.added
    }

    /// The IDs only the old version defines.
    #[must_use]
    pub fn removed(&self) -> &[I] {
        &self.removed
    }

    /// The IDs both versions define, differently.
    #[must_use]
    pub fn changed(&self) -> &[I] {
        &self.changed
    }

    /// How many IDs, all lists together.
    #[must_use]
    pub fn len(&self) -> usize {
        self.added.len() + self.removed.len() + self.changed.len()
    }

    /// Whether nothing was added, removed or changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The maps a part's change touches: the live instances a reconciler of the part has work on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touched<'d> {
    /// None: the part did not change.
    None,
    /// Every map (a world setting).
    All,
    /// These maps, in ID order.
    Maps(&'d [MapId]),
}

/// What changed between two versions, per part (`docs/spec/content/reload.md` §2):
///
/// | Part | Changed when | Maps touched |
/// |---|---|---|
/// | `MapGrid` | a map is added or removed; its client map changes; its grid's cells change | those maps |
/// | `MapAttributes` | a map's name, music, flags or linked map change | those maps |
/// | `Portals` | a portal is added, removed or changes | the maps it stands on, before and after |
/// | `WorldSettings` | any world setting but the base speeds | all |
/// | `BaseSpeed` | a class's base speed | all |
#[derive(Debug, PartialEq, Eq)]
pub struct Diff {
    map_grid: Changes<MapId>,
    map_attributes: Changes<MapId>,
    portals: Changes<PortalId>,
    world_settings: bool,
    base_speed: Box<[Class]>,
    /// The maps `map_grid` names, in ID order.
    grid_maps: Box<[MapId]>,
    /// The maps the portals of `portals` stand on, before and after, in ID order.
    portal_maps: Box<[MapId]>,
}

impl Diff {
    /// What changed from `old` to `new`. Tables `new` shares with `old` are not compared.
    #[must_use]
    pub fn between(old: &Content, new: &Content) -> Self {
        Self::of(
            Some((old.maps_arc(), old.portals_arc(), old.world_arc())),
            (new.maps_arc(), new.portals_arc(), new.world_arc()),
        )
    }

    /// The diff of two sets of tables; no old tables means everything was added.
    pub(crate) fn of(old: Option<Tables<'_>>, new: Tables<'_>) -> Self {
        let (new_maps, new_portals, new_world) = new;
        let (no_maps, no_portals) = (Table::empty(), Table::empty());
        let (maps, portals, world) = match old {
            Some((old_maps, old_portals, old_world)) => (
                (!Arc::ptr_eq(old_maps, new_maps)).then_some(&**old_maps),
                (!Arc::ptr_eq(old_portals, new_portals)).then_some(&**old_portals),
                (!Arc::ptr_eq(old_world, new_world)).then_some(Some(&**old_world)),
            ),
            None => (Some(&no_maps), Some(&no_portals), Some(None)),
        };
        let (map_grid, map_attributes) =
            maps.map_or_else(|| (Changes::none(), Changes::none()), |old| map_changes(old, new_maps));
        let (portals, portal_maps) = portals.map_or_else(
            || (Changes::none(), Box::default()),
            |old| portal_changes(old, new_portals),
        );
        let (world_settings, base_speed) = match world {
            None => (false, Box::default()),
            Some(None) => (true, CLASSES.into()),
            Some(Some(old)) => (
                !old.same_but_base_speed(new_world),
                CLASSES
                    .into_iter()
                    .filter(|&class| old.base_speed(class) != new_world.base_speed(class))
                    .collect(),
            ),
        };
        let grid_maps = sorted(
            map_grid
                .added
                .iter()
                .chain(&map_grid.removed)
                .chain(&map_grid.changed)
                .copied(),
        );
        Self {
            map_grid,
            map_attributes,
            portals,
            world_settings,
            base_speed,
            grid_maps,
            portal_maps,
        }
    }

    /// Whether no part changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        ContentPart::ALL.into_iter().all(|part| !self.changed(part))
    }

    /// Whether a part changed.
    #[must_use]
    pub fn changed(&self, part: ContentPart) -> bool {
        match part {
            ContentPart::MapGrid => !self.map_grid.is_empty(),
            ContentPart::MapAttributes => !self.map_attributes.is_empty(),
            ContentPart::Portals => !self.portals.is_empty(),
            ContentPart::WorldSettings => self.world_settings,
            ContentPart::BaseSpeed => !self.base_speed.is_empty(),
        }
    }

    /// The parts that changed, in [`ContentPart::ALL`] order.
    pub fn parts(&self) -> impl Iterator<Item = ContentPart> + '_ {
        ContentPart::ALL.into_iter().filter(|&part| self.changed(part))
    }

    /// The maps a part's change touches.
    #[must_use]
    pub fn maps(&self, part: ContentPart) -> Touched<'_> {
        if !self.changed(part) {
            return Touched::None;
        }
        match part {
            ContentPart::MapGrid => Touched::Maps(&self.grid_maps),
            ContentPart::MapAttributes => Touched::Maps(&self.map_attributes.changed),
            ContentPart::Portals => Touched::Maps(&self.portal_maps),
            ContentPart::WorldSettings | ContentPart::BaseSpeed => Touched::All,
        }
    }

    /// The maps whose grid part changed: added, removed, or another client map or other cells.
    #[must_use]
    pub const fn map_grid(&self) -> &Changes<MapId> {
        &self.map_grid
    }

    /// The maps whose attributes changed (only maps both versions define: an added or removed map is a grid change).
    #[must_use]
    pub const fn map_attributes(&self) -> &Changes<MapId> {
        &self.map_attributes
    }

    /// The portals added, removed and changed.
    #[must_use]
    pub const fn portals(&self) -> &Changes<PortalId> {
        &self.portals
    }

    /// Whether a world setting other than the base speeds changed.
    #[must_use]
    pub const fn world_settings(&self) -> bool {
        self.world_settings
    }

    /// The classes whose base speed changed, in code order.
    #[must_use]
    pub fn base_speed(&self) -> &[Class] {
        &self.base_speed
    }
}

/// The tables a diff compares.
pub(crate) type Tables<'a> = (
    &'a Arc<Table<MapDef>>,
    &'a Arc<Table<PortalDef>>,
    &'a Arc<WorldSettings>,
);

/// Calls `each` with every ID of either table and its definitions, in ID order.
fn join<'a, D: Definition>(
    old: &'a Table<D>,
    new: &'a Table<D>,
    mut each: impl FnMut(D::Id, Option<&'a D>, Option<&'a D>),
) {
    let (mut old, mut new) = (old.iter().peekable(), new.iter().peekable());
    loop {
        match (old.peek(), new.peek()) {
            (None, None) => return,
            (Some(a), Some(b)) if a.id() == b.id() => {
                each(a.id(), Some(a), Some(b));
                old.next();
                new.next();
            }
            (Some(a), b) if b.is_none_or(|b| a.id() < b.id()) => {
                each(a.id(), Some(a), None);
                old.next();
            }
            (_, Some(b)) => {
                each(b.id(), None, Some(b));
                new.next();
            }
            (Some(_), None) => return,
        }
    }
}

/// The grid and attribute changes of two map tables.
fn map_changes(old: &Table<MapDef>, new: &Table<MapDef>) -> (Changes<MapId>, Changes<MapId>) {
    let (mut added, mut removed, mut grid, mut attributes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    join(old, new, |id, old, new| match (old, new) {
        (None, Some(_)) => added.push(id),
        (Some(_), None) => removed.push(id),
        (Some(old), Some(new)) => {
            if !old.same_grid(new) {
                grid.push(id);
            }
            if !old.same_attributes(new) {
                attributes.push(id);
            }
        }
        (None, None) => {}
    });
    (
        Changes {
            added: added.into(),
            removed: removed.into(),
            changed: grid.into(),
        },
        Changes {
            changed: attributes.into(),
            ..Changes::none()
        },
    )
}

/// The changes of two portal tables, and the maps they stand on before and after.
fn portal_changes(old: &Table<PortalDef>, new: &Table<PortalDef>) -> (Changes<PortalId>, Box<[MapId]>) {
    let (mut added, mut removed, mut changed, mut maps) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    join(old, new, |id, old, new| match (old, new) {
        (None, Some(new)) => {
            added.push(id);
            maps.push(new.map());
        }
        (Some(old), None) => {
            removed.push(id);
            maps.push(old.map());
        }
        (Some(old), Some(new)) if old != new => {
            changed.push(id);
            maps.extend([old.map(), new.map()]);
        }
        _ => {}
    });
    let changes = Changes {
        added: added.into(),
        removed: removed.into(),
        changed: changed.into(),
    };
    (changes, sorted(maps.into_iter()))
}

/// The maps, sorted, each once.
fn sorted(maps: impl Iterator<Item = MapId>) -> Box<[MapId]> {
    let mut maps: Vec<MapId> = maps.collect();
    maps.sort_unstable();
    maps.dedup();
    maps.into()
}

/// The most IDs a list shows; the rest are counted.
const SHOWN: usize = 20;

/// A list of IDs: `none`, or the first [`SHOWN`] and how many more.
struct Ids<'a, I>(&'a [I]);

impl<I: fmt::Display> fmt::Display for Ids<'_, I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("none");
        }
        for (index, id) in self.0.iter().take(SHOWN).enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{id}")?;
        }
        if self.0.len() > SHOWN {
            write!(f, " and {} more", self.0.len() - SHOWN)?;
        }
        Ok(())
    }
}

/// One line per changed part, `no change` when none did:
///
/// ```text
/// map grid: added 12; removed none; changed 1, 5
/// map attributes: changed 3
/// portals: added 475; removed 9; changed none; on maps 1, 2
/// world settings: changed
/// base speed: Adventurer, Mage
/// ```
impl fmt::Display for Diff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut lines = 0;
        let mut line = |f: &mut fmt::Formatter<'_>| {
            lines += 1;
            if lines > 1 { f.write_str("\n") } else { Ok(()) }
        };
        if !self.map_grid.is_empty() {
            line(f)?;
            let grid = &self.map_grid;
            write!(
                f,
                "map grid: added {}; removed {}; changed {}",
                Ids(&grid.added),
                Ids(&grid.removed),
                Ids(&grid.changed)
            )?;
        }
        if !self.map_attributes.is_empty() {
            line(f)?;
            write!(f, "map attributes: changed {}", Ids(&self.map_attributes.changed))?;
        }
        if !self.portals.is_empty() {
            line(f)?;
            let portals = &self.portals;
            write!(
                f,
                "portals: added {}; removed {}; changed {}; on maps {}",
                Ids(&portals.added),
                Ids(&portals.removed),
                Ids(&portals.changed),
                Ids(&self.portal_maps)
            )?;
        }
        if self.world_settings {
            line(f)?;
            f.write_str("world settings: changed")?;
        }
        if !self.base_speed.is_empty() {
            line(f)?;
            f.write_str("base speed: ")?;
            for (index, class) in self.base_speed.iter().enumerate() {
                if index > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{class:?}")?;
            }
        }
        if lines == 0 {
            f.write_str("no change")?;
        }
        Ok(())
    }
}
