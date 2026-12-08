//! MCP's JSON-RPC: the handshake, the tools, the calls and every error.

use crate::support::{answers, block_on, control};
use control::Mode;
use control::mcp::Mcp;
use game_api::CommandError;
use serde_json::{Value, json};

fn mcp(mode: Mode) -> Mcp {
    let (control, _) = control(
        mode,
        vec![
            answers(Ok(Err(CommandError::NotFound("player")))),
            answers(Ok(Ok("{\"moved\":true}".into()))),
        ],
    );
    Mcp::new(control, "nosvibe", "0.0.0")
}

fn handle(mcp: &Mcp, message: &Value) -> Option<Value> {
    block_on(mcp.handle(message.to_string().as_bytes()))
}

fn request(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params })
}

#[test]
fn initialize_answers_the_clients_version_when_known_else_the_newest() {
    let mcp = mcp(Mode::Development);
    let answer = handle(&mcp, &request("initialize", json!({ "protocolVersion": "2025-06-18" }))).unwrap();
    assert_eq!(answer["id"], 7);
    assert_eq!(answer["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        answer["result"]["capabilities"],
        json!({ "tools": { "listChanged": false } })
    );
    assert_eq!(
        answer["result"]["serverInfo"],
        json!({ "name": "nosvibe", "version": "0.0.0" })
    );
    let answer = handle(&mcp, &request("initialize", json!({ "protocolVersion": "1999-01-01" }))).unwrap();
    assert_eq!(answer["result"]["protocolVersion"], control::mcp::PROTOCOL_VERSIONS[0]);
    let answer = handle(&mcp, &request("ping", json!({}))).unwrap();
    assert_eq!(answer["result"], json!({}));
}

#[test]
fn notifications_and_client_answers_get_no_answer() {
    let mcp = mcp(Mode::Development);
    let notification = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(handle(&mcp, &notification), None);
    let answer = json!({ "jsonrpc": "2.0", "id": 1, "result": {} });
    assert_eq!(handle(&mcp, &answer), None);
    let failed = json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": 1, "message": "no" } });
    assert_eq!(handle(&mcp, &failed), None);
    // An error about a request whose id could not be read has a null id.
    let unread = json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "no" } });
    assert_eq!(handle(&mcp, &unread), None);
}

#[test]
fn malformed_messages_get_their_json_rpc_errors() {
    let mcp = mcp(Mode::Development);
    let code = |answer: Option<Value>| answer.unwrap()["error"]["code"].as_i64().unwrap();
    assert_eq!(code(block_on(mcp.handle(b"{not json"))), -32700);
    // Batches were taken out of the protocol.
    assert_eq!(code(handle(&mcp, &json!([request("ping", json!({}))]))), -32600);
    assert_eq!(
        code(handle(&mcp, &json!({ "jsonrpc": "1.0", "id": 1, "method": "ping" }))),
        -32600
    );
    assert_eq!(
        code(handle(&mcp, &json!({ "jsonrpc": "2.0", "id": [1], "method": "ping" }))),
        -32600
    );
    assert_eq!(code(handle(&mcp, &request("resources/list", json!({})))), -32601);
    // Council G21: an object with neither a method nor a result or an error is not a response.
    assert_eq!(code(handle(&mcp, &json!({ "jsonrpc": "2.0", "id": 1 }))), -32600);
    // Council J10: a response has an id and exactly one of a result and an error.
    for message in [
        json!({ "jsonrpc": "2.0", "result": {} }),
        json!({ "jsonrpc": "2.0", "error": { "code": 1, "message": "no" } }),
        json!({ "jsonrpc": "2.0", "result": {}, "error": { "code": 1, "message": "no" } }),
        json!({ "jsonrpc": "2.0", "id": 1, "result": {}, "error": { "code": 1, "message": "no" } }),
        json!({ "jsonrpc": "2.0", "id": [1], "result": {} }),
    ] {
        assert_eq!(code(handle(&mcp, &message)), -32600, "{message}");
    }
    assert_eq!(
        code(handle(&mcp, &json!({ "jsonrpc": "2.0", "id": 1, "method": 7 }))),
        -32600
    );
    assert_eq!(
        code(handle(&mcp, &request("tools/call", json!({ "name": "nothing" })))),
        -32602
    );
    assert_eq!(
        code(handle(&mcp, &request("tools/call", json!({ "arguments": {} })))),
        -32602
    );
    assert_eq!(
        code(handle(
            &mcp,
            &request("tools/call", json!({ "name": "echo", "arguments": [1] }))
        )),
        -32602
    );
}

fn tool_names(answer: &Value) -> Vec<&str> {
    answer["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect()
}

#[test]
fn tools_are_listed_with_underscores_and_production_lists_all_but_the_development_ones() {
    let answer = handle(&mcp(Mode::Development), &request("tools/list", json!({}))).unwrap();
    assert_eq!(
        tool_names(&answer),
        [
            "echo",
            "fixture_apply",
            "help",
            "packets_inject",
            "player_teleport",
            "players_list"
        ]
    );
    let teleport = &answer["result"]["tools"][4];
    assert_eq!(teleport["title"], "player.teleport");
    assert_eq!(teleport["description"], "moves a player");
    // A player left out in game is the caller; off the game there is none, so MCP must name it (PR #6 review).
    assert_eq!(teleport["inputSchema"]["required"], json!(["map", "player"]));
    assert_eq!(teleport["annotations"]["readOnlyHint"], false);
    let answer = handle(&mcp(Mode::Production), &request("tools/list", json!({}))).unwrap();
    assert_eq!(
        tool_names(&answer),
        ["echo", "help", "packets_inject", "player_teleport", "players_list"]
    );
}

#[test]
fn a_call_answers_its_text_and_arguments_that_do_not_fit_are_invalid_params() {
    let mcp = mcp(Mode::Development);
    let call = |name: &str, arguments: Value| {
        let answer = handle(
            &mcp,
            &request("tools/call", json!({ "name": name, "arguments": arguments })),
        )
        .unwrap();
        let result = answer["result"].clone();
        (
            result["content"][0]["text"].as_str().unwrap().to_owned(),
            result["isError"].as_bool().unwrap(),
        )
    };
    assert_eq!(
        call("player_teleport", json!({ "map": 1, "player": "A" })),
        ("{\"moved\":true}".into(), false)
    );
    // Council G13 (commands.md §5): arguments that do not fit are JSON-RPC's invalid params, with the reason.
    let answer = handle(
        &mcp,
        &request(
            "tools/call",
            json!({ "name": "player_teleport", "arguments": { "map": "x" } }),
        ),
    )
    .unwrap();
    assert_eq!(answer["error"]["code"], -32602);
    assert_eq!(
        answer["error"]["message"],
        "`map` takes a whole number; usage: player.teleport <map> [x] [y] [player]"
    );
    // No player: there is no caller to stand for it, so the call is refused before any shard runs it.
    let answer = handle(
        &mcp,
        &request(
            "tools/call",
            json!({ "name": "player_teleport", "arguments": { "map": 1 } }),
        ),
    )
    .unwrap();
    assert_eq!(answer["error"]["code"], -32602);
    assert!(
        answer["error"]["message"].as_str().unwrap().contains("`player`"),
        "{answer}"
    );
}
