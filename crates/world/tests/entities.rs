//! Monsters, NPCs and ground items of a map instance (`docs/spec/monsters/entities.md`): client IDs, the spatial
//! index kept on every move, the respawn list, the table walk, and what goes with an instance.

use crate::support::{CHANNEL, player};
use content::CellPos;
use ids::{CharacterId, ItemVnum, MapId, MonsterVnum, SpawnId};
use proto::Codepage;
use world::{
    Attackers, ClientId, Entity, EntityKind, EntityKinds, GameTime, MapInstanceId, MonsterKey, NewGroundItem,
    NewMonster, NewNpc, World,
};

fn monster(n: u32, x: u16, y: u16) -> NewMonster {
    NewMonster {
        vnum: MonsterVnum::new(1),
        spawn: Some(SpawnId::monster(n)),
        cell: CellPos::new(x, y),
        direction: 2,
        moves: true,
        hp: 100,
        mp: 10,
    }
}

fn npc(x: u16, y: u16) -> NewNpc {
    NewNpc {
        vnum: MonsterVnum::new(2),
        spawn: None,
        cell: CellPos::new(x, y),
        direction: 0,
        moves: false,
        hp: 50,
        mp: 0,
    }
}

fn field(world: &mut World) -> MapInstanceId {
    world.open_base_instance(CHANNEL, MapId::new(2), GameTime::ZERO).0
}

fn near(world: &World, instance: MapInstanceId, x: u16, y: u16, radius: u16, kinds: EntityKinds) -> Vec<Entity> {
    let mut out = Vec::new();
    world.within(instance, CellPos::new(x, y), radius, kinds, &mut out);
    out
}

#[test]
fn client_ids_count_from_one_across_kinds_and_are_never_given_twice() {
    let mut world = World::new();
    let field = field(&mut world);
    let a = world.spawn_monster(field, monster(1, 5, 5), GameTime::ZERO).unwrap();
    let n = world.spawn_npc(field, npc(6, 6)).unwrap();
    let item = NewGroundItem {
        vnum: ItemVnum::new(1),
        amount: 1,
        cell: CellPos::new(7, 7),
        owner: Some(CharacterId::new(9)),
        dropped_by: None,
    };
    let g = world.drop_ground_item(field, item, GameTime::ZERO).unwrap();
    let ids = [
        world.monster(a).unwrap().client_id(),
        world.npc(n).unwrap().client_id(),
        world.ground_item(g).unwrap().client_id(),
    ];
    assert_eq!(ids, [ClientId::new(1), ClientId::new(2), ClientId::new(3)]);
    // A monster that dies and comes back is a new one: a new slot generation, a new client ID.
    world.remove_monster(a).unwrap();
    let b = world.spawn_monster(field, monster(1, 5, 5), GameTime::ZERO).unwrap();
    assert_eq!(world.monster(b).unwrap().client_id(), ClientId::new(4));
    assert!(
        world.monster(a).is_none(),
        "the old key misses, though the slot is reused"
    );
    assert_eq!(a.slab_key().index(), b.slab_key().index());
    // The client finds each by its ID and kind; a kind that does not match finds nothing.
    let lookup = |kind, id| world.entity_by_client_id(field, kind, ClientId::new(id));
    assert_eq!(lookup(EntityKind::Monster, 4), Some(Entity::Monster(b)));
    assert_eq!(lookup(EntityKind::Npc, 2), Some(Entity::Npc(n)));
    assert_eq!(lookup(EntityKind::Ground, 3), Some(Entity::Ground(g)));
    assert_eq!(lookup(EntityKind::Monster, 1), None, "the dead one");
    assert_eq!(lookup(EntityKind::Monster, 2), None, "an NPC's ID asked as a monster");
}

#[test]
fn the_spatial_index_finds_what_stands_in_the_square_and_follows_every_move() {
    let mut world = World::new();
    let field = field(&mut world);
    // Across bucket edges (8 cells): 7 and 8 are in two buckets.
    let a = world.spawn_monster(field, monster(1, 7, 7), GameTime::ZERO).unwrap();
    let b = world.spawn_monster(field, monster(2, 8, 8), GameTime::ZERO).unwrap();
    let far = world.spawn_monster(field, monster(3, 30, 30), GameTime::ZERO).unwrap();
    let n = world.spawn_npc(field, npc(9, 7)).unwrap();
    let hero = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    world.attach(hero, field, CellPos::new(6, 6)).unwrap();

    let all = near(&world, field, 7, 7, 2, EntityKinds::ALL);
    assert_eq!(all.len(), 4, "{all:?}");
    for entity in [
        Entity::Monster(a),
        Entity::Monster(b),
        Entity::Npc(n),
        Entity::Player(hero),
    ] {
        assert!(all.contains(&entity), "{entity} in {all:?}");
    }
    assert!(!all.contains(&Entity::Monster(far)));
    // The square, exactly: (9, 7) is two columns from (7, 7); radius 1 leaves it out.
    let one = near(&world, field, 7, 7, 1, EntityKinds::MONSTERS.with(EntityKinds::NPCS));
    assert_eq!(one, [Entity::Monster(a), Entity::Monster(b)]);
    assert_eq!(
        near(&world, field, 7, 7, 2, EntityKinds::PLAYERS),
        [Entity::Player(hero)]
    );
    // At the grid's edge the square is cut, not wrapped.
    assert!(near(&world, field, 0, 0, 3, EntityKinds::ALL).is_empty());

    // Moves are followed, across buckets and within one.
    world.move_monster(a, CellPos::new(31, 31)).unwrap();
    world.move_player(hero, CellPos::new(29, 29)).unwrap();
    world.move_npc(n, CellPos::new(10, 7)).unwrap();
    let there = near(&world, field, 30, 30, 1, EntityKinds::ALL);
    assert_eq!(there.len(), 3, "{there:?}");
    // Bucket rows first: the NPC's row (cells 0–7) before the monster's (8–15).
    assert_eq!(
        near(&world, field, 7, 7, 3, EntityKinds::ALL),
        [Entity::Npc(n), Entity::Monster(b)]
    );
    // Removals: a dead monster, a player that left.
    world.remove_monster(far).unwrap();
    world.detach(hero, GameTime::ZERO).unwrap();
    assert_eq!(near(&world, field, 30, 30, 1, EntityKinds::ALL), [Entity::Monster(a)]);
}

#[test]
fn a_query_allocates_nothing_once_its_buffer_has_room() {
    let mut world = World::new();
    let field = field(&mut world);
    for n in 0..40 {
        world
            .spawn_monster(field, monster(n, (n % 20) as u16, (n / 20) as u16), GameTime::ZERO)
            .unwrap();
    }
    let mut out = Vec::with_capacity(64);
    let capacity = out.capacity();
    for _ in 0..10 {
        out.clear();
        world.within(field, CellPos::new(10, 1), 12, EntityKinds::ALL, &mut out);
    }
    assert_eq!(out.len(), 40);
    assert_eq!(out.capacity(), capacity);
}

#[test]
fn respawns_come_due_in_order_and_a_cancelled_one_never_does() {
    let mut world = World::new();
    let field = field(&mut world);
    let at = GameTime::from_millis;
    world.schedule_respawn(field, at(500), SpawnId::monster(2)).unwrap();
    world.schedule_respawn(field, at(100), SpawnId::monster(9)).unwrap();
    world.schedule_respawn(field, at(500), SpawnId::monster(1)).unwrap();
    world.schedule_respawn(field, at(300), SpawnId::monster(4)).unwrap();
    assert_eq!(world.cancel_respawn(field, SpawnId::monster(4)), 1);
    assert!(world.take_due_respawn(field, at(99)).is_none());
    let due: Vec<_> = core::iter::from_fn(|| world.take_due_respawn(field, at(500)))
        .map(|respawn| (respawn.due.as_millis(), respawn.spawn.get()))
        .collect();
    assert_eq!(due, [(100, 9), (500, 1), (500, 2)], "by due time, then placement");
}

#[test]
fn a_walk_of_the_table_lets_the_caller_change_the_world_between_steps() {
    let mut world = World::new();
    let field = field(&mut world);
    let keys: Vec<MonsterKey> = (0..4)
        .map(|n| {
            world
                .spawn_monster(field, monster(n, n as u16, 0), GameTime::ZERO)
                .unwrap()
        })
        .collect();
    let mut seen = Vec::new();
    let mut after = None;
    while let Some((key, _)) = world.next_monster(field, after) {
        after = Some(key);
        seen.push(key);
        // The one ahead dies while the walk is under way: it is not met.
        if key == keys[1] {
            world.remove_monster(keys[2]).unwrap();
        }
    }
    assert_eq!(seen, [keys[0], keys[1], keys[3]]);
}

#[test]
fn a_dropped_instance_takes_its_monsters_and_a_new_one_counts_from_one() {
    let mut world = World::new();
    let first = field(&mut world);
    let a = world.spawn_monster(first, monster(1, 5, 5), GameTime::ZERO).unwrap();
    let hero = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    world.attach(hero, first, CellPos::new(5, 5)).unwrap();
    let epoch = world.detach(hero, GameTime::ZERO).unwrap().went_warm.unwrap();
    assert!(world.wind_down(first, epoch));
    assert!(world.monster(a).is_none());
    assert_eq!(world.monsters(first).count(), 0);
    let second = field(&mut world);
    let b = world.spawn_monster(second, monster(1, 5, 5), GameTime::ZERO).unwrap();
    assert_eq!(world.monster(b).unwrap().client_id(), ClientId::new(1));
    assert!(
        world.monster(a).is_none(),
        "a key of the dropped instance misses the new one"
    );
}

/// `entities.md` §1: the counter never gives a number twice. An instance restored at the counter's last number gives
/// it once, then refuses every further spawn (of any kind) with an error, reported once for the host to log.
#[test]
fn an_instance_at_the_counters_end_refuses_further_spawns() {
    let mut world = World::new();
    let instance = field(&mut world);
    let layout = world::PopulationLayout {
        monsters: &[],
        free_monsters: &[],
        npcs: &[],
        free_npcs: &[],
        ground: &[],
        free_ground: &[],
        mates: &[],
        free_mates: &[],
        next_client_id: u32::MAX,
    };
    world.prepare_population(instance, &layout).unwrap();
    let last = world.spawn_monster(instance, monster(1, 5, 5), GameTime::ZERO).unwrap();
    assert_eq!(world.monster(last).unwrap().client_id(), ClientId::new(u32::MAX));
    let refused = world::WorldError::ClientIdsExhausted(instance);
    assert_eq!(
        world.spawn_monster(instance, monster(2, 6, 6), GameTime::ZERO),
        Err(refused)
    );
    assert_eq!(world.spawn_npc(instance, npc(6, 6)), Err(refused));
    let item = NewGroundItem {
        vnum: ItemVnum::new(1),
        amount: 1,
        cell: CellPos::new(7, 7),
        owner: None,
        dropped_by: None,
    };
    assert_eq!(world.drop_ground_item(instance, item, GameTime::ZERO), Err(refused));
    // A recording of the instance keeps the exhausted counter (0: no number left), and a restore of it refuses too.
    assert_eq!(world.instance(instance).unwrap().next_client_id(), 0);
    // The host hears of it once, however many spawns were refused.
    assert_eq!(world.take_exhausted_instances().collect::<Vec<_>>(), [instance]);
    assert_eq!(world.take_exhausted_instances().count(), 0);
    let mut again = World::new();
    let restored = field(&mut again);
    again
        .prepare_population(
            restored,
            &world::PopulationLayout {
                next_client_id: 0,
                ..layout
            },
        )
        .unwrap();
    assert_eq!(
        again.spawn_monster(restored, monster(1, 5, 5), GameTime::ZERO),
        Err(world::WorldError::ClientIdsExhausted(restored))
    );
}

/// `ai.md` §3 (council P5A, Z3): a monster remembers at most eight attackers, each once, refreshed when seen again;
/// a ninth takes the place of the one seen longest ago. The list goes with the monster, and its place in the pool is
/// reused.
#[test]
fn a_monster_remembers_eight_attackers_and_drops_the_oldest() {
    let mut world = World::new();
    let instance = field(&mut world);
    let a = world.spawn_monster(instance, monster(1, 5, 5), GameTime::ZERO).unwrap();
    let players: Vec<Entity> = (1..=9)
        .map(|n| {
            let key = world.insert_player(player(n, Codepage::Windows1252)).unwrap();
            Entity::Player(key)
        })
        .collect();
    let at = GameTime::from_millis;
    assert!(world.attackers(a).is_empty());
    for (n, &entity) in players.iter().take(8).enumerate() {
        world.note_attacker(a, entity, at(100 * n as u64)).unwrap();
    }
    // The first one hits again: refreshed, not added twice.
    world.note_attacker(a, players[0], at(5_000)).unwrap();
    assert_eq!(world.attackers(a).len(), world::ATTACKERS);
    assert_eq!(world.attackers(a)[0].last, at(5_000));
    // The ninth takes the place of the one seen longest ago (the second, at 100); the order stays the first seen.
    world.note_attacker(a, players[8], at(6_000)).unwrap();
    let listed: Vec<Entity> = world.attackers(a).iter().map(|x| x.entity).collect();
    let mut expected = players[..8].to_vec();
    expected.remove(1);
    expected.push(players[8]);
    assert_eq!(listed, expected);
    // Kept by a rule; none left frees the place, which the next monster engaged takes.
    world.retain_attackers(a, |x| x.last >= at(5_000));
    assert_eq!(world.attackers(a).len(), 2);
    world.retain_attackers(a, |_| false);
    assert!(world.attackers(a).is_empty());
    let b = world.spawn_monster(instance, monster(2, 6, 6), GameTime::ZERO).unwrap();
    world.note_attacker(b, players[0], at(7_000)).unwrap();
    world.note_attacker(a, players[1], at(7_000)).unwrap();
    world.remove_monster(a);
    // A monster gone gives its place back: the next one engaged takes it, the pool does not grow.
    let bytes = world.heap_bytes();
    let c = world.spawn_monster(instance, monster(3, 7, 7), GameTime::ZERO).unwrap();
    let bytes_with_c = world.heap_bytes();
    world.note_attacker(c, players[2], at(7_100)).unwrap();
    assert_eq!(world.heap_bytes(), bytes_with_c, "the pool reuses its places");
    assert!(bytes_with_c >= bytes);
    assert!(world.note_attacker(a, players[0], at(8_000)).is_err(), "a monster gone");
}

/// A monster's attackers that dealt damage lead its list in the order of their first damage, so its first damager is
/// the first to hit, not the first noticed: A noticed, then B hits, then A hits.
#[test]
fn the_first_damager_is_the_first_to_deal_damage() {
    let mut world = World::new();
    let a = Entity::Player(world.insert_player(player(1, Codepage::Windows1252)).unwrap());
    let b = Entity::Player(world.insert_player(player(2, Codepage::Windows1252)).unwrap());
    let c = Entity::Player(world.insert_player(player(3, Codepage::Windows1252)).unwrap());
    let mut list = Attackers::default();
    list.note(a, GameTime::from_millis(100));
    list.note(c, GameTime::from_millis(150));
    list.note_damage(b, GameTime::from_millis(200), 30);
    list.note_damage(a, GameTime::from_millis(300), 50);
    assert_eq!(list.first_damager(), Some(b));
    let order: Vec<Entity> = list.as_slice().iter().map(|attacker| attacker.entity).collect();
    assert_eq!(order, [b, a, c], "damagers by first damage, then the others as seen");
    list.note_damage(b, GameTime::from_millis(400), 10);
    assert_eq!(list.first_damager(), Some(b), "more damage keeps its place");
}
