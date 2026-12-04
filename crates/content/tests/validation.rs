//! What a content version refuses (`docs/spec/content/format.md`, "Validation"), through the builder: the same
//! checks run on a directory.

use crate::support::{ROOM, base_map, base_speed, client_map, grid, portal, reasons, two_rooms};
use content::reload::ContentKind;
use content::{CellPos, ContentBuilder, ContentVersion, Destination, Grid, MapDoc, MapFlag, Reason, testing};
use ids::{Class, MapId, PortalId, PortalType};

#[test]
fn valid_content_has_every_definition_by_its_id() {
    let content = two_rooms()
        .portal(portal(7, (1, 4, 1), 2, Some((1, 2))))
        .portal(portal(3, (2, 1, 2), 1, None))
        .version(ContentVersion::new(5))
        .build()
        .unwrap();
    assert_eq!(content.version(), ContentVersion::new(5));
    let ids: Vec<MapId> = content.maps().iter().map(content::MapDef::id).collect();
    assert_eq!(ids, [MapId::new(1), MapId::new(2)]);
    let map = content.map(MapId::new(2)).unwrap();
    assert_eq!(
        (client_map(&content, 2), map.name_id(), map.music()),
        (MapId::new(2), 102, 2)
    );
    assert!(!map.flags().is_base());
    let seven = content.portals().get(PortalId::new(7)).unwrap();
    assert_eq!(
        (seven.map(), seven.cell(), seven.kind()),
        (MapId::new(1), CellPos::new(4, 1), PortalType::MAP)
    );
    assert_eq!(
        seven.destination(),
        Destination::Cell {
            map: MapId::new(2),
            cell: CellPos::new(1, 2)
        }
    );
    let three = content.portals().get(PortalId::new(3)).unwrap();
    assert_eq!(three.destination(), Destination::Random { map: MapId::new(1) });
    assert!(content.portals().get(PortalId::new(4)).is_none());
}

#[test]
fn maps_of_one_client_map_share_one_grid() {
    let mut copy = MapDoc::new(3, 103, 3);
    copy.client_map = Some(1);
    copy.flags = vec![MapFlag::Base, MapFlag::Base];
    let content = two_rooms().map(copy).build().unwrap();
    let (one, two, three) = (
        content.map(MapId::new(1)).unwrap(),
        content.map(MapId::new(2)).unwrap(),
        content.map(MapId::new(3)).unwrap(),
    );
    assert_eq!(client_map(&content, three.id().get()), MapId::new(1));
    assert!(three.flags().is_base());
    let shared = |a: &content::MapDef, b: &content::MapDef| {
        std::ptr::eq(grid(&content, a.id().get()), grid(&content, b.id().get()))
    };
    assert!(shared(three, one));
    // Equal bytes, but another client map: not shared.
    assert!(!shared(two, one));
    assert_eq!(content.grid_bytes(), 2 * 24);
}

#[test]
fn a_portals_map_lists_its_portals_in_id_order() {
    let content = two_rooms()
        .portal(portal(9, (2, 1, 1), 1, None))
        .portal(portal(5, (1, 4, 1), 2, None))
        .portal(portal(2, (2, 4, 2), 1, None))
        .portal(portal(1, (1, 1, 2), 2, None))
        .build()
        .unwrap();
    let on = |map| {
        content
            .portals_on(MapId::new(map))
            .map(|p| p.id().get())
            .collect::<Vec<_>>()
    };
    assert_eq!(on(1), [1, 5]);
    assert_eq!(on(2), [2, 9]);
    assert_eq!(on(3), Vec::<u32>::new());
    assert_eq!(on(0), Vec::<u32>::new());
    assert_eq!(content.portals().len(), 4);
}

#[test]
fn an_id_given_twice_is_refused_at_the_second() {
    let refused = two_rooms()
        .map(MapDoc::new(2, 999, 9))
        .portal(portal(1, (1, 1, 1), 2, None))
        .portal(portal(1, (2, 1, 1), 1, None))
        .build()
        .unwrap_err();
    assert_eq!(
        reasons(&refused),
        [
            Reason::Duplicate {
                kind: ContentKind::Map,
                id: 2
            },
            Reason::Duplicate {
                kind: ContentKind::Portal,
                id: 1
            },
        ]
    );
    // The builder writes every map to one file, an entry each: the third entry is the duplicate.
    let location = &refused.problems()[0].location;
    assert_eq!(
        (location.file.to_str(), location.field),
        (Some(content::BUILDER_MAPS), Some("id"))
    );
    let lines: Vec<usize> = refused.problems().iter().filter_map(|p| p.location.line).collect();
    assert_eq!(lines.len(), 2, "every entry has its line");
}

#[test]
fn a_map_needs_the_grid_of_its_client_map() {
    let mut elsewhere = MapDoc::new(3, 103, 3);
    elsewhere.client_map = Some(40);
    let refused = two_rooms()
        .map(MapDoc::new(30, 130, 1))
        .map(elsewhere)
        .build()
        .unwrap_err();
    let fields: Vec<_> = refused
        .problems()
        .iter()
        .map(|p| (p.location.field, p.reason.clone()))
        .collect();
    assert_eq!(
        fields,
        [
            (Some("id"), Reason::MissingGrid(MapId::new(30))),
            (Some("client_map"), Reason::MissingGrid(MapId::new(40))),
        ]
    );
}

/// Plan, phase 2, "Map data and content": portal maps exist and both cells are walkable.
#[test]
fn a_portal_stands_on_and_leads_to_walkable_cells_of_known_maps() {
    let refused = two_rooms()
        // From an unknown map; to an unknown map.
        .portal(portal(1, (9, 1, 1), 8, None))
        // From a wall; to the pillar.
        .portal(portal(2, (1, 0, 0), 2, Some((3, 2))))
        // From outside the grid; to outside the grid.
        .portal(portal(3, (1, 6, 1), 2, Some((1, 4))))
        .build()
        .unwrap_err();
    let fields: Vec<_> = refused
        .problems()
        .iter()
        .map(|p| (p.location.field, p.reason.clone()))
        .collect();
    let (one, two) = (MapId::new(1), MapId::new(2));
    assert_eq!(
        fields,
        [
            (Some("map"), Reason::UnknownMap(MapId::new(9))),
            (Some("to_map"), Reason::UnknownMap(MapId::new(8))),
            (
                Some("x"),
                Reason::NotWalkable {
                    map: one,
                    cell: CellPos::new(0, 0)
                }
            ),
            (
                Some("to_x"),
                Reason::NotWalkable {
                    map: two,
                    cell: CellPos::new(3, 2)
                }
            ),
            (
                Some("x"),
                Reason::OutsideGrid {
                    map: one,
                    cell: CellPos::new(6, 1)
                }
            ),
            (
                Some("to_x"),
                Reason::OutsideGrid {
                    map: two,
                    cell: CellPos::new(1, 4)
                }
            ),
        ]
    );
}

/// Reference server, portal trigger: a destination is a fixed cell or random (`-1, -1`); one coordinate alone is
/// neither.
#[test]
fn a_destination_has_both_coordinates_or_neither() {
    let mut half = portal(1, (1, 1, 1), 2, None);
    half.to_x = Some(1);
    let mut other_half = portal(2, (1, 1, 1), 2, None);
    other_half.to_y = Some(1);
    let refused = two_rooms().portal(half).portal(other_half).build().unwrap_err();
    let fields: Vec<_> = refused
        .problems()
        .iter()
        .map(|p| (p.location.field, p.reason.clone()))
        .collect();
    assert_eq!(
        fields,
        [
            (Some("to_y"), Reason::HalfDestination),
            (Some("to_x"), Reason::HalfDestination)
        ]
    );
}

/// Plan, phase 2, "Map data and content": the start point and the safe cell are walkable; speeds and periods that
/// divide or repeat are above zero.
#[test]
fn the_world_settings_point_at_walkable_cells_and_hold_no_zero_period() {
    let mut world = testing::world_doc(1, (3, 2));
    world.safe.map = 7;
    world.base_speed.mage = 0;
    world.walk.cell_ms_at_speed_1 = 0;
    world.saves.interval_seconds = 0;
    // Zero is a valid idle time (instances dropped at once) and a valid cooldown.
    world.maps.idle_seconds = 0;
    world.portals.cooldown_ms = 0;
    let refused = ContentBuilder::new(world)
        .grid(1, Grid::from_text(ROOM).unwrap())
        .map(base_map(1, 1, 1))
        .build()
        .unwrap_err();
    let fields: Vec<_> = refused
        .problems()
        .iter()
        .map(|p| (p.location.field, p.reason.clone()))
        .collect();
    assert_eq!(
        fields,
        [
            (
                Some("start.x"),
                Reason::NotWalkable {
                    map: MapId::new(1),
                    cell: CellPos::new(3, 2)
                }
            ),
            (Some("safe.map"), Reason::UnknownMap(MapId::new(7))),
            (Some("base_speed.mage"), Reason::Zero),
            (Some("walk.cell_ms_at_speed_1"), Reason::Zero),
            (Some("saves.interval_seconds"), Reason::Zero),
        ]
    );
}

/// Positions are saved only on base maps (`docs/spec/world/saves.md`): a start or a safe place elsewhere would lose
/// every character put there.
#[test]
fn the_start_and_the_safe_place_are_on_base_maps() {
    let mut world = testing::world_doc(2, (1, 1));
    world.safe.map = 1;
    let refused = ContentBuilder::new(world)
        .grid(1, Grid::from_text(ROOM).unwrap())
        .grid(2, Grid::from_text(ROOM).unwrap())
        .map(base_map(1, 101, 1))
        .map(MapDoc::new(2, 102, 2))
        .build()
        .unwrap_err();
    let fields: Vec<_> = refused
        .problems()
        .iter()
        .map(|p| (p.location.field, p.reason.clone()))
        .collect();
    assert_eq!(fields, [(Some("start.map"), Reason::NotBase(MapId::new(2)))]);
    assert!(refused.to_string().contains("map 2 is not a base map"));

    let mut world = testing::world_doc(1, (1, 1));
    world.safe.map = 2;
    let refused = ContentBuilder::new(world)
        .grid(1, Grid::from_text(ROOM).unwrap())
        .grid(2, Grid::from_text(ROOM).unwrap())
        .map(base_map(1, 101, 1))
        .map(MapDoc::new(2, 102, 2))
        .build()
        .unwrap_err();
    assert_eq!(reasons(&refused), [Reason::NotBase(MapId::new(2))]);
}

/// Linked maps (`format.md`, `[[map]]`; owner, 2026-12-04): each names the other, both exist and are base maps.
#[test]
fn a_link_between_maps_is_mutual_between_two_base_maps() {
    let linked = |id: u16, to: Option<u16>, base: bool| MapDoc {
        linked: to,
        flags: if base { vec![MapFlag::Base] } else { Vec::new() },
        ..MapDoc::new(id, 100 + u32::from(id), 1)
    };
    let build = |maps: [MapDoc; 3]| {
        let mut builder = ContentBuilder::new(testing::world_doc(1, (1, 1)));
        for map in maps {
            builder = builder.grid(map.id, Grid::from_text(ROOM).unwrap()).map(map);
        }
        builder.build()
    };
    let content = build([
        linked(1, Some(2), true),
        linked(2, Some(1), true),
        linked(3, None, true),
    ])
    .unwrap();
    let map = |id| content.map(MapId::new(id)).unwrap().linked();
    assert_eq!(
        (map(1), map(2), map(3)),
        (Some(MapId::new(2)), Some(MapId::new(1)), None)
    );

    for (maps, expected) in [
        (
            [linked(1, Some(2), true), linked(2, None, true), linked(3, None, true)],
            vec![Reason::LinkNotMutual {
                map: MapId::new(1),
                linked: MapId::new(2),
            }],
        ),
        (
            [
                linked(1, Some(2), true),
                linked(2, Some(3), true),
                linked(3, Some(2), true),
            ],
            vec![Reason::LinkNotMutual {
                map: MapId::new(1),
                linked: MapId::new(2),
            }],
        ),
        (
            [linked(1, Some(1), true), linked(2, None, true), linked(3, None, true)],
            vec![Reason::LinkedToItself],
        ),
        (
            [linked(1, Some(9), true), linked(2, None, true), linked(3, None, true)],
            vec![Reason::UnknownMap(MapId::new(9))],
        ),
        (
            [
                linked(1, Some(2), true),
                linked(2, Some(1), false),
                linked(3, None, true),
            ],
            vec![Reason::LinkedNotBase(MapId::new(2))],
        ),
    ] {
        let refused = build(maps).unwrap_err();
        assert_eq!(reasons(&refused), expected, "{refused}");
        assert!(
            refused.problems().iter().all(|p| p.location.field == Some("linked")),
            "{refused}"
        );
    }
}

/// The digest changes with a link.
#[test]
fn a_link_changes_the_digest() {
    let build = |linked: bool| {
        let map = |id: u16, to: u16| MapDoc {
            linked: linked.then_some(to),
            ..base_map(id, 100 + u32::from(id), 1)
        };
        ContentBuilder::new(testing::world_doc(1, (1, 1)))
            .grid(1, Grid::from_text(ROOM).unwrap())
            .grid(2, Grid::from_text(ROOM).unwrap())
            .map(map(1, 2))
            .map(map(2, 1))
            .build()
            .unwrap()
    };
    assert_ne!(build(true).digest(), build(false).digest());
}

/// Source: reference server, battle entity algorithms, speed by class.
#[test]
fn each_class_has_its_base_speed() {
    let content = two_rooms().build().unwrap();
    let world = content.world();
    let speeds = [
        (Class::Adventurer, 14),
        (Class::Swordsman, 14),
        (Class::Archer, 15),
        (Class::Mage, 13),
        (Class::MartialArtist, 14),
    ];
    for (class, speed) in speeds {
        assert_eq!(base_speed(&content, class), speed, "{class:?}");
    }
    assert_eq!(world.start().cell, CellPos::new(1, 1));
    assert_eq!(world.safe().map, MapId::new(1));
    assert_eq!(world.walk().cell_ms_at_speed_1, 2500);
    assert_eq!((world.portal_cooldown_ms(), world.portal_reach()), (2000, 1));
    assert_eq!((world.map_idle_seconds(), world.save_interval_seconds()), (300, 300));
}

#[test]
fn a_refusal_lists_every_problem_in_one_report() {
    let refused = two_rooms()
        .portal(portal(1, (9, 1, 1), 2, None))
        .portal(portal(2, (1, 1, 1), 9, None))
        .build()
        .unwrap_err();
    let report = refused.to_string();
    assert!(report.starts_with("the content is refused (2 problems):"), "{report}");
    // The builder writes its portals to one file, an entry each, at its line.
    assert!(
        report.contains("\n  portals/builder.toml:1 (map): there is no map 9"),
        "{report}"
    );
    assert!(
        report.contains("\n  portals/builder.toml:10 (to_map): there is no map 9"),
        "{report}"
    );
}

/// Council round 1 of Phase 2: duplicates were found only among the rows already built, so an ID whose first
/// definition was refused could be given again without a problem, and portals then resolved against the second.
/// Every ID is checked against every definition before it, refused or not.
#[test]
fn an_id_given_again_after_a_refused_definition_is_a_duplicate_too() {
    let mut elsewhere = MapDoc::new(30, 130, 1);
    elsewhere.client_map = Some(40);
    let mut again = MapDoc::new(30, 131, 1);
    again.client_map = Some(1);
    let refused = two_rooms()
        // Refused: no grid for client map 40...
        .map(elsewhere)
        // ...and its ID given again, on a grid that exists.
        .map(again)
        // Refused: no map 99...
        .portal(portal(4, (99, 1, 1), 1, None))
        // ...and its ID given again, valid otherwise.
        .portal(portal(4, (1, 1, 1), 2, None))
        // A portal on the duplicated map: map 30 is not defined, the second definition does not count.
        .portal(portal(5, (30, 1, 1), 1, None))
        .build()
        .unwrap_err();
    assert_eq!(
        reasons(&refused),
        [
            Reason::MissingGrid(MapId::new(40)),
            Reason::Duplicate {
                kind: ContentKind::Map,
                id: 30
            },
            Reason::UnknownMap(MapId::new(99)),
            Reason::Duplicate {
                kind: ContentKind::Portal,
                id: 4
            },
            Reason::UnknownMap(MapId::new(30)),
        ]
    );
}
