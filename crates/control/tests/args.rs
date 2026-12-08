//! Arguments from JSON and from `$` lines into the keyed form; the schema and usage.

use crate::support::{FIXTURE_PARAMS, INJECT_PARAMS, TELEPORT_PARAMS};
use control::args::{ArgError, check_params, from_json, from_line, input_schema, usage};
use game_api::{Args, Param, ParamKind};
use serde_json::{Value, json};

fn object(value: Value) -> serde_json::Map<String, Value> {
    match value {
        Value::Object(object) => object,
        _ => panic!("not an object"),
    }
}

#[test]
fn a_json_object_becomes_keyed_words_in_parameter_order() {
    let keyed = from_json(
        TELEPORT_PARAMS,
        &object(json!({ "player": "Alice", "map": 1, "y": "3", "x": 4 })),
    );
    assert_eq!(keyed.as_deref(), Ok("map=1 x=4 y=3 player=Alice"));
    // Left out, or null: not given.
    let keyed = from_json(
        TELEPORT_PARAMS,
        &object(json!({ "map": 2, "x": null, "player": "Alice" })),
    );
    assert_eq!(keyed.as_deref(), Ok("map=2 player=Alice"));
    // A player left out means the caller in game; off the game there is none: it must be named (PR #6 review).
    let keyed = from_json(TELEPORT_PARAMS, &object(json!({ "map": 2 })));
    assert_eq!(keyed, Err(ArgError::Missing("player")));
}

#[test]
fn a_json_object_that_does_not_fit_is_refused_by_name() {
    let refused = |value: Value| from_json(TELEPORT_PARAMS, &object(value)).unwrap_err();
    assert_eq!(refused(json!({ "x": 1 })), ArgError::Missing("map"));
    assert_eq!(refused(json!({ "map": 1, "z": 1 })), ArgError::Unknown("z".into()));
    assert_eq!(
        refused(json!({ "map": "one" })),
        ArgError::Invalid("map", "a whole number")
    );
    assert_eq!(
        refused(json!({ "map": 1.5 })),
        ArgError::Invalid("map", "a whole number")
    );
    assert_eq!(
        refused(json!({ "map": true })),
        ArgError::Invalid("map", "a whole number")
    );
    // A one-word value cannot hold what separates the keyed form's words.
    for name in ["Al ice", "Al=ice", "Al^ice", "Al\nice", ""] {
        assert_eq!(
            refused(json!({ "map": 1, "player": name })),
            ArgError::Invalid("player", "a character's name"),
            "{name:?}"
        );
    }
    let choice = from_json(
        INJECT_PARAMS,
        &object(json!({ "player": "A", "direction": "up", "line": "x" })),
    );
    assert_eq!(choice, Err(ArgError::Invalid("direction", "one of its choices")));
}

#[test]
fn free_text_and_json_go_last_after_a_line_break_whole() {
    let keyed = from_json(
        INJECT_PARAMS,
        &object(json!({ "line": "say a=b  c\nd", "direction": "in", "player": "Alice" })),
    )
    .unwrap();
    assert_eq!(keyed, "player=Alice direction=in\nline=say a=b  c\nd");
    let args = Args::new(&keyed);
    assert_eq!(args.get("line"), Some("say a=b  c\nd"));
    assert_eq!(args.get("direction"), Some("in"));
    // Any JSON value, written compactly.
    let keyed = from_json(
        FIXTURE_PARAMS,
        &object(json!({ "name": "bob", "fixture": { "level": 9, "map": [1, 2] } })),
    );
    assert_eq!(keyed.as_deref(), Ok("name=bob\nfixture={\"level\":9,\"map\":[1,2]}"));
    // Free text must be a string.
    let refused = from_json(
        INJECT_PARAMS,
        &object(json!({ "player": "A", "direction": "in", "line": 4 })),
    );
    assert_eq!(refused, Err(ArgError::Invalid("line", "text")));
}

#[test]
fn a_game_line_places_words_by_kind_and_leaves_the_caller_as_the_player() {
    let line = |text: &str| from_line(TELEPORT_PARAMS, text, Some("Gm"));
    // The reference server's `$tp` forms: a map, or a map and a cell; the caller is moved.
    assert_eq!(line("1").as_deref(), Ok("map=1 player=Gm"));
    assert_eq!(line("1 4 3").as_deref(), Ok("map=1 x=4 y=3 player=Gm"));
    // A name passes over the optional cell.
    assert_eq!(line("1 Alice").as_deref(), Ok("map=1 player=Alice"));
    assert_eq!(line("1 4 3 Alice").as_deref(), Ok("map=1 x=4 y=3 player=Alice"));
    // `^` is a space, as the client writes it; spaces repeat.
    assert_eq!(line("1^4  3").as_deref(), Ok("map=1 x=4 y=3 player=Gm"));
    // Named words, in any order.
    assert_eq!(line("player=Alice map=2 y=7").as_deref(), Ok("map=2 y=7 player=Alice"));
    // A required word that does not fit, or one too many.
    assert_eq!(line("Alice"), Err(ArgError::Invalid("map", "a whole number")));
    assert_eq!(line("1 4 3 Alice Bob"), Err(ArgError::Extra(5)));
    assert_eq!(line(""), Err(ArgError::Missing("map")));
    assert_eq!(line("map=x"), Err(ArgError::Invalid("map", "a whole number")));
    // Without a caller (no game), a player left out stays out.
    assert_eq!(from_line(TELEPORT_PARAMS, "1", None).as_deref(), Ok("map=1"));
}

#[test]
fn a_game_line_gives_free_text_the_rest_of_the_line_as_typed() {
    let keyed = from_line(INJECT_PARAMS, "Alice in say  hi x=1", Some("Gm")).unwrap();
    assert_eq!(keyed, "player=Alice direction=in\nline=say  hi x=1");
    let keyed = from_line(INJECT_PARAMS, "Gm direction=out line=say a b", Some("Gm")).unwrap();
    assert_eq!(keyed, "player=Gm direction=out\nline=say a b");
    // A choice that is not one.
    assert_eq!(
        from_line(INJECT_PARAMS, "Alice sideways x", None),
        Err(ArgError::Invalid("direction", "one of its choices"))
    );
}

/// Council R1-7: only an optional player stands for the caller left out; a required one (`$kick <player>`) names
/// someone else, and left out it is missing, never the caller (`$kick` alone kicked the game master).
#[test]
fn a_required_player_left_out_is_missing_not_the_caller() {
    let kick = [Param::required("player", ParamKind::Player, "who")];
    assert_eq!(from_line(&kick, "", Some("Gm")), Err(ArgError::Missing("player")));
    assert_eq!(from_line(&kick, "Alice", Some("Gm")).as_deref(), Ok("player=Alice"));
    assert_eq!(
        from_line(INJECT_PARAMS, "direction=out line=say a b", Some("Gm")),
        Err(ArgError::Missing("player"))
    );
    let speed = [
        Param::required("speed", ParamKind::Integer, "how fast"),
        Param::optional("player", ParamKind::Player, "who (in game: yourself)"),
    ];
    assert_eq!(from_line(&speed, "40", Some("Gm")).as_deref(), Ok("speed=40 player=Gm"));
}

#[test]
fn parameters_are_checked_like_the_registry_checks_them() {
    assert_eq!(check_params(TELEPORT_PARAMS), None);
    assert_eq!(check_params(INJECT_PARAMS), None);
    let text_first = [
        Param::required("line", ParamKind::Text, ""),
        Param::required("player", ParamKind::Player, ""),
    ];
    assert_eq!(check_params(&text_first), Some("line"));
    let required_late = [
        Param::optional("a", ParamKind::Word, ""),
        Param::required("b", ParamKind::Word, ""),
    ];
    assert_eq!(check_params(&required_late), Some("b"));
    assert_eq!(
        check_params(&[Param::required("Bad", ParamKind::Word, "")]),
        Some("Bad")
    );
}

#[test]
fn the_schema_and_the_usage_follow_the_parameters() {
    assert_eq!(
        input_schema(INJECT_PARAMS),
        json!({
            "type": "object",
            "properties": {
                "player": { "type": "string", "description": "who" },
                "direction": { "type": "string", "enum": ["in", "out"], "description": "which way" },
                "line": { "type": "string", "description": "the packet" },
            },
            "required": ["player", "direction", "line"],
            "additionalProperties": false,
        })
    );
    assert_eq!(
        input_schema(FIXTURE_PARAMS)["properties"]["fixture"],
        json!({ "description": "what to make" })
    );
    assert_eq!(
        usage("player.teleport", TELEPORT_PARAMS),
        "player.teleport <map> [x] [y] [player]"
    );
}

#[test]
fn a_number_or_word_and_pairs_pass_a_name_on_to_the_player() {
    // `$speed Alice` (PR #23 review): a word that is neither a number nor `off` is not the speed but the player.
    const SPEED: &[Param] = &[
        Param::optional("speed", ParamKind::NumberOr(&["off"]), ""),
        Param::optional("player", ParamKind::Player, ""),
    ];
    let line = |words: &str| from_line(SPEED, words, Some("Keeper"));
    assert_eq!(line("Alice").as_deref(), Ok("player=Alice"));
    assert_eq!(line("off Alice").as_deref(), Ok("speed=off player=Alice"));
    assert_eq!(line("20").as_deref(), Ok("speed=20 player=Keeper"));
    assert_eq!(line("").as_deref(), Ok("player=Keeper"));
    assert_eq!(
        line("speed=fast"),
        Err(ArgError::Invalid("speed", "a whole number or one of its words"))
    );
    // `$shell main random Alice`: not pairs, so the player.
    const SHELL: &[Param] = &[
        Param::optional("lines", ParamKind::Pairs, ""),
        Param::optional("player", ParamKind::Player, ""),
    ];
    let line = |words: &str| from_line(SHELL, words, Some("Keeper"));
    assert_eq!(line("Alice").as_deref(), Ok("player=Alice"));
    assert_eq!(line("hp:5,def:3 Alice").as_deref(), Ok("lines=hp:5,def:3 player=Alice"));
    for bad in ["lines=hp", "lines=hp:5,", "lines=:5"] {
        assert!(line(bad).is_err(), "{bad}");
    }
    // Over MCP: a number or the words; the pairs' pattern.
    let schema = input_schema(SPEED);
    assert_eq!(
        schema["properties"]["speed"]["anyOf"],
        json!([
            { "type": "integer" },
            { "type": "string", "pattern": "^-?[0-9]+$" },
            { "type": "string", "enum": ["off"] },
        ])
    );
    // A number as a string, as the parser takes it (and the schema says).
    assert_eq!(
        from_json(SPEED, &object(json!({ "speed": "25", "player": "A" }))).as_deref(),
        Ok("speed=25 player=A")
    );
    assert_eq!(
        from_json(SPEED, &object(json!({ "speed": 20, "player": "A" }))).as_deref(),
        Ok("speed=20 player=A")
    );
    assert_eq!(
        from_json(SPEED, &object(json!({ "speed": "off", "player": "A" }))).as_deref(),
        Ok("speed=off player=A")
    );
    assert!(from_json(SPEED, &object(json!({ "speed": "fast", "player": "A" }))).is_err());
    assert_eq!(input_schema(SHELL)["properties"]["lines"]["type"], "string");
}
