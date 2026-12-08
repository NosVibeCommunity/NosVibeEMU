//! A command's answer as the `$` line shows it: its [`ChatForm`] rendered into chat lines (decision D171,
//! `docs/spec/toolkit/commands.md` §6). Only the `$` line reads this; MCP and the CLI answer the JSON unchanged.
//!
//! - [`ChatForm::Generic`]: an object as `key: value` pairs joined by `, ` (nested objects flattened as `a.b`, `null`
//!   left out, arrays of scalars comma-joined), packed into lines of [`WIDTH`] between pairs; an array of objects
//!   inside an object as a line `<path> (<n>):` and one `- ` line per element; an answer that is an array as one line
//!   per element; a string as itself. Never raw JSON.
//! - [`ChatForm::Template`] and the lines of a [`ChatForm::List`]: the templates `game_api::ChatForm` documents.
//! - [`ChatForm::Field`]: the handler's text field; [`ChatForm::Lines`]: the handler's lines. A field that is an
//!   empty string (or an empty array) shows **no** line: the handler says so when the system's own packets answer
//!   (`$fl`, `$bl`, `$pinv`); every other empty rendering reads [`DONE`].
//!
//! Every rendering ends with the chat's cut ([`fit`]): a line longer than [`WIDTH`] characters wraps at its last space
//! within the width (or is cut there when it has none), and at most [`MAX_LINES`] lines are shown, the last saying how
//! many were left out (a list's foot stays last). A form that does not fit its answer (a field missing outside an
//! optional segment, a template that does not parse, a format its value does not take) renders the generic form
//! instead, and the command is logged once: a bug, not a crash. [`lines`] is the strict rendering the unit tests read.
//!
//! [`ChatForm`]: game_api::ChatForm

use crate::command::Command;
use crate::game::chat_lines;
use game_api::{ChatForm, ChatList};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::fmt;
use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

/// The longest chat line, in characters: what the client shows on one line of its chat (`say`).
pub const WIDTH: usize = 120;

/// The most chat lines one answer takes: the rest is left out, the last line saying how much.
pub const MAX_LINES: usize = 20;

/// What an answer with nothing to show reads (an empty object, `null`): the command ran.
pub const DONE: &str = "Done.";

/// Why a chat form does not fit its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatError {
    /// The answer is not JSON.
    NotJson,
    /// The template does not parse (an unclosed `{` or `[`, a lone `}` or `]`, a segment inside a segment).
    Template(String),
    /// A field the form names is missing or `null` outside an optional segment: its path.
    Missing(String),
    /// A field's value does not take its format (`{name:n}` over a string): the placeholder.
    Format(String),
    /// The answer is not of the form's shape: a list without its array, a field that is not text, lines that are not
    /// strings.
    Shape,
}

impl fmt::Display for ChatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson => f.write_str("the answer is not JSON"),
            Self::Template(template) => write!(f, "the template {template:?} does not parse"),
            Self::Missing(path) => write!(f, "the answer has no `{path}`"),
            Self::Format(placeholder) => write!(f, "`{{{placeholder}}}` does not fit its value"),
            Self::Shape => f.write_str("the answer is not of the form's shape"),
        }
    }
}

impl std::error::Error for ChatError {}

/// The chat lines of `command`'s answer `answer` (one JSON value as text; for a [`game_api::Reach::Every`] command,
/// the shards' answers joined), green in the chat: its chat form, or the generic form when the form does not fit the
/// answer (logged once per command).
#[must_use]
pub fn render(command: &Command, answer: &str) -> Vec<String> {
    match lines(command.chat, answer) {
        Ok(lines) => lines,
        Err(ChatError::NotJson) => fit(text_lines(answer), Vec::new()),
        Err(error) => {
            warn_once(command.name, &error);
            lines(ChatForm::Generic, answer).unwrap_or_else(|_| fit(text_lines(answer), Vec::new()))
        }
    }
}

/// The chat lines of an error's text (red in the chat): the text's lines, wrapped and cut like any answer.
#[must_use]
pub fn error(text: &str) -> Vec<String> {
    fit(text_lines(text), Vec::new())
}

/// The chat lines of `answer` in `form`, strictly: the error when the form does not fit the answer, where
/// [`render`] falls back to the generic form. The unit test of a command's chat form calls this on a recorded answer.
///
/// # Errors
/// [`ChatError`].
pub fn lines(form: ChatForm, answer: &str) -> Result<Vec<String>, ChatError> {
    let value: Value = serde_json::from_str(answer).map_err(|_| ChatError::NotJson)?;
    let lines = match form {
        ChatForm::Generic => fit(generic(&value), Vec::new()),
        ChatForm::Template(template) => fit(template_lines(template, &value)?, Vec::new()),
        ChatForm::List(list) => render_list(list, &value)?,
        // The handler's own text: empty means the system's packets answered, so no line (`$fl`, `$bl`, `$pinv`).
        ChatForm::Field(name) => return field(name, &value, answer),
        ChatForm::Lines => string_lines(&value, answer)?,
    };
    Ok(if lines.is_empty() { vec![DONE.to_owned()] } else { lines })
}

/// The commands whose form fell back already: each is logged once.
static WARNED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn warn_once(command: &'static str, error: &ChatError) {
    let mut warned = WARNED.lock().unwrap_or_else(PoisonError::into_inner);
    if !warned.contains(&command) {
        warned.push(command);
        tracing::warn!(command, %error, "chat form does not fit the answer: the generic form instead");
    }
}

/// The chat's cut: `body` then `tail` (a list's foot, kept last), each line wrapped at [`WIDTH`], at most
/// [`MAX_LINES`] lines in all; when lines are left out, the last line of the body says how many.
pub(crate) fn fit(body: Vec<String>, tail: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = body.iter().flat_map(|line| wrap(line, WIDTH)).collect();
    let tail: Vec<String> = tail.iter().flat_map(|line| wrap(line, WIDTH)).collect();
    let room = MAX_LINES.saturating_sub(tail.len());
    if out.len() > room {
        let kept = room.saturating_sub(1);
        let left = out.len() - kept;
        out.truncate(kept);
        out.push(format!("... ({left} more lines)"));
    }
    out.extend(tail);
    out
}

/// One line wrapped into lines of at most `width` characters: at the last space within the width, else cut there.
/// Leading and trailing spaces are trimmed; an empty line gives none.
fn wrap(line: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        if rest.chars().count() <= width {
            out.push(rest.to_owned());
            break;
        }
        // The byte index of the character just past the width.
        let past = rest.char_indices().nth(width).map_or(rest.len(), |(at, _)| at);
        // A space just past the width cuts there; else the last space within it. `past` is a character boundary, so
        // the slices hold whatever character (one byte or more) sits at either side (council R1-5).
        let space = if rest.get(past..).is_some_and(|after| after.starts_with(' ')) {
            Some(past)
        } else {
            rest.get(..past).and_then(|head| head.rfind(' '))
        }
        .filter(|&at| at > 0);
        let (line, after) = match space {
            Some(at) => (rest.get(..at).unwrap_or(rest), rest.get(at + 1..).unwrap_or("")),
            None => rest.split_at(past),
        };
        out.push(line.trim_end().to_owned());
        rest = after.trim_start();
    }
    out
}

/// A text's lines (`\n` splits it), empty ones dropped.
fn text_lines(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

// --- The generic form -------------------------------------------------------------------------------------------

/// Any JSON as lines: see the module documentation.
fn generic(value: &Value) -> Vec<String> {
    match value {
        Value::Null => Vec::new(),
        Value::String(text) => text_lines(text),
        Value::Bool(_) | Value::Number(_) => vec![scalar(value)],
        Value::Array(items) if items.is_empty() => vec!["None.".to_owned()],
        Value::Array(items) => items.iter().flat_map(generic).collect(),
        Value::Object(object) => object_lines(object),
    }
}

/// An object's lines: its scalar pairs packed, then each array of objects or arrays as a head and a line per element.
fn object_lines(object: &Map<String, Value>) -> Vec<String> {
    let mut pairs = Vec::new();
    let mut nested = Vec::new();
    flatten("", object, &mut pairs, &mut nested);
    let mut lines = pack(&pairs, WIDTH);
    for (path, items) in nested {
        lines.push(format!("{path} ({}):", items.len()));
        for item in items {
            let mut element = match item {
                Value::Array(scalars) if scalars.iter().all(is_scalar) => vec![join_scalars(scalars)],
                _ => generic(item),
            }
            .into_iter();
            if let Some(first) = element.next() {
                lines.push(format!("- {first}"));
            }
            lines.extend(element.map(|line| format!("  {line}")));
        }
    }
    lines
}

/// The `path: value` pairs of an object (nested objects flattened as `a.b`, `null` left out, arrays of scalars
/// comma-joined), and its arrays that hold objects or arrays, by path.
fn flatten<'a>(
    prefix: &str,
    object: &'a Map<String, Value>,
    pairs: &mut Vec<String>,
    nested: &mut Vec<(String, &'a [Value])>,
) {
    for (key, value) in object {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match value {
            Value::Null => {}
            Value::Object(inner) => flatten(&path, inner, pairs, nested),
            Value::Array(items) if items.iter().all(is_scalar) => {
                let joined = join_scalars(items);
                pairs.push(format!("{path}: {}", if joined.is_empty() { "none" } else { &joined }));
            }
            Value::Array(items) => nested.push((path, items)),
            _ => pairs.push(format!("{path}: {}", scalar(value))),
        }
    }
}

/// Pairs joined by `, ` into lines of at most `width` characters, a line broken between two pairs (a pair longer than
/// the width is wrapped by the cut).
fn pack(pairs: &[String], width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut length = 0;
    for pair in pairs {
        let size = pair.chars().count();
        if !line.is_empty() && length + 2 + size > width {
            lines.push(std::mem::take(&mut line));
            length = 0;
        }
        if !line.is_empty() {
            line.push_str(", ");
            length += 2;
        }
        line.push_str(pair);
        length += size;
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

const fn is_scalar(value: &Value) -> bool {
    matches!(
        value,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)
    )
}

/// A scalar as text: a string as it is, a number in full, `true`/`false`.
fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// An array's scalars comma-joined, `null`s left out.
fn join_scalars(items: &[Value]) -> String {
    let mut text = String::new();
    for item in items.iter().filter(|item| !item.is_null()) {
        if !text.is_empty() {
            text.push_str(", ");
        }
        text.push_str(&scalar(item));
    }
    text
}

// --- Lists, fields, lines --------------------------------------------------------------------------------------

fn render_list(list: ChatList, value: &Value) -> Result<Vec<String>, ChatError> {
    let items = match list.of {
        None => Cow::Borrowed(value),
        Some(path) => lookup(value, path).ok_or_else(|| ChatError::Missing(path.to_owned()))?,
    };
    let Value::Array(items) = items.as_ref() else {
        return Err(ChatError::Shape);
    };
    let mut body = Vec::new();
    if let Some(head) = list.head {
        body.extend(template_lines(head, value)?);
    }
    if items.is_empty() {
        body.extend(template_lines(list.empty, value)?);
        return Ok(fit(body, Vec::new()));
    }
    for item in items {
        body.extend(template_lines(list.item, item)?);
    }
    let tail = match list.foot {
        Some(foot) => template_lines(foot, value)?,
        None => Vec::new(),
    };
    Ok(fit(body, tail))
}

/// [`ChatForm::Field`]: the object's field `name`, a string (its lines) or an array of strings (one line each). An
/// answer that is itself an array of strings reads as [`ChatForm::Lines`] (a command answering either, as
/// `combat.trace` does).
fn field(name: &str, value: &Value, answer: &str) -> Result<Vec<String>, ChatError> {
    match value {
        Value::Array(_) => string_lines(value, answer),
        Value::Object(object) => match object.get(name) {
            Some(Value::String(text)) => Ok(fit(text_lines(text), Vec::new())),
            Some(Value::Array(items)) => {
                let lines: Option<Vec<String>> = items.iter().map(|item| item.as_str().map(str::to_owned)).collect();
                Ok(fit(lines.ok_or(ChatError::Shape)?, Vec::new()))
            }
            None | Some(Value::Null) => Err(ChatError::Missing(name.to_owned())),
            Some(_) => Err(ChatError::Shape),
        },
        _ => Err(ChatError::Shape),
    }
}

/// [`ChatForm::Lines`]: an array of strings, cut as [`chat_lines`] cuts it (its own `...` notice kept last).
fn string_lines(value: &Value, answer: &str) -> Result<Vec<String>, ChatError> {
    match value {
        Value::Array(items) if items.iter().all(Value::is_string) => {
            if items.is_empty() {
                Ok(Vec::new())
            } else {
                Ok(chat_lines(answer, WIDTH, MAX_LINES))
            }
        }
        _ => Err(ChatError::Shape),
    }
}

// --- Templates ---------------------------------------------------------------------------------------------------

/// A template rendered over `root`, split at its `\n`s, the lines that render empty dropped.
fn template_lines(template: &str, root: &Value) -> Result<Vec<String>, ChatError> {
    Ok(text_lines(&template_text(template, root)?))
}

/// A template rendered over `root` (the syntax of `game_api::ChatForm`).
fn template_text(template: &str, root: &Value) -> Result<String, ChatError> {
    let bad = || ChatError::Template(template.to_owned());
    let mut out = String::new();
    // The optional segment being written, and whether a field in it was missing.
    let mut segment: Option<(String, bool)> = None;
    let mut chars = template.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let doubled = chars.peek().is_some_and(|&(_, next)| next == c);
        let literal = match c {
            '{' | '}' | '[' | ']' if doubled => {
                chars.next();
                Some(c)
            }
            '{' => {
                let start = at + 1;
                let end = template
                    .get(start..)
                    .and_then(|rest| rest.find('}'))
                    .map(|len| start + len)
                    .ok_or_else(bad)?;
                let spec = template.get(start..end).ok_or_else(bad)?;
                while chars.peek().is_some_and(|&(next, _)| next <= end) {
                    chars.next();
                }
                let text = placeholder(root, spec)?;
                match (&mut segment, text) {
                    (Some((buffer, _)), Some(text)) => buffer.push_str(&text),
                    (None, Some(text)) => out.push_str(&text),
                    (Some((_, missing)), None) => *missing = true,
                    (None, None) => {
                        let path = spec.split_once(':').map_or(spec, |(path, _)| path);
                        return Err(ChatError::Missing(path.to_owned()));
                    }
                }
                None
            }
            '[' => {
                if segment.is_some() {
                    return Err(bad());
                }
                segment = Some((String::new(), false));
                None
            }
            ']' => {
                let (buffer, missing) = segment.take().ok_or_else(bad)?;
                if !missing {
                    out.push_str(&buffer);
                }
                None
            }
            '}' => return Err(bad()),
            other => Some(other),
        };
        if let Some(c) = literal {
            match &mut segment {
                Some((buffer, _)) => buffer.push(c),
                None => out.push(c),
            }
        }
    }
    if segment.is_some() {
        return Err(bad());
    }
    Ok(out)
}

/// One placeholder's text (`path` or `path:format`), `None` when its field is missing or `null`.
fn placeholder(root: &Value, spec: &str) -> Result<Option<String>, ChatError> {
    let (path, format) = spec
        .split_once(':')
        .map_or((spec, None), |(path, format)| (path, Some(format)));
    let Some(value) = lookup(root, path).filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let wrong = || ChatError::Format(spec.to_owned());
    let text = match format {
        None | Some("list") => match value.as_ref() {
            Value::Array(items) if items.iter().all(is_scalar) => join_scalars(items),
            Value::Array(_) | Value::Object(_) => return Err(wrong()),
            other => scalar(other),
        },
        Some("n") => thousands(integer(&value).ok_or_else(wrong)?, false),
        Some("+n") => thousands(integer(&value).ok_or_else(wrong)?, true),
        Some("len") => match value.as_ref() {
            Value::Array(items) => items.len().to_string(),
            Value::String(text) => text.chars().count().to_string(),
            _ => return Err(wrong()),
        },
        Some("onoff") => if value.as_bool().ok_or_else(wrong)? {
            "on"
        } else {
            "off"
        }
        .to_owned(),
        Some("yesno") => if value.as_bool().ok_or_else(wrong)? {
            "yes"
        } else {
            "no"
        }
        .to_owned(),
        Some("utc") => utc(value.as_i64().ok_or_else(wrong)?),
        Some(_) => return Err(wrong()),
    };
    Ok(Some(text))
}

/// The value at `path` (keys through nested objects); over an array, `count` is its length and `sum.<field>` the sum
/// of that numeric field over its elements.
fn lookup<'a>(root: &'a Value, path: &str) -> Option<Cow<'a, Value>> {
    if let Value::Array(items) = root {
        if path == "count" {
            return Some(Cow::Owned(Value::from(items.len())));
        }
        if let Some(field) = path.strip_prefix("sum.") {
            let mut sum: i128 = 0;
            for item in items {
                match lookup(item, field)?.as_ref() {
                    Value::Null => {}
                    value => sum += integer(value)?,
                }
            }
            return Some(Cow::Owned(
                i64::try_from(sum).map_or_else(|_| Value::from(sum.to_string()), Value::from),
            ));
        }
    }
    let mut value = root;
    for key in path.split('.') {
        value = value.as_object()?.get(key)?;
    }
    Some(Cow::Borrowed(value))
}

/// A whole number of a JSON number.
fn integer(value: &Value) -> Option<i128> {
    value
        .as_i64()
        .map(i128::from)
        .or_else(|| value.as_u64().map(i128::from))
}

/// A whole number with its thousands separated by commas, with its sign always when `signed`.
fn thousands(n: i128, signed: bool) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if n < 0 {
        out.push('-');
    } else if signed {
        out.push('+');
    }
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Microseconds since the Unix epoch as `2026-12-08 14:00 UTC` (the proleptic Gregorian calendar, no locale).
#[must_use]
pub fn utc(micros: i64) -> String {
    let minutes = micros.div_euclid(60_000_000);
    let days = minutes.div_euclid(1440);
    let minute = minutes.rem_euclid(1440);
    let (year, month, day) = civil(days);
    let mut out = String::with_capacity(20);
    let _ = write!(
        out,
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        minute / 60,
        minute % 60
    );
    out
}

/// The civil date of a day count since 1970-01-01 (H. Hinnant's `civil_from_days`).
const fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}
