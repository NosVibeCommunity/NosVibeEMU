//! JSON values to Luau values and back: what commands answer, and the arguments a script gives them. By hand, as
//! `mlua`'s `serialize` feature is left out (`Cargo.toml`).

use mlua::{Lua, Table, Value as LuaValue};
use serde_json::{Map, Number, Value};

/// The deepest table a script may give as a command's argument.
const MAX_DEPTH: usize = 32;

/// A JSON value as a Luau value: `null` is `nil`, an array a sequence, an object a table with string keys.
///
/// # Errors
/// [`mlua::Error`] when the VM is out of memory.
pub fn to_lua(lua: &Lua, value: &Value) -> mlua::Result<LuaValue> {
    Ok(match value {
        Value::Null => LuaValue::Nil,
        Value::Bool(b) => LuaValue::Boolean(*b),
        Value::Number(n) => match n.as_i64() {
            // Luau's numbers are doubles: whole numbers up to 2^53 are exact, which covers every ID of the server.
            Some(i) => LuaValue::Number(i as f64),
            None => LuaValue::Number(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => LuaValue::String(lua.create_string(s)?),
        Value::Array(items) => {
            let table = lua.create_table_with_capacity(items.len(), 0)?;
            for item in items {
                table.raw_push(to_lua(lua, item)?)?;
            }
            LuaValue::Table(table)
        }
        Value::Object(map) => {
            let table = lua.create_table_with_capacity(0, map.len())?;
            for (key, item) in map {
                table.raw_set(key.as_str(), to_lua(lua, item)?)?;
            }
            LuaValue::Table(table)
        }
    })
}

/// Why a Luau value has no JSON form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotJson {
    /// A function, userdata, thread or other value JSON has no form for.
    Kind(&'static str),
    /// A table key that is neither a string nor a sequence index.
    Key,
    /// A number that is not finite.
    Number,
    /// Tables nested deeper than 32.
    TooDeep,
}

impl core::fmt::Display for NotJson {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Kind(kind) => write!(f, "a {kind} has no JSON form"),
            Self::Key => f.write_str("a table key must be a string, or the table a sequence"),
            Self::Number => f.write_str("a number must be finite"),
            Self::TooDeep => f.write_str("tables nested too deep"),
        }
    }
}

impl std::error::Error for NotJson {}

/// A Luau value as JSON: a sequence (an empty table too) is an array, a table with string keys an object, a whole
/// number an integer.
///
/// # Errors
/// [`NotJson`] for a value without a JSON form.
pub fn from_lua(value: &LuaValue) -> Result<Value, NotJson> {
    from_lua_at(value, 0)
}

fn from_lua_at(value: &LuaValue, depth: usize) -> Result<Value, NotJson> {
    if depth > MAX_DEPTH {
        return Err(NotJson::TooDeep);
    }
    Ok(match value {
        LuaValue::Nil => Value::Null,
        LuaValue::Boolean(b) => Value::Bool(*b),
        LuaValue::Integer(i) => Value::from(*i),
        LuaValue::Number(n) => number(*n)?,
        LuaValue::String(s) => Value::String(s.to_string_lossy()),
        LuaValue::Table(table) => table_value(table, depth)?,
        other => return Err(NotJson::Kind(other.type_name())),
    })
}

/// A double as JSON: an integer when it is whole and exact.
fn number(n: f64) -> Result<Value, NotJson> {
    if !n.is_finite() {
        return Err(NotJson::Number);
    }
    // 2^53: beyond, a double no longer holds every whole number.
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if n.fract() == 0.0 && n.abs() <= EXACT {
        return Ok(Value::from(n as i64));
    }
    Number::from_f64(n).map(Value::Number).ok_or(NotJson::Number)
}

fn table_value(table: &Table, depth: usize) -> Result<Value, NotJson> {
    let length = table.raw_len();
    let mut count = 0;
    let mut object = Map::new();
    let mut sequence = true;
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (key, item) = pair.map_err(|_| NotJson::Key)?;
        count += 1;
        match key {
            LuaValue::String(key) => {
                sequence = false;
                object.insert(key.to_string_lossy(), from_lua_at(&item, depth + 1)?);
            }
            LuaValue::Integer(_) | LuaValue::Number(_) => {}
            _ => return Err(NotJson::Key),
        }
    }
    if sequence && count == length {
        let mut items = Vec::with_capacity(length);
        for index in 1..=length {
            let item: LuaValue = table.raw_get(index).map_err(|_| NotJson::Key)?;
            items.push(from_lua_at(&item, depth + 1)?);
        }
        return Ok(Value::Array(items));
    }
    if object.len() == count {
        Ok(Value::Object(object))
    } else {
        Err(NotJson::Key)
    }
}
