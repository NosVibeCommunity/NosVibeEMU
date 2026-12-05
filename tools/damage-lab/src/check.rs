//! `damage-lab check`: every observation replayed through `rules::combat` with its damage rolls enumerated, for the
//! formula in use and for each candidate (`docs/spec/combat/damage.md` §8).
//!
//! An observation is explained when the pipeline's least and most damage match what was seen: exactly for `game`,
//! `video` and `wiki`; within the calculator's band for `calculator` (its answer shows `a ~ a + 1` when the hit has
//! a fraction it does not round one way: both ends are accepted). A `game` observation the formula in use cannot
//! explain fails the check; the others are reported.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use content::{Formula, FormulaDoc};
use rules::combat::{Chance, Enumerate, Off, Rolls, SourceRef, hit};
use serde::Deserialize;

use crate::case::{EvidenceFile, Observation, Observed, RollSpec, Source};

/// The rolls of an observation: the landing it shows (always hit; crit and procs as written, a 0 % or 100 % chance
/// keeping its own answer), every damage roll enumerated.
struct LabRolls {
    landing: RollSpec,
    ranges: Enumerate,
}

const fn decide(chance: Chance, wanted: bool) -> bool {
    if chance.is_never() {
        false
    } else if chance.is_always() {
        true
    } else {
        wanted
    }
}

impl Rolls for LabRolls {
    fn hit(&mut self, chance: Chance) -> bool {
        decide(chance, true)
    }

    fn crit(&mut self, chance: Chance) -> bool {
        decide(chance, self.landing.crit)
    }

    fn range(&mut self, low: i32, high: i32) -> i32 {
        self.ranges.range(low, high)
    }

    fn proc(&mut self, _source: SourceRef, chance: Chance) -> bool {
        decide(chance, self.landing.procs)
    }

    fn low_damage(&mut self, low: i32, high: i32) -> i32 {
        self.ranges.low_damage(low, high)
    }
}

/// The most damage paths one observation may enumerate.
const MAX_PATHS: usize = 1 << 20;

/// The least and most damage the pipeline gives an observation's hit.
pub fn replay(observation: &Observation, formula: &Formula) -> Result<Observed, String> {
    let built = observation.build()?;
    let ctx = observation.context(&built);
    let mut rolls = LabRolls {
        landing: observation.rolls,
        ranges: Enumerate::new(),
    };
    let (mut min, mut max) = (i32::MAX, i32::MIN);
    for _ in 0..MAX_PATHS {
        let outcome = hit(&ctx, formula, &mut rolls, &mut Off);
        min = min.min(outcome.damage);
        max = max.max(outcome.damage);
        if !rolls.ranges.advance() {
            return Ok(Observed { min, max });
        }
    }
    Err(format!("more than {MAX_PATHS} damage paths"))
}

/// Whether the pipeline's range explains what was seen.
#[must_use]
pub fn explains(source: Source, seen: Observed, ours: Observed) -> bool {
    match source {
        Source::Calculator => seen.min <= ours.min && ours.max <= seen.max,
        Source::Game | Source::Video | Source::Wiki => seen == ours,
    }
}

/// A formula to compare: the one in use, or a candidate.
pub struct Candidate {
    /// Its name.
    pub name: String,
    /// What it changes, in words.
    pub note: String,
    /// The constants.
    pub formula: Formula,
}

/// `candidates.toml`: formulas to compare, each the code's defaults with its own lines.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CandidatesFile {
    #[serde(default, rename = "candidate")]
    candidates: Vec<CandidateDoc>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CandidateDoc {
    name: String,
    #[serde(default)]
    note: String,
    formula: FormulaDoc,
}

/// The constants of a `formula.toml` document (the content's loader checks its bounds; the lab takes it as written).
#[must_use]
pub fn formula_of(doc: FormulaDoc) -> Formula {
    let mut formula = Formula::default();
    formula.base = doc.base;
    formula.upgrade = doc.upgrade;
    formula.hidden_defence = doc.hidden_defence.into();
    formula.monster_bonus = doc.monster_bonus.into();
    formula.element = doc.element;
    formula.hit = doc.hit;
    formula.crit = doc.crit;
    formula.range_penalty = doc.range_penalty;
    formula.low_damage = doc.low_damage;
    formula.pvp = doc.pvp;
    formula.switches = doc.switches;
    formula
}

/// Reads a `formula.toml`.
pub fn read_formula(path: &Path) -> Result<Formula, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let doc: FormulaDoc = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(formula_of(doc))
}

/// Reads the candidates of `candidates.toml` (none when the file is missing).
pub fn read_candidates(path: &Path) -> Result<Vec<Candidate>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file: CandidatesFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(file
        .candidates
        .into_iter()
        .map(|doc| Candidate {
            name: doc.name,
            note: doc.note,
            formula: formula_of(doc.formula),
        })
        .collect())
}

/// Every evidence file under `root` (`<topic>/*.toml`), sorted by path.
pub fn evidence_files(root: &Path) -> Result<Vec<(PathBuf, EvidenceFile)>, String> {
    let mut paths = Vec::new();
    let topics = std::fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))?;
    for topic in topics.flatten() {
        if !topic.path().is_dir() {
            continue;
        }
        let files = std::fs::read_dir(topic.path()).map_err(|e| format!("{}: {e}", topic.path().display()))?;
        for file in files.flatten() {
            if file.path().extension().is_some_and(|ext| ext == "toml") {
                paths.push(file.path());
            }
        }
    }
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let file: EvidenceFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok((path, file))
        })
        .collect()
}

/// One observation's result under one formula.
pub struct Line {
    /// The file.
    pub file: PathBuf,
    /// The source.
    pub source: Source,
    /// The observation's name.
    pub name: String,
    /// What was seen.
    pub seen: Observed,
    /// What the formula gives (or why it cannot run).
    pub ours: Result<Observed, String>,
}

impl Line {
    /// Explained.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.ours
            .as_ref()
            .is_ok_and(|ours| explains(self.source, self.seen, *ours))
    }
}

/// Every observation under one formula.
#[must_use]
pub fn run(files: &[(PathBuf, EvidenceFile)], formula: &Formula) -> Vec<Line> {
    files
        .iter()
        .flat_map(|(path, file)| {
            file.observations.iter().map(move |observation| Line {
                file: path.clone(),
                source: file.source,
                name: observation.name.clone(),
                seen: observation.observed,
                ours: replay(observation, formula),
            })
        })
        .collect()
}

/// The report: the formula in use observation by observation (`quiet`: only those it does not explain), then each
/// candidate's count; `false` when the formula in use misses a `game` observation or an observation cannot run.
pub fn report(
    files: &[(PathBuf, EvidenceFile)],
    current: &Formula,
    candidates: &[Candidate],
    quiet: bool,
) -> (String, bool) {
    let mut out = String::new();
    let lines = run(files, current);
    let mut ok = true;
    let mut last: Option<&Path> = None;
    for line in &lines {
        if quiet && line.passed() {
            continue;
        }
        if last != Some(line.file.as_path()) {
            let _ = writeln!(out, "{} ({})", line.file.display(), line.source.name());
            last = Some(line.file.as_path());
        }
        let seen = format!("{} ~ {}", line.seen.min, line.seen.max);
        match &line.ours {
            Ok(ours) => {
                let verdict = if line.passed() {
                    "ok  "
                } else if line.source == Source::Game {
                    ok = false;
                    "FAIL"
                } else {
                    "miss"
                };
                let _ = writeln!(
                    out,
                    "  {verdict} {:<40} seen {seen:<14} ours {} ~ {}",
                    line.name, ours.min, ours.max
                );
            }
            Err(error) => {
                ok = false;
                let _ = writeln!(out, "  ERR  {:<40} {error}", line.name);
            }
        }
    }
    let passed = lines.iter().filter(|line| line.passed()).count();
    let _ = writeln!(out, "\nin use: explains {passed} of {}", lines.len());
    for candidate in candidates {
        let lines = run(files, &candidate.formula);
        let passed = lines.iter().filter(|line| line.passed()).count();
        let _ = writeln!(
            out,
            "{}: explains {passed} of {} ({})",
            candidate.name,
            lines.len(),
            candidate.note
        );
    }
    (out, ok)
}
