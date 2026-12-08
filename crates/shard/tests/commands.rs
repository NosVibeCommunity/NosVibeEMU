//! Commands: lookup, roles, answers, a command that fails; shutdown.

use crate::support::{FIELD, Harness, SAFE, TOWN, cell, record};
use game_api::{CommandError, DisconnectReason};
use ids::CharacterId;
use shard::{CommandCaller, Inbound, Outbound};
use world::{Role, SessionId};

#[test]
fn commands_answer_by_name_and_check_the_role_of_a_player() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter_as(2, Role::GameMaster, record(2, TOWN, cell(1, 0)));
    assert_eq!(
        h.command("players.count", "", CommandCaller::Operator),
        Ok("2".to_owned())
    );
    assert_eq!(
        h.command("players.count", "", CommandCaller::Session(SessionId::new(2))),
        Ok("2".to_owned())
    );
    assert_eq!(
        h.command("players.count", "", CommandCaller::Session(SessionId::new(1))),
        Err(CommandError::Forbidden)
    );
    assert_eq!(
        h.command("players.count", "", CommandCaller::Session(SessionId::new(9))),
        Err(CommandError::Forbidden),
        "a session not in the world"
    );
    assert_eq!(
        h.command("no.such", "", CommandCaller::Operator),
        Err(CommandError::Unknown)
    );
}

#[test]
fn a_command_that_panics_answers_an_error_and_is_reported_without_touching_the_callers_map() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.take(1);
    h.take(2);
    h.take_outbound();
    let town = h.shard.world().base_instance(crate::support::CHANNEL, TOWN);
    let answer = h.command("crash", "", CommandCaller::Session(SessionId::new(1)));
    assert!(matches!(answer, Err(CommandError::Refused(_))), "{answer:?}");
    let reports: Vec<_> = h
        .outbound
        .iter()
        .filter_map(|m| match m {
            Outbound::Fault(report) => Some(report.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(reports.len(), 1);
    assert_eq!(
        (reports[0].during, reports[0].instance, reports[0].players),
        ("command", None, 0)
    );
    // A command has no map instance (runtime.md §6): the caller's town and everyone on it stay as they were.
    assert_eq!(h.shard.world().base_instance(crate::support::CHANNEL, TOWN), town);
    assert_eq!(h.location(1), Some((TOWN, cell(0, 0))));
    assert_eq!(h.location(2), Some((TOWN, cell(1, 0))));
    assert!(h.take(2).is_empty());
}

/// Council J7, runtime.md §4: a command that asks for a map change answers once the change ran, from the world as it
/// left it: the map it asked for, or the safe place when joining it failed (the dungeon's join breaks).
#[test]
fn a_command_answer_finished_when_settled_reads_where_its_request_left_the_player() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    let answer = h.command("goto", "session=1 map=2", CommandCaller::Operator).unwrap();
    let (x, y) = h.location(1).map(|(_, at)| (at.x, at.y)).unwrap();
    assert_eq!(answer, format!("2 {x} {y}"));
    assert_eq!(h.location(1).map(|(map, _)| map), Some(FIELD));
    // The join of the dungeon faults: the player is moved to the safe place, and the answer says so.
    let answer = h.command("goto", "session=1 map=5", CommandCaller::Operator).unwrap();
    assert_eq!(answer, "3 1 1");
    assert_eq!(h.location(1), Some((SAFE, cell(1, 1))));
}

#[test]
fn shutdown_disconnects_and_saves_everyone_then_stops() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.send(2, &["walk 4 3"]);
    h.take_outbound();
    h.handle(Inbound::Shutdown);
    let outbound = h.take_outbound();
    assert_eq!(
        outbound,
        [
            Outbound::Disconnect {
                session: SessionId::new(1),
                reason: DisconnectReason::Shutdown
            },
            Outbound::Left {
                session: SessionId::new(1),
                character: CharacterId::new(1),
                final_save: None
            },
            Outbound::Disconnect {
                session: SessionId::new(2),
                reason: DisconnectReason::Shutdown
            },
            Outbound::Save {
                character: CharacterId::new(2),
                session: SessionId::new(2),
                snapshot: shard::SaveSnapshot {
                    map: TOWN,
                    cell: cell(4, 3),
                    hp: 500,
                    mp: 300,
                    levels: world::Levels {
                        level: 10,
                        job: 5,
                        hero: 0
                    },
                    items: world::items::ItemsSnapshot::default(),
                    progress: Default::default(),
                    class: ids::Class::Archer,
                    gender: ids::Gender::Female,
                    hair_style: ids::HairStyle::new(1),
                    hair_color: ids::HairColor::new(2),
                },
                version: 4
            },
            Outbound::Left {
                session: SessionId::new(2),
                character: CharacterId::new(2),
                final_save: Some(4)
            },
            Outbound::Stopped,
        ]
    );
    assert!(h.shard.is_stopped());
    // A stopped shard takes nobody in.
    h.enter(3, TOWN, cell(0, 0));
    assert!(h.take_outbound().is_empty());
    assert_eq!(h.shard.world().player_count(), 0);
}
