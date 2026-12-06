//! The team follows its owner: a map change, a channel move, a relog, the owner's death and revival elsewhere, and the
//! map tick bringing back one left far behind (`entities.md` §3).

use crate::support::{
    CH1, CH2, FIELD, TOWN, command, enter, game, hero, login, mate_of, mates_in, player_on, record, same_instance,
    send, server, team, two_channels, with,
};
use game_api::CompanionRef;
use ids::CharacterId;

/// A teleport to another map: the players left behind get the mates' `out 2`; the team stands next to its owner on
/// the new map.
#[test]
fn the_team_follows_a_map_change() {
    let mut sim = server();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    let (two, _) = enter(&mut sim, hero(2, TOWN, (8, 5), Vec::new()));
    let (partner, _) = mate_of(&sim, 0, 1, CompanionRef::partner(0)).unwrap();
    let (pet, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    sim.received(one).unwrap();
    command(&mut sim, "player.teleport", "map=2 x=14 y=8 player=Hero1");
    let seen = sim.received(two).unwrap();
    assert_eq!(
        with(&seen, "out 2 "),
        [format!("out 2 {partner}"), format!("out 2 {pet}")]
    );
    let lines = sim.received(one).unwrap();
    assert_eq!(mates_in(&lines).len(), 2, "{lines:?}");
    for at in [CompanionRef::partner(0), CompanionRef::pet(0)] {
        assert!(same_instance(&sim, 0, 1, at), "{at} on the field");
    }
    let (_, cell) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    assert_eq!((cell.x, cell.y), (15, 9));
    assert_eq!(player_on(&sim, 0, 1).location().unwrap().map, FIELD);
    assert_eq!(
        sim.shard(0)
            .unwrap()
            .world()
            .mates(player_on(&sim, 0, 2).instance().unwrap())
            .count(),
        0
    );
}

/// Logging out takes the mates off the map (`out 2`) and saves the records; logging in again places the team.
#[test]
fn a_relog_keeps_the_records_and_places_the_team_again() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    let (two, _) = enter(&mut sim, hero(2, TOWN, (8, 5), Vec::new()));
    send(&mut sim, one, &["walk 6 5 0 14"]);
    sim.received(two).unwrap();
    // The records as entered, their HP and MP as the shard holds them (cut to the maxima when placed).
    let vitals: Vec<(u32, u32)> = player_on(&sim, 0, 1)
        .companions()
        .unwrap()
        .all()
        .iter()
        .map(|record| (record.hp, record.mp))
        .collect();
    let mut held = team();
    for (record, (hp, mp)) in held.iter_mut().zip(vitals) {
        (record.hp, record.mp) = (hp, mp);
    }
    sim.disconnect(one).unwrap();
    let seen = sim.received(two).unwrap();
    assert_eq!(with(&seen, "out 2 ").len(), 2, "{seen:?}");
    let saved = sim.store().get(CharacterId::new(1)).unwrap();
    assert_eq!(saved.progress.companions.len(), 3);
    assert!(saved.progress.companions.iter().all(|c| c.mate().is_none()));
    assert_eq!(saved.progress.companions, held);

    let again = sim.enter(login(1, CH1)).unwrap();
    let lines = sim.received(again).unwrap();
    assert_eq!(with(&lines, "pinit").len(), 1, "{lines:?}");
    assert!(same_instance(&sim, 0, 1, CompanionRef::pet(0)));
}

/// A channel move carries the records with the save; the team stands next to its owner on the other channel.
#[test]
fn a_channel_move_carries_the_team() {
    let mut sim = two_channels();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    command(&mut sim, "channel.move", "channel=2 player=Hero1");
    assert!(sim.is_closed(one));
    let there = sim.enter_from(login(1, CH2), ids::CharacterSlot::new(0)).unwrap();
    let lines = sim.received(there).unwrap();
    assert_eq!(mates_in(&lines).len(), 2, "{lines:?}");
    let shard = sim.shard_index(CH2).unwrap();
    assert!(same_instance(&sim, shard, 1, CompanionRef::partner(0)));
    assert!(same_instance(&sim, shard, 1, CompanionRef::pet(0)));
    assert_eq!(sim.shard(0).unwrap().world().players().count(), 0);
}

/// The owner dies on the field and, without an answer, revives at the town's save point: its team stays by its body
/// while it is dead, then follows it to the town.
#[test]
fn the_owners_death_and_revival_elsewhere_take_the_team_along() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, FIELD, (14, 8), team()));
    command(&mut sim, "player.kill", "player=Hero1");
    assert!(same_instance(&sim, 0, 1, CompanionRef::pet(0)), "by its body");
    sim.advance(20_100).unwrap();
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "revive ").len(), 1, "{lines:?}");
    assert_eq!(player_on(&sim, 0, 1).location().unwrap().map, TOWN);
    assert!(same_instance(&sim, 0, 1, CompanionRef::partner(0)));
    assert!(same_instance(&sim, 0, 1, CompanionRef::pet(0)));
    assert!(record(&sim, 0, 1, CompanionRef::pet(1)).unwrap().mate().is_none());
}

/// A mate left `follow_distance` (20) cells or more behind its owner is placed next to it again by the map tick, and
/// the map gets its `tp 2`; one 19 cells away stays.
#[test]
fn a_mate_left_far_behind_is_brought_back() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (2, 5), team()));
    let (two, _) = enter(&mut sim, hero(2, TOWN, (8, 5), Vec::new()));
    let (pet, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    send(&mut sim, one, &[&format!("ptctl 1 1 {pet} 21 5")]);
    sim.advance(1_000).unwrap();
    let (_, cell) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    assert_eq!((cell.x, cell.y), (21, 5), "19 cells away: it stays");
    sim.received(two).unwrap();
    send(&mut sim, one, &[&format!("ptctl 1 1 {pet} 22 5")]);
    sim.advance(1_000).unwrap();
    let (_, cell) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    assert_eq!((cell.x, cell.y), (3, 6));
    let seen = sim.received(two).unwrap();
    assert_eq!(with(&seen, "tp "), [format!("tp 2 {pet} 3 6 0")], "{seen:?}");
}
