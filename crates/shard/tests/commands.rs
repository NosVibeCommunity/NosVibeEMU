//! Commands: lookup, roles, answers, a command that fails; shutdown.

use crate::support::{Harness, TOWN, cell, record};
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
fn a_command_that_panics_answers_an_error_and_is_reported() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take_outbound();
    let answer = h.command("crash", "", CommandCaller::Session(SessionId::new(1)));
    assert!(matches!(answer, Err(CommandError::Refused(_))), "{answer:?}");
    assert!(
        h.outbound
            .iter()
            .any(|m| matches!(m, Outbound::Fault(r) if r.during == "command"))
    );
    // The caller's map was the scope: it was moved to safety.
    assert_eq!(h.location(1).unwrap().0, crate::support::SAFE);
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
                snapshot: shard::SaveSnapshot {
                    map: TOWN,
                    cell: cell(4, 3)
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
