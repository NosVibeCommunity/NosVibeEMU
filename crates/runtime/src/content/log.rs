//! The change log (`docs/spec/content/reload.md` §8, decision D44): one JSON line per applied or refused change of
//! the content, appended to `[content] log`, and the last [`KEPT`] in memory for `content.status`.
//!
//! A line says when, who and from where (origin and caller), which version it made from which (or why it was
//! refused, with every problem), the digest, every file written or removed with the FNV-1a hash of its new bytes, the
//! folder's git commit, the diff's counts per part and the time of each stage.

use super::source::GitCommit;
use content::reload::ContentPart;
use content::{ChangeSet, Changes, ContentVersion, Diff, Origin, Problem};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// How many lines the log keeps in memory.
pub(crate) const KEPT: usize = 64;

/// The default `[content] log`, relative to the configuration file's folder.
pub const DEFAULT_LOG: &str = "content-changes.jsonl";

/// What became of a change.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Outcome<'a> {
    /// Committed as this version, with this digest.
    Applied {
        /// The new version.
        version: ContentVersion,
        /// Its digest.
        digest: u64,
    },
    /// Nothing changed: why, and the content's problems when it was the content that was refused.
    Refused {
        /// Why, in one line (`the content is refused`, `a shard is busy`, ...).
        reason: &'a str,
        /// The content's problems, every one; empty when the refusal was not the content's.
        problems: &'a [Problem],
    },
}

/// How long each stage of a change took; a stage not run is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stages {
    /// Reading the files (the rescan).
    pub read: Option<Duration>,
    /// Parsing the changed files.
    pub parse: Option<Duration>,
    /// Assembling and validating the tables.
    pub validate: Option<Duration>,
    /// Comparing the tables.
    pub diff: Option<Duration>,
    /// The dry run's impact on the shards.
    pub plan: Option<Duration>,
    /// From the commit sent to every shard settled.
    pub commit: Option<Duration>,
}

/// One change, as the log writes it. Borrowed from the pipeline's own values.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChangeRecord<'a> {
    /// When, in milliseconds since the Unix epoch.
    pub at_ms: u64,
    /// Where the change came from.
    pub origin: Origin,
    /// Who asked (`operator`, a player's name, `watcher`, `scenario`).
    pub caller: &'a str,
    /// The version current before it.
    pub previous: ContentVersion,
    /// What became of it.
    pub outcome: Outcome<'a>,
    /// The files written or removed.
    pub changes: &'a ChangeSet,
    /// The folder's git commit when it was read.
    pub commit: Option<&'a GitCommit>,
    /// What changed per part, when it got as far as the diff.
    pub diff: Option<&'a Diff>,
    /// How long each stage took.
    pub stages: Stages,
}

impl ChangeRecord<'_> {
    /// The record as one JSON object (its line in the file, without the line break).
    pub(crate) fn line(self) -> Value {
        let mut line = Map::new();
        line.insert("at_ms".into(), json!(self.at_ms));
        let (origin, to) = origin_name(self.origin);
        line.insert("origin".into(), json!(origin));
        if let Some(to) = to {
            line.insert("rollback_to".into(), json!(to));
        }
        line.insert("caller".into(), json!(self.caller));
        line.insert("previous".into(), json!(self.previous.get()));
        match self.outcome {
            Outcome::Applied { version, digest } => {
                line.insert("result".into(), json!("applied"));
                line.insert("version".into(), json!(version.get()));
                line.insert("digest".into(), json!(format!("{digest:016x}")));
            }
            Outcome::Refused { reason, problems } => {
                line.insert("result".into(), json!("refused"));
                line.insert("reason".into(), json!(reason));
                line.insert("problems".into(), problems_json(problems));
            }
        }
        line.insert(
            "commit".into(),
            self.commit.map_or(
                Value::Null,
                |commit| json!({ "commit": commit.commit, "ref": commit.reference }),
            ),
        );
        line.insert(
            "files".into(),
            self.changes
                .iter()
                .map(|(path, bytes)| match bytes {
                    Some(bytes) => json!({ "path": path, "fnv1a": format!("{:016x}", content::fnv1a(bytes)) }),
                    None => json!({ "path": path, "removed": true }),
                })
                .collect(),
        );
        line.insert("diff".into(), self.diff.map_or(Value::Null, diff_counts));
        let micros = |stage: Option<Duration>| stage.map(|time| u64::try_from(time.as_micros()).unwrap_or(u64::MAX));
        line.insert(
            "stages_us".into(),
            json!({
                "read": micros(self.stages.read),
                "parse": micros(self.stages.parse),
                "validate": micros(self.stages.validate),
                "diff": micros(self.stages.diff),
                "plan": micros(self.stages.plan),
                "commit": micros(self.stages.commit),
            }),
        );
        Value::Object(line)
    }
}

/// An origin's name in the log and the answers, with the version a rollback brings back.
pub(crate) fn origin_name(origin: Origin) -> (&'static str, Option<u64>) {
    match origin {
        Origin::Start => ("start", None),
        Origin::Apply => ("apply", None),
        Origin::Watch => ("watch", None),
        Origin::Rollback { to } => ("rollback", Some(to.get())),
        Origin::Scenario => ("scenario", None),
    }
}

/// The content's problems: each with its file, line, field and reason.
pub(crate) fn problems_json(problems: &[Problem]) -> Value {
    problems
        .iter()
        .map(|problem| {
            json!({
                "file": problem.location.file.display().to_string(),
                "line": problem.location.line,
                "field": problem.location.field,
                "reason": problem.reason.to_string(),
            })
        })
        .collect()
}

/// The diff's counts per part: added, removed and changed IDs (classes for the base speeds).
fn diff_counts(diff: &Diff) -> Value {
    fn counts<I>(changes: &Changes<I>) -> Value {
        json!({
            "added": changes.added().len(),
            "removed": changes.removed().len(),
            "changed": changes.changed().len(),
        })
    }
    let mut parts = Map::new();
    for part in ContentPart::ALL {
        let value = match part {
            ContentPart::MapGrid => counts(diff.map_grid()),
            ContentPart::MapAttributes => counts(diff.map_attributes()),
            ContentPart::Portals => counts(diff.portals()),
            ContentPart::WorldSettings => json!(diff.world_settings()),
            ContentPart::BaseSpeed => json!(diff.base_speed().len()),
        };
        parts.insert(part.name().replace(' ', "_"), value);
    }
    Value::Object(parts)
}

/// The change log: the file (opened at the first line, and again after a failed write) and the last lines.
#[derive(Debug)]
pub(crate) struct ChangeLog {
    path: Option<PathBuf>,
    state: Mutex<LogState>,
}

#[derive(Debug, Default)]
struct LogState {
    file: Option<File>,
    kept: VecDeque<Value>,
}

impl ChangeLog {
    /// A log appending to `path` (its folders are made when needed); none keeps the lines in memory only (tests).
    pub(crate) fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            state: Mutex::new(LogState::default()),
        }
    }

    /// Adds a change: kept in memory (the oldest of [`KEPT`] goes), and appended to the file as one line.
    ///
    /// # Errors
    ///
    /// The error of opening or writing the file: the line is still kept in memory, and the next change opens the
    /// file again.
    #[cfg(test)]
    pub(crate) fn record(&self, record: &ChangeRecord<'_>) -> io::Result<()> {
        self.append(record.line())
    }

    /// Adds a change's line ([`ChangeRecord::line`]), as [`ChangeLog::record`] does: blocking (it writes the file).
    ///
    /// # Errors
    ///
    /// As [`ChangeLog::record`].
    pub(crate) fn append(&self, line: Value) -> io::Result<()> {
        let mut text = line.to_string();
        text.push('\n');
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.kept.len() == KEPT {
            state.kept.pop_front();
        }
        state.kept.push_back(line);
        let Some(path) = &self.path else {
            return Ok(());
        };
        let written = match &mut state.file {
            Some(file) => file.write_all(text.as_bytes()),
            None => open(path).and_then(|mut file| {
                file.write_all(text.as_bytes())?;
                state.file = Some(file);
                Ok(())
            }),
        };
        if let Err(error) = &written {
            tracing::error!(path = %path.display(), %error, "the content change log could not be written");
            state.file = None;
        }
        written
    }

    /// The last changes, oldest first.
    pub(crate) fn recent(&self) -> Vec<Value> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.kept.iter().cloned().collect()
    }
}

/// Opens the log to append, making its folder.
fn open(path: &Path) -> io::Result<File> {
    if let Some(folder) = path.parent()
        && !folder.as_os_str().is_empty()
    {
        fs::create_dir_all(folder)?;
    }
    File::options().create(true).append(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::{Location, Reason};

    fn changes() -> ChangeSet {
        let mut changes = ChangeSet::new();
        changes.write("maps/a.toml", &b"[[map]]\n"[..]).remove("portals/p.toml");
        changes
    }

    #[test]
    fn an_applied_change_is_one_line_with_its_files_diff_and_stages() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
        let current = content::load(&root).unwrap();
        let mut edit = ChangeSet::new();
        let world = String::from_utf8(current.source().file("world.toml").unwrap().to_vec()).unwrap();
        edit.write(
            "world.toml",
            world.replace("cooldown_ms = ", "cooldown_ms = 1").into_bytes(),
        );
        let prepared = content::prepare(&current, edit).unwrap();
        let commit = GitCommit {
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            reference: Some("refs/heads/dev".into()),
        };
        let record = ChangeRecord {
            at_ms: 1_700_000_000_000,
            origin: Origin::Rollback {
                to: ContentVersion::new(1),
            },
            caller: "operator",
            previous: current.version(),
            outcome: Outcome::Applied {
                version: prepared.content().version(),
                digest: 0xab,
            },
            changes: prepared.changes(),
            commit: Some(&commit),
            diff: Some(prepared.diff()),
            stages: Stages {
                parse: Some(Duration::from_micros(12)),
                ..Stages::default()
            },
        };
        let line = record.line();
        let hash = format!(
            "{:016x}",
            content::fnv1a(prepared.changes().get("world.toml").flatten().unwrap())
        );
        assert_eq!(
            line,
            json!({
                "at_ms": 1_700_000_000_000_u64,
                "origin": "rollback",
                "rollback_to": 1,
                "caller": "operator",
                "previous": 1,
                "result": "applied",
                "version": 2,
                "digest": "00000000000000ab",
                "commit": { "commit": "0123456789abcdef0123456789abcdef01234567", "ref": "refs/heads/dev" },
                "files": [{ "path": "world.toml", "fnv1a": hash }],
                "diff": {
                    "map_grid": { "added": 0, "removed": 0, "changed": 0 },
                    "map_attributes": { "added": 0, "removed": 0, "changed": 0 },
                    "portals": { "added": 0, "removed": 0, "changed": 0 },
                    "world_settings": true,
                    "base_speed": 0,
                },
                "stages_us": { "read": null, "parse": 12, "validate": null, "diff": null, "plan": null, "commit": null },
            })
        );
    }

    #[test]
    fn a_refused_change_lists_every_problem() {
        let changes = changes();
        let problems = [
            Problem::new(Location::line("maps/a.toml", Some(1)).field("id"), Reason::MissingWorld),
            Problem::new(Location::file("portals/p.toml"), Reason::UnexpectedFile),
        ];
        let record = ChangeRecord {
            at_ms: 5,
            origin: Origin::Watch,
            caller: "watcher",
            previous: ContentVersion::new(3),
            outcome: Outcome::Refused {
                reason: "the content is refused",
                problems: &problems,
            },
            changes: &changes,
            commit: None,
            diff: None,
            stages: Stages::default(),
        };
        let line = record.line();
        assert_eq!(line["result"], "refused");
        assert_eq!(line["origin"], "watch");
        assert!(line.get("version").is_none() && line.get("rollback_to").is_none());
        assert_eq!(line["commit"], Value::Null);
        assert_eq!(line["diff"], Value::Null);
        assert_eq!(
            line["problems"],
            json!([
                { "file": "maps/a.toml", "line": 1, "field": "id", "reason": Reason::MissingWorld.to_string() },
                { "file": "portals/p.toml", "line": null, "field": null, "reason": Reason::UnexpectedFile.to_string() },
            ])
        );
        assert_eq!(
            line["files"],
            json!([
                { "path": "maps/a.toml", "fnv1a": format!("{:016x}", content::fnv1a(b"[[map]]\n")) },
                { "path": "portals/p.toml", "removed": true },
            ])
        );
    }

    fn refused<'a>(changes: &'a ChangeSet, at_ms: u64) -> ChangeRecord<'a> {
        ChangeRecord {
            at_ms,
            origin: Origin::Apply,
            caller: "operator",
            previous: ContentVersion::FIRST,
            outcome: Outcome::Refused {
                reason: "a shard is busy",
                problems: &[],
            },
            changes,
            commit: None,
            diff: None,
            stages: Stages::default(),
        }
    }

    #[test]
    fn the_log_appends_lines_and_keeps_the_last_64() {
        let dir = std::env::temp_dir().join(format!("nosvibe-change-log-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("logs/content.jsonl");
        let changes = changes();
        let log = ChangeLog::new(Some(path.clone()));
        for at in 0..70 {
            log.record(&refused(&changes, at)).unwrap();
        }
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(lines.len(), 70);
        assert_eq!(lines[69]["at_ms"], 69);
        let recent = log.recent();
        assert_eq!(recent.len(), KEPT);
        assert_eq!(
            (recent[0]["at_ms"].as_u64(), recent[63]["at_ms"].as_u64()),
            (Some(6), Some(69))
        );
        // A second log on the same file appends.
        ChangeLog::new(Some(path.clone()))
            .record(&refused(&changes, 70))
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 71);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_log_that_cannot_be_written_keeps_the_line_and_tries_again() {
        let dir = std::env::temp_dir().join(format!("nosvibe-change-log-fail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // The log's folder is a file: it cannot be made.
        fs::write(dir.join("blocked"), "").unwrap();
        let path = dir.join("blocked/content.jsonl");
        let changes = changes();
        let log = ChangeLog::new(Some(path.clone()));
        assert!(log.record(&refused(&changes, 1)).is_err());
        assert_eq!(log.recent().len(), 1);
        fs::remove_file(dir.join("blocked")).unwrap();
        log.record(&refused(&changes, 2)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
