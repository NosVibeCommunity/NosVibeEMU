//! `damage-lab coverage`: the decode rows the observations touch, with their marks, and the rows combat reads that no
//! observation touches (phase 5 D94).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;

use effects::decode::{Meaning, row, shell};
use effects::{Action, ServerId, ShellOption, StatGroup, Verification};

use crate::case::{EvidenceFile, RowRef};

/// Whether the hit reads a meaning: a damage bucket, an offence, defence or element stat, a proc that changes the hit.
const fn combat_reads(meaning: Meaning) -> bool {
    match meaning {
        Meaning::Damage(..) | Meaning::Proc(Action::ModifyHit(_)) => true,
        Meaning::Stat(stat, _) => matches!(
            stat.group(),
            StatGroup::Offence | StatGroup::Defence | StatGroup::Element
        ),
        _ => false,
    }
}

fn mark(row: RowRef) -> Verification {
    match row {
        RowRef::BCard(id) => effects::decode::row(id).status,
        RowRef::Shell(option) => shell::rule_of(option).status,
    }
}

fn label(row: RowRef) -> String {
    match row {
        RowRef::BCard(id) => id.to_string(),
        RowRef::Shell(option) => format!("shell {}", option.name()),
    }
}

/// The report; `all` also lists every untouched combat row.
pub fn report(files: &[(PathBuf, EvidenceFile)], all: bool) -> Result<String, String> {
    let mut touched = BTreeSet::new();
    for (_, file) in files {
        for observation in &file.observations {
            touched.extend(observation.rows()?);
        }
    }
    let mut out = String::new();
    let _ = writeln!(out, "rows the observations touch: {}", touched.len());
    for row in &touched {
        let _ = writeln!(out, "  {:<24} {}", label(*row), mark(*row));
    }
    let untouched: Vec<RowRef> = ServerId::all()
        .filter(|id| combat_reads(row(*id).meaning))
        .map(RowRef::BCard)
        .chain(
            ShellOption::ALL
                .iter()
                .filter(|option| combat_reads(shell::rule_of(**option).meaning))
                .map(|option| RowRef::Shell(*option)),
        )
        .filter(|row| !touched.contains(row))
        .collect();
    let assumed = untouched
        .iter()
        .filter(|row| mark(**row) == Verification::Assumed)
        .count();
    let _ = writeln!(
        out,
        "rows combat reads that no observation touches: {} ({assumed} of them assumed)",
        untouched.len()
    );
    if all {
        for row in &untouched {
            let _ = writeln!(out, "  {:<24} {}", label(*row), mark(*row));
        }
    }
    Ok(out)
}
