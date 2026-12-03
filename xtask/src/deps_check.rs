//! `xtask deps-check`: the crate graph and lint policy of `docs/architecture/crate-graph.md`, enforced from one policy
//! table. It is the main guard against a change that quietly bypasses the architecture (plan §15, risk 4), so every
//! error names the crate, the offending edge or file, and the rule. A test keeps this table and the document equal.

use crate::metadata::{Metadata, Package};
use std::path::{Path, PathBuf};

/// What a crate may depend on inside the workspace (normal and build dependencies; `workspace-hack` always).
#[derive(Debug, Clone, Copy)]
pub enum Allowed {
    Only(&'static [&'static str]),
    /// Every crate in [`LIBRARIES`].
    Libraries,
    /// Every crate in [`LIBRARIES`] and every system.
    LibrariesAndSystems,
}

/// Policy key of every system crate (`crates/systems/*`, package `system-*`).
pub const SYSTEMS: &str = "systems/*";
/// The `cargo hakari` crate: every member may depend on it.
pub const HACK: &str = "workspace-hack";
pub const LICENSE: &str = "AGPL-3.0-only";

/// The library crates of the table, in its order ("every library crate above" for `server` and `testkit`).
pub const LIBRARIES: &[&str] = &[
    "ids",
    "proto",
    "proto-derive",
    "packets",
    "effects",
    "content",
    "rules",
    "world",
    "game-api",
    "net",
    "persistence",
    "control",
];

/// "Allowed normal dependencies" of `docs/architecture/crate-graph.md`, row by row. `workspace-hack` is not a row
/// there (a paragraph covers it) and may depend on nothing internal.
pub const EDGES: &[(&str, Allowed)] = &[
    ("ids", Allowed::Only(&[])),
    ("proto", Allowed::Only(&[])),
    ("proto-derive", Allowed::Only(&[])),
    ("packets", Allowed::Only(&["proto", "proto-derive", "ids"])),
    ("effects", Allowed::Only(&["ids"])),
    ("content", Allowed::Only(&["ids", "effects"])),
    ("rules", Allowed::Only(&["ids", "effects", "content"])),
    ("world", Allowed::Only(&["ids", "content", "effects", "rules"])),
    (
        "game-api",
        Allowed::Only(&["ids", "content", "effects", "rules", "world", "packets"]),
    ),
    (
        SYSTEMS,
        Allowed::Only(&["game-api", "rules", "effects", "content", "packets", "ids"]),
    ),
    ("net", Allowed::Only(&["ids", "proto", "packets"])),
    ("persistence", Allowed::Only(&["ids", "content"])),
    ("control", Allowed::Only(&["ids", "content", "world", "game-api"])),
    ("server", Allowed::LibrariesAndSystems),
    ("testkit", Allowed::Libraries),
    (
        "tools/damage-lab",
        Allowed::Only(&["rules", "effects", "content", "ids"]),
    ),
    ("tools/importer", Allowed::Only(&["content", "effects", "ids"])),
    ("xtask", Allowed::Only(&[])),
];

/// Never a dependency of a system, of any kind (plan §5).
pub const SYSTEM_FORBIDDEN: &[&str] = &["net", "persistence", "tokio", "sqlx"];

/// Lint policy: crates that inherit the strict root `clippy.toml`, and crates with a relaxed one of their own.
pub const STRICT: &[&str] = &[
    "rules",
    "effects",
    "world",
    "game-api",
    SYSTEMS,
    "ids",
    "proto",
    "proto-derive",
    "packets",
];
pub const RELAXED: &[&str] = &[
    "net",
    "persistence",
    "control",
    "server",
    "testkit",
    "content",
    "tools/damage-lab",
    "tools/importer",
    HACK,
    "xtask",
];

/// External (non-workspace) crates a strict crate may use, any dependency kind. Empty until a decision adds one.
pub const EXTERNAL_ALLOWED: &[(&str, &[&str])] = &[];

/// The only crate with its own `[lints]` table, where `unsafe_code` is `deny` instead of `forbid`.
pub const OWN_LINTS: &str = "proto";

/// The policy key of a package name: `system-*` → `systems/*`, the tools by their folder, otherwise the name.
pub fn key(name: &str) -> Option<&'static str> {
    if name.starts_with("system-") {
        return Some(SYSTEMS);
    }
    if name == HACK {
        return Some(HACK);
    }
    let tool = format!("tools/{name}");
    EDGES.iter().map(|(k, _)| *k).find(|k| *k == name || *k == tool)
}

/// The crates `key` may depend on (normal and build dependencies).
pub fn allowed(key: &str) -> Vec<&'static str> {
    match EDGES.iter().find(|(k, _)| *k == key).map(|(_, a)| *a) {
        None => Vec::new(),
        Some(Allowed::Only(list)) => list.to_vec(),
        Some(Allowed::Libraries) => LIBRARIES.to_vec(),
        Some(Allowed::LibrariesAndSystems) => LIBRARIES.iter().copied().chain([SYSTEMS]).collect(),
    }
}

pub fn run(root: &Path) -> crate::Result<()> {
    let metadata = Metadata::load(root)?;
    let mut errors = check_metadata(&metadata);
    errors.extend(check_files(&metadata));
    for error in &errors {
        println!("deps-check: {error}");
    }
    match errors.len() {
        0 => {
            println!(
                "deps-check: {} crates follow docs/architecture/crate-graph.md",
                metadata.packages.len()
            );
            Ok(())
        }
        n => Err(format!(
            "deps-check: {n} violations of docs/architecture/crate-graph.md"
        )),
    }
}

/// Rules read from `cargo metadata`: edges, systems, external crates, `publish` and the licence.
pub fn check_metadata(metadata: &Metadata) -> Vec<String> {
    let mut errors = Vec::new();
    for package in &metadata.packages {
        let name = &package.name;
        if package.publish.as_deref() != Some(&[]) {
            errors.push(format!("`{name}` can be published: every member has `publish = false`"));
        }
        if package.license.as_deref() != Some(LICENSE) {
            errors.push(format!(
                "`{name}` has licence {:?}: every member is `{LICENSE}`",
                package.license
            ));
        }
        let Some(key) = key(name) else {
            errors.push(format!(
                "`{name}` has no policy: add it to the policy table in xtask/src/deps_check.rs and to \
                 docs/architecture/crate-graph.md"
            ));
            continue;
        };
        for dep in &package.dependencies {
            errors.extend(check_edge(metadata, package, key, &dep.name, dep.kind.as_deref()));
        }
    }
    errors
}

fn check_edge(metadata: &Metadata, package: &Package, key: &str, dep: &str, kind: Option<&str>) -> Option<String> {
    let edge = format!(
        "`{} -> {dep}`{}",
        package.name,
        kind.map(|k| format!(" ({k})")).unwrap_or_default()
    );
    let internal = metadata.is_member(dep);
    let dep_key = if internal { self::key(dep) } else { None };
    if key == SYSTEMS && (dep_key == Some(SYSTEMS) || SYSTEM_FORBIDDEN.contains(&dep_key.unwrap_or(dep))) {
        return Some(format!(
            "{edge}: a system never depends on another system, `net`, `persistence`, `tokio` or `sqlx`; systems talk \
             through events and the traits in `game-api`"
        ));
    }
    if !internal {
        let allowed: &[&str] = EXTERNAL_ALLOWED
            .iter()
            .find(|(k, _)| *k == key)
            .map_or(&[], |(_, list)| list);
        return (STRICT.contains(&key) && !allowed.contains(&dep)).then(|| {
            format!(
                "{edge}: `{key}` is a strict crate and may use only the external crates its policy lists \
                 ({allowed:?}); adding one needs a decision and an entry in EXTERNAL_ALLOWED"
            )
        });
    }
    let dep_key = dep_key?; // A member without a policy is reported on its own.
    let mut allowed = allowed(key);
    if kind == Some("dev") {
        allowed.push("testkit");
    }
    (dep != HACK && !allowed.contains(&dep_key)).then(|| {
        format!(
            "{edge}: not an allowed edge; `{key}` may depend on {allowed:?}{} (docs/architecture/crate-graph.md)",
            if kind == Some("dev") {
                ""
            } else {
                ", and on `testkit` only as a dev-dependency"
            }
        )
    })
}

/// Rules read from the files of each member: its `[lints]` table and the `clippy.toml` files that apply to it.
pub fn check_files(metadata: &Metadata) -> Vec<String> {
    let mut errors = Vec::new();
    for package in &metadata.packages {
        let (name, key) = (&package.name, key(&package.name));
        let lints = match std::fs::read_to_string(&package.manifest_path) {
            Ok(text) => manifest_lints(&text),
            Err(e) => {
                errors.push(format!("`{name}`: reading {}: {e}", package.manifest_path.display()));
                continue;
            }
        };
        if key == Some(OWN_LINTS) {
            if lints
                != (Lints::Own {
                    unsafe_code: Some("deny".to_owned()),
                })
            {
                errors.push(format!(
                    "`{name}` must keep its own `[lints]` table with `unsafe_code = \"deny\"` (found {lints:?})"
                ));
            }
        } else if lints != Lints::Workspace {
            errors.push(format!(
                "`{name}` lacks `[lints] workspace = true` (found {lints:?}): only `{OWN_LINTS}` may relax \
                 `unsafe_code = \"forbid\"`"
            ));
        }
        let Some(key) = key else { continue }; // Reported by `check_metadata`.
        let found = clippy_files(package.dir(), &metadata.workspace_root);
        if STRICT.contains(&key) {
            for file in &found {
                errors.push(format!(
                    "`{name}` is strict but {} applies to it: strict crates use only the root clippy.toml",
                    file.strip_prefix(&metadata.workspace_root).unwrap_or(file).display()
                ));
            }
        } else if !found.iter().any(|f| f.parent() == Some(package.dir())) {
            errors.push(format!(
                "`{name}` is relaxed but has no clippy.toml of its own (docs/architecture/crate-graph.md, Lint policy)"
            ));
        }
    }
    errors
}

/// The `clippy.toml` (or `.clippy.toml`) files from `dir` up to, not including, the workspace root.
pub fn clippy_files(dir: &Path, root: &Path) -> Vec<PathBuf> {
    dir.ancestors()
        .take_while(|d| *d != root && d.starts_with(root))
        .flat_map(|d| [d.join("clippy.toml"), d.join(".clippy.toml")])
        .filter(|f| f.is_file())
        .collect()
}

/// The lint setup of a manifest, read line by line (no TOML parser, D6).
#[derive(Debug, PartialEq, Eq)]
pub enum Lints {
    Workspace,
    Own { unsafe_code: Option<String> },
    Missing,
}

pub fn manifest_lints(manifest: &str) -> Lints {
    let (mut section, mut workspace, mut own, mut unsafe_code) = (String::new(), false, false, None);
    for line in manifest.lines() {
        let line = line.split(" #").next().unwrap_or("").trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            section = header.trim_end_matches(']').trim().to_owned();
            own |= section.starts_with("lints.");
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = if section.is_empty() {
            key.trim().to_owned()
        } else {
            format!("{section}.{}", key.trim())
        };
        let value = value.trim();
        match key.as_str() {
            "lints.workspace" => workspace = value == "true",
            "lints" => workspace = value.replace(' ', "") == "{workspace=true}",
            "lints.rust.unsafe_code" => unsafe_code = Some(value.trim_matches('"').to_owned()),
            _ => own |= key.starts_with("lints."),
        }
    }
    match (workspace, own) {
        (true, false) => Lints::Workspace,
        (_, true) => Lints::Own { unsafe_code },
        (false, false) => Lints::Missing,
    }
}
