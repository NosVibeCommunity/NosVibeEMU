//! A compact text form for the realm's plain-data messages (the families' requests, answers, operations and rows, and
//! the families' state in a recording): one word, the values in their declared order separated by `,`, so a recording
//! line (`crate::text`) carries a whole message in one field. Each type writes and reads itself ([`Wire`]); the
//! [`wire_struct!`] and [`wire_enum!`] macros give a struct or an enum of named fields its form from its fields.
//!
//! - numbers in decimal; `bool` as `0` or `1`;
//! - text as `'` and its escaped bytes ([`crate::text::escape`]: never a `,` or a space), so the empty text is `'`;
//! - `Option` as `-`, or `+` then the value; a list as its length, then its items;
//! - an enum as its variant's number, then its fields.

use crate::text::{escape, unescape};
use core::fmt::Write as _;
use ids::{ChannelId, CharacterId, FamilyId, ItemInstanceId};

/// The values of a word, read in order.
pub struct Tokens<'a> {
    parts: core::str::Split<'a, char>,
}

impl<'a> Tokens<'a> {
    /// The values of `word`.
    #[must_use]
    pub fn new(word: &'a str) -> Self {
        Self { parts: word.split(',') }
    }

    /// The next value.
    pub fn next_token(&mut self) -> Option<&'a str> {
        self.parts.next()
    }

    /// Whether every value was read.
    pub fn is_done(&mut self) -> bool {
        self.parts.next().is_none()
    }
}

/// A type with a text form (see the module documentation).
pub trait Wire: Sized {
    /// Writes its values, each followed by `,`.
    fn put(&self, out: &mut String);
    /// Reads what [`Wire::put`] wrote.
    fn take(tokens: &mut Tokens<'_>) -> Option<Self>;
}

/// The text form of a value: one word (its last `,` dropped).
#[must_use]
pub fn to_word<T: Wire>(value: &T) -> String {
    let mut out = String::new();
    value.put(&mut out);
    out.pop();
    if out.is_empty() {
        out.push('.');
    }
    out
}

/// A value as [`to_word`] writes it; `None` when it does not read whole.
#[must_use]
pub fn of_word<T: Wire>(word: &str) -> Option<T> {
    let word = if word == "." { "" } else { word };
    let mut tokens = Tokens::new(word);
    let value = T::take(&mut tokens)?;
    tokens.is_done().then_some(value)
}

macro_rules! wire_number {
    ($($ty:ty),*) => {
        $(impl Wire for $ty {
            fn put(&self, out: &mut String) {
                let _ = write!(out, "{self},");
            }
            fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
                tokens.next_token()?.parse().ok()
            }
        })*
    };
}

wire_number!(u8, u16, u32, u64, usize, i8, i16, i32, i64);

impl Wire for bool {
    fn put(&self, out: &mut String) {
        out.push_str(if *self { "1," } else { "0," });
    }
    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        match tokens.next_token()? {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        }
    }
}

impl Wire for Box<str> {
    fn put(&self, out: &mut String) {
        out.push('\'');
        out.push_str(&escape(self));
        out.push(',');
    }
    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        let word = tokens.next_token()?.strip_prefix('\'')?;
        unescape(word).map(String::into_boxed_str)
    }
}

impl<T: Wire> Wire for Option<T> {
    fn put(&self, out: &mut String) {
        match self {
            None => out.push_str("-,"),
            Some(value) => {
                out.push_str("+,");
                value.put(out);
            }
        }
    }
    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        match tokens.next_token()? {
            "-" => Some(None),
            "+" => T::take(tokens).map(Some),
            _ => None,
        }
    }
}

impl<T: Wire> Wire for Box<[T]> {
    fn put(&self, out: &mut String) {
        let _ = write!(out, "{},", self.len());
        for item in self {
            item.put(out);
        }
    }
    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        let count: usize = tokens.next_token()?.parse().ok()?;
        let mut items = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            items.push(T::take(tokens)?);
        }
        Some(items.into_boxed_slice())
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn put(&self, out: &mut String) {
        let _ = write!(out, "{},", self.len());
        for item in self {
            item.put(out);
        }
    }
    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        Box::<[T]>::take(tokens).map(Vec::from)
    }
}

impl<T: Wire> Wire for Box<T> {
    fn put(&self, out: &mut String) {
        (**self).put(out);
    }
    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        T::take(tokens).map(Box::new)
    }
}

impl<A: Wire, B: Wire> Wire for (A, B) {
    fn put(&self, out: &mut String) {
        self.0.put(out);
        self.1.put(out);
    }
    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        Some((A::take(tokens)?, B::take(tokens)?))
    }
}

impl<A: Wire, B: Wire, C: Wire> Wire for (A, B, C) {
    fn put(&self, out: &mut String) {
        self.0.put(out);
        self.1.put(out);
        self.2.put(out);
    }
    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        Some((A::take(tokens)?, B::take(tokens)?, C::take(tokens)?))
    }
}

impl<T: Wire, const N: usize> Wire for [T; N] {
    fn put(&self, out: &mut String) {
        for item in self {
            item.put(out);
        }
    }
    fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
        let items: Vec<T> = (0..N).map(|_| T::take(tokens)).collect::<Option<_>>()?;
        items.try_into().ok()
    }
}

macro_rules! wire_id {
    ($($ty:ty),*) => {
        $(impl Wire for $ty {
            fn put(&self, out: &mut String) {
                self.get().put(out);
            }
            fn take(tokens: &mut Tokens<'_>) -> Option<Self> {
                Wire::take(tokens).map(<$ty>::new)
            }
        })*
    };
}

wire_id!(CharacterId, FamilyId, ItemInstanceId, ChannelId);

/// Gives a struct of named fields its text form: its fields in order.
macro_rules! wire_struct {
    ($name:ident { $($field:ident),* $(,)? }) => {
        impl $crate::wire::Wire for $name {
            fn put(&self, out: &mut String) {
                $( $crate::wire::Wire::put(&self.$field, out); )*
                let _ = out;
            }
            fn take(tokens: &mut $crate::wire::Tokens<'_>) -> Option<Self> {
                let _ = &tokens;
                Some(Self { $( $field: $crate::wire::Wire::take(tokens)?, )* })
            }
        }
    };
}

/// Gives an enum its text form: each variant's number, then its named fields in order (a variant without fields is
/// written with empty braces in the macro: `Unit {}`).
macro_rules! wire_enum {
    ($name:ident { $($tag:literal => $variant:ident { $($field:ident),* $(,)? }),* $(,)? }) => {
        impl $crate::wire::Wire for $name {
            fn put(&self, out: &mut String) {
                match self {
                    $( Self::$variant { $($field),* } => {
                        $crate::wire::Wire::put(&($tag as u8), out);
                        $( $crate::wire::Wire::put($field, out); )*
                    } )*
                }
            }
            fn take(tokens: &mut $crate::wire::Tokens<'_>) -> Option<Self> {
                let tag: u8 = $crate::wire::Wire::take(tokens)?;
                match tag {
                    $( $tag => Some(Self::$variant { $( $field: $crate::wire::Wire::take(tokens)?, )* }), )*
                    _ => None,
                }
            }
        }
    };
}

pub(crate) use {wire_enum, wire_struct};
