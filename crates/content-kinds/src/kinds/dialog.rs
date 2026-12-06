//! The `dialog` kind: what each NPC dialog of the client offers the server (`dialogs.toml`; decision D131 of
//! `docs/plan/phase-7.md`). Client data: `importer game-data` writes it from the client's `npctalk.dat` on every
//! import. Per dialog, the server actions its buttons send: `n_run <kind> <arg>` and `shopping <tab>`. Pages, texts
//! and the buttons that only turn a page (`n_talk`, never sent) are not kept: the client draws them.

use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use serde::{Deserialize, Serialize};

/// `dialogs.toml` as written.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DialogsDoc {
    /// The dialogs.
    #[serde(default)]
    pub dialog: Vec<DialogDoc>,
}

/// `[[dialog]]`: a dialog and what its buttons send.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DialogDoc {
    /// Its number (`npctalk.dat`'s `%` line; a placement's `dialog`).
    pub id: u32,
    /// Each `n_run <kind> <arg>` a button sends, as `[kind, arg]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub run: Vec<[i32; 2]>,
    /// Each `shopping <tab>` a button sends: the tab.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shopping: Vec<u8>,
}

/// A dialog, checked: its runs and shopping tabs sorted, each once.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DialogDef {
    /// Its number.
    pub id: u32,
    /// Its runs, `(kind, arg)`, sorted.
    pub runs: Box<[(i32, i32)]>,
    /// Its shopping tabs, sorted.
    pub shopping: Box<[u8]>,
}

impl DialogDef {
    /// Whether a button of the dialog sends `n_run <kind> <arg>`.
    #[must_use]
    pub fn offers_run(&self, kind: i32, arg: i32) -> bool {
        self.runs.binary_search(&(kind, arg)).is_ok()
    }

    /// Whether a button of the dialog sends `n_run <kind> …` with any argument.
    #[must_use]
    pub fn offers_run_kind(&self, kind: i32) -> bool {
        let at = self.runs.partition_point(|&(of, _)| of < kind);
        self.runs.get(at).is_some_and(|&(of, _)| of == kind)
    }

    /// Whether a button of the dialog sends `shopping <tab>`.
    #[must_use]
    pub fn offers_shopping(&self, tab: u8) -> bool {
        self.shopping.binary_search(&tab).is_ok()
    }
}

/// The dialogs of a version ([`crate::reload::ContentPart::Dialogs`]), by number. Empty when the content has no
/// `dialogs.toml`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Dialogs {
    dialogs: Box<[DialogDef]>,
}

impl Dialogs {
    /// A dialog.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&DialogDef> {
        self.dialogs
            .binary_search_by_key(&id, |dialog| dialog.id)
            .ok()
            .and_then(|at| self.dialogs.get(at))
    }

    /// Every dialog, by number.
    #[must_use]
    pub fn all(&self) -> &[DialogDef] {
        &self.dialogs
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.dialogs)
            + self
                .dialogs
                .iter()
                .map(|dialog| size_of_val(&*dialog.runs) + size_of_val(&*dialog.shopping))
                .sum::<usize>()
    }

    /// The document checked: each dialog once (a run or tab written twice is kept once).
    pub fn check(doc: &DialogsDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut dialogs: Vec<DialogDef> = doc
            .dialog
            .iter()
            .map(|dialog| {
                let mut runs: Vec<(i32, i32)> = dialog.run.iter().map(|&[kind, arg]| (kind, arg)).collect();
                runs.sort_unstable();
                runs.dedup();
                let mut shopping = dialog.shopping.clone();
                shopping.sort_unstable();
                shopping.dedup();
                DialogDef {
                    id: dialog.id,
                    runs: runs.into(),
                    shopping: shopping.into(),
                }
            })
            .collect();
        dialogs.sort_by_key(|dialog| dialog.id);
        for pair in dialogs.windows(2) {
            if let [a, b] = pair
                && a.id == b.id
            {
                let reason = Reason::Duplicate {
                    kind: ContentKind::Dialog,
                    id: a.id,
                };
                problems.push(Problem::new(location.field("dialog.id"), reason));
            }
        }
        (problems.len() == before).then(|| Self {
            dialogs: dialogs.into(),
        })
    }
}
