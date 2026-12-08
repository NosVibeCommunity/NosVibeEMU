//! Arguments: what a front end's caller wrote (an MCP or CLI JSON object, the words of a `$` line) turned into the
//! keyed form a handler reads (`game_api::Args`), checked against the command's parameters; and each command's
//! parameters as a JSON Schema for MCP.

use game_api::{Param, ParamKind};
use serde_json::{Map, Value, json};
use std::fmt;

/// Arguments that do not fit the command's parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgError {
    /// An argument the command has no parameter for.
    Unknown(String),
    /// A required argument is missing.
    Missing(&'static str),
    /// An argument is not of its parameter's kind (the parameter, what it takes).
    Invalid(&'static str, &'static str),
    /// A `$` line holds more words than the command has parameters for: the position of the first word left (1 for
    /// the first word after the command's name). Never the word itself: an error is no place for an argument's value.
    Extra(usize),
}

impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(name) => write!(f, "no parameter `{name}`"),
            Self::Missing(name) => write!(f, "`{name}` is missing"),
            Self::Invalid(name, takes) => write!(f, "`{name}` takes {takes}"),
            Self::Extra(word) => write!(f, "too many arguments, from word {word}"),
        }
    }
}

impl std::error::Error for ArgError {}

/// What a parameter of this kind takes, for error messages.
const fn takes(kind: ParamKind) -> &'static str {
    match kind {
        ParamKind::Integer => "a whole number",
        ParamKind::Word => "one word",
        ParamKind::Choice(_) => "one of its choices",
        ParamKind::NumberOr(_) => "a whole number or one of its words",
        ParamKind::Pairs => "name:value pairs joined by commas",
        ParamKind::Player => "a character's name",
        ParamKind::Text => "text",
        ParamKind::Json => "a JSON value",
    }
}

/// Whether `word` may be the value of a one-word parameter: no space, line break, `^` or `=` (`game_api`'s keyed
/// form), and not empty.
fn is_word(word: &str) -> bool {
    !word.is_empty() && !word.contains(|c: char| c.is_whitespace() || c == '^' || c == '=')
}

/// Whether a one-word `value` fits `kind`.
fn fits(kind: ParamKind, value: &str) -> bool {
    match kind {
        ParamKind::Integer => value.parse::<i64>().is_ok(),
        ParamKind::Word | ParamKind::Player => is_word(value),
        ParamKind::Choice(choices) => choices.contains(&value),
        ParamKind::NumberOr(words) => value.parse::<i64>().is_ok() || words.contains(&value),
        ParamKind::Pairs => {
            is_word(value)
                && value.split(',').all(|pair| {
                    pair.split_once(':')
                        .is_some_and(|(n, v)| !n.is_empty() && !v.is_empty())
                })
        }
        ParamKind::Text | ParamKind::Json => true,
    }
}

/// The first parameter of `params` that breaks `game_api`'s rules for one argument line: a malformed or repeated
/// name, a rest of the line that is not last, a required parameter after an optional one. (Host commands do not pass
/// through `game_api`'s registry, so they are checked here.)
#[must_use]
pub fn check_params(params: &[Param]) -> Option<&'static str> {
    let mut optional_seen = false;
    for (index, param) in params.iter().enumerate() {
        let well_formed = !param.name.is_empty()
            && param
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        let taken = params.iter().take(index).any(|p| p.name == param.name);
        let rest_not_last = param.kind.is_rest() && index + 1 != params.len();
        if !well_formed || taken || rest_not_last || (param.required && optional_seen) {
            return Some(param.name);
        }
        optional_seen |= !param.required;
    }
    None
}

/// The keyed line of `values` (one per parameter, in order): `name=value` words, the rest of the line last after a
/// line break.
fn keyed(params: &[Param], values: &[Option<String>]) -> String {
    let mut line = String::new();
    for (param, value) in params.iter().zip(values) {
        let Some(value) = value else { continue };
        if param.kind.is_rest() {
            line.push('\n');
        } else if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(param.name);
        line.push('=');
        line.push_str(value);
    }
    line
}

/// Whether a parameter must be given outside the game (MCP, `server control`): a required one, and a player left out
/// in game (it means the caller there), since off the game there is no caller to stand for it.
fn required_off_game(param: &Param) -> bool {
    param.required || param.kind == ParamKind::Player
}

/// The keyed arguments of an MCP or CLI call: a JSON object with one member per parameter given (`null` is left
/// out). An integer may be a JSON number or a string of one; a one-word value a string or a number; free text a
/// string; a JSON parameter any value.
///
/// # Errors
/// [`ArgError`] when a member names no parameter, a required one is missing, or a value is not of its kind.
pub fn from_json(params: &[Param], object: &Map<String, Value>) -> Result<String, ArgError> {
    if let Some(unknown) = object.keys().find(|key| !params.iter().any(|p| p.name == key.as_str())) {
        return Err(ArgError::Unknown(unknown.clone()));
    }
    let mut values = Vec::with_capacity(params.len());
    for param in params {
        let value = match object.get(param.name) {
            None | Some(Value::Null) => None,
            Some(value) => Some(json_value(param, value)?),
        };
        if value.is_none() && required_off_game(param) {
            return Err(ArgError::Missing(param.name));
        }
        values.push(value);
    }
    Ok(keyed(params, &values))
}

fn json_value(param: &Param, value: &Value) -> Result<String, ArgError> {
    let invalid = || ArgError::Invalid(param.name, takes(param.kind));
    let text = match (param.kind, value) {
        (ParamKind::Json, value) => return Ok(value.to_string()),
        (ParamKind::Text, Value::String(text)) => return Ok(text.clone()),
        (ParamKind::Text, _) => return Err(invalid()),
        (_, Value::String(text)) => text.clone(),
        (_, Value::Number(number)) => number.to_string(),
        _ => return Err(invalid()),
    };
    if fits(param.kind, &text) {
        Ok(text)
    } else {
        Err(invalid())
    }
}

/// The keyed arguments of a `$` line: the words after the command's name, `^` read as a space (the client writes it
/// for a space). A word `name=value` gives that parameter; any other word goes to the next parameter not given yet
/// that takes it, passing over optional parameters that do not (`$teleport 1 Alice`: map 1, no cell, the player
/// Alice; `$speed Alice`: a number-or-word speed does not take `Alice`, so no speed, the player Alice). A free text or JSON parameter takes the rest of the line. An optional player parameter left out is `self_name`, the
/// caller's own character.
///
/// # Errors
/// [`ArgError`] when a word fits no parameter, a required one is missing, or a value is not of its kind.
pub fn from_line(params: &[Param], line: &str, self_name: Option<&str>) -> Result<String, ArgError> {
    let line = line.replace('^', " ");
    let mut values: Vec<Option<String>> = vec![None; params.len()];
    let mut next = 0;
    let mut rest = line.trim_start();
    let mut position = 0;
    while !rest.is_empty() {
        position += 1;
        let (word, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let explicit = word
            .split_once('=')
            .and_then(|(key, value)| Some((params.iter().position(|p| p.name == key)?, value)));
        if let Some((index, value)) = explicit {
            let param = params.get(index).ok_or_else(|| ArgError::Unknown(word.to_owned()))?;
            let value = if param.kind.is_rest() {
                // `name=` then the rest of the line.
                let start = word.find('=').map_or(0, |at| at + 1);
                let whole = rest.get(start..).unwrap_or_default();
                rest = "";
                whole.to_owned()
            } else {
                rest = after.trim_start();
                value.to_owned()
            };
            if !fits(param.kind, &value) {
                return Err(ArgError::Invalid(param.name, takes(param.kind)));
            }
            if let Some(slot) = values.get_mut(index) {
                *slot = Some(value);
            }
            continue;
        }
        // Positional: the next parameter not given yet that takes the word, over optional ones that do not.
        let mut placed = false;
        while let Some(param) = params.get(next) {
            let given = values.get(next).is_some_and(Option::is_some);
            if given {
                next += 1;
                continue;
            }
            if param.kind.is_rest() {
                if let Some(slot) = values.get_mut(next) {
                    *slot = Some(rest.to_owned());
                }
                rest = "";
                placed = true;
                next += 1;
                break;
            }
            if fits(param.kind, word) {
                if let Some(slot) = values.get_mut(next) {
                    *slot = Some(word.to_owned());
                }
                rest = after.trim_start();
                placed = true;
                next += 1;
                break;
            }
            if param.required {
                return Err(ArgError::Invalid(param.name, takes(param.kind)));
            }
            next += 1;
        }
        if !placed {
            return Err(ArgError::Extra(position));
        }
    }
    for (param, value) in params.iter().zip(values.iter_mut()) {
        // Only an optional player stands for the caller: a required one names someone else (`$kick`, `$ban`), and
        // left out it is a usage error, never the caller (council R1-7).
        if value.is_none()
            && param.kind == ParamKind::Player
            && !param.required
            && let Some(name) = self_name
        {
            *value = Some(name.to_owned());
        }
        if value.is_none() && param.required {
            return Err(ArgError::Missing(param.name));
        }
    }
    Ok(keyed(params, &values))
}

/// The JSON Schema of a command's arguments, for MCP's `tools/list`.
#[must_use]
pub fn input_schema(params: &[Param]) -> Value {
    let mut properties = Map::new();
    for param in params {
        let mut schema = match param.kind {
            ParamKind::Integer => json!({ "type": "integer" }),
            ParamKind::Word | ParamKind::Player | ParamKind::Text => json!({ "type": "string" }),
            ParamKind::Choice(choices) => json!({ "type": "string", "enum": choices }),
            ParamKind::NumberOr(words) => {
                json!({ "anyOf": [
                    { "type": "integer" },
                    { "type": "string", "pattern": "^-?[0-9]+$" },
                    { "type": "string", "enum": words },
                ] })
            }
            ParamKind::Pairs => {
                json!({ "type": "string", "pattern": "^[^,:=^\\s]+:[^,=^\\s]+(,[^,:=^\\s]+:[^,=^\\s]+)*$" })
            }
            ParamKind::Json => json!({}),
        };
        if let Value::Object(schema) = &mut schema {
            schema.insert("description".into(), Value::String(param.summary.to_owned()));
        }
        properties.insert(param.name.to_owned(), schema);
    }
    let required: Vec<&str> = params.iter().filter(|p| required_off_game(p)).map(|p| p.name).collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

/// The usage of a command, as a `$` line writes it: `name <required> [optional]`.
#[must_use]
pub fn usage(name: &str, params: &[Param]) -> String {
    let mut text = name.to_owned();
    for param in params {
        let (open, close) = if param.required { ('<', '>') } else { ('[', ']') };
        text.push(' ');
        text.push(open);
        text.push_str(param.name);
        text.push(close);
    }
    text
}
