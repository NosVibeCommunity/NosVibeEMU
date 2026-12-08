//! `help` (D172), names without case (D173) and the chat's errors (D180).

use crate::support::{answers, block_on, commands, control};
use control::help::{TOPICS, topic};
use control::{CallError, DispatchError, GameAnswer, Mode, PlayerCaller};
use game_api::CommandError;
use ids::ChannelId;
use serde_json::{Map, Value, json};
use world::{Role, SessionId};

fn caller(role: Role) -> PlayerCaller {
    PlayerCaller {
        session: SessionId::new(7),
        channel: ChannelId::new(2),
        role,
        name: "Gm".into(),
        line: 1,
    }
}

fn done(answer: GameAnswer) -> Vec<String> {
    match answer {
        GameAnswer::Done(lines) => lines,
        other => panic!("{other:?}"),
    }
}

#[test]
fn each_role_sees_exactly_its_commands_and_production_hides_development_ones() {
    let (front, _) = control(Mode::Production, vec![]);
    let help = |role| done(block_on(front.game_line(caller(role), "$help")));
    assert_eq!(
        help(Role::Player),
        [
            "Your commands (2); $help <command> or <topic> for more:",
            "Server: e, help"
        ]
    );
    assert_eq!(help(Role::Moderator), help(Role::Player));
    assert_eq!(
        help(Role::GameMaster),
        [
            "Your commands (4); $help <command> or <topic> for more:",
            "World: players.list, teleport",
            "Server: e, help"
        ]
    );
    // `packets.inject` is an administrator's; `fixture.apply` is development only, so production has none.
    assert_eq!(
        help(Role::Administrator),
        [
            "Your commands (5); $help <command> or <topic> for more:",
            "World: players.list, teleport",
            "Server: e, help, packets.inject"
        ]
    );
    let (front, _) = control(Mode::Development, vec![]);
    assert_eq!(
        done(block_on(front.game_line(caller(Role::Administrator), "$help")))[2],
        "Server: e, fixture.apply, help, packets.inject"
    );
}

#[test]
fn help_on_a_command_by_alias_or_name_without_case() {
    let (front, _) = control(Mode::Production, vec![]);
    let expected = [
        "$teleport <map> [x] [y] [player]",
        "moves a player",
        "Also: player.teleport. Role: gm.",
        "map: the map",
        "x: the column",
        "y: the row",
        "player: who",
    ];
    assert_eq!(
        done(block_on(front.game_line(caller(Role::GameMaster), "$Help Teleport"))),
        expected
    );
    assert_eq!(
        done(block_on(
            front.game_line(caller(Role::GameMaster), "$help player.teleport")
        ))[..3],
        [
            "$player.teleport <map> [x] [y] [player]",
            "moves a player",
            "Also: teleport. Role: gm."
        ]
    );
}

#[test]
fn help_on_a_topic_lists_usages_and_summaries() {
    let (front, _) = control(Mode::Production, vec![]);
    assert_eq!(
        done(block_on(front.game_line(caller(Role::GameMaster), "$help world"))),
        [
            "World (2):",
            "$players.list - the players",
            "$teleport <map> [x] [y] [player] - moves a player"
        ]
    );
}

#[test]
fn help_on_a_higher_or_unknown_command_answers_the_same() {
    let (front, _) = control(Mode::Production, vec![]);
    let refused = |line: &str| block_on(front.game_line(caller(Role::Player), line));
    assert_eq!(
        refused("$help teleport"),
        GameAnswer::Failed(vec!["help: no command teleport".into()])
    );
    assert_eq!(
        refused("$help nothing"),
        GameAnswer::Failed(vec!["help: no command nothing".into()])
    );
    // A topic with none of the caller's commands is no topic for it.
    assert_eq!(
        refused("$help world"),
        GameAnswer::Failed(vec!["help: no command world".into()])
    );
    // A development command in production does not exist.
    assert_eq!(
        block_on(front.game_line(caller(Role::Administrator), "$help fixture.apply")),
        GameAnswer::Failed(vec!["help: no command fixture.apply".into()])
    );
}

#[test]
fn help_over_mcp_lists_every_command_of_the_mode_as_json() {
    let (front, _) = control(Mode::Production, vec![]);
    let answer = block_on(front.call_json("help", &Map::new())).unwrap();
    let listing: Value = serde_json::from_str(&answer).unwrap();
    let names: Vec<&str> = listing["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["echo", "help", "packets.inject", "player.teleport", "players.list"]
    );
    assert_eq!(
        listing["commands"][3],
        json!({
            "name": "player.teleport",
            "aliases": ["teleport"],
            "role": "gm",
            "usage": "player.teleport <map> [x] [y] [player]",
            "summary": "moves a player",
            "topic": "World",
        })
    );
    let one = block_on(front.call_json("help", json!({ "topic": "world" }).as_object().unwrap())).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&one).unwrap()["commands"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        block_on(front.call_json("help", json!({ "topic": "nothing" }).as_object().unwrap())),
        Err(CallError::Command(CommandError::NotFound("command")))
    );
}

#[test]
fn topics_come_from_the_names_first_segment() {
    assert_eq!(topic("player.teleport"), "World");
    assert_eq!(topic("player.goto"), "World");
    assert_eq!(topic("sessions.list"), "World");
    assert_eq!(topic("player.gold"), "Character");
    assert_eq!(topic("item.create"), "Items");
    assert_eq!(topic("monster.spawn"), "Combat");
    assert_eq!(topic("sp.set"), "Companions");
    assert_eq!(topic("family.xp"), "Social");
    assert_eq!(topic("account.ban"), "Accounts");
    assert_eq!(topic("content.apply"), "Server");
    assert_eq!(topic("help"), "Server");
    assert!(
        commands(Mode::Development)
            .iter()
            .all(|c| TOPICS.contains(&topic(c.name)))
    );
}

#[test]
fn names_are_found_without_case_and_errors_name_what_was_typed() {
    let (front, shards) = control(
        Mode::Production,
        vec![answers(Ok(Err(CommandError::Refused("not now"))))],
    );
    assert_eq!(
        block_on(front.game_line(caller(Role::GameMaster), "$TelePort 1")),
        GameAnswer::Failed(vec!["TelePort: not now".into()])
    );
    assert_eq!(shards.calls.lock().unwrap()[0].1, "player.teleport");
    assert_eq!(
        block_on(front.game_line(caller(Role::GameMaster), "$Nothing")),
        GameAnswer::Failed(vec!["Unknown command $Nothing. $help lists yours.".into()])
    );
    assert_eq!(
        block_on(front.game_line(caller(Role::GameMaster), "$TP x")),
        GameAnswer::Failed(vec!["Unknown command $TP. $help lists yours.".into()])
    );
    assert_eq!(
        block_on(front.game_line(caller(Role::GameMaster), "$Teleport x")),
        GameAnswer::Failed(vec![
            "Teleport: `map` takes a whole number".into(),
            "Usage: $teleport <map> [x] [y] [player]".into()
        ])
    );
    // Above the role: nothing, whatever the case.
    assert_eq!(
        block_on(front.game_line(caller(Role::Player), "$TELEPORT 1")),
        GameAnswer::Silent
    );
}

#[test]
fn a_handlers_usage_error_and_a_busy_shard_read_plainly() {
    let (front, _) = control(
        Mode::Production,
        vec![answers(Ok(Err(CommandError::Usage(
            "player.teleport <map> | <x> <y> [<player>]",
        ))))],
    );
    assert_eq!(
        block_on(front.game_line(caller(Role::GameMaster), "$teleport 1")),
        GameAnswer::Failed(vec![
            "teleport: wrong arguments".into(),
            "Usage: $teleport <map> | <x> <y> [<player>]".into()
        ])
    );
    let (front, _) = control(Mode::Production, vec![answers(Err(DispatchError::Busy))]);
    assert_eq!(
        block_on(front.game_line(caller(Role::GameMaster), "$teleport 1")),
        GameAnswer::Failed(vec!["teleport: busy, try again".into()])
    );
}
