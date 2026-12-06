//! The size estimators against the budgets of plan §11 (`docs/plan/phase-2.md`, "Budgets switched on").

use crate::support::{CHANNEL, player};
use content::CellPos;
use ids::MapId;
use proto::Codepage;
use world::{GameTime, INLINE_PLAYERS, World};

#[test]
fn a_player_entity_stays_under_one_kilobyte() {
    let mut world = World::new();
    let key = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    let bytes = world.player_bytes(key).unwrap();
    assert!(bytes <= 1024, "{bytes} bytes");
}

#[test]
fn a_map_instance_without_monsters_stays_under_sixteen_kilobytes() {
    let mut world = World::new();
    let (town, _) = world.open_base_instance(CHANNEL, MapId::new(1), GameTime::ZERO);
    let quiet = world.instance_bytes(town).unwrap();
    for n in 1..=u64::try_from(INLINE_PLAYERS).unwrap() {
        let key = world.insert_player(player(n, Codepage::Windows1252)).unwrap();
        world.attach(key, town, CellPos::new(1, 1)).unwrap();
    }
    // A few players live inline in the instance's list; each costs only its entry of the spatial index (16 bytes:
    // `docs/spec/monsters/entities.md` §3), in a list grown to the next power of two.
    let few = world.instance_bytes(town).unwrap();
    assert!(
        few <= quiet + INLINE_PLAYERS * 16,
        "a few players live inline: {quiet} -> {few}"
    );
    for n in 100..300 {
        let key = world.insert_player(player(n, Codepage::Windows1252)).unwrap();
        world.attach(key, town, CellPos::new(1, 1)).unwrap();
    }
    let crowded = world.instance_bytes(town).unwrap();
    assert!(crowded > quiet && crowded <= 16 * 1024, "{crowded} bytes");
}

#[test]
fn a_cold_map_costs_nothing_and_a_wound_down_world_returns_to_its_baseline() {
    let mut world = World::new();
    let key = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    let baseline = world.heap_bytes();
    let (town, _) = world.open_base_instance(CHANNEL, MapId::new(1), GameTime::ZERO);
    world.attach(key, town, CellPos::new(1, 1)).unwrap();
    let epoch = world.detach(key, GameTime::ZERO).unwrap().went_warm.unwrap();
    assert!(world.wind_down(town, epoch));
    assert_eq!(world.instance_count(), 0);
    // The instance table keeps its first slots for the next visitor (a one-time cost, not one per map: the table's
    // first four rows); nothing grows per cold map.
    let after = world.heap_bytes();
    let (town, _) = world.open_base_instance(CHANNEL, MapId::new(1), GameTime::ZERO);
    world.attach(key, town, CellPos::new(1, 1)).unwrap();
    let epoch = world.detach(key, GameTime::ZERO).unwrap().went_warm.unwrap();
    world.wind_down(town, epoch);
    assert_eq!(world.heap_bytes(), after);
    // Four rows of the instance table, and the first entries of the world's lists of instances (active, base).
    let rows = 4 * (size_of::<world::MapInstance>() + 8) + 128;
    assert!(after - baseline <= rows, "{baseline} -> {after}, rows {rows}");
}
