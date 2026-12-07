//! `xtask deps-check`: the crate graph and lint policy of `docs/architecture/crate-graph.md`, enforced from one policy
//! table. It is the main guard against a change that quietly bypasses the architecture (plan §15, risk 4), so every
//! error names the crate, the offending edge or file, and the rule. A test keeps this table and the document equal.

use crate::metadata::{Metadata, Package};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a crate may depend on inside the workspace (normal and build dependencies; `workspace-hack` always, except
/// the crates in [`HACK_EXCLUDED`]).
#[derive(Debug, Clone, Copy)]
pub enum Allowed {
    Only(&'static [&'static str]),
    /// Every crate in [`LIBRARIES`].
    Libraries,
    /// The listed crates and every system: only [`GAME`], the crate that lists the systems.
    OnlyAndSystems(&'static [&'static str]),
}

/// Policy key of every system crate (`crates/systems/*`, package `system-*`).
pub const SYSTEMS: &str = "systems/*";
/// The `cargo hakari` crate: every member may depend on it.
pub const HACK: &str = "workspace-hack";
/// Members kept out of the workspace-hack in `.config/hakari.toml`: `proto` is `no_std`; `ids`, `proto-derive` and
/// `packets` have no external dependency, and the fuzz workspace builds them without the unified set; `xtask` must not
/// compile the server's unified dependencies before every build.
pub const HACK_EXCLUDED: &[&str] = &["ids", "packets", "proto", "proto-derive", "xtask"];
/// The crate that lists every system (decision D17 in `docs/plan/phase-2.md`): `server` and `testkit` reach the systems
/// through it, so a system it does not depend on is in neither the server nor the simulator.
pub const GAME: &str = "game";
/// The only crate that may use `sqlx` (database queries only in `persistence`, plan §5.1).
pub const DATABASE: &str = "persistence";
pub const LICENSE: &str = "AGPL-3.0-only";

/// The library crates of the table, in its order ("every library crate above" for `server` and `testkit`).
pub const LIBRARIES: &[&str] = &[
    "ids",
    "proto",
    "proto-derive",
    "packets",
    "effects",
    "content-kinds",
    "content",
    "rules",
    "world",
    "realm",
    "game-api",
    "shard",
    "game",
    "net",
    "persistence",
    "lobby",
    "control",
    "telemetry",
    "runtime",
];

/// "Allowed normal dependencies" of `docs/architecture/crate-graph.md`, row by row. `workspace-hack` is not a row
/// there (a paragraph covers it) and may depend on nothing internal.
pub const EDGES: &[(&str, Allowed)] = &[
    ("ids", Allowed::Only(&[])),
    ("proto", Allowed::Only(&[])),
    ("proto-derive", Allowed::Only(&[])),
    ("packets", Allowed::Only(&["proto", "proto-derive", "ids"])),
    ("effects", Allowed::Only(&["ids"])),
    ("content-kinds", Allowed::Only(&["ids", "effects"])),
    ("content", Allowed::Only(&["ids", "effects", "content-kinds"])),
    ("rules", Allowed::Only(&["ids", "effects", "content"])),
    ("world", Allowed::Only(&["ids", "proto", "content", "effects", "rules"])),
    ("realm", Allowed::Only(&["ids", "content"])),
    (
        "game-api",
        Allowed::Only(&[
            "ids", "proto", "content", "effects", "rules", "world", "packets", "realm",
        ]),
    ),
    (
        SYSTEMS,
        Allowed::Only(&["game-api", "rules", "effects", "content", "packets", "ids"]),
    ),
    (
        "shard",
        Allowed::Only(&["ids", "proto", "packets", "content", "world", "game-api", "realm"]),
    ),
    (GAME, Allowed::OnlyAndSystems(&["game-api"])),
    ("net", Allowed::Only(&["ids", "proto", "packets"])),
    ("persistence", Allowed::Only(&["ids", "content"])),
    (
        "lobby",
        Allowed::Only(&["ids", "proto", "packets", "net", "persistence", "content"]),
    ),
    ("control", Allowed::Only(&["ids", "content", "world", "game-api"])),
    ("telemetry", Allowed::Only(&[])),
    (
        "runtime",
        Allowed::Only(&[
            "ids",
            "proto",
            "packets",
            "content",
            "world",
            "realm",
            "game-api",
            "shard",
            "lobby",
            "net",
            "persistence",
            "control",
            "telemetry",
        ]),
    ),
    ("server", Allowed::Libraries),
    ("testkit", Allowed::Libraries),
    (
        "scenario",
        Allowed::Only(&[
            "testkit",
            "control",
            "runtime",
            "game",
            "game-api",
            "lobby",
            "persistence",
            "packets",
            "proto",
            "content",
            "ids",
        ]),
    ),
    (
        "tools/damage-lab",
        Allowed::Only(&["rules", "effects", "content", "ids"]),
    ),
    ("tools/importer", Allowed::Only(&["content", "effects", "ids", "proto"])),
    ("xtask", Allowed::Only(&[])),
];

/// Never a dependency of a system, of any kind (plan §5).
pub const SYSTEM_FORBIDDEN: &[&str] = &["net", "persistence", "tokio", "sqlx"];

/// Lint policy: crates that inherit the strict root `clippy.toml`, and crates with a relaxed one of their own.
pub const STRICT: &[&str] = &[
    "rules",
    "effects",
    "world",
    "realm",
    "game-api",
    SYSTEMS,
    "shard",
    GAME,
    "ids",
    "proto",
    "proto-derive",
    "packets",
];
pub const RELAXED: &[&str] = &[
    "net",
    "lobby",
    "persistence",
    "control",
    "runtime",
    "server",
    "telemetry",
    "testkit",
    "scenario",
    "content",
    "content-kinds",
    "tools/damage-lab",
    "tools/importer",
    HACK,
    "xtask",
];

/// External (non-workspace) crates a strict crate may use, any dependency kind; each entry comes from a decision.
/// `world -> smallvec`: the small lists of entities (plan §6; dependency table of `docs/plan/phase-2.md`).
pub const EXTERNAL_ALLOWED: &[(&str, &[&str])] = &[("world", &["smallvec"])];

/// The only crates with their own `[lints]` table: `[workspace.lints]` entry for entry, with `unsafe_code` at `deny`
/// instead of `forbid` (plan §5: no `unsafe` outside `proto` and low-level telemetry).
pub const OWN_LINTS: &[&str] = &["proto", "telemetry"];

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
        Some(Allowed::OnlyAndSystems(list)) => list.iter().copied().chain([SYSTEMS]).collect(),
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

/// Rules read from `cargo metadata`: edges, systems, external crates, `sqlx`, `publish` and the licence.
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
    errors.extend(check_game_lists_every_system(metadata));
    errors
}

/// `game` has a normal, non-optional, unconditional dependency on every system of the workspace: a system behind an
/// optional dependency or a `[target.'cfg(..)'.dependencies]` condition is missing from some builds.
fn check_game_lists_every_system(metadata: &Metadata) -> Vec<String> {
    let Some(game) = metadata.packages.iter().find(|p| p.name == GAME) else {
        return Vec::new(); // Only partial fixtures lack it; the real workspace always has it.
    };
    metadata
        .packages
        .iter()
        .filter(|p| key(&p.name) == Some(SYSTEMS))
        .filter(|system| {
            !game
                .dependencies
                .iter()
                .any(|d| d.name == system.name && d.kind.is_none() && !d.optional && d.target.is_none())
        })
        .map(|system| {
            format!(
                "`{GAME}` has no normal, non-optional dependency on `{}` for every target: `{GAME}` lists every \
                 system, or the system is in neither the server nor the simulator (docs/architecture/crate-graph.md)",
                system.name
            )
        })
        .collect()
}

/// `sqlx` and its sub-crates (`sqlx-core`, `sqlx-postgres`, ...).
fn is_sqlx(name: &str) -> bool {
    name == "sqlx" || name.starts_with("sqlx-")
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
    // `workspace-hack` only unifies the features of what members already use: `cargo hakari` puts `sqlx` there once
    // `persistence` uses it.
    if !internal && is_sqlx(dep) && key != DATABASE && key != HACK {
        return Some(format!(
            "{edge}: database queries and `sqlx` belong only in `{DATABASE}` (plan §5.1); go through its API"
        ));
    }
    if dep == HACK && HACK_EXCLUDED.contains(&key) {
        return Some(format!(
            "{edge}: `{key}` is excluded from the workspace-hack in .config/hakari.toml (`proto` is `no_std`, the \
             fuzz workspace builds the protocol crates without it, `xtask` runs before every build); run `cargo \
             hakari manage-deps`"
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

/// Rules read from the files: the root `[workspace.lints]` table, each member's `[lints]` table and the `clippy.toml`
/// files that apply to it.
pub fn check_files(metadata: &Metadata) -> Vec<String> {
    let root_manifest = metadata.workspace_root.join("Cargo.toml");
    let workspace = match std::fs::read_to_string(&root_manifest) {
        Ok(text) => workspace_lints(&text),
        Err(e) => return vec![format!("reading {}: {e}", root_manifest.display())],
    };
    let mut errors = check_workspace_lints(&workspace);
    let root_clippy = metadata.workspace_root.join("clippy.toml");
    match std::fs::read_to_string(&root_clippy) {
        Ok(text) => errors.extend(check_root_clippy(&text)),
        Err(e) => errors.push(format!(
            "the root clippy.toml is missing ({e}): it is the strict policy of the deterministic crates"
        )),
    }
    for package in &metadata.packages {
        let (name, key) = (&package.name, key(&package.name));
        let lints = match std::fs::read_to_string(&package.manifest_path) {
            Ok(text) => manifest_lints(&text),
            Err(e) => {
                errors.push(format!("`{name}`: reading {}: {e}", package.manifest_path.display()));
                continue;
            }
        };
        if key.is_some_and(|key| OWN_LINTS.contains(&key)) {
            errors.extend(check_own_lints(name, &lints, &workspace));
        } else if lints != Lints::Workspace {
            errors.push(format!(
                "`{name}` lacks `[lints] workspace = true` (found {lints:?}): only {OWN_LINTS:?} may relax \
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

/// Methods the root `clippy.toml` must keep in `disallowed-methods`: one or more for each kind of nondeterminism the
/// strict crates must not reach (docs/architecture/crate-graph.md, Lint policy). The file bans more; these are the
/// entries whose loss would let the wall clock, sleeping, global randomness, files or the network into a game crate.
pub const ESSENTIAL_METHODS: &[&str] = &[
    "std::time::Instant::now",
    "std::time::SystemTime::now",
    "std::thread::sleep",
    "rand::random",
    "rand::rng",
    "std::fs::File::open",
    "std::fs::File::create",
    "std::fs::read",
    "std::fs::read_to_string",
    "std::fs::write",
    "std::net::TcpStream::connect",
    "std::net::TcpListener::bind",
    "std::net::UdpSocket::bind",
];

/// Types the root `clippy.toml` must keep in `disallowed-types`: the randomly seeded hash containers.
pub const ESSENTIAL_TYPES: &[&str] = &[
    "std::collections::HashMap",
    "std::collections::HashSet",
    "std::hash::RandomState",
];

/// The root `clippy.toml` still bans every [`ESSENTIAL_METHODS`] and [`ESSENTIAL_TYPES`] entry. Comments and the
/// bodies of multiline strings are ignored, so a commented-out or emptied list fails; entries are read in both forms
/// clippy accepts (`"path"` and `{ path = "path", ... }`).
pub fn check_root_clippy(text: &str) -> Vec<String> {
    let text = strip_comments_and_multiline_strings(text);
    let mut errors = Vec::new();
    for (key, essential) in [
        ("disallowed-methods", ESSENTIAL_METHODS),
        ("disallowed-types", ESSENTIAL_TYPES),
    ] {
        let Some(banned) = banned_paths(&text, key) else {
            errors.push(format!(
                "the root clippy.toml has no `{key}` list: it is the strict policy of the deterministic crates \
                 (docs/architecture/crate-graph.md, Lint policy)"
            ));
            continue;
        };
        let missing: Vec<&str> = essential
            .iter()
            .copied()
            .filter(|path| !banned.iter().any(|b| b == path))
            .collect();
        if !missing.is_empty() {
            errors.push(format!(
                "the root clippy.toml no longer bans {} in `{key}`: the deterministic crates need these bans \
                 (docs/architecture/crate-graph.md, Lint policy)",
                missing.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ")
            ));
        }
    }
    errors
}

/// The paths in the top-level array `key = [...]` of a TOML text already stripped of comments; `None` when the key
/// is not set to an array before the first table header (clippy reads only top-level keys).
fn banned_paths(text: &str, key: &str) -> Option<Vec<String>> {
    let mut offset = 0;
    let mut start = None;
    for line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let trimmed = line.trim();
        // A table header (`[name]`, `[[name]]`); the lines of an array value start with a string, `{` or `]`.
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed[1..].starts_with(|c: char| c != ']') {
            break;
        }
        let rest = trimmed
            .strip_prefix(key)
            .or_else(|| trimmed.strip_prefix(&format!("\"{key}\"")))
            .or_else(|| trimmed.strip_prefix(&format!("'{key}'")));
        if let Some(value) = rest.and_then(|r| r.trim_start().strip_prefix('=')) {
            let indent = line.len() - line.trim_start().len();
            start = Some(line_start + indent + trimmed.len() - value.len());
            break;
        }
    }
    let array = text[start?..].trim_start().strip_prefix('[')?;

    let mut paths = Vec::new();
    let (mut brackets, mut braces) = (1usize, 0usize);
    let mut word = String::new();
    let mut key_of_value = String::new();
    let mut chars = array.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => {
                let mut string = String::new();
                while let Some(s) = chars.next() {
                    match s {
                        '\\' if c == '"' => string.extend(chars.next()),
                        s if s == c => break,
                        s => string.push(s),
                    }
                }
                if braces == 0 {
                    // A bare string in the array is a path.
                    if brackets == 1 {
                        paths.push(string);
                    }
                } else if key_of_value.is_empty() {
                    // Before its `=`: a quoted key (`"path" = ...`), read like a bare one.
                    word = string;
                } else {
                    // In an inline table, only the value of `path` is a path.
                    if key_of_value == "path" {
                        paths.push(string);
                    }
                    key_of_value.clear();
                }
            }
            '[' => brackets += 1,
            ']' => {
                brackets -= 1;
                if brackets == 0 {
                    return Some(paths);
                }
            }
            '{' => {
                braces += 1;
                word.clear();
                key_of_value.clear();
            }
            '}' => braces = braces.saturating_sub(1),
            '=' => key_of_value = std::mem::take(&mut word),
            ',' => {
                word.clear();
                key_of_value.clear();
            }
            c if c.is_ascii_alphanumeric() || c == '-' || c == '_' => word.push(c),
            _ => {}
        }
    }
    None // The array never closes: not valid TOML, so clippy would not read it either.
}

/// The root `[workspace.lints]` keeps `unsafe_code = "forbid"`: `deny` would let any crate `#[allow(unsafe_code)]`.
pub fn check_workspace_lints(workspace: &LintTable) -> Vec<String> {
    match workspace.get(UNSAFE_CODE).map(String::as_str) {
        Some("forbid") => Vec::new(),
        found => vec![format!(
            "the root `[workspace.lints]` must set `unsafe_code = \"forbid\"` (found {found:?}): only {OWN_LINTS:?} \
             relaxes it (plan §5)"
        )],
    }
}

/// `proto`'s own table equals `[workspace.lints]` except `rust.unsafe_code = "deny"`.
pub fn check_own_lints(name: &str, lints: &Lints, workspace: &LintTable) -> Option<String> {
    let Lints::Own(own) = lints else {
        return Some(format!(
            "`{name}` must keep its own `[lints]` table with `unsafe_code = \"deny\"` (found {lints:?})"
        ));
    };
    let mut expected = workspace.clone();
    expected.insert(UNSAFE_CODE.to_owned(), "deny".to_owned());
    let mut differences = Vec::new();
    for (lint, level) in &expected {
        match own.get(lint) {
            None => differences.push(format!("missing {lint} = {level:?}")),
            Some(found) if found != level => differences.push(format!("{lint} is {found:?}, expected {level:?}")),
            Some(_) => {}
        }
    }
    for (lint, level) in own {
        if !expected.contains_key(lint) {
            differences.push(format!("extra {lint} = {level:?}"));
        }
    }
    (!differences.is_empty()).then(|| {
        format!(
            "`{name}` must keep its own `[lints]` table equal to `[workspace.lints]` with only \
             `unsafe_code = \"deny\"` changed: {}",
            differences.join("; ")
        )
    })
}

/// The `clippy.toml` (or `.clippy.toml`) files from `dir` up to, not including, the workspace root.
pub fn clippy_files(dir: &Path, root: &Path) -> Vec<PathBuf> {
    dir.ancestors()
        .take_while(|d| *d != root && d.starts_with(root))
        .flat_map(|d| [d.join("clippy.toml"), d.join(".clippy.toml")])
        .filter(|f| f.is_file())
        .collect()
}

/// Lint levels by `group.lint` (for example `rust.unsafe_code` → `forbid`); values without quotes and spaces.
pub type LintTable = BTreeMap<String, String>;

const UNSAFE_CODE: &str = "rust.unsafe_code";

/// The lint setup of a member's manifest, read line by line (no TOML parser, D6).
#[derive(Debug, PartialEq, Eq)]
pub enum Lints {
    Workspace,
    Own(LintTable),
    Missing,
}

pub fn manifest_lints(manifest: &str) -> Lints {
    let table = lint_table(manifest, "lints");
    match (table.inherits, table.own) {
        (true, false) => Lints::Workspace,
        (_, true) => Lints::Own(table.entries),
        (false, false) => Lints::Missing,
    }
}

/// The `[workspace.lints]` table of the root manifest.
pub fn workspace_lints(manifest: &str) -> LintTable {
    lint_table(manifest, "workspace.lints").entries
}

struct ParsedLints {
    /// `workspace = true` under the prefix.
    inherits: bool,
    /// A `[<prefix>.<group>]` header or a lint entry exists.
    own: bool,
    entries: LintTable,
}

/// Every lint under `prefix` (`lints` or `workspace.lints`), in table, dotted-key and inline forms.
fn lint_table(manifest: &str, prefix: &str) -> ParsedLints {
    let mut parsed = ParsedLints {
        inherits: false,
        own: false,
        entries: LintTable::new(),
    };
    let mut section = String::new();
    for line in strip_comments_and_multiline_strings(manifest).lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            section = header.trim_end_matches(']').trim().to_owned();
            parsed.own |= section.strip_prefix(prefix).is_some_and(|r| r.starts_with('.'));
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
        let value = value.trim().replace(' ', "");
        let Some(rest) = key.strip_prefix(prefix) else {
            continue;
        };
        match rest {
            "" => parsed.inherits = value == "{workspace=true}",
            ".workspace" => parsed.inherits = value == "true",
            _ => {
                if let Some(lint) = rest.strip_prefix('.') {
                    parsed.own = true;
                    parsed.entries.insert(lint.to_owned(), lint_level(&value));
                }
            }
        }
    }
    parsed
}

/// The level of a lint value with spaces removed: `"forbid"`, `'forbid'` and `{level="forbid",priority=0}` all give
/// `forbid`; a non-zero priority is kept (`{level="warn",priority=1}` gives `warn (priority 1)`), so two tables that
/// differ only in priority still differ.
pub fn lint_level(value: &str) -> String {
    let unquote = |v: &str| v.trim_matches(|c| c == '"' || c == '\'').to_owned();
    let Some(table) = value.strip_prefix('{').and_then(|v| v.strip_suffix('}')) else {
        return unquote(value);
    };
    let field = |name: &str| table.split(',').find_map(|e| e.strip_prefix(name)).map(unquote);
    let level = field("level=").unwrap_or_default();
    match field("priority=") {
        Some(priority) if priority != "0" => format!("{level} (priority {priority})"),
        _ => level,
    }
}

/// The manifest without comments and with the body of every multiline string (`"""..."""` and `'''...'''`)
/// removed, so text inside them that looks like a table or a setting is never read as one. Single-line strings are
/// kept as they are: a `#` inside one is not a comment.
fn strip_comments_and_multiline_strings(manifest: &str) -> String {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Normal,
        Basic,
        Literal,
        MultiBasic,
        MultiLiteral,
        Comment,
    }
    let chars: Vec<char> = manifest.chars().collect();
    let triple = |i: usize, quote: char| chars.get(i..i + 3).is_some_and(|w| w.iter().all(|c| *c == quote));
    let mut out = String::with_capacity(manifest.len());
    let mut state = State::Normal;
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        match state {
            State::Normal | State::Basic | State::Literal if c == '\n' => {
                out.push(c);
                state = State::Normal; // An unterminated single-line string ends with its line.
            }
            State::Normal if c == '#' => state = State::Comment,
            State::Normal if c == '"' || c == '\'' => {
                let multi = triple(i, c);
                state = match (c, multi) {
                    ('"', true) => State::MultiBasic,
                    ('"', false) => State::Basic,
                    (_, true) => State::MultiLiteral,
                    (_, false) => State::Literal,
                };
                let len = if multi { 3 } else { 1 };
                out.extend(&chars[i..i + len]);
                i += len;
                continue;
            }
            State::Basic if c == '\\' => {
                out.extend(&chars[i..(i + 2).min(chars.len())]);
                i += 2;
                continue;
            }
            State::Basic if c == '"' => {
                out.push(c);
                state = State::Normal;
            }
            State::Literal if c == '\'' => {
                out.push(c);
                state = State::Normal;
            }
            State::MultiBasic if c == '\\' => {
                i += 2;
                continue;
            }
            State::MultiBasic | State::MultiLiteral => {
                let quote = if state == State::MultiBasic { '"' } else { '\'' };
                if triple(i, quote) {
                    // Up to two quotes right before the closing delimiter belong to the string.
                    let run = chars[i..].iter().take_while(|q| **q == quote).count().min(5);
                    out.extend([quote; 3]);
                    state = State::Normal;
                    i += run;
                    continue;
                }
            }
            State::Comment if c == '\n' => {
                out.push(c);
                state = State::Normal;
            }
            State::Comment => {}
            State::Normal | State::Basic | State::Literal => out.push(c),
        }
        i += 1;
    }
    out
}
