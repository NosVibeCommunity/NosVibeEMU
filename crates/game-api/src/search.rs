//! Content searches by name (decision D177, `docs/spec/toolkit/commands.md` §7): `item.search`, `monster.search`,
//! `skill.search`, `buff.search`. Each owning system reads its own kind through its content view and hands the
//! `(number, name)` pairs here; this module matches, pages and writes the one answer they share, so the four read and
//! page alike.
//!
//! A match is a case-insensitive substring of the name, or, when the text is a number, that number itself. Matches go
//! by number. The answer: `{"text", "count", "page", "pages", "next_page", "more", "matches": [{"vnum", "name"}]}`:
//! `count` every match, `more` those after this page, `next_page` `null` on the last page.
//!
//! Source: reference server, its search commands (a case-insensitive substring of the name in the player's language,
//! `[<number>] <name>` per match, by number); the paging is ours (a chat holds 20 lines; D177).

use crate::command::{ChatForm, ChatList, CommandCall, CommandError, Param, ParamKind};
use core::fmt::Write as _;

/// Matches per page by default: a head line, 18 matches and a foot line fill the chat's 20 lines.
pub const PAGE: usize = 18;

/// The most matches one page may hold (`limit`).
pub const MAX_LIMIT: usize = 100;

/// The parameters of every search: `[page] [limit] <text>`; the text last, the rest of the line (a name may hold
/// spaces). A trailing ` page=<n>` in the text is read as the page (the chat's foot tells the player to add it).
/// The text is declared optional (a free text comes after the optional parameters) and checked by [`Query::of`].
pub const PARAMS: &[Param] = &[
    Param::optional("page", ParamKind::Integer, "the page, from 1 (default 1)"),
    Param::optional("limit", ParamKind::Integer, "matches per page, 1 to 100 (default 18)"),
    // Optional only for the order of the parameters (a free text comes last, after the optional ones): the search
    // refuses a call without it. A number alone is a page in game: `text=<number>` searches a number.
    Param::optional(
        "text",
        ParamKind::Text,
        "a part of the name, or a number (`text=<n>`); required",
    ),
];

/// The chat form of every search: a head, `[<vnum>] <name>` per match, the next page's hint.
pub const CHAT: ChatForm = ChatForm::List(
    ChatList::new("[[{vnum}]] {name}", "No match.")
        .of("matches")
        .head("{count} matches for \"{text}\" (page {page} of {pages}):")
        .foot("[... {more} more: add page={next_page}]"),
);

/// What a search asks: the text, the page (from 1) and the page's size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// The text as typed, trimmed.
    pub text: String,
    /// The text lowercased, as names are matched.
    pub lower: String,
    /// The number the text reads as, if it does.
    pub number: Option<u64>,
    /// The page, from 1.
    pub page: usize,
    /// Matches per page.
    pub limit: usize,
}

impl Query {
    /// The query of a call; `usage` for an argument that does not fit.
    ///
    /// # Errors
    /// [`CommandError::Usage`] when the text is empty, the page 0, or the limit outside 1 to [`MAX_LIMIT`].
    pub fn of(call: &CommandCall<'_>, usage: &'static str) -> Result<Self, CommandError> {
        let args = call.args();
        let bad = |_| CommandError::Usage(usage);
        let mut text = args.required("text").map_err(bad)?.trim();
        let mut page = args.number::<usize>("page").map_err(bad)?;
        if let Some((before, after)) = text.rsplit_once(' ')
            && let Some(number) = after.strip_prefix("page=")
            && page.is_none()
        {
            page = Some(number.parse::<usize>().map_err(|_| CommandError::Usage(usage))?);
            text = before.trim_end();
        }
        let page = page.unwrap_or(1);
        let limit = args.number::<usize>("limit").map_err(bad)?.unwrap_or(PAGE);
        if text.is_empty() || page == 0 || !(1..=MAX_LIMIT).contains(&limit) {
            return Err(CommandError::Usage(usage));
        }
        Ok(Self {
            text: text.to_owned(),
            lower: text.to_lowercase(),
            number: text.parse::<u64>().ok(),
            page,
            limit,
        })
    }

    /// Whether a definition matches: its number is the text's, or its name holds the text without case.
    #[must_use]
    pub fn matches(&self, number: u64, name: &str) -> bool {
        self.number == Some(number) || (!name.is_empty() && contains_without_case(name, &self.lower))
    }

    /// The answer over every match, `(number, name)`, in any order (sorted here by number).
    #[must_use]
    pub fn answer(&self, mut matches: Vec<(u64, &str)>) -> String {
        matches.sort_unstable_by_key(|&(number, _)| number);
        matches.dedup_by_key(|&mut (number, _)| number);
        let count = matches.len();
        let pages = count.div_ceil(self.limit).max(1);
        let start = (self.page - 1).saturating_mul(self.limit).min(count);
        let end = start.saturating_add(self.limit).min(count);
        let more = count - end;
        let mut out = String::from("{\"text\":");
        quote(&mut out, &self.text);
        let _ = write!(
            out,
            ",\"count\":{count},\"page\":{},\"pages\":{pages},\"next_page\":",
            self.page
        );
        if more > 0 {
            let _ = write!(out, "{}", self.page + 1);
        } else {
            out.push_str("null");
        }
        let _ = write!(out, ",\"more\":{more},\"matches\":[");
        for (index, (number, name)) in matches.get(start..end).unwrap_or_default().iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let _ = write!(out, "{{\"vnum\":{number},\"name\":");
            quote(&mut out, name);
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}

/// Whether `haystack` holds `needle` (already lowercase), without case.
fn contains_without_case(haystack: &str, needle: &str) -> bool {
    if haystack.is_ascii() && needle.is_ascii() {
        let (h, n) = (haystack.as_bytes(), needle.as_bytes());
        return n.len() <= h.len() && h.windows(n.len()).any(|window| window.eq_ignore_ascii_case(n));
    }
    haystack.to_lowercase().contains(needle)
}

/// `text` as a JSON string, appended to `out`.
pub fn quote(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
