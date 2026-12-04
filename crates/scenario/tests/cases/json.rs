//! JSON values to Luau values and back.

use mlua::{Lua, Value};
use scenario::json::{NotJson, from_lua, to_lua};
use serde_json::json;

fn round_trip(lua: &Lua, source: &str) -> Result<serde_json::Value, NotJson> {
    let value: Value = lua.load(source).eval().unwrap();
    from_lua(&value)
}

#[test]
fn tables_become_arrays_or_objects() {
    let lua = Lua::new();
    assert_eq!(round_trip(&lua, "return { 1, 2.5, 'a' }"), Ok(json!([1, 2.5, "a"])));
    assert_eq!(
        round_trip(&lua, "return { a = { b = true } }"),
        Ok(json!({ "a": { "b": true } }))
    );
    assert_eq!(
        round_trip(&lua, "return {}"),
        Ok(json!([])),
        "an empty table is an empty sequence"
    );
    assert_eq!(
        round_trip(&lua, "return 9007199254740992"),
        Ok(json!(9_007_199_254_740_992_i64))
    );
    assert_eq!(round_trip(&lua, "return { 1, a = 2 }"), Err(NotJson::Key), "mixed keys");
    assert_eq!(round_trip(&lua, "return { [true] = 1 }"), Err(NotJson::Key));
    assert_eq!(round_trip(&lua, "return 1/0"), Err(NotJson::Number));
    assert_eq!(round_trip(&lua, "return print"), Err(NotJson::Kind("function")));
    assert_eq!(
        round_trip(
            &lua,
            "local t = {} local c = t for i = 1, 40 do c.x = {} c = c.x end return t"
        ),
        Err(NotJson::TooDeep)
    );
}

#[test]
fn answers_become_luau_values() {
    let lua = Lua::new();
    let answer = json!({ "players": [{ "name": "Ada", "x": 12, "map": null }], "frozen": true });
    let value = to_lua(&lua, &answer).unwrap();
    lua.globals().set("answer", value).unwrap();
    let ok: bool = lua
        .load("return answer.players[1].name == 'Ada' and answer.players[1].x == 12 and answer.players[1].map == nil and answer.frozen")
        .eval()
        .unwrap();
    assert!(ok);
    assert_eq!(
        from_lua(&to_lua(&lua, &answer).unwrap()),
        Ok(json!({ "players": [{ "name": "Ada", "x": 12 }], "frozen": true }))
    );
}

/// A table that holds the same child twice at every level expands to 2^depth values: the conversion is native work,
/// outside the VM's memory limit and its interrupt, so it stops at its limits with a clear error, long before the
/// process runs out of memory (council K6). A table that holds itself is named as such.
#[test]
fn shared_children_and_cycles_are_refused_within_the_limits() {
    let lua = Lua::new();
    let shared = "local t = {} local c = t for i = 1, 30 do local n = {} c.a = n c.b = n c = n end return t";
    let started = std::time::Instant::now();
    assert_eq!(round_trip(&lua, shared), Err(NotJson::TooLarge));
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert!(NotJson::TooLarge.to_string().contains("100000 values"));
    let text = "local s = string.rep('x', 1024 * 1024) local t = {} for i = 1, 20 do t[i] = s end return t";
    assert_eq!(
        round_trip(&lua, text),
        Err(NotJson::TooLarge),
        "text counted at each place"
    );
    assert_eq!(
        round_trip(&lua, "local t = {} t.self = t return t"),
        Err(NotJson::Cycle)
    );
    assert_eq!(
        round_trip(&lua, "local t = {} t.x = { y = { t } } return t"),
        Err(NotJson::Cycle)
    );
    // A child held twice, not inside itself, converts: twice.
    assert_eq!(
        round_trip(&lua, "local n = { 1 } return { a = n, b = n }"),
        Ok(json!({ "a": [1], "b": [1] }))
    );
}

/// The run's deadline is looked at during a conversion (the VM's interrupt does not run inside it).
#[test]
fn a_conversion_stops_at_the_run_deadline() {
    let lua = Lua::new();
    let value: Value = lua
        .load("local t = {} for i = 1, 5000 do t[i] = i end return t")
        .eval()
        .unwrap();
    let past = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let limits = scenario::json::Limits::until(Some(past));
    assert_eq!(scenario::json::from_lua_within(&value, limits), Err(NotJson::OutOfTime));
    assert!(scenario::json::from_lua_within(&value, scenario::json::Limits::until(None)).is_ok());
}
