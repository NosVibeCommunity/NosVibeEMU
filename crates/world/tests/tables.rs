//! The slab, the players table and the map instance lifecycle.

use crate::support::{CHANNEL, player, player_in_session};
use content::CellPos;
use ids::{CharacterId, MapId};
use proto::Codepage;
use world::{GameTime, Lifecycle, Slab, SlabKey, SlabLayoutError, World, WorldError};

const TOWN: MapId = MapId::new(1);
const FIELD: MapId = MapId::new(2);
const CELL: CellPos = CellPos::new(3, 4);

#[test]
fn a_slab_key_misses_once_its_value_is_removed_even_after_reuse() {
    let mut slab = Slab::new();
    let a = slab.insert("a");
    let b = slab.insert("b");
    assert_eq!(slab.remove(a), Some("a"));
    assert_eq!(slab.get(a), None);
    let c = slab.insert("c");
    assert_eq!(c.index(), a.index(), "the freed slot is reused");
    assert_ne!(c, a);
    assert_eq!(slab.get(a), None);
    assert_eq!(slab.remove(a), None);
    assert_eq!(
        slab.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        ["c", "b"],
        "slot order"
    );
    assert_eq!((slab.len(), slab.get(b)), (2, Some(&"b")));
}

#[test]
fn a_character_or_session_enters_once() {
    let mut world = World::new();
    world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    let again = player_in_session(1, 99, Codepage::Windows1252);
    assert_eq!(
        world.insert_player(again),
        Err(WorldError::DuplicateCharacter(CharacterId::new(1)))
    );
    let same_session = player_in_session(2, 1, Codepage::Windows1252);
    assert_eq!(
        world.insert_player(same_session),
        Err(WorldError::DuplicateSession(world::SessionId::new(1)))
    );
}

#[test]
fn an_instance_goes_warm_with_its_last_player_and_winds_down_only_at_its_own_deadline() {
    let mut world = World::new();
    let p1 = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    let p2 = world.insert_player(player(2, Codepage::Windows1252)).unwrap();
    let (town, created) = world.open_base_instance(CHANNEL, TOWN, GameTime::ZERO);
    assert!(created);
    assert_eq!(world.open_base_instance(CHANNEL, TOWN, GameTime::ZERO), (town, false));

    assert!(
        world.attach(p1, town, CELL).unwrap().woke,
        "a new instance wakes with its first player"
    );
    assert!(!world.attach(p2, town, CELL).unwrap().woke);
    assert_eq!(world.instance(town).unwrap().lifecycle(), Lifecycle::Active);
    assert_eq!(world.instance(town).unwrap().players(), [p1, p2]);

    assert_eq!(world.detach(p1, GameTime::from_millis(5)).unwrap().went_warm, None);
    let left = world.detach(p2, GameTime::from_millis(6)).unwrap();
    assert_eq!(left.location.map, TOWN);
    let first_epoch = left.went_warm.expect("the last player leaving makes it warm");
    assert_eq!(
        world.instance(town).unwrap().lifecycle(),
        Lifecycle::Warm {
            since: GameTime::from_millis(6)
        }
    );

    // A player comes back before the deadline and leaves again: the first wind-down is stale.
    assert!(world.attach(p1, town, CELL).unwrap().woke);
    let second_epoch = world.detach(p1, GameTime::from_millis(7)).unwrap().went_warm.unwrap();
    assert_ne!(first_epoch, second_epoch);
    assert!(!world.wind_down(town, first_epoch));
    assert!(world.instance(town).is_some());
    assert!(world.wind_down(town, second_epoch));
    assert!(world.instance(town).is_none());
    assert_eq!(world.base_instance(CHANNEL, TOWN), None, "the map is cold again");

    // The next visitor gets a new instance; the old key misses.
    let (again, created) = world.open_base_instance(CHANNEL, TOWN, GameTime::ZERO);
    assert!(created);
    assert_ne!(again, town);
    assert_eq!(world.attach(p1, town, CELL), Err(WorldError::NoInstance(town)));
}

#[test]
fn a_player_stands_on_one_map_at_a_time() {
    let mut world = World::new();
    let p = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    let (town, _) = world.open_base_instance(CHANNEL, TOWN, GameTime::ZERO);
    let (field, _) = world.open_base_instance(CHANNEL, FIELD, GameTime::ZERO);
    assert_eq!(world.detach(p, GameTime::ZERO), Err(WorldError::NotPlaced(p)));
    assert_eq!(world.move_player(p, CELL), Err(WorldError::NotPlaced(p)));
    world.attach(p, town, CELL).unwrap();
    assert_eq!(world.attach(p, field, CELL), Err(WorldError::AlreadyPlaced(p)));
    world.move_player(p, CellPos::new(5, 5)).unwrap();
    let location = world.player(p).unwrap().location().unwrap();
    assert_eq!(
        (location.instance, location.map, location.cell),
        (town, TOWN, CellPos::new(5, 5))
    );
}

#[test]
fn removing_a_player_takes_it_off_its_map() {
    let mut world = World::new();
    let p = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    let (town, _) = world.open_base_instance(CHANNEL, TOWN, GameTime::ZERO);
    world.attach(p, town, CELL).unwrap();
    let (removed, left) = world.remove_player(p, GameTime::ZERO).unwrap();
    assert_eq!(removed.character(), CharacterId::new(1));
    assert!(left.unwrap().went_warm.is_some());
    assert!(world.instance(town).unwrap().players().is_empty());
    assert_eq!(world.player_by_session(world::SessionId::new(1)), None);
    assert_eq!(world.player_by_character(CharacterId::new(1)), None);
    assert_eq!(
        world.remove_player(p, GameTime::ZERO).unwrap_err(),
        WorldError::NoPlayer(p)
    );
}

#[test]
fn evicting_a_failed_instance_frees_every_player_that_stood_on_it() {
    let mut world = World::new();
    let keys: Vec<_> = (1..=3)
        .map(|n| world.insert_player(player(n, Codepage::Windows1252)).unwrap())
        .collect();
    let (town, _) = world.open_base_instance(CHANNEL, TOWN, GameTime::ZERO);
    let (field, _) = world.open_base_instance(CHANNEL, FIELD, GameTime::ZERO);
    world.attach(keys[0], town, CELL).unwrap();
    world.attach(keys[1], field, CELL).unwrap();
    world.attach(keys[2], town, CELL).unwrap();
    let mut evicted = Vec::new();
    assert!(world.evict_instance(town, &mut evicted));
    assert_eq!(evicted, [keys[0], keys[2]]);
    assert!(world.player(keys[0]).unwrap().location().is_none());
    assert!(world.instance(town).is_none());
    assert_eq!(world.base_instance(CHANNEL, TOWN), None);
    assert_eq!(world.instance(field).unwrap().players(), [keys[1]]);
    assert!(!world.evict_instance(town, &mut evicted));
}

/// A slab laid out as another one was gives the same keys to its values, then the same keys to later inserts (the
/// freed slots in the order they were freed, at their generations) and the same iteration order.
#[test]
fn a_slab_laid_out_as_another_gives_the_same_keys_and_order() {
    let mut live = Slab::new();
    let keys: Vec<SlabKey> = (0..6).map(|n| live.insert(n)).collect();
    live.remove(keys[1]);
    live.remove(keys[4]);
    let reused = live.insert(10); // slot 4, generation 1
    live.remove(reused); // slot 4 free at generation 2
    live.remove(keys[2]);
    let occupied: Vec<SlabKey> = live.iter().map(|(key, _)| key).collect();
    let free = live.free_slots();
    assert_eq!(free.len(), 3);

    let mut copy = Slab::new();
    copy.prepare_layout(&occupied, &free).unwrap();
    for (&key, (_, value)) in occupied.iter().zip(live.iter()) {
        assert_eq!(copy.insert(*value), key);
    }
    assert_eq!(copy.free_slots(), free);
    for n in 20..25 {
        assert_eq!(copy.insert(n), live.insert(n));
    }
    assert!(copy.iter().map(|(k, v)| (k, *v)).eq(live.iter().map(|(k, v)| (k, *v))));

    let mut bad = Slab::<u8>::new();
    assert_eq!(
        bad.prepare_layout(&[SlabKey::new(1, 0), SlabKey::new(0, 0)], &[]),
        Err(SlabLayoutError::Unordered)
    );
    assert_eq!(
        bad.prepare_layout(&[SlabKey::new(0, 0)], &[SlabKey::new(2, 0)]),
        Err(SlabLayoutError::Slots),
        "slot 1 is missing"
    );
    assert_eq!(
        bad.prepare_layout(&[SlabKey::new(0, 0)], &[SlabKey::new(0, 1)]),
        Err(SlabLayoutError::Slots),
        "slot 0 twice"
    );
    bad.insert(1);
    assert_eq!(bad.prepare_layout(&[], &[]), Err(SlabLayoutError::NotEmpty));
}
