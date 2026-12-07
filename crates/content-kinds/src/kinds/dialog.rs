//! The `dialog` kind: what each NPC dialog of the client offers the server (`dialogs.toml`; decision D131 of
//! `docs/plan/phase-7.md`). Client data: `importer game-data` writes it from the client's `npctalk.dat` on every
//! import. Per dialog, the server actions its buttons send: `n_run <kind> <arg>` and `shopping <tab>`. Pages, texts
//! and the buttons that only turn a page (`n_talk`, never sent) are not kept: the client draws them.
//!
//! The file also holds the client's shop signs (`shoptype.dat`, written by the same import): per sign, the services
//! its shop window offers as tabs. A click on an NPC's sign, or a dialog's `shopping <sign>` button, opens that
//! window; its service tabs send `shopping <tab>` (an item or skill tab) or an `n_run` (the upgrade, jewellery,
//! rarity, sum, specialist and crafting windows: [`SERVICE_RUNS`]) without any `npctalk.dat` button.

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
    /// The shop signs (`shoptype.dat`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign: Vec<SignDoc>,
}

/// `[[sign]]`: a shop sign of the client and the services its window offers.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SignDoc {
    /// Its number (`shoptype.dat`'s first column; a shop's `sign`).
    pub id: u8,
    /// The services of its window, as the client numbers them (`shoptype.dat`'s other columns).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<u8>,
}

/// The `n_run` a shop window's service tab sends, by service (`shoptype.dat`'s service numbers): `(service, kind,
/// arg)`, `None` for any argument. 4 upgrade (`n_run 2`), 6 rarity (`n_run 12 7`), 10 jewellery (`n_run 10`), 12 the
/// sum (`n_run 12 8`), 13 and 21 alchemy production (`n_run 14`), 20 specialist upgrade (`n_run 12 9`), 45
/// specialist perfection (`n_run 12 41`).
///
/// Source: the client's `shoptype.dat` (the service list in its header: upgrade 4, rarify 6, accessory option 10,
/// resistance sum 12, alchemy production 13 and 21, specialist card 20, specialist card plus 45); the run kinds and
/// window codes the reference's upgrade, jewellery, open-window and production run handlers take.
pub const SERVICE_RUNS: [(u8, i32, Option<i32>); 8] = [
    (4, 2, None),
    (6, 12, Some(7)),
    (10, 10, None),
    (12, 12, Some(8)),
    (13, 14, None),
    (20, 12, Some(9)),
    (21, 14, None),
    (45, 12, Some(41)),
];

/// A shop sign, checked: its services sorted, each once.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SignDef {
    /// Its number.
    pub id: u8,
    /// Its services, sorted.
    pub services: Box<[u8]>,
}

impl SignDef {
    /// Whether a service tab of the sign's window sends `n_run <kind> <arg>` ([`SERVICE_RUNS`]).
    #[must_use]
    pub fn offers_run(&self, kind: i32, arg: i32) -> bool {
        SERVICE_RUNS.iter().any(|&(service, of, with)| {
            of == kind && with.is_none_or(|with| with == arg) && self.services.binary_search(&service).is_ok()
        })
    }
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
    signs: Box<[SignDef]>,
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

    /// A shop sign.
    #[must_use]
    pub fn sign(&self, id: u8) -> Option<&SignDef> {
        self.signs
            .binary_search_by_key(&id, |sign| sign.id)
            .ok()
            .and_then(|at| self.signs.get(at))
    }

    /// Every shop sign, by number.
    #[must_use]
    pub fn signs(&self) -> &[SignDef] {
        &self.signs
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
            + size_of_val(&*self.signs)
            + self.signs.iter().map(|sign| sign.services.len()).sum::<usize>()
    }

    /// The document checked: each dialog and sign once (a run, tab or service written twice is kept once).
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
        let mut signs: Vec<SignDef> = doc
            .sign
            .iter()
            .map(|sign| {
                let mut services = sign.services.clone();
                services.sort_unstable();
                services.dedup();
                SignDef {
                    id: sign.id,
                    services: services.into(),
                }
            })
            .collect();
        signs.sort_by_key(|sign| sign.id);
        for pair in signs.windows(2) {
            if let [a, b] = pair
                && a.id == b.id
            {
                let reason = Reason::Duplicate {
                    kind: ContentKind::Dialog,
                    id: u32::from(a.id),
                };
                problems.push(Problem::new(location.field("sign.id"), reason));
            }
        }
        (problems.len() == before).then(|| Self {
            dialogs: dialogs.into(),
            signs: signs.into(),
        })
    }
}
