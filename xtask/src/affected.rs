//! `xtask check --affected`: which packages a change can break. Changed files → owning packages (longest manifest
//! directory prefix) → everything that depends on them, directly or not, through any kind of dependency.

use crate::metadata::Metadata;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What clippy and the tests must cover.
#[derive(Debug, PartialEq, Eq)]
pub enum Scope {
    /// A file outside every package changed (build configuration, lint policy, CI): everything.
    Workspace,
    /// These packages, sorted; empty when only documentation changed.
    Packages(Vec<String>),
}

/// The scope of the changes since the merge base of `base` (default `origin/dev`, else `dev`) and `HEAD`, including
/// uncommitted and untracked files.
pub fn resolve(root: &Path, base: Option<&str>) -> crate::Result<Scope> {
    let git = |args: &[&str]| crate::proc::git(root, args);
    let base = match base {
        Some(base) => base.to_owned(),
        None if git(&["rev-parse", "--verify", "--quiet", "origin/dev"]).is_ok() => "origin/dev".to_owned(),
        None => "dev".to_owned(),
    };
    let merge_base = match git(&["merge-base", &base, "HEAD"]) {
        Ok(sha) => sha,
        Err(e) => {
            println!("affected: no merge base with `{base}` ({e}); checking the whole workspace");
            return Ok(Scope::Workspace);
        }
    };
    let mut files = BTreeSet::new();
    for args in [
        &["diff", "--name-only", "--no-renames", &merge_base, "HEAD"][..],
        &["diff", "--name-only", "--no-renames", "HEAD"],
        &["ls-files", "--others", "--exclude-standard"],
    ] {
        files.extend(git(args)?.lines().filter(|l| !l.is_empty()).map(str::to_owned));
    }
    let scope = scope_for(&files, &Metadata::load(root)?);
    let short = merge_base.get(..10).unwrap_or(&merge_base);
    let what = match &scope {
        Scope::Workspace => "the whole workspace".to_owned(),
        Scope::Packages(p) if p.is_empty() => "no packages (documentation only)".to_owned(),
        Scope::Packages(p) => p.join(", "),
    };
    println!(
        "affected: base {base} (merge base {short}), {} changed files → {what}",
        files.len()
    );
    Ok(scope)
}

/// Files outside every package that a package's tests read, with that package. Without this entry a change to the
/// document alone would count as documentation and skip the test that keeps it equal to the `deps-check` policy.
pub const READ_BY_TESTS: &[(&str, &str)] = &[("docs/architecture/crate-graph.md", "xtask")];

/// The scope for a set of changed paths, relative to the workspace root.
pub fn scope_for(files: &BTreeSet<String>, metadata: &Metadata) -> Scope {
    let dirs: Vec<(&str, String)> = metadata
        .packages
        .iter()
        .filter_map(|p| {
            let rel = p.dir().strip_prefix(&metadata.workspace_root).ok()?;
            Some((p.name.as_str(), rel.to_string_lossy().into_owned()))
        })
        .collect();
    let mut changed = BTreeSet::new();
    for file in files {
        if let Some((_, package)) = READ_BY_TESTS.iter().find(|(path, _)| path == file) {
            changed.insert(*package);
            continue;
        }
        let owner = dirs
            .iter()
            .filter(|(_, dir)| !dir.is_empty() && file.strip_prefix(dir.as_str()).is_some_and(|r| r.starts_with('/')))
            .max_by_key(|(_, dir)| dir.len());
        match owner {
            Some((name, _)) => {
                changed.insert(*name);
            }
            None if is_documentation(file) => {}
            None => return Scope::Workspace,
        }
    }
    Scope::Packages(
        with_dependents(changed, metadata)
            .into_iter()
            .map(str::to_owned)
            .collect(),
    )
}

/// Files outside every package that no build or test reads.
fn is_documentation(file: &str) -> bool {
    file.starts_with("docs/") || file.ends_with(".md") || file == "LICENSE"
}

fn with_dependents<'a>(changed: BTreeSet<&'a str>, metadata: &'a Metadata) -> BTreeSet<&'a str> {
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (package, deps) in metadata.internal_edges() {
        for dep in deps {
            dependents.entry(dep).or_default().push(package);
        }
    }
    let mut result = changed.clone();
    let mut queue: Vec<&str> = changed.into_iter().collect();
    while let Some(name) = queue.pop() {
        for &dependent in dependents.get(name).into_iter().flatten() {
            if result.insert(dependent) {
                queue.push(dependent);
            }
        }
    }
    result
}
