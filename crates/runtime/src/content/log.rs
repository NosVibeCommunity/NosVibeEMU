//! The change log (`docs/spec/content/reload.md` §8, decision D44): one JSON line per applied or refused change of
//! the content, appended to `[content] log`, and the last [`KEPT`] in memory for `content.status`.
//!
//! A line says when, who and from where (origin and caller), which version it made from which (or why it was
//! refused, with every problem), the digest, every file written or removed with the FNV-1a hash of its new bytes, the
//! folder's git commit, the diff's counts per part and the time of each stage.
//!
//! A line is kept in memory at once; the file is written by a thread of its own, in order, through a bounded queue,
//! so a slow or stalled disk never holds a reload, a report or `content.status`. A line the full queue cannot take is
//! dropped from the file (counted, and said in `content.status`); a write that fails half-way is cut back, so the
//! next line starts on a line of its own.

use super::source::GitCommit;
use content::reload::ContentPart;
use content::{ChangeSet, Changes, ContentVersion, Diff, Origin, Problem};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How many lines the log keeps in memory.
pub const KEPT: usize = 64;

/// The default `[content] log`, relative to the configuration file's folder.
pub const DEFAULT_LOG: &str = "content-changes.jsonl";

/// How many lines wait for the file at most; beyond, a line is dropped from the file (still kept in memory).
const QUEUE: usize = 64;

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
pub fn origin_name(origin: Origin) -> (&'static str, Option<u64>) {
    match origin {
        Origin::Start => ("start", None),
        Origin::Apply => ("apply", None),
        Origin::Watch => ("watch", None),
        Origin::Rollback { to } => ("rollback", Some(to.get())),
        Origin::Scenario => ("scenario", None),
    }
}

/// The content's problems: each with its file, line, field and reason.
pub fn problems_json(problems: &[Problem]) -> Value {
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

/// The diff's counts per part: added, removed and changed IDs (classes for the base speeds), with what a part holds
/// beside its IDs: the shell draw tables (`draws`), the carving steps and side limits (`levels`) and the BCard
/// templates (`templates`, counted as the texts are).
fn diff_counts(diff: &Diff) -> Value {
    fn with(mut counts: Value, key: &str, value: Value) -> Value {
        if let Value::Object(map) = &mut counts {
            map.insert(key.into(), value);
        }
        counts
    }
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
            ContentPart::BaseSpeed => diff.base_speed().iter().map(|class| format!("{class:?}")).collect(),
            ContentPart::ItemStats => counts(diff.item_stats()),
            ContentPart::ItemAttributes => counts(diff.item_attributes()),
            ContentPart::Cards => counts(diff.cards()),
            ContentPart::Skills => counts(diff.skills()),
            ContentPart::Monsters => counts(diff.monsters()),
            ContentPart::Shells => with(counts(diff.shells()), "draws", json!(diff.shell_draws())),
            ContentPart::Runes => with(counts(diff.runes()), "levels", json!(diff.rune_levels())),
            ContentPart::Cellons => counts(diff.cellons()),
            ContentPart::Tattoos => counts(diff.tattoos()),
            ContentPart::BaseStats => diff.base_stats().iter().map(|class| format!("{class:?}")).collect(),
            ContentPart::Formula => json!(diff.formula()),
            ContentPart::Texts => with(counts(diff.texts()), "templates", counts(diff.templates())),
            ContentPart::Spawns => counts(diff.spawns()),
            ContentPart::Drops => with(counts(diff.drops()), "map_drops", counts(diff.map_drops())),
            ContentPart::Progression => json!(diff.progression()),
            ContentPart::SpecialistRules => json!(diff.specialists()),
            ContentPart::CompanionRules => json!(diff.companions()),
            ContentPart::Dialogs => with(counts(diff.dialogs()), "signs", counts(diff.signs())),
            ContentPart::Shops => counts(diff.shops()),
            ContentPart::Recipes => counts(diff.recipes()),
            ContentPart::UpgradeRules => json!(diff.upgrade_rules()),
            ContentPart::SocialRules => json!(diff.social_rules()),
            ContentPart::FamilyRules => json!(diff.family_rules()),
            ContentPart::BazaarRules => json!(diff.bazaar_rules()),
        };
        parts.insert(part.name().replace(' ', "_"), value);
    }
    Value::Object(parts)
}

/// The change log: the last lines in memory, and the file's writer (started at the first line).
#[derive(Debug)]
pub(crate) struct ChangeLog {
    path: Option<PathBuf>,
    kept: Mutex<VecDeque<Value>>,
    writer: Mutex<Option<SyncSender<ToWrite>>>,
    counts: Arc<Counts>,
}

/// What became of the lines sent to the file.
#[derive(Debug, Default)]
struct Counts {
    /// Lines the full queue could not take.
    dropped: AtomicU64,
    /// Lines whose write failed.
    failed: AtomicU64,
}

/// What the writer thread is sent.
#[derive(Debug)]
enum ToWrite {
    /// A line, with its line break.
    Line(String),
    /// Answer once every line before it was written (or failed).
    Flush(mpsc::Sender<()>),
}

impl ChangeLog {
    /// A log appending to `path` (its folders are made when needed); none keeps the lines in memory only (tests).
    pub(crate) fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            kept: Mutex::new(VecDeque::new()),
            writer: Mutex::new(None),
            counts: Arc::new(Counts::default()),
        }
    }

    /// Adds a change: kept in memory (the oldest of [`KEPT`] goes), and queued for the file as one line.
    #[cfg(test)]
    pub(crate) fn record(&self, record: &ChangeRecord<'_>) {
        self.append(record.line());
    }

    /// Adds a change's line ([`ChangeRecord::line`]), as [`ChangeLog::record`] does. Never waits on the disk: the
    /// file's writer gets it through its queue, or, the queue full, the line is dropped from the file and counted.
    pub(crate) fn append(&self, line: Value) {
        let text = self.path.is_some().then(|| {
            let mut text = line.to_string();
            text.push('\n');
            text
        });
        {
            let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
            if kept.len() == KEPT {
                kept.pop_front();
            }
            kept.push_back(line);
        }
        let (Some(path), Some(text)) = (&self.path, text) else {
            return;
        };
        let mut writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let sender = writer.get_or_insert_with(|| start_writer(path.clone(), Arc::clone(&self.counts)));
        match sender.try_send(ToWrite::Line(text)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.counts.dropped.fetch_add(1, Ordering::Relaxed);
                tracing::error!(path = %path.display(), "the content change log's queue is full: a line was dropped from the file");
            }
            Err(TrySendError::Disconnected(_)) => {
                // The writer ended (it panicked): start another for the next line.
                self.counts.failed.fetch_add(1, Ordering::Relaxed);
                *writer = None;
            }
        }
    }

    /// The last changes, oldest first.
    pub(crate) fn recent(&self) -> Vec<Value> {
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }

    /// How many lines were dropped from the file (the queue was full), and how many could not be written.
    pub(crate) fn unwritten(&self) -> (u64, u64) {
        (
            self.counts.dropped.load(Ordering::Relaxed),
            self.counts.failed.load(Ordering::Relaxed),
        )
    }

    /// Waits until the lines queued so far are written (or failed), at most `wait`; whether they were. Blocking.
    pub(crate) fn flush(&self, wait: Duration) -> bool {
        let Some(sender) = self.writer.lock().unwrap_or_else(PoisonError::into_inner).clone() else {
            return true;
        };
        let (done, written) = mpsc::channel();
        let sent = std::time::Instant::now();
        // The queue may be full: wait for room within the same time.
        let mut flush = ToWrite::Flush(done);
        loop {
            match sender.try_send(flush) {
                Ok(()) => break,
                Err(TrySendError::Full(back)) if sent.elapsed() < wait => {
                    flush = back;
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(_) => return false,
            }
        }
        written.recv_timeout(wait.saturating_sub(sent.elapsed())).is_ok()
    }
}

/// Starts the thread that appends the lines to `path`, in order.
fn start_writer(path: PathBuf, counts: Arc<Counts>) -> SyncSender<ToWrite> {
    let (sender, lines) = mpsc::sync_channel(QUEUE);
    let spawned = std::thread::Builder::new().name("content-log".into()).spawn(move || {
        let mut file = LogFile::new(path);
        for message in lines {
            match message {
                ToWrite::Line(text) => {
                    if file.write_line(text.as_bytes()).is_err() {
                        counts.failed.fetch_add(1, Ordering::Relaxed);
                    }
                }
                ToWrite::Flush(done) => {
                    let _ = done.send(());
                }
            }
        }
    });
    if let Err(error) = spawned {
        // The sender's receiver is gone with the closure: the next line sees it and tries again.
        tracing::error!(%error, "the content change log's writer could not start");
    }
    sender
}

/// What the writer needs of its file: a test's stand-in fails half-way.
trait Sink {
    /// Its length.
    fn len(&mut self) -> io::Result<u64>;
    /// Whether it is empty or ends with a line break.
    fn ends_a_line(&mut self) -> io::Result<bool>;
    /// Appends `bytes`.
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Cuts it back to `len`.
    fn cut(&mut self, len: u64) -> io::Result<()>;
}

impl Sink for File {
    fn len(&mut self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }

    fn ends_a_line(&mut self) -> io::Result<bool> {
        let len = Sink::len(self)?;
        if len == 0 {
            return Ok(true);
        }
        self.seek(SeekFrom::Start(len - 1))?;
        let mut last = [0];
        self.read_exact(&mut last)?;
        Ok(last[0] == b'\n')
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.write_all(bytes)
    }

    fn cut(&mut self, len: u64) -> io::Result<()> {
        self.set_len(len)
    }
}

/// How the writer opens its file (a test's stand-in gives its own).
type Open<S> = Box<dyn FnMut(&Path) -> io::Result<S> + Send>;

/// The writer's file, opened by its path for every line (a line is written per reload, rarely): a rotated, replaced,
/// removed or remounted file is never written through an old handle.
struct LogFile<S = File> {
    path: PathBuf,
    open: Open<S>,
}

impl LogFile {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            open: Box::new(open),
        }
    }
}

impl<S: Sink> LogFile<S> {
    /// Appends one line (`text` ends with its line break). A file that does not end a line (a write that failed
    /// half-way and could not be cut back, a crash) gets a line break first, so the line stays a line of its own.
    fn write_line(&mut self, text: &[u8]) -> io::Result<()> {
        let written = self.try_write(text);
        if let Err(error) = &written {
            tracing::error!(path = %self.path.display(), %error, "the content change log could not be written");
        }
        written
    }

    fn try_write(&mut self, text: &[u8]) -> io::Result<()> {
        let mut file = (self.open)(&self.path)?;
        if !file.ends_a_line()? {
            file.append(b"\n")?;
        }
        let before = file.len()?;
        if let Err(error) = file.append(text) {
            // Cut the part written back; if that fails too, the next line starts with a line break (it looks at the
            // file's last byte when it opens it).
            let _ = file.cut(before);
            return Err(error);
        }
        Ok(())
    }
}

/// Opens the log to append (and read its last byte), making its folder.
fn open(path: &Path) -> io::Result<File> {
    if let Some(folder) = path.parent()
        && !folder.as_os_str().is_empty()
    {
        fs::create_dir_all(folder)?;
    }
    File::options().create(true).append(true).read(true).open(path)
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
        // Apart: one more nesting level inside the line's `json!` passes the macro's recursion limit.
        let dialogs = json!({
            "added": 0, "removed": 0, "changed": 0,
            "signs": { "added": 0, "removed": 0, "changed": 0 },
        });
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
                    "base_speed": [],
                    "item_stats": { "added": 0, "removed": 0, "changed": 0 },
                    "item_attributes": { "added": 0, "removed": 0, "changed": 0 },
                    "cards": { "added": 0, "removed": 0, "changed": 0 },
                    "skills": { "added": 0, "removed": 0, "changed": 0 },
                    "monsters": { "added": 0, "removed": 0, "changed": 0 },
                    "shells": { "added": 0, "removed": 0, "changed": 0, "draws": false },
                    "runes": { "added": 0, "removed": 0, "changed": 0, "levels": false },
                    "cellons": { "added": 0, "removed": 0, "changed": 0 },
                    "tattoos": { "added": 0, "removed": 0, "changed": 0 },
                    "base_stats": [],
                    "formula": false,
                    "texts": {
                        "added": 0, "removed": 0, "changed": 0,
                        "templates": { "added": 0, "removed": 0, "changed": 0 },
                    },
                    "spawns": { "added": 0, "removed": 0, "changed": 0 },
                    "drops": {
                        "added": 0, "removed": 0, "changed": 0,
                        "map_drops": { "added": 0, "removed": 0, "changed": 0 },
                    },
                    "progression": false,
                    "specialist_rules": false,
                    "companion_rules": false,
                    "dialogs": dialogs,
                    "shops": { "added": 0, "removed": 0, "changed": 0 },
                    "recipes": { "added": 0, "removed": 0, "changed": 0 },
                    "upgrade_rules": false,
                    "social_rules": false,
                    "family_rules": false,
                    "bazaar_rules": false,
                },
                "stages_us": { "read": null, "parse": 12, "validate": null, "diff": null, "plan": null, "commit": null },
            })
        );
    }

    /// A change of only the shell draws, the carving steps or a BCard template shows in the diff's counts (council
    /// P4A): each part's line says what changed beside its IDs.
    #[test]
    fn draws_levels_and_templates_show_in_the_counts() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
        let current = content::load(&root).unwrap();
        let edited = |path: &str, from: &str, to: &str| {
            let text = String::from_utf8(current.source().file(path).unwrap().to_vec()).unwrap();
            assert!(text.contains(from), "{path}: {from}");
            let mut edit = ChangeSet::new();
            edit.write(path, text.replacen(from, to, 1).into_bytes());
            let prepared = content::prepare(&current, edit).unwrap();
            diff_counts(prepared.diff())
        };
        let draws = edited("upgrades/shells.toml", "weights = [3, 1]", "weights = [2, 1]");
        assert_eq!(draws["shells"]["draws"], true);
        let levels = edited("upgrades/runes.toml", "lines = 2, powers = 1", "lines = 3, powers = 1");
        assert_eq!(levels["runes"]["levels"], true);
        let template = edited("bcards.toml", "format = 4", "format = 5");
        assert_eq!(template["texts"]["templates"]["changed"], 1);
        // A sign-only edit (PR #18 rider): the dialogs' counts say which signs.
        let sign = edited("dialogs.toml", "services = [15, 16]", "services = [15]");
        assert_eq!(sign["dialogs"]["signs"]["changed"], 1);
        assert_eq!(sign["dialogs"]["changed"], 0);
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
            log.record(&refused(&changes, at));
            // The queue holds 64: wait for the file now and then.
            if at % 32 == 31 {
                assert!(log.flush(Duration::from_secs(10)));
            }
        }
        assert!(log.flush(Duration::from_secs(10)));
        assert_eq!(log.unwritten(), (0, 0));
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
        let second = ChangeLog::new(Some(path.clone()));
        second.record(&refused(&changes, 70));
        assert!(second.flush(Duration::from_secs(10)));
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
        log.record(&refused(&changes, 1));
        assert!(log.flush(Duration::from_secs(10)));
        assert_eq!(log.unwritten(), (0, 1));
        assert_eq!(log.recent().len(), 1);
        fs::remove_file(dir.join("blocked")).unwrap();
        log.record(&refused(&changes, 2));
        assert!(log.flush(Duration::from_secs(10)));
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A file's bytes: its next write may write a few bytes, then fail; its cut may fail too.
    #[derive(Default)]
    struct Disk {
        bytes: Vec<u8>,
        fail_after: Option<usize>,
        cut_fails: bool,
    }

    type Shared = Arc<Mutex<Disk>>;

    /// A handle on a [`Disk`].
    struct Flaky {
        disk: Shared,
    }

    impl Flaky {
        fn disk(&self) -> io::Result<std::sync::MutexGuard<'_, Disk>> {
            Ok(self.disk.lock().unwrap())
        }
    }

    impl Sink for Flaky {
        fn len(&mut self) -> io::Result<u64> {
            Ok(self.disk()?.bytes.len() as u64)
        }

        fn ends_a_line(&mut self) -> io::Result<bool> {
            Ok(self.disk()?.bytes.last().is_none_or(|&last| last == b'\n'))
        }

        fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
            let mut disk = self.disk()?;
            match disk.fail_after.take() {
                Some(after) => {
                    disk.bytes.extend_from_slice(&bytes[..after.min(bytes.len())]);
                    Err(io::Error::other("the disk is full"))
                }
                None => {
                    disk.bytes.extend_from_slice(bytes);
                    Ok(())
                }
            }
        }

        fn cut(&mut self, len: u64) -> io::Result<()> {
            let mut disk = self.disk()?;
            if disk.cut_fails {
                return Err(io::Error::other("cannot cut"));
            }
            disk.bytes.truncate(usize::try_from(len).unwrap());
            Ok(())
        }
    }

    /// A log whose path names the disk `path` holds (another can be put there: a replaced file).
    fn flaky(path: &Arc<Mutex<Shared>>) -> LogFile<Flaky> {
        let path = Arc::clone(path);
        LogFile {
            path: PathBuf::from("flaky.jsonl"),
            open: Box::new(move |_| {
                Ok(Flaky {
                    disk: Arc::clone(&path.lock().unwrap()),
                })
            }),
        }
    }

    fn disk(start: &[u8], cut_fails: bool) -> Arc<Mutex<Shared>> {
        Arc::new(Mutex::new(Arc::new(Mutex::new(Disk {
            bytes: start.to_vec(),
            fail_after: None,
            cut_fails,
        }))))
    }

    fn bytes(path: &Arc<Mutex<Shared>>) -> Vec<u8> {
        path.lock().unwrap().lock().unwrap().bytes.clone()
    }

    /// A write that fails half-way is cut back; when it cannot be, the next line starts with a line break. A file
    /// left without one (a crash) gets one before the first line.
    #[test]
    fn a_write_that_fails_half_way_leaves_no_partial_line() {
        let path = disk(b"{\"a\":1}\n", false);
        let mut log = flaky(&path);
        path.lock().unwrap().lock().unwrap().fail_after = Some(4);
        assert!(log.write_line(b"{\"b\":2}\n").is_err());
        log.write_line(b"{\"c\":3}\n").unwrap();
        assert_eq!(bytes(&path), b"{\"a\":1}\n{\"c\":3}\n");

        let path = disk(b"", true);
        let mut log = flaky(&path);
        path.lock().unwrap().lock().unwrap().fail_after = Some(4);
        assert!(log.write_line(b"{\"b\":2}\n").is_err());
        log.write_line(b"{\"c\":3}\n").unwrap();
        assert_eq!(bytes(&path), b"{\"b\"\n{\"c\":3}\n");

        let path = disk(b"{\"cut", false);
        let mut log = flaky(&path);
        log.write_line(b"{\"c\":3}\n").unwrap();
        assert_eq!(bytes(&path), b"{\"cut\n{\"c\":3}\n");
    }

    /// Council P3B r2 (W7) and the review of PR #10: every line opens the path, so a file replaced under the log (a
    /// rotation, a remount) gets the lines from then on, whether or not a write failed; the old file gets none.
    #[test]
    fn a_file_replaced_between_two_lines_gets_the_second() {
        let path = disk(b"", false);
        let mut log = flaky(&path);
        log.write_line(b"{\"a\":1}\n").unwrap();
        let first = Arc::clone(&path.lock().unwrap());
        // The path now names another file (that does not end a line).
        *path.lock().unwrap() = Arc::new(Mutex::new(Disk {
            bytes: b"{\"rotated".to_vec(),
            ..Disk::default()
        }));
        log.write_line(b"{\"b\":2}\n").unwrap();
        assert_eq!(first.lock().unwrap().bytes, b"{\"a\":1}\n");
        assert_eq!(bytes(&path), b"{\"rotated\n{\"b\":2}\n");
    }

    /// A real file renamed away between two lines: the second line lands in a new file at the path.
    #[test]
    fn a_renamed_log_file_is_not_written_again() {
        let dir = std::env::temp_dir().join(format!("nosvibe-change-log-rotate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("changes.jsonl");
        let mut log = LogFile::new(path.clone());
        log.write_line(b"{\"a\":1}\n").unwrap();
        fs::rename(&path, dir.join("changes.jsonl.1")).unwrap();
        log.write_line(b"{\"b\":2}\n").unwrap();
        assert_eq!(fs::read(dir.join("changes.jsonl.1")).unwrap(), b"{\"a\":1}\n");
        assert_eq!(fs::read(&path).unwrap(), b"{\"b\":2}\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The queue holds [`QUEUE`] lines: beyond, a line is dropped from the file and counted, never waited for.
    #[test]
    fn a_full_queue_drops_lines_from_the_file_and_counts_them() {
        let dir = std::env::temp_dir().join(format!("nosvibe-change-log-full-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let log = ChangeLog::new(Some(dir.join("content.jsonl")));
        // A writer that never takes a line: the queue fills.
        let (sender, stalled) = mpsc::sync_channel(QUEUE);
        *log.writer.lock().unwrap() = Some(sender);
        let changes = changes();
        let started = std::time::Instant::now();
        for at in 0..(QUEUE as u64 + 3) {
            log.record(&refused(&changes, at));
        }
        assert!(started.elapsed() < Duration::from_secs(1), "never waits on the file");
        assert_eq!(log.unwritten(), (3, 0));
        assert_eq!(log.recent().len(), KEPT);
        drop(stalled);
        let _ = fs::remove_dir_all(&dir);
    }
}
