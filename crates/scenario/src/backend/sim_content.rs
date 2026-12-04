//! The content commands in the simulator (`content.status`, `content.plan`, `content.apply`, `content.rollback`,
//! `content.check`, `content.overlay`; `docs/spec/toolkit/scenarios.md` §2): the host's content service as a script
//! sees it, over the same `content::Versions` store and `Simulator::commit_content`, answered with the host's own JSON
//! builders (`runtime::content_answers`), so a script reads one shape in both modes.
//!
//! The simulator has no folder: an apply lays the overlay over the files the world started with, as a server without
//! a folder does (`docs/spec/content/reload.md` §6). Every answer is deterministic: no `timings_us`, the simulator's
//! time for `at_ms`, no change log.

use crate::error::Error;
use content::{ChangeSet, Content, ContentVersion, Origin, PlanId, Prepared, RollbackError, Versions};
use game_api::Registry;
use ids::{CharacterId, MapId};
use runtime::content_answers as answers;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use testkit::sim::{SimError, Simulator};

/// Who asks, in every answer: the script's commands run as the operator, as MCP calls do live.
const CALLER: &str = "operator";

/// The content commands the simulator answers, with their usage.
const COMMANDS: &[(&str, &str)] = &[
    ("content.status", "content.status"),
    ("content.plan", "content.plan [full=yes]"),
    ("content.apply", "content.apply [plan=<id>] [full=yes]"),
    ("content.rollback", "content.rollback <version>"),
    ("content.check", "content.check"),
    (
        "content.overlay",
        "content.overlay [clear=yes] [files=<JSON object: path → text or null>]",
    ),
];

/// The dotted name of a content command, from its name, alias (`reload`) or MCP tool name (`content_apply`).
#[must_use]
pub fn content_command(name: &str) -> Option<&'static str> {
    let name = match name {
        "reload" => "content.apply",
        other => other,
    };
    COMMANDS
        .iter()
        .find(|(dotted, _)| *dotted == name || dotted.replace('.', "_") == name)
        .map(|(dotted, _)| *dotted)
}

/// What a reload works from.
#[derive(Clone, Copy, Debug)]
enum Wanted {
    /// The start's files with the overlay on top.
    Files,
    /// The staged dry run.
    Staged(PlanId),
    /// An earlier version.
    Rollback(ContentVersion),
}

/// The content a script's simulated world keeps: its versions (the overlay and the staged plan among them), the files
/// it started with, and the folder they came from, if any.
#[derive(Debug)]
pub struct SimContent {
    versions: Versions,
    start_files: ChangeSet,
    /// The content folder: an apply reads it again as the host's rescan does (the grids the maps with the overlay on
    /// top draw on); without one, an apply lays the overlay over the files the world started with.
    folder: Option<PathBuf>,
}

/// What a content command needs of the world besides the versions.
pub struct World<'a> {
    /// The simulator.
    pub sim: &'a mut Simulator,
    /// Its systems.
    pub registry: &'a Registry,
    /// Every character the script made, for the saved references of a removed map.
    pub characters: &'a [CharacterId],
}

impl SimContent {
    /// The content of a world that starts on `first` (read from `folder`, if given), keeping
    /// [`Versions::DEFAULT_RETAIN`] versions as a server does by default.
    #[must_use]
    pub fn new(first: &Arc<Content>, folder: Option<PathBuf>) -> Self {
        let mut start_files = ChangeSet::new();
        for (path, bytes) in first.source().files() {
            start_files.write(path, Arc::clone(bytes));
        }
        Self {
            versions: Versions::new(Arc::clone(first), Origin::Start, 0, Versions::DEFAULT_RETAIN),
            start_files,
            folder,
        }
    }

    /// The version the world runs.
    #[must_use]
    pub fn current(&self) -> &Arc<Content> {
        self.versions.current()
    }

    /// Runs the content command `dotted` ([`content_command`]) with its JSON arguments.
    ///
    /// # Errors
    /// [`Error::Command`] with the command's usage when the arguments do not read.
    pub fn command(
        &mut self,
        dotted: &'static str,
        args: &Map<String, Value>,
        world: World<'_>,
    ) -> Result<Value, Error> {
        let usage = COMMANDS
            .iter()
            .find(|(name, _)| *name == dotted)
            .map_or(dotted, |(_, usage)| usage);
        let bad = || Error::Command {
            name: dotted.to_owned(),
            message: format!("usage: {usage}"),
        };
        let allowed: &[&str] = match dotted {
            "content.plan" => &["full"],
            "content.apply" => &["plan", "full"],
            "content.rollback" => &["version"],
            "content.overlay" => &["clear", "drop_plan", "files"],
            _ => &[],
        };
        if args.keys().any(|key| !allowed.contains(&key.as_str())) {
            return Err(bad());
        }
        // `full` reads every file of a folder: the simulator has none, so it changes nothing here.
        if let Some(full) = args.get("full")
            && !matches!(full.as_str(), Some("yes" | "no"))
        {
            return Err(bad());
        }
        match dotted {
            "content.status" => Ok(self.status(world.sim)),
            "content.check" => Ok(self.check(world.sim)),
            "content.overlay" => {
                let yes = |name| match args.get(name).map(Value::as_str) {
                    None | Some(Some("no")) => Ok(false),
                    Some(Some("yes")) => Ok(true),
                    Some(_) => Err(bad()),
                };
                let (clear, drop_plan) = (yes("clear")?, yes("drop_plan")?);
                Ok(answers::apply_overlay(
                    &mut self.versions,
                    clear,
                    drop_plan,
                    args.get("files"),
                ))
            }
            "content.plan" => Ok(self.reload(world, Wanted::Files, true)),
            "content.apply" => {
                let wanted = match args.get("plan") {
                    None => Wanted::Files,
                    Some(plan) => Wanted::Staged(PlanId::new(plan.as_u64().ok_or_else(bad)?)),
                };
                Ok(self.reload(world, wanted, false))
            }
            "content.rollback" => {
                let to = args.get("version").and_then(Value::as_u64).ok_or_else(bad)?;
                Ok(self.reload(world, Wanted::Rollback(ContentVersion::new(to)), false))
            }
            _ => Err(Error::NotInSimulator(dotted.to_owned())),
        }
    }

    /// One reload, as the host's service runs it (`runtime`'s `service::reload`): the candidate, the dry run, and
    /// unless `dry_run` the commit to every shard until each settled.
    fn reload(&mut self, world: World<'_>, wanted: Wanted, dry_run: bool) -> Value {
        let previous = self.versions.current().version();
        let origin = match wanted {
            Wanted::Rollback(to) => Origin::Rollback { to },
            Wanted::Files | Wanted::Staged(_) => Origin::Apply,
        };
        let refused = |reason: String, problems: Value| {
            let mut answer = Map::new();
            answer.insert("result".into(), json!("refused"));
            answer.insert("version".into(), json!(previous.get()));
            insert_origin(&mut answer, origin);
            answer.insert("reason".into(), json!(reason));
            answer.insert("problems".into(), problems);
            Value::Object(answer)
        };
        let no_problems = || json!([]);
        // 1. The candidate, shared with the shards it is shown to, and the overlay it holds; or the staged plan's.
        let (prepared, staged, overlay): (Arc<Prepared>, Option<PlanId>, ChangeSet) = match wanted {
            Wanted::Files => {
                let overlay = self.versions.overlay().clone();
                let files = match &self.folder {
                    Some(folder) => match content::read_folder_under(folder, &overlay) {
                        Ok(files) => files,
                        Err(refusal) => {
                            return refused(
                                "the content folder is refused".into(),
                                answers::problems_json(refusal.problems()),
                            );
                        }
                    },
                    None => self.start_files.clone(),
                };
                let changes = Versions::changes_with(self.versions.current(), &files, &overlay);
                if changes.is_empty() {
                    return unchanged(previous);
                }
                match self.versions.prepare(changes) {
                    Ok(prepared) => (Arc::new(prepared), None, overlay),
                    Err(refusal) => {
                        return refused(
                            "the content is refused".into(),
                            answers::problems_json(refusal.problems()),
                        );
                    }
                }
            }
            Wanted::Staged(plan) => match self.versions.staged_plan(plan) {
                Ok(prepared) => (prepared, Some(plan), ChangeSet::new()),
                Err(error) => return refused(error.to_string(), no_problems()),
            },
            Wanted::Rollback(to) => {
                let rollback = self.versions.rollback(to);
                match rollback.and_then(|rollback| Ok((rollback.prepare()?, rollback.overlay().clone()))) {
                    Ok((prepared, overlay)) => (Arc::new(prepared), None, overlay),
                    Err(RollbackError::NotRetained(version)) => {
                        return refused(
                            format!("version {version} is not retained: content.status lists those that are"),
                            no_problems(),
                        );
                    }
                    Err(RollbackError::Refused(refusal)) => {
                        return refused(
                            "the version's files are refused".into(),
                            answers::problems_json(refusal.problems()),
                        );
                    }
                }
            }
        };
        if prepared.changes().is_empty() {
            return unchanged(previous);
        }

        // 2. The dry run.
        let mut answer = Map::new();
        answer.insert("version".into(), json!(prepared.content().version().get()));
        answer.insert("previous".into(), json!(previous.get()));
        answer.insert("digest".into(), json!(answers::hex(prepared.content().digest())));
        insert_origin(&mut answer, origin);
        answer.insert("files".into(), answers::files(prepared.changes()));
        answer.insert("diff".into(), answers::diff(prepared.diff()));
        answer.insert("readers".into(), answers::readers(world.registry, prepared.diff()));
        let impacts: Vec<Value> = world
            .sim
            .impact(prepared.content(), prepared.diff())
            .iter()
            .enumerate()
            .map(|(shard, impact)| {
                let mut value = json!({ "shard": shard, "state": "answered" });
                if let (Value::Object(detail), Value::Object(value)) = (answers::impact(impact), &mut value) {
                    value.extend(detail);
                }
                value
            })
            .collect();
        answer.insert("impact".into(), Value::Array(impacts));
        let mut warnings = Vec::new();
        let saved = saved_on(world.sim, world.characters, prepared.diff().map_grid().removed());
        let saved: Vec<Value> = saved
            .into_iter()
            .map(|(map, characters)| {
                warnings.push(format!(
                    "{characters} character(s) are saved on map {map}, which this version removes: they enter at the \
                     safe place at their next login"
                ));
                json!({ "map": map.get(), "characters": characters })
            })
            .collect();
        answer.insert("saved".into(), Value::Array(saved));
        if dry_run {
            let plan = self.versions.stage(prepared, overlay);
            answer.insert("result".into(), json!("planned"));
            answer.insert("plan".into(), json!(plan.get()));
            answer.insert("warnings".into(), json!(warnings));
            return Value::Object(answer);
        }

        // 3. The commit, and 4. settling.
        let at_ms = world.sim.now().as_millis();
        let committed = match staged {
            Some(plan) => {
                drop(prepared);
                self.versions.commit_staged(plan, origin, at_ms)
            }
            None => match Arc::try_unwrap(prepared) {
                Ok(prepared) => self.versions.commit(prepared, origin, at_ms, overlay),
                // Nothing else holds it here: the simulator's dry run is a call, not a message.
                Err(_) => return refused("the candidate is still shown to a shard".into(), no_problems()),
            },
        };
        let committed = match committed {
            Ok(committed) => committed,
            Err(stale) => return refused(stale.to_string(), no_problems()),
        };
        let version = committed.content.version();
        let unsettled = match world
            .sim
            .commit_content(Arc::clone(&committed.content), Arc::new(committed.diff))
        {
            Ok(()) => false,
            Err(SimError::Unsettled) => true,
            Err(error) => {
                warnings.push(format!("the simulator failed during the reconcile: {error}"));
                true
            }
        };
        let shards: Vec<Value> = (0..world.sim.shard_count())
            .map(|index| {
                let shard = world.sim.shard(index);
                let pending = shard.is_some_and(|shard| shard.reconciles_pending() > 0);
                match shard.and_then(|shard| shard.reconcile_report()) {
                    Some(_) if unsettled && pending => {
                        warnings.push(format!("shard {index} did not settle: its reconcile goes on"));
                        json!({ "shard": index, "state": "unsettled" })
                    }
                    Some(report) if report.version == version => {
                        let places = shard
                            .map(|shard| answers::places(report, shard.world()))
                            .unwrap_or_default();
                        let mut value = json!({ "shard": index, "state": "settled" });
                        if let (Value::Object(detail), Value::Object(value)) =
                            (answers::reconciled(report, &places), &mut value)
                        {
                            value.extend(detail);
                        }
                        value
                    }
                    _ => json!({ "shard": index, "state": "stopped" }),
                }
            })
            .collect();
        answer.insert("result".into(), json!("applied"));
        answer.insert("version".into(), json!(version.get()));
        answer.insert("digest".into(), json!(answers::hex(committed.content.digest())));
        answer.insert("shards".into(), Value::Array(shards));
        answer.insert("warnings".into(), json!(warnings));
        Value::Object(answer)
    }

    /// `content.status`: what the host answers, without a folder, a watcher or a change log.
    fn status(&self, sim: &Simulator) -> Value {
        let pins: Vec<(usize, Value, ContentVersion)> = (0..sim.shard_count())
            .filter_map(|index| sim.shard(index).map(|shard| (index, shard)))
            .flat_map(|(index, shard)| {
                shard.pins().map(move |pin| {
                    let mut value = answers::pin(&pin);
                    if let Value::Object(value) = &mut value {
                        value.insert("shard".into(), json!(index));
                    }
                    (index, value, pin.version)
                })
            })
            .collect();
        let versions: Vec<Value> = self
            .versions
            .list()
            .into_iter()
            .map(|info| {
                let (origin, to) = answers::origin_name(info.origin);
                let held: Vec<&Value> = pins
                    .iter()
                    .filter(|(_, _, version)| *version == info.version)
                    .map(|(_, pin, _)| pin)
                    .collect();
                json!({
                    "version": info.version.get(),
                    "digest": answers::hex(info.digest),
                    "origin": origin,
                    "rollback_to": to,
                    "at_ms": info.at_ms,
                    "retained": info.retained,
                    "pins": held,
                })
            })
            .collect();
        let plan = self.versions.staged().map(|(plan, prepared)| {
            json!({
                "plan": plan.get(),
                "version": prepared.content().version().get(),
                "files": answers::files(prepared.changes()),
                "diff": prepared.diff().to_string(),
            })
        });
        let current = self.versions.current();
        json!({
            "version": current.version().get(),
            "digest": answers::hex(current.digest()),
            "folder": null,
            "commit": null,
            "maps": current.maps().len(),
            "portals": current.portals().len(),
            "grid_bytes": current.grid_bytes(),
            "versions": versions,
            "pins_unknown": [],
            "plan": plan,
            "overlay": answers::overlay_paths(self.versions.overlay()),
            "overlay_applied": answers::overlay_paths(self.versions.applied_overlay()),
            "watcher": null,
            "reloading": false,
            "changes": [],
            "changes_kept": answers::KEPT,
            "log": { "dropped": 0, "failed": 0 },
        })
    }

    /// `content.check`: every checker of every shard, in shard order.
    fn check(&self, sim: &mut Simulator) -> Value {
        let mut violations = Vec::new();
        for index in 0..sim.shard_count() {
            if let Some(shard) = sim.shard_mut(index) {
                violations.extend(shard.check_content().into_iter().map(|violation| {
                    json!({
                        "shard": index,
                        "system": violation.system,
                        "part": answers::part_key(violation.part),
                        "message": violation.message,
                    })
                }));
            }
        }
        json!({
            "version": self.versions.current().version().get(),
            "violations": violations,
            "unchecked": [],
        })
    }
}

fn unchanged(version: ContentVersion) -> Value {
    json!({ "result": "unchanged", "version": version.get() })
}

fn insert_origin(answer: &mut Map<String, Value>, origin: Origin) {
    let (name, to) = answers::origin_name(origin);
    answer.insert("origin".into(), json!(name));
    if let Some(to) = to {
        answer.insert("rollback_to".into(), json!(to));
    }
    answer.insert("caller".into(), json!(CALLER));
}

/// How many of `characters` are saved on each of `removed` (the store's place: `CharacterRepository::count_on_maps`
/// live), in map order, maps without any left out.
fn saved_on(sim: &Simulator, characters: &[CharacterId], removed: &[MapId]) -> Vec<(MapId, u64)> {
    let mut counts: BTreeMap<MapId, u64> = BTreeMap::new();
    for &character in characters {
        if let Some((map, _)) = sim.store().position(character)
            && removed.contains(&map)
        {
            *counts.entry(map).or_default() += 1;
        }
    }
    counts.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::content_command;

    /// A content command is named as MCP or the game names it: dotted, as a tool, or by its alias.
    #[test]
    fn content_commands_by_every_name() {
        assert_eq!(content_command("content.apply"), Some("content.apply"));
        assert_eq!(content_command("reload"), Some("content.apply"));
        assert_eq!(content_command("content_rollback"), Some("content.rollback"));
        assert_eq!(content_command("content.reload"), None);
        assert_eq!(content_command("players.list"), None);
    }
}
