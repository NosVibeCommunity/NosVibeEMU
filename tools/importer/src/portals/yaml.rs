//! The small part of YAML the reference server's portal files use, read without a YAML library
//! (`docs/spec/content/format.md`, "importer portals").
//!
//! A file is one mapping with the key `portals`, whose value is a list of flat mappings of scalars, each written as a
//! block (`- key: value` and more `key: value` lines under it) or in flow style (`- {key: value, key: value}`, `{}`, one
//! comma after the last field). The list may be empty (`portals: []`, or no item). Comments, a `---` document start and
//! quoted scalars are taken. Anything else (anchors, nested values, multi-line scalars, several documents, an empty
//! entry between flow fields) is refused with its line, never guessed.

use core::fmt;

/// The one key of a portal file.
pub const LIST_KEY: &str = "portals";

/// A scalar as written: its text, or none for `null`, `~` or nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scalar {
    /// No value.
    Null,
    /// The text, without quotes.
    Text(String),
}

/// One `key: value` of an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Its line, from 1.
    pub line: usize,
    /// The key.
    pub key: String,
    /// The value.
    pub value: Scalar,
}

/// One item of the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// The line of its `-`, from 1.
    pub line: usize,
    /// Its fields, in file order, each key once.
    pub fields: Vec<Field>,
}

/// What the reader refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum YamlErrorKind {
    /// A construct this reader does not take.
    Unsupported,
    /// A top-level key other than `portals`.
    UnknownKey(String),
    /// A key written twice in one mapping.
    DuplicateKey(String),
    /// A tab in the indentation (YAML forbids it).
    Tab,
    /// A quoted scalar without its closing quote.
    UnclosedQuote,
    /// No `portals` key.
    MissingList,
}

/// A refused line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YamlError {
    /// The line, from 1.
    pub line: usize,
    /// What is wrong.
    pub kind: YamlErrorKind,
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: ", self.line)?;
        match &self.kind {
            YamlErrorKind::Unsupported => f.write_str("not the YAML of a portal file (a flat list of scalar fields)"),
            YamlErrorKind::UnknownKey(key) => write!(f, "unknown key {key:?} (a portal file has only {LIST_KEY:?})"),
            YamlErrorKind::DuplicateKey(key) => write!(f, "key {key:?} written twice"),
            YamlErrorKind::Tab => f.write_str("a tab in the indentation"),
            YamlErrorKind::UnclosedQuote => f.write_str("a quote is not closed"),
            YamlErrorKind::MissingList => write!(f, "no {LIST_KEY:?} key"),
        }
    }
}

impl std::error::Error for YamlError {}

/// Where the reader is in the list.
enum State {
    /// Before `portals:`.
    Start,
    /// After `portals:` (or between items).
    List,
    /// In a block item whose keys start at this column (none yet after a bare `-`).
    Block(Option<usize>),
    /// After the list ended (`portals: []`, a flow item, or the list itself is done).
    Done,
}

/// Reads a portal file into its items.
///
/// # Errors
///
/// [`YamlError`] at the first line the reader refuses.
pub fn read(text: &str) -> Result<Vec<Item>, YamlError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut items: Vec<Item> = Vec::new();
    let mut state = State::Start;
    let mut list_indent: Option<usize> = None;
    let mut seen_document_start = false;
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let fail = |kind| YamlError { line, kind };
        let content = strip_comment(raw)
            .map_err(|()| fail(YamlErrorKind::UnclosedQuote))?
            .trim_end();
        let indent = content.len() - content.trim_start_matches([' ', '\t']).len();
        if content[..indent].contains('\t') {
            return Err(fail(YamlErrorKind::Tab));
        }
        let body = &content[indent..];
        if body.is_empty() {
            continue;
        }
        if body == "---" && indent == 0 && matches!(state, State::Start) && !seen_document_start {
            seen_document_start = true;
            continue;
        }
        let item_start = body == "-" || body.starts_with("- ");
        // The list's own lines: a new item at the list's indentation, or a field of the current block item.
        let in_list = matches!(state, State::List | State::Block(_));
        if in_list && item_start && list_indent.is_none_or(|list| list == indent) {
            list_indent = Some(indent);
            let rest = body.get(1..).unwrap_or_default().trim_start();
            let mut item = Item {
                line,
                fields: Vec::new(),
            };
            if rest.is_empty() {
                state = State::Block(None);
            } else if let Some(flow) = rest.strip_prefix('{') {
                let inner = flow.strip_suffix('}').ok_or_else(|| fail(YamlErrorKind::Unsupported))?;
                let pairs = split_flow(inner).map_err(fail)?;
                let last = pairs.len().saturating_sub(1);
                for (at, pair) in pairs.iter().enumerate() {
                    let pair = pair.trim();
                    if pair.is_empty() {
                        // `{}`, or one comma after the last field; YAML refuses an empty entry anywhere else.
                        let empty_item = pairs.len() == 1;
                        let trailing_comma = at == last && at > 0 && !pairs[at - 1].trim().is_empty();
                        if empty_item || trailing_comma {
                            continue;
                        }
                        return Err(fail(YamlErrorKind::Unsupported));
                    }
                    push_field(&mut item, line, pair)?;
                }
                state = State::List;
            } else {
                push_field(&mut item, line, rest)?;
                state = State::Block(Some(indent + (body.len() - rest.len())));
            }
            items.push(item);
            continue;
        }
        if let State::Block(column) = state
            && indent > list_indent.unwrap_or(0)
            && !item_start
        {
            let column = column.unwrap_or(indent);
            if indent != column {
                return Err(fail(YamlErrorKind::Unsupported));
            }
            let item = items.last_mut().ok_or_else(|| fail(YamlErrorKind::Unsupported))?;
            push_field(item, line, body)?;
            state = State::Block(Some(column));
            continue;
        }
        // Anything else must be the top-level key.
        if indent != 0 || item_start {
            return Err(fail(YamlErrorKind::Unsupported));
        }
        let (key, value) = split_key(body).ok_or_else(|| fail(YamlErrorKind::Unsupported))?;
        if key != LIST_KEY {
            return Err(fail(YamlErrorKind::UnknownKey(key.to_owned())));
        }
        if !matches!(state, State::Start) {
            return Err(fail(YamlErrorKind::DuplicateKey(key.to_owned())));
        }
        state = match value {
            // Only an empty value opens a block list; a null, like `[]`, is an empty file, and an item after it is
            // invalid YAML (a key with a null value and items at once).
            "" => State::List,
            "~" | "null" | "Null" | "NULL" | "[]" => State::Done,
            _ => return Err(fail(YamlErrorKind::Unsupported)),
        };
    }
    if matches!(state, State::Start) {
        return Err(YamlError {
            line: text.lines().count().max(1),
            kind: YamlErrorKind::MissingList,
        });
    }
    Ok(items)
}

/// Adds `key: value` to an item.
fn push_field(item: &mut Item, line: usize, pair: &str) -> Result<(), YamlError> {
    let fail = |kind| YamlError { line, kind };
    let (key, value) = split_key(pair).ok_or_else(|| fail(YamlErrorKind::Unsupported))?;
    if item.fields.iter().any(|field| field.key == key) {
        return Err(fail(YamlErrorKind::DuplicateKey(key.to_owned())));
    }
    let value = scalar(value).ok_or_else(|| fail(YamlErrorKind::Unsupported))?;
    item.fields.push(Field {
        line,
        key: key.to_owned(),
        value,
    });
    Ok(())
}

/// `key: value` split at its colon; the key is plain (letters, digits, `_`).
fn split_key(pair: &str) -> Option<(&str, &str)> {
    let (key, value) = pair.split_once(':')?;
    // Spaces may stand between a key and its colon (`type : -1`, keys aligned by hand).
    let key = key.trim_end_matches([' ', '\t']);
    let plain = !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    // A colon must be followed by a space or a tab, or end the line (`a:b` is one plain scalar in YAML, not a pair).
    (plain && (value.is_empty() || value.starts_with([' ', '\t']))).then(|| (key, value.trim()))
}

/// A scalar: null, a quoted text without escapes, or a plain one that starts with no YAML indicator and holds no
/// mapping colon (a `:` followed by a space or a tab, or ending it: YAML would open a mapping there, so `1: 2` is not a
/// value; a colon inside a word, `a:b`, is text).
fn scalar(value: &str) -> Option<Scalar> {
    if matches!(value, "" | "~" | "null" | "Null" | "NULL") {
        return Some(Scalar::Null);
    }
    for quote in ['\'', '"'] {
        if let Some(inner) = value.strip_prefix(quote) {
            let inner = inner.strip_suffix(quote)?;
            let escaped = inner.contains(quote) || (quote == '"' && inner.contains('\\'));
            return (!escaped).then(|| Scalar::Text(inner.to_owned()));
        }
    }
    let first = value.chars().next()?;
    let negative_number = first == '-' && value[1..].starts_with(|digit: char| digit.is_ascii_digit());
    let indicator = "[]{},&*!|>%@`#-".contains(first) && !negative_number;
    let mapping_colon = value.ends_with(':') || value.contains(": ") || value.contains(":\t");
    (!indicator && !mapping_colon).then(|| Scalar::Text(value.to_owned()))
}

/// The pairs of a flow mapping's inside, split at commas outside quotes.
fn split_flow(inner: &str) -> Result<Vec<&str>, YamlErrorKind> {
    let mut pairs = Vec::new();
    let (mut start, mut quote) = (0, None);
    for (at, c) in inner.char_indices() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            (None, ',') => {
                pairs.push(&inner[start..at]);
                start = at + 1;
            }
            (None, '{' | '}' | '[' | ']') => return Err(YamlErrorKind::Unsupported),
            _ => {}
        }
    }
    if quote.is_some() {
        return Err(YamlErrorKind::UnclosedQuote);
    }
    pairs.push(&inner[start..]);
    Ok(pairs)
}

/// A line without its comment: `#` at the start or after a space, outside quotes.
fn strip_comment(line: &str) -> Result<&str, ()> {
    let mut quote = None;
    let mut previous = ' ';
    for (at, c) in line.char_indices() {
        match (quote, c) {
            (None, '#') if previous == ' ' || previous == '\t' => return Ok(&line[..at]),
            (None, '\'' | '"') if matches!(previous, ' ' | '\t' | '{' | ',' | ':') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            _ => {}
        }
        previous = c;
    }
    if quote.is_some() { Err(()) } else { Ok(line) }
}
