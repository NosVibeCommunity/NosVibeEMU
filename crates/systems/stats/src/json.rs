//! A small JSON writer for the commands' answers: systems depend on no JSON library (`AGENTS.md` §2), and the answers
//! are written once per call, off the game path.

use core::fmt::Write as _;

/// A JSON value being written into a string: objects and arrays open and close in order, commas are placed for the
/// caller.
#[derive(Debug, Default)]
pub struct Json {
    out: String,
    /// Per open object or array: whether it has a member yet.
    open: Vec<bool>,
    /// A key was written: the next value is its, with no comma before it.
    after_key: bool,
}

impl Json {
    /// An empty writer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The text written.
    #[must_use]
    pub fn finish(self) -> String {
        self.out
    }

    /// Before a value or a key: the comma, when the open object or array already has a member.
    fn separate(&mut self) {
        if core::mem::take(&mut self.after_key) {
            return;
        }
        if let Some(has) = self.open.last_mut() {
            if *has {
                self.out.push(',');
            }
            *has = true;
        }
    }

    /// Opens an object as the next value; close it with [`Json::end`].
    pub fn object(&mut self) -> &mut Self {
        self.separate();
        self.out.push('{');
        self.open.push(false);
        self
    }

    /// Opens an array as the next value; close it with [`Json::end_array`].
    pub fn array(&mut self) -> &mut Self {
        self.separate();
        self.out.push('[');
        self.open.push(false);
        self
    }

    /// Closes the innermost object.
    pub fn end(&mut self) -> &mut Self {
        self.open.pop();
        self.out.push('}');
        self
    }

    /// Closes the innermost array.
    pub fn end_array(&mut self) -> &mut Self {
        self.open.pop();
        self.out.push(']');
        self
    }

    /// A member's key in the open object; its value comes next.
    pub fn key(&mut self, key: &str) -> &mut Self {
        self.separate();
        string(&mut self.out, key);
        self.out.push(':');
        self.after_key = true;
        self
    }

    /// A string value.
    pub fn str(&mut self, value: &str) -> &mut Self {
        self.separate();
        string(&mut self.out, value);
        self
    }

    /// A number value.
    pub fn num(&mut self, value: impl Into<i64>) -> &mut Self {
        self.separate();
        let _ = write!(self.out, "{}", value.into());
        self
    }

    /// A boolean value.
    pub fn bool(&mut self, value: bool) -> &mut Self {
        self.separate();
        self.out.push_str(if value { "true" } else { "false" });
        self
    }

    /// `null`.
    pub fn null(&mut self) -> &mut Self {
        self.separate();
        self.out.push_str("null");
        self
    }

    /// A member with a string value.
    pub fn field_str(&mut self, key: &str, value: &str) -> &mut Self {
        self.key(key).str(value)
    }

    /// A member with a number value.
    pub fn field_num(&mut self, key: &str, value: impl Into<i64>) -> &mut Self {
        self.key(key).num(value)
    }

    /// A member with a boolean value.
    pub fn field_bool(&mut self, key: &str, value: bool) -> &mut Self {
        self.key(key).bool(value)
    }

    /// A member whose value is an object, opened: close it with [`Json::end`].
    pub fn field_object(&mut self, key: &str) -> &mut Self {
        self.key(key).object()
    }

    /// A member whose value is an array, opened: close it with [`Json::end_array`].
    pub fn field_array(&mut self, key: &str) -> &mut Self {
        self.key(key).array()
    }
}

/// `text` as a JSON string.
pub fn string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
