//! Where a character entering the world stands (`docs/spec/world/entry.md` §1, `maps.md` §5).

use crate::support::{SAFE_ROOM, TOWN, character, content, game, login, new_character, position};
use content::{CellPos, ContentBuilder, Grid, MapDoc, MapFlag, Place};
use game_api::{Arrival, Rng};
use ids::{CharacterId, MapId};
use system_presence::Reads;
use system_presence::placement::{saved_place, start_place};
use testkit::sim::HostEvent;

/// The synthetic start point: the town, (12, 6), radius 2; (14, 4) and (14, 8) are pillar cells within it.
const START: CellPos = CellPos::new(12, 6);

#[test]
fn a_new_character_starts_on_a_walkable_cell_within_the_radius_on_each_side() {
    let content = content();
    let (mut lowest, mut highest) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
    for seed in 0..2000 {
        let place = start_place(content.view::<Reads>(), &mut Rng::seeded(seed));
        assert_eq!(place.map, TOWN);
        let town = content.view::<Reads>().grid(TOWN).unwrap();
        assert!(town.is_walkable(place.cell), "seed {seed}: {place:?}");
        let dx = i32::from(place.cell.x) - i32::from(START.x);
        let dy = i32::from(place.cell.y) - i32::from(START.y);
        lowest = (lowest.0.min(dx), lowest.1.min(dy));
        highest = (highest.0.max(dx), highest.1.max(dy));
    }
    // Symmetric: both ends of [-2, 2] are reached on both axes (the reference server never reaches +2).
    assert_eq!((lowest, highest), ((-2, -2), (2, 2)));
}

/// A content whose only map is `drawing`, starting on `start` with `radius`.
fn start_on(drawing: &str, start: (u16, u16), radius: u8) -> content::Content {
    let mut world = content::testing::world_doc(1, start);
    world.start.radius = radius;
    let mut map = MapDoc::new(1, 1, 1);
    map.flags = vec![MapFlag::Base];
    ContentBuilder::new(world)
        .grid(1, Grid::from_text(drawing).unwrap())
        .map(map)
        .build()
        .unwrap()
}

#[test]
fn a_new_character_whose_drawn_cell_is_blocked_or_off_the_grid_starts_on_the_start_point() {
    let walled = start_on("#####\n#####\n##.##\n#####\n#####", (2, 2), 2);
    let corner = start_on("..\n..", (0, 0), 3);
    for seed in 0..500 {
        let place = start_place(walled.view::<Reads>(), &mut Rng::seeded(seed));
        assert_eq!(place.cell, CellPos::new(2, 2), "seed {seed}");
        let place = start_place(corner.view::<Reads>(), &mut Rng::seeded(seed));
        assert!(place.cell.x < 2 && place.cell.y < 2, "seed {seed}: {place:?}");
    }
}

#[test]
fn a_radius_of_zero_starts_on_the_start_point() {
    let open = start_on(".....\n.....\n.....", (2, 1), 0);
    for seed in 0..50 {
        assert_eq!(
            start_place(open.view::<Reads>(), &mut Rng::seeded(seed)).cell,
            CellPos::new(2, 1)
        );
    }
}

#[test]
fn a_saved_cell_that_is_blocked_or_off_the_grid_becomes_a_random_walkable_cell_of_its_map() {
    let content = content();
    let town = content.view::<Reads>().grid(TOWN).unwrap();
    let pillar = CellPos::new(5, 3);
    assert!(!town.is_walkable(pillar));
    for cell in [pillar, CellPos::new(200, 200)] {
        let arrival = Arrival {
            map: TOWN,
            cell,
            never_saved: false,
        };
        let first = saved_place(content.view::<Reads>(), &mut Rng::seeded(7), arrival);
        assert_eq!(first.map, TOWN);
        assert!(town.is_walkable(first.cell), "{first:?}");
        assert_eq!(
            saved_place(content.view::<Reads>(), &mut Rng::seeded(7), arrival),
            first,
            "the seed decides"
        );
    }
}

#[test]
fn a_blocked_saved_cell_moves_to_a_cell_with_room_around_it() {
    // Isolated walkable cells everywhere but one room whose only cell with a walkable 3×3 square is (5, 1).
    let content = start_on(".#.#...\n#.#....\n.#.#...\n#.#.#.#", (0, 0), 0);
    let arrival = Arrival {
        map: MapId::new(1),
        cell: CellPos::new(1, 0),
        never_saved: false,
    };
    for seed in 0..300 {
        let place = saved_place(content.view::<Reads>(), &mut Rng::seeded(seed), arrival);
        assert_eq!(place.cell, CellPos::new(5, 1), "seed {seed}");
    }
    // No cell with room: any walkable cell (ours; the reference server's draw has no answer there).
    let cramped = start_on("#.#\n.#.\n#.#", (1, 0), 0);
    let place = saved_place(
        cramped.view::<Reads>(),
        &mut Rng::seeded(3),
        Arrival {
            cell: CellPos::new(0, 0),
            ..arrival
        },
    );
    assert!(
        cramped
            .view::<Reads>()
            .grid(MapId::new(1))
            .unwrap()
            .is_walkable(place.cell),
        "{place:?}"
    );
}

#[test]
fn a_saved_map_that_no_longer_exists_sends_the_character_to_the_safe_place() {
    let content = content();
    let arrival = Arrival {
        map: MapId::new(99),
        cell: CellPos::new(3, 3),
        never_saved: false,
    };
    let safe = Place {
        map: SAFE_ROOM,
        cell: CellPos::new(3, 3),
    };
    assert_eq!(saved_place(content.view::<Reads>(), &mut Rng::seeded(1), arrival), safe);
}

#[test]
fn a_new_character_enters_around_the_start_point_and_comes_back_where_it_was_saved() {
    let mut sim = game(3);
    sim.store_mut().insert(new_character(5));
    let session = sim.enter(login(5)).unwrap();
    let (map, cell) = position(&sim, session);
    assert_eq!(map, TOWN);
    assert!(
        cell.x.abs_diff(START.x) <= 2 && cell.y.abs_diff(START.y) <= 2,
        "{cell:?}"
    );

    // Placed off its stored cell, it is saved by the first periodic save.
    sim.advance(300_000).unwrap();
    assert_eq!(sim.store().position(CharacterId::new(5)), Some((TOWN, cell)));
    sim.disconnect(session).unwrap();
    let again = sim.enter(login(5)).unwrap();
    assert_eq!(position(&sim, again), (TOWN, cell), "no longer new: no offset");
}

#[test]
fn a_character_on_its_saved_walkable_cell_is_not_saved_again() {
    let mut sim = game(1);
    let session = sim.enter(login(1)).unwrap();
    assert_eq!(position(&sim, session), (TOWN, CellPos::new(11, 6)));
    sim.advance(300_000).unwrap();
    assert!(
        !sim.events().iter().any(|e| matches!(e, HostEvent::Saved { .. })),
        "{:?}",
        sim.events()
    );
}

#[test]
fn a_character_saved_on_a_pillar_enters_elsewhere_on_its_map_and_is_saved_there() {
    let mut sim = game(1);
    sim.store_mut().insert(character(5, TOWN, CellPos::new(5, 3)));
    let session = sim.enter(login(5)).unwrap();
    let (map, cell) = position(&sim, session);
    assert_eq!(map, TOWN);
    assert_ne!(cell, CellPos::new(5, 3));
    sim.advance(300_000).unwrap();
    assert_eq!(sim.store().position(CharacterId::new(5)), Some((TOWN, cell)));
}
