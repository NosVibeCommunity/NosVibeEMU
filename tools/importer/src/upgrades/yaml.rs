//! The part of YAML the reference server's configuration files use, read into a tree without a YAML library (D20):
//! block mappings and sequences nested by indentation, a sequence item that starts a mapping (`- key: value`), flow
//! sequences of scalars (`[1, 2]`, `[]`, also over several lines with a comment at each line's end, also on the line
//! after its key), the empty flow mapping `{}`, plain and quoted scalars, comments, a byte order mark. Anything else
//! (anchors, multi-line scalars, other flow mappings, tabs in indentation) is refused at its line.

use std::fmt;

/// A node of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// A scalar, as written (quotes removed); empty for an empty value.
    Scalar(String),
    /// A sequence.
    Seq(Vec<Node>),
    /// A mapping, in file order.
    Map(Vec<(String, Node)>),
}

/// A line the reader refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YamlError {
    /// The line, from 1.
    pub line: usize,
    /// Why.
    pub message: String,
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl Node {
    /// The value of a key of a mapping.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Map(entries) => entries.iter().find(|(name, _)| name == key).map(|(_, node)| node),
            _ => None,
        }
    }

    /// The items of a sequence (none for anything else; an empty value is an empty sequence).
    #[must_use]
    pub fn items(&self) -> &[Self] {
        match self {
            Self::Seq(items) => items,
            _ => &[],
        }
    }

    /// A scalar's text.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Scalar(text) => Some(text),
            _ => None,
        }
    }

    /// A scalar as an integer.
    #[must_use]
    pub fn int(&self) -> Option<i64> {
        self.text()?.parse().ok()
    }
}

/// One significant line: its number, its indentation and its text without the comment.
#[derive(Clone, Copy, Debug)]
struct Line<'a> {
    number: usize,
    indent: usize,
    text: &'a str,
}

/// Reads a document.
///
/// # Errors
///
/// The first line the reader refuses.
pub fn parse(text: &str) -> Result<Node, YamlError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // A flow sequence left open at a line's end goes on over the next lines (each without its comment) to its `]`.
    let mut joined: Vec<(usize, String)> = Vec::new();
    let mut open: Option<(usize, String)> = None;
    for (index, raw) in text.lines().enumerate() {
        let body = strip_comment(raw).trim_end();
        match open.as_mut() {
            Some((_, line)) => {
                line.push(' ');
                line.push_str(body.trim_start());
            }
            None => open = Some((index + 1, body.to_owned())),
        }
        if let Some((number, line)) = open.take_if(|(_, line)| !unclosed(line)) {
            joined.push((number, line));
        }
    }
    if let Some((number, _)) = open {
        return Err(error(number, "a flow sequence without its `]`"));
    }
    let mut lines = Vec::new();
    for (number, body) in &joined {
        let number = *number;
        let trimmed = body.as_str();
        if trimmed.trim_start().is_empty() || trimmed.trim_start() == "---" {
            continue;
        }
        let indent = trimmed.len() - trimmed.trim_start_matches(' ').len();
        if trimmed[indent..].starts_with('\t') {
            return Err(error(number, "a tab in the indentation"));
        }
        lines.push(Line {
            number,
            indent,
            text: &trimmed[indent..],
        });
    }
    let mut at = 0;
    let Some(first) = lines.first().copied() else {
        return Ok(Node::Map(Vec::new()));
    };
    let node = block(&mut lines, &mut at, first.indent)?;
    match lines.get(at) {
        Some(line) => Err(error(line.number, "a line outside the document's indentation")),
        None => Ok(node),
    }
}

/// A block at `indent`: a sequence when its first line starts with `-`, else a mapping.
fn block(lines: &mut Vec<Line<'_>>, at: &mut usize, indent: usize) -> Result<Node, YamlError> {
    let first = lines[*at];
    if is_item(first.text) {
        let mut items = Vec::new();
        while let Some(line) = lines.get(*at).copied() {
            if line.indent != indent || !is_item(line.text) {
                break;
            }
            let rest = line.text[1..].trim_start_matches(' ');
            if rest.is_empty() {
                *at += 1;
                items.push(nested(lines, at, indent)?);
            } else if key_value(rest).is_some() {
                // `- key: value`: a mapping whose first key sits after the dash.
                let offset = line.text.len() - rest.len();
                lines[*at] = Line {
                    number: line.number,
                    indent: indent + offset,
                    text: rest,
                };
                items.push(block(lines, at, indent + offset)?);
            } else {
                *at += 1;
                items.push(scalar(rest, line.number)?);
            }
        }
        return Ok(Node::Seq(items));
    }
    let mut entries = Vec::new();
    while let Some(line) = lines.get(*at).copied() {
        if line.indent != indent || is_item(line.text) {
            break;
        }
        let Some((key, value)) = key_value(line.text) else {
            return Err(error(line.number, "neither `key: value` nor `- item`"));
        };
        *at += 1;
        let node = if value.is_empty() {
            match lines.get(*at).copied() {
                // A flow sequence on the line after its key.
                Some(next) if next.indent > indent && next.text.starts_with('[') => {
                    *at += 1;
                    scalar(next.text, next.number)?
                }
                // A sequence may sit at its key's indentation.
                Some(next) if next.indent == indent && is_item(next.text) => block(lines, at, indent)?,
                Some(next) if next.indent > indent => block(lines, at, next.indent)?,
                _ => Node::Scalar(String::new()),
            }
        } else {
            scalar(value, line.number)?
        };
        if entries.iter().any(|(known, _): &(String, Node)| *known == key) {
            return Err(error(line.number, format!("the key `{key}` twice")));
        }
        entries.push((key.to_owned(), node));
    }
    Ok(Node::Map(entries))
}

/// The block under an item, deeper than `indent`; an empty value when there is none.
fn nested(lines: &mut Vec<Line<'_>>, at: &mut usize, indent: usize) -> Result<Node, YamlError> {
    match lines.get(*at) {
        Some(next) if next.indent > indent => block(lines, at, next.indent),
        Some(_) | None => Ok(Node::Scalar(String::new())),
    }
}

fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// `key: value` or `key:` (the value empty); a colon inside a quoted or plain word is not a separator.
fn key_value(text: &str) -> Option<(&str, &str)> {
    if text.starts_with(['"', '\'', '[', '{']) {
        return None;
    }
    let colon = text
        .find(": ")
        .or_else(|| text.ends_with(':').then(|| text.len() - 1))?;
    let key = text[..colon].trim_end();
    if key.is_empty() {
        return None;
    }
    Some((key, text[colon + 1..].trim()))
}

/// A scalar or a flow sequence of scalars.
fn scalar(text: &str, number: usize) -> Result<Node, YamlError> {
    if let Some(inner) = text.strip_prefix('[') {
        let inner = inner
            .strip_suffix(']')
            .ok_or_else(|| error(number, "a flow sequence on more than one line"))?;
        if inner.trim().is_empty() {
            return Ok(Node::Seq(Vec::new()));
        }
        return inner
            .split(',')
            .map(|item| match item.trim() {
                "" => Err(error(number, "an empty item in a flow sequence")),
                item if item.starts_with(['[', '{']) => Err(error(number, "a nested flow value")),
                item => Ok(Node::Scalar(unquote(item).to_owned())),
            })
            .collect::<Result<_, _>>()
            .map(Node::Seq);
    }
    if text == "{}" {
        return Ok(Node::Map(Vec::new()));
    }
    if text.starts_with(['{', '&', '*', '|', '>', '!']) {
        return Err(error(number, format!("`{text}` is not read here")));
    }
    let value = unquote(text);
    Ok(Node::Scalar(if value == "~" || value == "null" {
        String::new()
    } else {
        value.to_owned()
    }))
}

fn unquote(text: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = text.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote)) {
            return inner;
        }
    }
    text
}

/// Whether a line opens a flow sequence it does not close (outside quotes).
fn unclosed(line: &str) -> bool {
    let mut depth = 0_i32;
    let mut quote = None;
    for c in line.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '[' => depth += 1,
            None if c == ']' => depth -= 1,
            None => {}
        }
    }
    depth > 0
}

/// A line without its comment: from a `#` at its start or after a space, outside quotes.
fn strip_comment(line: &str) -> &str {
    let mut quote = None;
    let mut previous = ' ';
    for (at, c) in line.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' && previous.is_whitespace() => return &line[..at],
            None => {}
        }
        previous = c;
    }
    line
}

fn error(line: usize, message: impl Into<String>) -> YamlError {
    YamlError {
        line,
        message: message.into(),
    }
}
