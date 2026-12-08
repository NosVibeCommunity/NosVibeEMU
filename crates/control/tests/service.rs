//! One call: joining the shards' answers, the checks of mode and role, the `$` line, the chat lines.

use crate::support::{Script, answers, block_on, control};
use control::game::chat_lines;
use control::{CallError, Caller, DispatchError, GameAnswer, JoinError, Mode, PlayerCaller, join};
use game_api::{CommandError, Reach};
use ids::ChannelId;
use serde_json::{Map, json};
use world::{Role, SessionId};

fn ok(text: &str) -> control::ShardAnswer {
    Ok(Ok(text.to_owned()))
}

#[test]
fn every_shard_joins_lists_in_shard_order_and_any_failure_is_the_answer() {
    assert_eq!(
        join(Reach::Every, vec![ok("[1,2]"), ok("[]"), ok("[3]")]),
        Ok("[1,2,3]".to_owned())
    );
    assert_eq!(join(Reach::Every, vec![]), Ok("[]".to_owned()));
    // A list with a shard missing would look whole.
    assert_eq!(
        join(Reach::Every, vec![ok("[1]"), Err(DispatchError::Busy)]),
        Err(JoinError::Dispatch(DispatchError::Busy))
    );
    assert_eq!(
        join(Reach::Every, vec![Ok(Err(CommandError::Usage("u"))), ok("[1]")]),
        Err(JoinError::Command(CommandError::Usage("u")))
    );
    assert_eq!(join(Reach::Every, vec![ok("{\"a\":1}")]), Err(JoinError::NotAList));
    assert_eq!(join(Reach::Every, vec![ok("not json")]), Err(JoinError::NotAList));
}

#[test]
fn find_takes_the_shard_that_holds_the_target_else_the_most_telling_error() {
    let not_found = || Ok(Err(CommandError::NotFound("player")));
    assert_eq!(
        join(Reach::Find, vec![not_found(), ok("{\"x\":1}")]),
        Ok("{\"x\":1}".to_owned())
    );
    // Found on one shard, another gone: found.
    assert_eq!(
        join(Reach::Find, vec![Err(DispatchError::Gone), ok("1")]),
        Ok("1".to_owned())
    );
    // Found nowhere.
    assert_eq!(
        join(Reach::Find, vec![not_found(), not_found()]),
        Err(JoinError::Command(CommandError::NotFound("player")))
    );
    // Not found here, but a shard that did not answer may hold it: that is the answer.
    assert_eq!(
        join(Reach::Find, vec![not_found(), Err(DispatchError::Busy)]),
        Err(JoinError::Dispatch(DispatchError::Busy))
    );
    // The target is there and refuses: its error, not the others' `NotFound`.
    assert_eq!(
        join(
            Reach::Find,
            vec![not_found(), Ok(Err(CommandError::Refused("blocked cell")))]
        ),
        Err(JoinError::Command(CommandError::Refused("blocked cell")))
    );
}

#[test]
fn the_operator_runs_shard_commands_on_every_shard_with_keyed_arguments() {
    let (control, shards) = control(Mode::Development, vec![answers(ok("[1]")), answers(ok("[2]"))]);
    let answer = block_on(control.call_json("players_list", &Map::new()));
    assert_eq!(answer, Ok("[1,2]".to_owned()));
    let arguments = json!({ "map": 1, "player": "Alice" });
    let answer = block_on(control.call_json("player.teleport", arguments.as_object().unwrap()));
    assert_eq!(answer, Ok("[1]".to_owned()), "the first shard that answers");
    let calls = shards.calls.lock().unwrap();
    assert_eq!(calls.len(), 4);
    assert_eq!(
        (calls[2].0, calls[2].1.as_str(), calls[2].2.as_str(), &calls[2].3),
        (0, "player.teleport", "map=1 player=Alice", &Caller::Operator)
    );
}

#[test]
fn production_runs_every_command_but_has_no_development_command() {
    // Decision D32: MCP runs in production, with every command but the development ones.
    let shard: Script = Box::new(|name, _, _| if name == "player.teleport" { ok("{}") } else { ok("[]") });
    let (control, shards) = control(Mode::Production, vec![shard]);
    let arguments = json!({ "map": 1, "player": "Alice" });
    assert_eq!(
        block_on(control.call_json("player_teleport", arguments.as_object().unwrap())),
        Ok("{}".to_owned())
    );
    assert_eq!(shards.calls.lock().unwrap()[0].1, "player.teleport");
    assert!(control.commands().get("fixture.apply").is_none());
    assert_eq!(
        block_on(control.call_json("fixture_apply", &Map::new())),
        Err(CallError::Unknown)
    );
    assert_eq!(
        block_on(control.call_json("players.list", &Map::new())),
        Ok("[]".to_owned())
    );
    // Development has it.
    let (control, _) = crate::support::control(Mode::Development, vec![]);
    assert!(control.commands().get("fixture.apply").is_some());
}

#[test]
fn arguments_that_do_not_fit_are_refused_with_the_usage() {
    let (control, shards) = control(Mode::Development, vec![answers(ok("{}"))]);
    let answer = block_on(control.call_json("player_teleport", json!({ "x": 1 }).as_object().unwrap()));
    let Err(error) = answer else { panic!("{answer:?}") };
    assert_eq!(
        error.to_string(),
        "`map` is missing; usage: player.teleport <map> [x] [y] [player]"
    );
    assert!(shards.calls.lock().unwrap().is_empty());
}

fn player(role: Role) -> PlayerCaller {
    PlayerCaller {
        session: SessionId::new(7),
        channel: ChannelId::new(2),
        role,
        name: "Gm".into(),
        line: 1,
    }
}

#[test]
fn a_game_line_runs_by_name_or_alias_as_its_caller() {
    let (control, shards) = control(Mode::Production, vec![answers(ok("{\"moved\":true}"))]);
    let answer = block_on(control.game_line(player(Role::GameMaster), "$teleport 1^4 3"));
    assert_eq!(answer, GameAnswer::Done(vec!["moved: true".into()]));
    let calls = shards.calls.lock().unwrap();
    assert_eq!(calls[0].1, "player.teleport");
    assert_eq!(calls[0].2, "map=1 x=4 y=3 player=Gm");
    assert_eq!(calls[0].3, Caller::Player(player(Role::GameMaster)));
}

#[test]
fn a_game_line_in_production_may_change_the_world_for_its_role() {
    let (control, _) = control(Mode::Production, vec![answers(ok("{}"))]);
    assert_eq!(
        block_on(control.game_line(player(Role::GameMaster), "$player.teleport 1")),
        GameAnswer::Done(vec!["Done.".into()])
    );
}

#[test]
fn a_player_below_the_role_gets_nothing_and_an_unknown_command_an_error() {
    let (control, shards) = control(Mode::Development, vec![answers(ok("{}"))]);
    assert_eq!(
        block_on(control.game_line(player(Role::Player), "$teleport 1")),
        GameAnswer::Silent
    );
    assert_eq!(
        block_on(control.game_line(player(Role::Player), "$nothing")),
        GameAnswer::Failed(vec!["Unknown command $nothing. $help lists yours.".into()])
    );
    assert!(shards.calls.lock().unwrap().is_empty());
    // A command for players, here a host one, by its alias; the rest of the line is its text.
    assert_eq!(
        block_on(control.game_line(player(Role::Player), "$e hello  world")),
        GameAnswer::Done(vec!["text=hello  world".into()])
    );
    assert_eq!(
        block_on(control.game_line(player(Role::GameMaster), "$teleport")),
        GameAnswer::Failed(vec![
            "teleport: `map` is missing".into(),
            "Usage: $teleport <map> [x] [y] [player]".into()
        ])
    );
}

#[test]
fn a_command_error_names_the_command() {
    let refused = answers(Ok(Err(CommandError::NotFound("player"))));
    let (control, _) = control(Mode::Development, vec![refused]);
    assert_eq!(
        block_on(control.game_line(player(Role::Administrator), "$teleport 1 Nobody")),
        GameAnswer::Failed(vec!["teleport: player not found".into()])
    );
}

#[test]
fn an_answer_is_cut_into_chat_lines() {
    assert_eq!(chat_lines("abcdefg", 3, 5), ["abc", "def", "g"]);
    assert_eq!(chat_lines("  ", 3, 5), Vec::<String>::new());
    // Characters, not bytes.
    assert_eq!(chat_lines("ąęść", 2, 5), ["ąę", "ść"]);
    // The last line says what is left out.
    assert_eq!(chat_lines("abcdefghij", 3, 2), ["abc", "... (7 more characters)"]);
    assert_eq!(chat_lines("abcdef", 3, 2), ["abc", "def"]);
    // A JSON array of strings is one line each (`stats.show`), each cut the same way; other JSON is its text.
    assert_eq!(chat_lines(r#"["ab","cdefg"]"#, 3, 5), ["ab", "cde", "fg"]);
    // Y16: the limit holds after the cut, and its last line is the notice: the array's own when it ends with one, else
    // how many lines were left out.
    assert_eq!(chat_lines(r#"["a","b","c"]"#, 3, 2), ["a", "... (2 more lines)"]);
    assert_eq!(
        chat_lines(r#"["abcdef","ghijkl","... (all)"]"#, 9, 3),
        ["abcdef", "ghijkl", "... (all)"]
    );
    assert_eq!(
        chat_lines(r#"["abcdefghijkl","mnopqr","... (all)"]"#, 9, 3),
        ["abcdefghi", "jkl", "... (all)"]
    );
    assert_eq!(chat_lines(r#"[1,"b"]"#, 3, 5), ["[1,", "\"b\"", "]"]);
}
