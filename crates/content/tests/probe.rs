//! The probe's mutations (`docs/spec/content/reload.md` §3, decision D47): each is accepted by `prepare` and changes
//! exactly its part, on the synthetic content and on the full content.

use crate::support::{grid, synthetic};
use content::probe::{self, Focus, ProbeError};
use content::reload::ContentPart;
use content::{CellPos, Content, Touched};
use ids::{Class, MapId, PortalId};
use std::path::{Path, PathBuf};

/// Every part's mutation applies to `content` and changes that part alone.
fn every_mutation_changes_its_part(content: &Content) -> Focus {
    let focus = probe::focus(content, Class::Adventurer).expect("a focus map");
    let map = content.map(focus.map).unwrap();
    assert!(map.flags().is_base() && content.portals_on(focus.map).len() > 0);
    assert!(
        focus
            .cells()
            .all(|cell| grid(content, focus.map.get()).is_walkable(cell))
    );
    for part in ContentPart::ALL {
        let changes = probe::mutation(part, content, &focus).unwrap_or_else(|error| panic!("{part:?}: {error}"));
        let prepared = content::prepare(content, changes).unwrap_or_else(|refused| panic!("{part:?}: {refused}"));
        let parts: Vec<_> = prepared.diff().parts().collect();
        assert_eq!(parts, [part], "{part:?}: {}", prepared.diff());
    }
    focus
}

#[test]
fn every_mutation_changes_its_part_on_the_synthetic_content() {
    let content = synthetic();
    let focus = every_mutation_changes_its_part(&content);
    // The town: the first base map with a portal; its first free 3×3 square in reading order.
    assert_eq!(focus.map, MapId::new(1));
    assert_eq!(focus.cells().count(), 9);
    assert!(focus.contains(focus.square) && !focus.contains(CellPos::new(focus.square.x + 3, focus.square.y)));

    // The grid: the square blocked on the town's grid (so on its twin's too), the field drawn as client map 6. The
    // version holds no other grid of the field's size (grid 6, which no map uses, is not read): a copy of the field's
    // own grid under the first number with no grid file, no map drawn as it and no map of its own (5 is the twin's),
    // sharing its bytes.
    assert_eq!(
        probe::client_map_swap(&content, &focus),
        Some((MapId::new(2), MapId::new(6)))
    );
    let grid = probe::mutation(ContentPart::MapGrid, &content, &focus).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        grid.get("grids/6.bin").unwrap().unwrap(),
        content.source().file("grids/2.bin").unwrap()
    ));
    let next = content::prepare(&content, grid).unwrap();
    assert_eq!(
        next.diff().maps(ContentPart::MapGrid),
        Touched::Maps(&[1, 2, 5].map(MapId::new))
    );
    let town = crate::support::grid(next.content(), 1);
    assert!(focus.cells().all(|cell| !town.is_walkable(cell)));

    // The portals: the town has two; the first is moved and flipped, the second removed, one added.
    let portals = probe::mutation(ContentPart::Portals, &content, &focus).unwrap();
    let next = content::prepare(&content, portals).unwrap();
    let diff = next.diff().portals();
    assert_eq!(
        (diff.added(), diff.removed(), diff.changed()),
        (
            &[PortalId::new(8)][..],
            &[PortalId::new(2)][..],
            &[PortalId::new(1)][..]
        )
    );
    let (before, after) = (
        content.portal(PortalId::new(1)).unwrap(),
        next.content().portal(PortalId::new(1)).unwrap(),
    );
    assert_ne!(before.cell(), after.cell());
    assert_ne!(before.is_disabled(), after.is_disabled());
    let added = next.content().portal(PortalId::new(8)).unwrap();
    assert!(!focus.contains(added.cell()) && !focus.contains(after.cell()));

    // The attributes: the town's music, and its link with the twin taken out on both sides. On a town without a link,
    // one is made, both ways, with the first base map without a link (the field: the start is the town).
    let (town, twin) = (MapId::new(1), MapId::new(5));
    assert_eq!(probe::link_partner(&content, &focus), Some(twin));
    let attributes = probe::mutation(ContentPart::MapAttributes, &content, &focus).unwrap();
    let apart = content::prepare(&content, attributes).unwrap().into_content();
    assert!(apart.map(town).unwrap().linked().is_none() && apart.map(twin).unwrap().linked().is_none());
    let field = MapId::new(2);
    assert_eq!(probe::link_partner(&apart, &focus), Some(field));
    let linking = probe::mutation(ContentPart::MapAttributes, &apart, &focus).unwrap();
    let linked = content::prepare(&apart, linking).unwrap().into_content();
    assert_eq!(linked.map(town).unwrap().linked(), Some(field));
    assert_eq!(linked.map(field).unwrap().linked(), Some(town));
}

#[test]
fn a_map_with_the_start_or_the_safe_place_cannot_be_removed() {
    let content = synthetic();
    for map in [1, 4] {
        assert!(matches!(
            probe::remove_map(&content, MapId::new(map)),
            Err(ProbeError::NotPossible(_))
        ));
    }
    // The twin: its link from the town goes with it.
    let removed = probe::remove_map(&content, MapId::new(5)).unwrap();
    let next = content::prepare(&content, removed).unwrap();
    assert_eq!(next.diff().map_grid().removed(), [MapId::new(5)]);
    assert_eq!(next.diff().map_attributes().changed(), [MapId::new(1)]);
    assert_eq!(next.content().map(MapId::new(1)).unwrap().linked(), None);
}

/// On the full game data (the repository's `data/`, or the folder `NOSVIBE_FULL_CONTENT` names): the mutations find
/// their place generically.
#[test]
fn every_mutation_changes_its_part_on_the_full_content() {
    let folder = std::env::var_os("NOSVIBE_FULL_CONTENT")
        .filter(|folder| !folder.is_empty())
        .map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"),
            PathBuf::from,
        );
    let content = content::load(&folder).unwrap_or_else(|refused| panic!("{refused}"));
    every_mutation_changes_its_part(&content);
}

/// The probe's item removal takes the item out with what must name an existing item: its tattoo designs and the
/// starting items that give it (`world.toml`), so removing the probe item (a starting weapon) is accepted.
#[test]
fn the_probe_item_can_be_removed() {
    let content = synthetic();
    let item = probe::probe_item(&content).expect("a probe item");
    assert!(
        content
            .world()
            .start_items(Class::Adventurer)
            .any(|start| start.item == item)
    );
    let changes = probe::remove_item(&content, item).unwrap();
    let prepared = content::prepare(&content, changes).unwrap_or_else(|refused| panic!("{refused}"));
    let new = prepared.content();
    assert!(new.item(item).is_none());
    assert!(
        !new.world()
            .start_items(Class::Adventurer)
            .any(|start| start.item == item)
    );
    assert!(new.world().start_items(Class::Adventurer).count() > 0);
    // A tattoo design is removed with its item.
    let design = content.tattoos().designs()[0].item;
    let changes = probe::remove_item(&content, design).unwrap();
    let prepared = content::prepare(&content, changes).unwrap_or_else(|refused| panic!("{refused}"));
    assert!(prepared.content().tattoos().design(design).is_none());
    // The drops of an item go with it: the hat is in monster 1's list and a map drop.
    let hat = ids::ItemVnum::new(20);
    let changes = probe::remove_item(&content, hat).unwrap();
    let prepared = content::prepare(&content, changes).unwrap_or_else(|refused| panic!("{refused}"));
    let new = prepared.content();
    assert!(
        new.drops()
            .iter()
            .all(|list| list.drops.iter().all(|drop| drop.item != hat))
    );
    assert!(new.map_drops().all().iter().all(|drop| drop.drop.item != hat));
    assert_eq!(new.drops().get(ids::MonsterVnum::new(1)).unwrap().drops.len(), 1);
}

/// The server data's mutations (plan phase 5, "Reload"): a placement moved and one removed on the first map
/// with monsters (the town has none: the field), a drop's chance, a level's experience.
#[test]
fn the_server_data_mutations() {
    let content = synthetic();
    let focus = probe::focus(&content, Class::Adventurer).unwrap();
    assert_eq!(probe::probe_spawn_map(&content, &focus), Some(MapId::new(2)));
    let spawns = probe::mutation(ContentPart::Spawns, &content, &focus).unwrap();
    let next = content::prepare(&content, spawns).unwrap();
    let diff = next.diff().spawns();
    assert_eq!(
        (diff.removed(), diff.changed()),
        (&[ids::SpawnId::monster(2)][..], &[ids::SpawnId::monster(1)][..])
    );
    let moved = next.content().spawns().get(ids::SpawnId::monster(1)).unwrap().1;
    assert_eq!(moved.cell, CellPos::new(1, 1));
    let drops = probe::mutation(ContentPart::Drops, &content, &focus).unwrap();
    let next = content::prepare(&content, drops).unwrap();
    assert_eq!(
        next.content().drops().get(ids::MonsterVnum::new(1)).unwrap().drops[0].chance,
        30_001
    );
    let progression = probe::mutation(ContentPart::Progression, &content, &focus).unwrap();
    let next = content::prepare(&content, progression).unwrap();
    assert_eq!(next.content().progression().level_xp(1), Some(101));
    // A map with placements and map drops removed (the field): its placements file goes, it leaves the drops' lists,
    // and a drop of no other map goes with it.
    let removed = probe::remove_map(&content, MapId::new(2)).unwrap();
    let next = content::prepare(&content, removed).unwrap();
    let after = next.content();
    assert!(after.spawns().on(MapId::new(2)).is_none());
    assert_eq!(after.map_drops().all().len(), 1);
    assert_eq!(
        (after.map_drops().all()[0].id, &after.map_drops().all()[0].maps[..]),
        (2, &[MapId::new(4)][..])
    );
}

/// The card mutation keeps a card's duration within its type (`i32`): at the top it goes down.
#[test]
fn the_card_mutation_stays_within_the_duration_type() {
    let content = synthetic();
    let cards = String::from_utf8(content.source().file("cards/00.toml").unwrap().to_vec()).unwrap();
    let mut changes = content::ChangeSet::new();
    changes.write(
        "cards/00.toml",
        cards.replacen("duration = 50", "duration = 2147483647", 1).into_bytes(),
    );
    let top = content::prepare(&content, changes).unwrap().into_content();
    let focus = probe::focus(&top, Class::Adventurer).unwrap();
    let changes = probe::mutation(ContentPart::Cards, &top, &focus).unwrap();
    let prepared = content::prepare(&top, changes).unwrap_or_else(|refused| panic!("{refused}"));
    let card = prepared.content().card(ids::CardId::new(1)).unwrap();
    assert_eq!(card.duration, i32::MAX - 1);
}
