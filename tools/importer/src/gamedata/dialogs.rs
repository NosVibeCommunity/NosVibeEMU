//! The client's NPC dialogs (`npctalk.dat` of `NSgtdData.NOS`) into `dialogs.toml` (format 5, decision D131 of
//! `docs/plan/phase-7.md`; `docs/spec/content/import.md` §16): per dialog, the server actions its buttons send.
//!
//! The file is lines of one letter and a value: `% <id>` starts a dialog, `t`, `s` and `c` are its title, pages and
//! their text (the client draws them), `b <text>  . <action>` is a button. An action `n_run <kind> <arg> …` or
//! `shopping <tab> …` is sent to the server; `n_talk <page> …` turns a page on the client and is not kept. Some
//! actions end in `&@` and a comment of the client's authors (`n_run 13 0&@`): the comment is dropped. A `%` line
//! whose value is not a number is a line its authors commented out (`% c`, `% //c …`: 38 in the owner's client): it
//! is counted and skipped, and the lines after it stay in the dialog before.
//!
//! The client's shop signs (`shoptype.dat`, [`signs`]) go into the same file: per sign, the services its shop window
//! offers.

use content::{DialogDoc, DialogsDoc, SignDoc};
use std::collections::BTreeMap;
use std::fmt;

/// The record of `NSgtdData.NOS`.
pub const FILE: &str = "npctalk.dat";

/// The record of `NSgtdData.NOS` with the shop signs.
pub const SIGNS_FILE: &str = "shoptype.dat";

/// What the import read.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DialogReport {
    /// Shop signs read (`shoptype.dat`).
    pub signs: usize,
    /// Dialogs read (every `%` line with a number), and how many have a server action.
    pub dialogs: (usize, usize),
    /// `%` lines whose value is not a number: lines commented out, skipped.
    pub commented: usize,
    /// `n_run` and `shopping` actions written (each once per dialog).
    pub runs: usize,
    /// See `runs`.
    pub shopping: usize,
    /// Page turns (`n_talk`), not kept.
    pub page_turns: usize,
    /// Buttons whose action is none of the three, by its first word, with how many.
    pub other: BTreeMap<String, usize>,
    /// Actions that could not be read (a number that is not one), with their line.
    pub unread: Vec<(usize, String)>,
}

impl fmt::Display for DialogReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "dialogs: {} ({} with a server action), n_run {}, shopping {}; page turns not kept {}; lines commented out \
             {}; shop signs {}",
            self.dialogs.0, self.dialogs.1, self.runs, self.shopping, self.page_turns, self.commented, self.signs
        )?;
        if !self.other.is_empty() {
            let other: Vec<String> = self
                .other
                .iter()
                .map(|(word, count)| format!("{word} {count}"))
                .collect();
            write!(f, "; other actions not kept: {}", other.join(", "))?;
        }
        for (line, action) in &self.unread {
            write!(f, "\n  {FILE}:{line}: action not read: {action}")?;
        }
        Ok(())
    }
}

/// The dialogs of the file's text (decoded rows, Latin-1).
///
/// # Errors
///
/// A message when a button comes before any dialog or a dialog comes twice.
pub fn dialogs(text: &str) -> Result<(DialogsDoc, DialogReport), String> {
    let mut report = DialogReport::default();
    let mut dialogs: Vec<DialogDoc> = Vec::new();
    let mut seen = BTreeMap::new();
    for (index, line) in text.split('\n').enumerate() {
        let number = index + 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(id) = line.strip_prefix("% ") {
            let Ok(id) = id.trim().parse::<u32>() else {
                report.commented += 1;
                continue;
            };
            if let Some(first) = seen.insert(id, number) {
                return Err(format!("{FILE}:{number}: dialog {id} again (first at line {first})"));
            }
            dialogs.push(DialogDoc {
                id,
                ..DialogDoc::default()
            });
            continue;
        }
        let Some(button) = line.strip_prefix("b ") else {
            continue;
        };
        let dialog = dialogs
            .last_mut()
            .ok_or_else(|| format!("{FILE}:{number}: a button before any dialog"))?;
        let Some((_, action)) = button.split_once(" . ") else {
            report.unread.push((number, button.to_owned()));
            continue;
        };
        let action = action.split_once('&').map_or(action, |(action, _)| action);
        let mut words = action.split_whitespace();
        let word = words.next().unwrap_or_default();
        let mut int = || words.next().and_then(|value| value.parse::<i32>().ok());
        match word {
            "n_run" => match (int(), int()) {
                (Some(kind), Some(arg)) => {
                    if !dialog.run.contains(&[kind, arg]) {
                        dialog.run.push([kind, arg]);
                    }
                }
                _ => report.unread.push((number, action.to_owned())),
            },
            "shopping" => match int().and_then(|tab| u8::try_from(tab).ok()) {
                Some(tab) => {
                    if !dialog.shopping.contains(&tab) {
                        dialog.shopping.push(tab);
                    }
                }
                None => report.unread.push((number, action.to_owned())),
            },
            "n_talk" => report.page_turns += 1,
            other => *report.other.entry(other.to_owned()).or_default() += 1,
        }
    }
    dialogs.sort_by_key(|dialog| dialog.id);
    for dialog in &mut dialogs {
        dialog.run.sort_unstable();
        dialog.shopping.sort_unstable();
    }
    report.dialogs = (
        dialogs.len(),
        dialogs
            .iter()
            .filter(|dialog| !dialog.run.is_empty() || !dialog.shopping.is_empty())
            .count(),
    );
    report.runs = dialogs.iter().map(|dialog| dialog.run.len()).sum();
    report.shopping = dialogs.iter().map(|dialog| dialog.shopping.len()).sum();
    Ok((
        DialogsDoc {
            dialog: dialogs,
            sign: Vec::new(),
        },
        report,
    ))
}

/// The shop signs of `shoptype.dat`'s text (decoded rows): each line `<sign> <service> <service>…`; lines starting
/// with `#` are its authors' comments (the service names, the shop each sign is for), `~` ends the file.
///
/// # Errors
///
/// A message when a line is not numbers or a sign comes twice.
pub fn signs(text: &str) -> Result<Vec<SignDoc>, String> {
    let mut signs: Vec<SignDoc> = Vec::new();
    let mut seen = BTreeMap::new();
    for (index, line) in text.split('\n').enumerate() {
        let number = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line == "~" {
            continue;
        }
        let mut words = line.split_whitespace().map(str::parse::<u8>);
        let (Some(Ok(id)), Ok(mut services)) = (words.next(), words.collect::<Result<Vec<u8>, _>>()) else {
            return Err(format!("{SIGNS_FILE}:{number}: not a sign and its services: {line}"));
        };
        if let Some(first) = seen.insert(id, number) {
            return Err(format!(
                "{SIGNS_FILE}:{number}: sign {id} again (first at line {first})"
            ));
        }
        services.sort_unstable();
        services.dedup();
        signs.push(SignDoc { id, services });
    }
    signs.sort_by_key(|sign| sign.id);
    Ok(signs)
}

/// `dialogs.toml`: one line per dialog (`{ id = 7, run = [[2, 0]], shopping = [3] }` as `[[dialog]]` tables).
#[must_use]
pub fn document(doc: &DialogsDoc, header: &str) -> String {
    let mut out = String::with_capacity(doc.dialog.len() * 40 + header.len());
    for line in header.lines() {
        out.push_str("# ");
        out.push_str(line);
        out.push('\n');
    }
    for dialog in &doc.dialog {
        out.push_str("\n[[dialog]]\nid = ");
        out.push_str(&dialog.id.to_string());
        out.push('\n');
        if !dialog.run.is_empty() {
            let runs: Vec<String> = dialog
                .run
                .iter()
                .map(|[kind, arg]| format!("[{kind}, {arg}]"))
                .collect();
            out.push_str("run = [");
            out.push_str(&runs.join(", "));
            out.push_str("]\n");
        }
        if !dialog.shopping.is_empty() {
            let tabs: Vec<String> = dialog.shopping.iter().map(u8::to_string).collect();
            out.push_str("shopping = [");
            out.push_str(&tabs.join(", "));
            out.push_str("]\n");
        }
    }
    for sign in &doc.sign {
        out.push_str("\n[[sign]]\nid = ");
        out.push_str(&sign.id.to_string());
        out.push('\n');
        if !sign.services.is_empty() {
            let services: Vec<String> = sign.services.iter().map(u8::to_string).collect();
            out.push_str("services = [");
            out.push_str(&services.join(", "));
            out.push_str("]\n");
        }
    }
    out
}
