//! The `text` kind: the client's texts in every language (`texts/<lang>/<table>.txt`, one `<number>\t<text>` line per
//! key, UTF-8) and the BCard templates (`bcards.toml`: per sub-type, the keys of its positive and negative text and
//! its value format) (`docs/spec/content/format.md` §2; decision D59).
//!
//! A text file's chunk is its own bytes and a sorted `(number, offset, length)` index: one allocation per file beside
//! the bytes the source already holds, `&str` lookups, no `String` per text. The client's markers (`[n]`, `%s`) are
//! kept as they are.

use crate::digest::Fnv1a;
use crate::kinds::effect::parse_bcard;
use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use effects::{BCardId, Sign};
use ids::{TextKey, TextTable};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A language of the client's texts. Source: the client's language archives (`NSlangData_<lang>.NOS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lang {
    /// Czech.
    Cz,
    /// German.
    De,
    /// Spanish.
    Es,
    /// French.
    Fr,
    /// Italian.
    It,
    /// Polish.
    Pl,
    /// Turkish.
    Tr,
    /// English (the client's `uk`): every text must exist in it; another language falls back to it.
    Uk,
}

impl Lang {
    /// Every language, in code order.
    pub const ALL: [Self; 8] = [
        Self::Cz,
        Self::De,
        Self::Es,
        Self::Fr,
        Self::It,
        Self::Pl,
        Self::Tr,
        Self::Uk,
    ];

    /// Its code in folder names (`texts/uk/`).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Cz => "cz",
            Self::De => "de",
            Self::Es => "es",
            Self::Fr => "fr",
            Self::It => "it",
            Self::Pl => "pl",
            Self::Tr => "tr",
            Self::Uk => "uk",
        }
    }

    /// The language of a code.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|lang| lang.code() == code)
    }
}

/// The texts of one file: its bytes and a sorted index of its keys.
#[derive(Debug)]
pub struct TextChunk {
    bytes: Arc<[u8]>,
    /// (number, offset, length) of each text in `bytes`, sorted by number.
    index: Box<[(u32, u32, u32)]>,
    digest: u64,
}

impl TextChunk {
    /// The chunk of a text file, or its problems: a line that is not `<number>\t<text>` (the number in decimal), a
    /// number twice, bytes that are not UTF-8.
    pub fn read(path: &str, bytes: Arc<[u8]>) -> Result<Self, Vec<Problem>> {
        let Ok(text) = core::str::from_utf8(&bytes) else {
            return Err(vec![Problem::new(
                Location::file(path),
                Reason::Read(std::io::ErrorKind::InvalidData),
            )]);
        };
        let mut problems = Vec::new();
        let mut index: Vec<(u32, u32, u32)> = Vec::new();
        let mut offset = 0usize;
        for (number, line) in (1..).zip(text.split_inclusive('\n')) {
            let start = offset;
            offset += line.len();
            let content = line.strip_suffix('\n').unwrap_or(line);
            let content = content.strip_suffix('\r').unwrap_or(content);
            let parsed = content.split_once('\t').and_then(|(key, text)| {
                let canonical = !key.is_empty()
                    && key.bytes().all(|byte| byte.is_ascii_digit())
                    && (key == "0" || !key.starts_with('0'));
                let key: u32 = canonical.then(|| key.parse().ok()).flatten()?;
                let at = start + key_len(content) + 1;
                Some((key, u32::try_from(at).ok()?, u32::try_from(text.len()).ok()?))
            });
            match parsed {
                Some(entry) => index.push(entry),
                None => problems.push(Problem::new(Location::line(path, Some(number)), Reason::TextLine)),
            }
        }
        index.sort_by_key(|&(key, _, _)| key);
        for pair in index.windows(2) {
            if let [(a, _, _), (b, _, _)] = pair
                && a == b
            {
                let reason = Reason::Duplicate {
                    kind: ContentKind::Text,
                    id: *a,
                };
                problems.push(Problem::new(Location::file(path), reason));
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        let mut digest = Fnv1a::new();
        digest.bytes(&bytes);
        Ok(Self {
            bytes,
            index: index.into(),
            digest: digest.finish(),
        })
    }

    /// Whether a key exists in this chunk (avoids UTF-8 slicing).
    #[must_use]
    pub fn contains(&self, number: u32) -> bool {
        self.index.binary_search_by_key(&number, |&(key, _, _)| key).is_ok()
    }

    /// The text of a key.
    pub fn get(&self, number: u32) -> Option<&str> {
        let position = self.index.binary_search_by_key(&number, |&(key, _, _)| key).ok()?;
        let &(_, offset, length) = self.index.get(position)?;
        let start = usize::try_from(offset).ok()?;
        let end = start.checked_add(usize::try_from(length).ok()?)?;
        core::str::from_utf8(self.bytes.get(start..end)?).ok()
    }

    /// The whole file's UTF-8 text (validated on read).
    fn as_str(&self) -> Option<&str> {
        core::str::from_utf8(&self.bytes).ok()
    }

    /// Every key, in order.
    pub fn keys(&self) -> impl Iterator<Item = u32> + '_ {
        self.index.iter().map(|&(key, _, _)| key)
    }

    /// How many texts.
    #[expect(clippy::len_without_is_empty, reason = "public only for the crate `content`")]
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// The digest of its bytes.
    pub const fn digest(&self) -> u64 {
        self.digest
    }

    /// The heap bytes of its index (its bytes are the source's).
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.index)
    }

    /// The bytes of its file's text.
    pub fn text_bytes(&self) -> usize {
        self.bytes.len()
    }

    /// Whether both hold the same text: the same allocation, or equal bytes (the index follows from the bytes).
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.bytes, &other.bytes) || self.bytes == other.bytes
    }
}

/// The length of the key of a line (the digits before the tab).
fn key_len(line: &str) -> usize {
    line.find('\t').unwrap_or(line.len())
}

/// `bcards.toml` as written: the text keys and value format of each BCard sub-type.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TemplatesDoc {
    /// One entry per sub-type that has texts.
    #[serde(default)]
    pub bcard: Vec<TemplateDoc>,
}

/// A sub-type's texts as written. Source: the client's `BCard.dat` (catalogue §5).
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TemplateDoc {
    /// `"<type>.<sub-type>"`.
    pub id: String,
    /// The text for a value of 0 or more: a key of `texts/<lang>/bcard.txt`.
    pub text: u32,
    /// The text for a negative value.
    pub negative: u32,
    /// The value format: what fills the `%s` (catalogue §5, formats 0–8).
    #[serde(default)]
    pub format: u8,
}

/// A sub-type's texts, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template {
    /// The sub-type.
    pub id: BCardId,
    /// The positive text's key (BCard table).
    pub text: u32,
    /// The negative text's key.
    pub negative: u32,
    /// The value format.
    pub format: u8,
}

impl Template {
    /// The key of the text a sign selects.
    #[must_use]
    pub const fn key(&self, sign: Sign) -> TextKey {
        TextKey::new(
            TextTable::BCard,
            match sign {
                Sign::X1 => self.text,
                Sign::X2 => self.negative,
            },
        )
    }
}

/// The BCard templates, by sub-type.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Templates {
    templates: Box<[Template]>,
}

impl Templates {
    /// Every template, by sub-type.
    #[must_use]
    pub fn all(&self) -> &[Template] {
        &self.templates
    }

    /// A sub-type's template.
    #[must_use]
    pub fn get(&self, id: BCardId) -> Option<&Template> {
        self.templates
            .binary_search_by_key(&id, |template| template.id)
            .ok()
            .and_then(|index| self.templates.get(index))
    }

    /// The document checked alone (its keys are checked against the texts with the whole candidate).
    pub fn check(doc: &TemplatesDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut templates: Vec<Template> = Vec::with_capacity(doc.bcard.len());
        for entry in &doc.bcard {
            let Some(id) = parse_bcard(&entry.id) else {
                problems.push(Problem::new(
                    location.field("bcard.id"),
                    Reason::BCard(entry.id.clone()),
                ));
                continue;
            };
            if templates.iter().any(|known| known.id == id) {
                problems.push(Problem::new(
                    location.field("bcard.id"),
                    Reason::DuplicateName(entry.id.clone()),
                ));
                continue;
            }
            templates.push(Template {
                id,
                text: entry.text,
                negative: entry.negative,
                format: entry.format,
            });
        }
        templates.sort_by_key(|template| template.id);
        (problems.len() == before).then(|| Self {
            templates: templates.into(),
        })
    }
}

/// What the texts' checks found that does not refuse the content (`content.status`, `importer check`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextReport {
    /// The languages without any text file (every text falls back to `uk`).
    pub absent: Vec<Lang>,
    /// Per language but `uk` with text files, how many keys of `uk` it lacks (they fall back to `uk`).
    pub fallbacks: Vec<(Lang, usize)>,
    /// Texts whose `%s` count differs from `uk`'s (filled as far as they go: catalogue §5), in key order per
    /// language.
    pub placeholders: Vec<(Lang, TextKey)>,
}

/// A text file of a version: its language and table, and its chunk.
pub type TextFile = ((Lang, TextTable), Arc<TextChunk>);

/// Every language's texts and the BCard templates ([`crate::reload::ContentPart::Texts`]).
#[derive(Debug, Default)]
pub struct Texts {
    /// The file of each (language, table), sorted.
    files: Box<[TextFile]>,
    templates: Arc<Templates>,
    report: TextReport,
    digest: u64,
}

impl Texts {
    /// The texts of these files and templates, with their report.
    pub fn new(mut files: Vec<TextFile>, templates: Arc<Templates>) -> Self {
        files.sort_by_key(|(at, _)| *at);
        let mut digest = Fnv1a::new();
        for ((lang, table), chunk) in &files {
            let _ = core::fmt::Write::write_fmt(
                &mut digest,
                format_args!("{} {} {:016x} ", lang.code(), table.name(), chunk.digest()),
            );
        }
        let _ = core::fmt::Write::write_fmt(&mut digest, format_args!("{templates:?}"));
        let mut texts = Self {
            files: files.into(),
            templates,
            report: TextReport::default(),
            digest: digest.finish(),
        };
        texts.report = texts.compute_report();
        texts
    }

    fn chunk(&self, lang: Lang, table: TextTable) -> Option<&TextChunk> {
        self.file(lang, table).map(|chunk| &**chunk)
    }

    /// The file of a language and table.
    pub fn file(&self, lang: Lang, table: TextTable) -> Option<&Arc<TextChunk>> {
        let index = self.files.binary_search_by_key(&(lang, table), |(at, _)| *at).ok()?;
        self.files.get(index).map(|(_, chunk)| chunk)
    }

    /// The text of a key in a language, or in `uk` when the language lacks it.
    #[must_use]
    pub fn get(&self, lang: Lang, key: TextKey) -> Option<&str> {
        self.chunk(lang, key.table())
            .and_then(|chunk| chunk.get(key.number()))
            .or_else(|| self.chunk(Lang::Uk, key.table())?.get(key.number()))
    }

    /// Whether `uk` has a key.
    #[must_use]
    pub fn has(&self, key: TextKey) -> bool {
        self.chunk(Lang::Uk, key.table())
            .is_some_and(|chunk| chunk.contains(key.number()))
    }

    /// The BCard templates.
    #[must_use]
    pub fn templates(&self) -> &Templates {
        &self.templates
    }

    /// What the checks found that does not refuse the content.
    #[must_use]
    pub const fn report(&self) -> &TextReport {
        &self.report
    }

    /// How many texts every file together holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.iter().map(|(_, chunk)| chunk.len()).sum()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub const fn digest(&self) -> u64 {
        self.digest
    }

    /// An estimate of the heap bytes the texts keep alive: every file's text (shared with the version's files), the
    /// indexes of their keys and the BCard templates (`content_text_bytes`, `docs/spec/toolkit/budgets.md`).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.files)
            + size_of_val(self.templates.all())
            + self
                .files
                .iter()
                .map(|(_, chunk)| size_of::<TextChunk>() + chunk.text_bytes() + chunk.heap_bytes())
                .sum::<usize>()
    }

    pub fn files(&self) -> &[TextFile] {
        &self.files
    }

    pub const fn templates_arc(&self) -> &Arc<Templates> {
        &self.templates
    }

    /// Whether these files (in any order) and templates hold what it holds, compared by value: equal templates (a
    /// comment in `bcards.toml` changes nothing) and, per (language, table), a file of the same bytes. The same
    /// allocations are equal at once.
    pub fn same_sources(&self, files: &[TextFile], templates: &Arc<Templates>) -> bool {
        let same_templates = Arc::ptr_eq(&self.templates, templates) || *self.templates == **templates;
        same_templates
            && files.len() == self.files.len()
            && files
                .iter()
                .all(|(at, chunk)| self.file(at.0, at.1).is_some_and(|ours| ours.same(chunk)))
    }

    /// Whether both hold the same files and templates, by value ([`Self::same_sources`]).
    pub fn same_chunks(&self, other: &Self) -> bool {
        self.same_sources(&other.files, &other.templates)
    }

    /// The fallbacks and the placeholder differences, from every file against `uk`'s.
    fn compute_report(&self) -> TextReport {
        let mut report = TextReport::default();
        let non_uk: [Lang; 7] = [
            Lang::Cz,
            Lang::De,
            Lang::Es,
            Lang::Fr,
            Lang::It,
            Lang::Pl,
            Lang::Tr,
        ];
        let mut present = [false; 7];
        for ((at, _), _) in &self.files {
            if let Some(pos) = non_uk.iter().position(|lang| lang == at) {
                present[pos] = true;
            }
        }
        let mut missing = [0usize; 7];
        let mut per_lang_placeholders: [Vec<TextKey>; 7] = core::array::from_fn(|_| Vec::new());
        let mut uk_counts: Vec<u16> = Vec::new();
        for table in TextTable::ALL {
            let Some(uk) = self.chunk(Lang::Uk, table) else {
                continue;
            };
            let Some(uk_text) = uk.as_str() else {
                continue;
            };
            uk_counts.clear();
            uk_counts.reserve(uk.index.len());
            for &(_, off, len) in &uk.index {
                let start = off as usize;
                let end = start + len as usize;
                let count = uk_text
                    .get(start..end)
                    .map_or(0, |s| u16::try_from(placeholders(s)).unwrap_or(u16::MAX));
                uk_counts.push(count);
            }
            for (li, &lang) in non_uk.iter().enumerate() {
                if !present[li] {
                    continue;
                }
                let Some(theirs) = self.chunk(lang, table) else {
                    missing[li] += uk.index.len();
                    continue;
                };
                let Some(their_text) = theirs.as_str() else {
                    missing[li] += uk.index.len();
                    continue;
                };
                // Linear two-pointer merge over the two sorted indexes (avoids O(N log N) binary searches and
                // repeated UTF-8 checks).
                let mut ti = 0usize;
                let t_entries = &*theirs.index;
                for (&(key, _, _), &uk_ph) in uk.index.iter().zip(&uk_counts) {
                    while ti < t_entries.len() && t_entries[ti].0 < key {
                        ti += 1;
                    }
                    if ti < t_entries.len() && t_entries[ti].0 == key {
                        let (_, off, len) = t_entries[ti];
                        let start = off as usize;
                        let end = start + len as usize;
                        if let Some(s) = their_text.get(start..end)
                            && u16::try_from(placeholders(s)).unwrap_or(u16::MAX) != uk_ph
                        {
                            per_lang_placeholders[li].push(TextKey::new(table, key));
                        }
                        ti += 1;
                    } else {
                        missing[li] += 1;
                    }
                }
            }
        }
        for (li, &lang) in non_uk.iter().enumerate() {
            if !present[li] {
                report.absent.push(lang);
            } else {
                report.fallbacks.push((lang, missing[li]));
                report
                    .placeholders
                    .extend(per_lang_placeholders[li].iter().map(|&key| (lang, key)));
            }
        }
        report
    }
}

/// How many `%s` a template has.
#[must_use]
pub fn placeholders(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut count = 0;
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'%' && bytes[i + 1] == b's' {
            count += 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    count
}
