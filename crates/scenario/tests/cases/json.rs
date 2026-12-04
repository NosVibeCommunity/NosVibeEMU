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
