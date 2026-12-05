//! [`MonsterSheets`]: the shard's cache of monster sheets, one per monster kind, for the content version it runs on
//! (D88, `docs/spec/monsters/entities.md` §4).

use content::{ContentVersion, MonsterDef};
use ids::MonsterVnum;
use rules::stats::MonsterSheet;
use std::collections::BTreeMap;

/// One [`MonsterSheet`] per monster kind met since the content version changed: every monster of a kind reads the
/// same. A sheet is built at its kind's first use on a version; a commit makes every sheet of the version before stale
/// (the next read on the new version empties the cache), so a reload never leaves a monster on old numbers and costs
/// one rebuild per kind in use. Derived state: a recording does not carry it (a replay rebuilds it the same).
#[derive(Debug, Default)]
pub struct MonsterSheets {
    version: Option<ContentVersion>,
    sheets: BTreeMap<MonsterVnum, MonsterSheet>,
}

impl MonsterSheets {
    /// The sheet of `vnum` on `version`, if it was built.
    #[must_use]
    pub fn get(&self, vnum: MonsterVnum, version: ContentVersion) -> Option<&MonsterSheet> {
        if self.version != Some(version) {
            return None;
        }
        self.sheets.get(&vnum)
    }

    /// Keeps the sheet of `vnum` built on `version`; the sheets of another version go first. The sheet kept.
    pub fn insert(&mut self, vnum: MonsterVnum, version: ContentVersion, sheet: MonsterSheet) -> &MonsterSheet {
        if self.version != Some(version) {
            self.sheets.clear();
            self.version = Some(version);
        }
        self.sheets.entry(vnum).insert_entry(sheet).into_mut()
    }

    /// The sheet of `def` on `version`, built and kept at its first use on the version.
    pub fn get_or_build(&mut self, def: &MonsterDef, version: ContentVersion) -> &MonsterSheet {
        if self.get(def.id, version).is_none() {
            return self.insert(def.id, version, MonsterSheet::of(def));
        }
        self.sheets.entry(def.id).or_insert_with(|| MonsterSheet::of(def))
    }

    /// How many sheets it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sheets.len()
    }

    /// Whether it holds none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sheets.is_empty()
    }

    /// The bytes it holds on the heap (estimated: a `BTreeMap` entry as twice its key and value).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        2 * self.sheets.len() * size_of::<(MonsterVnum, MonsterSheet)>()
    }
}
