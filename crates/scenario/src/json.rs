//! JSON values to Luau values and back: what commands answer, and the arguments a script gives them. By hand, as
//! `mlua`'s `serialize` feature is left out (`Cargo.toml`).

use mlua::{Lua, Table, Value as LuaValue};
use serde_json::{Map, Number, Value};
use std::time::Instant;

/// The deepest table a script may give as a command's argument.
const MAX_DEPTH: usize = 32;

/// The most values (every table, string, number... counted at each place it appears) one conversion expands. The
/// work is native, outside the VM's memory limit and its interrupt: a table that holds the same child twice at every
/// level expands to 2^depth values, so the count is bounded, not only the depth.
pub const MAX_NODES: usize = 100_000;

/// The most bytes of text (strings and keys, counted at each place they appear) one conversion copies out.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// How often (in values) a conversion or a comparison looks at the clock.
const CLOCK_EVERY: usize = 1024;

/// What one native walk over a script's tables may cost: [`MAX_NODES`] values, [`MAX_BYTES`] of text, and the run's
/// deadline, looked at as it goes (the VM's interrupt does not run inside it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most values.
    pub nodes: usize,
    /// The most bytes of text.
    pub bytes: usize,
    /// When the run must end.
    pub deadline: Option<Instant>,
}

impl Limits {
    /// The standard limits, with the run's deadline.
    #[must_use]
    pub const fn until(deadline: Option<Instant>) -> Self {
        Self {
            nodes: MAX_NODES,
            bytes: MAX_BYTES,
            deadline,
        }
    }
}

/// A walk's spending against its [`Limits`], and the tables on its path (a table inside itself is refused).
#[derive(Debug)]
pub struct Budget {
    limits: Limits,
    nodes: usize,
    bytes: usize,
    path: Vec<*const core::ffi::c_void>,
}

impl Budget {
    /// A walk within `limits`.
    #[must_use]
    pub const fn new(limits: Limits) -> Self {
        Self {
            limits,
            nodes: 0,
            bytes: 0,
            path: Vec::new(),
        }
    }

    /// One value more, of `bytes` bytes of text.
    ///
    /// # Errors
    /// [`NotJson::TooLarge`] past the limits, [`NotJson::OutOfTime`] past the deadline.
    pub fn spend(&mut self, bytes: usize) -> Result<(), NotJson> {
        self.nodes += 1;
        self.bytes = self.bytes.saturating_add(bytes);
        if self.nodes > self.limits.nodes || self.bytes > self.limits.bytes {
            return Err(NotJson::TooLarge);
        }
        if self.nodes.is_multiple_of(CLOCK_EVERY)
            && self.limits.deadline.is_some_and(|deadline| Instant::now() > deadline)
        {
            return Err(NotJson::OutOfTime);
        }
        Ok(())
    }

    /// Enters `table`.
    ///
    /// # Errors
    /// [`NotJson::Cycle`] when the table is already on the path (it holds itself).
    pub fn enter(&mut self, table: &Table) -> Result<(), NotJson> {
        let pointer = table.to_pointer();
        if self.path.contains(&pointer) {
            return Err(NotJson::Cycle);
        }
        self.path.push(pointer);
        Ok(())
    }

    /// Leaves the table entered last.
    pub fn leave(&mut self) {
        self.path.pop();
    }
}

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
    /// A table that holds itself.
    Cycle,
    /// More values or text than one conversion expands ([`MAX_NODES`], [`MAX_BYTES`]): a table that holds the same
    /// child many times counts it each time.
    TooLarge,
    /// The run reached its deadline during the conversion.
    OutOfTime,
}

impl core::fmt::Display for NotJson {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Kind(kind) => write!(f, "a {kind} has no JSON form"),
            Self::Key => f.write_str("a table key must be a string, or the table a sequence"),
            Self::Number => f.write_str("a number must be finite"),
            Self::TooDeep => f.write_str("tables nested too deep"),
            Self::Cycle => f.write_str("a table holds itself"),
            Self::TooLarge => write!(
                f,
                "more than {MAX_NODES} values or {MAX_BYTES} bytes of text (a table held in several places counts \
                 at each)"
            ),
            Self::OutOfTime => f.write_str("the scenario ran past its wall-clock limit while converting a table"),
        }
    }
}

impl std::error::Error for NotJson {}

/// A Luau value as JSON: a sequence (an empty table too) is an array, a table with string keys an object, a whole
/// number an integer. Within the standard [`Limits`], without a deadline.
///
/// # Errors
/// [`NotJson`] for a value without a JSON form, or beyond the limits.
pub fn from_lua(value: &LuaValue) -> Result<Value, NotJson> {
    from_lua_within(value, Limits::until(None))
}

/// [`from_lua`] within `limits`.
///
/// # Errors
/// [`NotJson`] for a value without a JSON form, a table that holds itself, more than the limits allow, or the
/// deadline passed.
pub fn from_lua_within(value: &LuaValue, limits: Limits) -> Result<Value, NotJson> {
    from_lua_at(value, 0, &mut Budget::new(limits))
}

fn from_lua_at(value: &LuaValue, depth: usize, budget: &mut Budget) -> Result<Value, NotJson> {
    if depth > MAX_DEPTH {
        return Err(NotJson::TooDeep);
    }
    Ok(match value {
        LuaValue::Nil => {
            budget.spend(0)?;
            Value::Null
        }
        LuaValue::Boolean(b) => {
            budget.spend(0)?;
            Value::Bool(*b)
        }
        LuaValue::Integer(i) => {
            budget.spend(0)?;
            Value::from(*i)
        }
        LuaValue::Number(n) => {
            budget.spend(0)?;
            number(*n)?
        }
        LuaValue::String(s) => {
            let bytes = s.as_bytes();
            budget.spend(bytes.len())?;
            Value::String(String::from_utf8_lossy(&bytes).into_owned())
        }
        LuaValue::Table(table) => {
            budget.spend(0)?;
            budget.enter(table)?;
            let value = table_value(table, depth, budget);
            budget.leave();
            value?
        }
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

fn table_value(table: &Table, depth: usize, budget: &mut Budget) -> Result<Value, NotJson> {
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
                let key = key.as_bytes();
                budget.spend(key.len())?;
                object.insert(
                    String::from_utf8_lossy(&key).into_owned(),
                    from_lua_at(&item, depth + 1, budget)?,
                );
            }
            LuaValue::Integer(_) | LuaValue::Number(_) => {}
            _ => return Err(NotJson::Key),
        }
    }
    if sequence && count == length {
        let mut items = Vec::with_capacity(length.min(budget.limits.nodes));
        for index in 1..=length {
            let item: LuaValue = table.raw_get(index).map_err(|_| NotJson::Key)?;
            items.push(from_lua_at(&item, depth + 1, budget)?);
        }
        return Ok(Value::Array(items));
    }
    if object.len() == count {
        Ok(Value::Object(object))
    } else {
        Err(NotJson::Key)
    }
}
