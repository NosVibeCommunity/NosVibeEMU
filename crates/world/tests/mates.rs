//! Companions and mates (`docs/spec/companions/entities.md` §1-2): the records' rules (slots, limits, one pet and one
//! partner in the team), and a team member standing on its owner's instance as a mate that names its record.

use crate::support::{CHANNEL, player};
use content::CellPos;
use ids::{MapId, MonsterVnum};
use proto::Codepage;
use world::{
    ClientId, Companion, CompanionError, CompanionKind, CompanionRef, Companions, Entity, EntityKind, EntityKinds,
    GameTime, MapInstanceId, MateLimits, NewMate, PlayerKey, World,
};

fn record(at: CompanionRef, in_team: bool) -> Companion {
    Companion::new(at, MonsterVnum::new(333), 5, 0, 1000, (300, 50), None, in_team, 0)
}

fn field(world: &mut World) -> MapInstanceId {
    world.open_base_instance(CHANNEL, MapId::new(2), GameTime::ZERO).0
}

/// A player on `field` with a partner (slot 0) and a pet (slot 1) in its team and a pet in the kennel (slot 0).
fn owner(world: &mut World, n: u64, field: MapInstanceId) -> PlayerKey {
    let key = world.insert_player(player(n, Codepage::Windows1252)).unwrap();
    world.attach(key, field, CellPos::new(10, 10)).unwrap();
    let companions = world.player_mut(key).unwrap().companions_mut();
    for (at, team) in [
        (CompanionRef::partner(0), true),
        (CompanionRef::pet(1), true),
        (CompanionRef::pet(0), false),
    ] {
        companions.insert(record(at, team), MateLimits::NEW).unwrap();
    }
    key
}

fn mate(owner: PlayerKey, companion: CompanionRef, x: u16) -> NewMate {
    NewMate {
        owner,
        companion,
        cell: CellPos::new(x, 11),
        direction: 2,
    }
}

/// D117: at most one pet and one partner in the team; a slot holds one companion; slots stop at the owner's limit.
#[test]
fn the_team_holds_one_pet_and_one_partner_and_slots_stop_at_the_limit() {
    let limits = MateLimits { pets: 2, partners: 1 };
    let mut companions = Companions::default();
    companions.insert(record(CompanionRef::pet(0), true), limits).unwrap();
    assert_eq!(
        companions.insert(record(CompanionRef::pet(1), true), limits),
        Err(CompanionError::TeamTaken)
    );
    companions.insert(record(CompanionRef::pet(1), false), limits).unwrap();
    assert_eq!(
        companions.insert(record(CompanionRef::pet(1), false), limits),
        Err(CompanionError::SlotTaken)
    );
    assert_eq!(
        companions.insert(record(CompanionRef::pet(2), false), limits),
        Err(CompanionError::NoSuchSlot)
    );
    assert_eq!(companions.free_slot(CompanionKind::Pet, limits), None);
    assert_eq!(companions.free_slot(CompanionKind::Partner, limits), Some(0));
    companions
        .insert(record(CompanionRef::partner(0), true), limits)
        .unwrap();

    assert_eq!(
        companions.set_team(CompanionRef::pet(1), true),
        Err(CompanionError::TeamTaken)
    );
    companions.set_team(CompanionRef::pet(0), false).unwrap();
    companions.set_team(CompanionRef::pet(1), true).unwrap();
    let team: Vec<_> = companions.team_members().map(Companion::at).collect();
    assert_eq!(team, [CompanionRef::partner(0), CompanionRef::pet(1)], "partner first");
    assert_eq!(
        companions.remove(CompanionRef::pet(0)).map(|c| c.at()),
        Some(CompanionRef::pet(0))
    );
    assert_eq!(companions.free_slot(CompanionKind::Pet, limits), Some(0));
}

/// Records out of the database's rules (an edited recording) restore within them: one per slot, one per kind in the
/// team, sorted by kind then slot.
#[test]
fn a_restore_keeps_the_rules() {
    let companions = Companions::restore([
        record(CompanionRef::pet(3), true),
        record(CompanionRef::partner(1), false),
        record(CompanionRef::pet(2), true),
        record(CompanionRef::pet(3), false),
    ]);
    let all: Vec<_> = companions.all().iter().map(|c| (c.at(), c.in_team)).collect();
    assert_eq!(
        all,
        [
            (CompanionRef::partner(1), false),
            (CompanionRef::pet(2), false),
            (CompanionRef::pet(3), true),
        ]
    );
}

/// A mate takes the instance's next client ID, stands in the spatial index, names its record and its record names it;
/// the key misses once it is removed, and its record is no longer linked.
#[test]
fn a_mate_names_its_record_and_its_record_names_it() {
    let mut world = World::new();
    let field = field(&mut world);
    let owner = owner(&mut world, 1, field);
    let before = world.instance(field).unwrap().next_client_id();
    let partner = world.spawn_mate(mate(owner, CompanionRef::partner(0), 9)).unwrap();
    let pet = world.spawn_mate(mate(owner, CompanionRef::pet(1), 11)).unwrap();
    assert_eq!(world.mate(partner).unwrap().client_id(), ClientId::new(before));
    assert_eq!(world.mate(pet).unwrap().client_id(), ClientId::new(before + 1));
    assert_eq!(
        world.entity_by_client_id(field, EntityKind::Mate, ClientId::new(before)),
        Some(Entity::Mate(partner))
    );
    let (m, r) = world.mate_record(pet).unwrap();
    assert_eq!((m.owner(), r.at(), r.hp), (owner, CompanionRef::pet(1), 300));
    let companions = world.player(owner).unwrap().companions().unwrap();
    assert_eq!(companions.get(CompanionRef::partner(0)).unwrap().mate(), Some(partner));
    assert_eq!(companions.by_mate(pet).map(Companion::at), Some(CompanionRef::pet(1)));

    let mut near = Vec::new();
    world.within(field, CellPos::new(10, 11), 2, EntityKinds::MATES, &mut near);
    assert_eq!(near, [Entity::Mate(partner), Entity::Mate(pet)]);
    world.move_mate(pet, CellPos::new(40, 40)).unwrap();
    near.clear();
    world.within(field, CellPos::new(10, 11), 2, EntityKinds::MATES, &mut near);
    assert_eq!(near, [Entity::Mate(partner)]);

    // A companion stands once: a second spawn of the same record is refused.
    assert!(world.spawn_mate(mate(owner, CompanionRef::pet(1), 12)).is_err());
    // The kennel's pet may be put on the map only once its record is in the world.
    assert!(world.spawn_mate(mate(owner, CompanionRef::pet(5), 12)).is_err());

    world.remove_mate(pet).unwrap();
    assert!(world.mate(pet).is_none());
    assert_eq!(
        world
            .player(owner)
            .unwrap()
            .companions()
            .unwrap()
            .get(CompanionRef::pet(1))
            .unwrap()
            .mate(),
        None
    );
    assert!(world.mate_record(pet).is_none());
}

/// A mate's buffs are its own (`World::effects` of `Entity::Mate`); a save's record never holds where it stands.
#[test]
fn a_mate_holds_its_buffs_and_a_save_never_its_place() {
    let mut world = World::new();
    let field = field(&mut world);
    let owner = owner(&mut world, 1, field);
    let pet = world.spawn_mate(mate(owner, CompanionRef::pet(1), 11)).unwrap();
    assert!(world.effects(Entity::Mate(pet)).is_none());
    assert!(world.effects_mut(Entity::Mate(pet)).is_some());
    assert!(world.effects(Entity::Mate(pet)).is_some());
    assert!(world.take_effects(Entity::Mate(pet)).is_some());

    let record = world.take_progress_snapshot(owner, 1, GameTime::ZERO).unwrap();
    assert_eq!(record.companions.len(), 3);
    assert!(record.companions.iter().all(|c| c.mate().is_none()));
    assert!(
        world
            .player(owner)
            .unwrap()
            .companions()
            .unwrap()
            .get(CompanionRef::pet(1))
            .unwrap()
            .mate()
            .is_some()
    );
}

/// A player leaving the world takes its mates off their instance (none is left behind with a stale owner).
#[test]
fn a_player_removed_takes_its_mates_along() {
    let mut world = World::new();
    let field = field(&mut world);
    let a = owner(&mut world, 1, field);
    let b = owner(&mut world, 2, field);
    let a_pet = world.spawn_mate(mate(a, CompanionRef::pet(1), 11)).unwrap();
    let b_pet = world.spawn_mate(mate(b, CompanionRef::pet(1), 12)).unwrap();
    assert_eq!(world.instance(field).unwrap().mate_count(), 2);
    world.remove_player(a, GameTime::ZERO).unwrap();
    assert!(world.mate(a_pet).is_none());
    assert!(world.mate(b_pet).is_some());
    assert_eq!(world.mates(field).map(|(key, _)| key).collect::<Vec<_>>(), [b_pet]);
}
