//! `xtask council prepare [<branch>]`: the reviewer packet of `docs/process/council.md` for a branch against `dev`.

use std::collections::BTreeSet;
use std::path::Path;

pub const BASE: &str = "dev";
/// Batch limit (D10): changed lines without generated files, fixtures and `Cargo.lock`. A batch is normally a whole
/// system or a large part of one.
pub const LIMIT: usize = 15_000;

pub fn prepare(root: &Path, branch: Option<&str>) -> crate::Result<()> {
    let git = |args: &[&str]| crate::proc::git(root, args);
    let head = match branch {
        Some(branch) => branch.to_owned(),
        None => Some(git(&["branch", "--show-current"])?)
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "HEAD".into()),
    };
    let range = format!("{BASE}...{head}");
    let (base_sha, head_sha) = (git(&["rev-parse", BASE])?, git(&["rev-parse", &head])?);
    let merge_base = git(&["merge-base", BASE, &head])?;
    // Rename detection: a moved file counts only its changed lines, not every line twice.
    let numstat = git(&["diff", "--numstat", "--find-renames", &range])?;
    let new_paths: Vec<String> = numstat
        .lines()
        .filter_map(|l| l.splitn(3, '\t').nth(2))
        .map(numstat_path)
        .collect();
    let paths: Vec<&str> = new_paths.iter().map(String::as_str).collect();
    let mut attr_args = vec!["check-attr", "--source", &head_sha, "linguist-generated", "--"];
    attr_args.extend(&paths);
    let generated = if paths.is_empty() {
        BTreeSet::new()
    } else {
        generated_paths(&git(&attr_args)?)
    };
    let lines = count_lines(&numstat, &generated);
    let specs: Vec<&str> = paths.iter().copied().filter(|p| p.starts_with("docs/spec/")).collect();

    println!("## Reviewer packet: {head}\n");
    println!("- Base: {BASE} {base_sha}\n- Head: {head} {head_sha}\n- Merge base: {merge_base}");
    println!(
        "- Diff: git diff {range}\n\n```\n{}\n```\n",
        git(&["diff", "--stat", &range])?
    );
    println!("- Changed lines without generated files, fixtures and Cargo.lock: {lines} (limit {LIMIT})");
    match specs.as_slice() {
        [] => println!("- Specs touched: none"),
        specs => println!(
            "- Specs touched:\n{}",
            specs.iter().map(|s| format!("  - {s}\n")).collect::<String>()
        ),
    }
    let evidence = std::fs::read_to_string(root.join("target/evidence.md"))
        .map_err(|_| "no target/evidence.md".to_owned())
        .and_then(|evidence| check_evidence(&evidence, &head_sha).map(|()| evidence));
    let evidence_error = match evidence {
        Ok(evidence) => {
            println!("\n{evidence}");
            None
        }
        Err(e) => {
            println!("\nNo evidence block: {e}.");
            Some(format!(
                "{e}: run `cargo xtask verify` on a clean checkout of {head} ({head_sha}) first"
            ))
        }
    };
    if lines > LIMIT {
        return Err(format!(
            "{lines} changed lines exceed the batch limit of {LIMIT} (D10): split the branch"
        ));
    }
    evidence_error.map_or(Ok(()), Err)
}

/// The evidence block belongs to the reviewed head: written by `xtask verify` at commit `head_sha`, from a tree without
/// uncommitted changes, with a passing `xtask check`.
pub fn check_evidence(evidence: &str, head_sha: &str) -> crate::Result<()> {
    let line = |prefix: &str| {
        evidence
            .lines()
            .find_map(|l| l.strip_prefix(prefix))
            .ok_or_else(|| format!("target/evidence.md has no `{prefix}` line"))
    };
    let commit = line("- Commit: ")?;
    let sha = commit.split_whitespace().next().unwrap_or_default();
    if sha != head_sha {
        return Err(format!(
            "target/evidence.md is for commit {sha}, not the reviewed head {head_sha}"
        ));
    }
    if commit.contains(crate::verify::DIRTY) {
        return Err(format!(
            "target/evidence.md comes from a tree with uncommitted changes at {sha}"
        ));
    }
    if !line("- xtask check: ")?.starts_with("pass") {
        return Err("target/evidence.md reports a failing `xtask check`".to_owned());
    }
    Ok(())
}

/// Paths that `git check-attr linguist-generated` reports as `set` or `true`.
pub fn generated_paths(check_attr: &str) -> BTreeSet<String> {
    check_attr
        .lines()
        .filter_map(|line| {
            let mut parts = line.rsplitn(3, ": ");
            let (value, _attr, path) = (parts.next()?, parts.next()?, parts.next()?);
            matches!(value, "set" | "true").then(|| path.to_owned())
        })
        .collect()
}

/// Added plus deleted lines of `git diff --numstat`, skipping binary files and [`is_excluded`] paths.
pub fn count_lines(numstat: &str, generated: &BTreeSet<String>) -> usize {
    numstat
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let (added, deleted, path) = (fields.next()?, fields.next()?, fields.next()?);
            if is_excluded(&numstat_path(path), generated) {
                return None;
            }
            Some(added.parse::<usize>().unwrap_or(0) + deleted.parse::<usize>().unwrap_or(0))
        })
        .sum()
}

/// The path after a change in a `git diff --numstat` line: `a => b` and `dir/{a => b}/f` give the new path.
pub fn numstat_path(field: &str) -> String {
    if let (Some(open), Some(close)) = (field.find('{'), field.find('}'))
        && let Some((_, new)) = field[open + 1..close].split_once(" => ")
    {
        return format!("{}{}{}", &field[..open], new, &field[close + 1..]).replace("//", "/");
    }
    match field.split_once(" => ") {
        Some((_, new)) => new.to_owned(),
        None => field.to_owned(),
    }
}

/// Generated files, fixtures (a `fixtures/` path component) and lock files are not reviewed line by line.
pub fn is_excluded(path: &str, generated: &BTreeSet<String>) -> bool {
    path.rsplit('/').next() == Some("Cargo.lock")
        || path.split('/').rev().skip(1).any(|c| c == "fixtures")
        || generated.contains(path)
}

/// The specs a range touches, for `verify`'s evidence block.
pub fn touched_specs(root: &Path, range: &str) -> crate::Result<Vec<String>> {
    let names = crate::proc::git(root, &["diff", "--name-only", range, "--", "docs/spec/"])?;
    Ok(names.lines().map(str::to_owned).collect())
}
