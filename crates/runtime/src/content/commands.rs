//! The content commands (`docs/spec/toolkit/commands.md` §7, `docs/spec/content/reload.md` §6, decision D54):
//! `content.status`, `content.plan`, `content.apply` (`$reload`), `content.rollback`, `content.check`, in every mode;
//! `content.overlay` (development, [`super::source`]).

use super::log::{KEPT, origin_name};
use super::report;
use super::service::{self, Asker, Gathered, Wanted, hex};
use super::source::apply_overlay;
use crate::commands::spec;
use crate::host::ShardHost;
use crate::runtime::{RuntimeError, Shared};
use content::{ContentVersion, Origin, PlanId};
use control::HostSpec as Spec;
use control::{Availability, Caller, CommandsBuilder, HostCall, HostFuture, HostSpec};
use game_api::{Access, Args, CommandError, Param, ParamKind, Role};
use serde_json::{Value, json};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

/// Who registers these commands.
const OWNER: &str = "runtime";

/// What `content.plan`, `content.apply` and `content.rollback` answer while another reload runs: worth a retry once it
/// is done (the watcher's reload, another operator's).
pub const CONTENT_BUSY: &str = "another content change is running; try again once it is done";

/// How many of the change log's last lines `content.status` shows.
const STATUS_CHANGES: usize = 8;

const FULL: Param = Param::optional(
    "full",
    ParamKind::Choice(&["yes", "no"]),
    "yes: read every file of the folder, not only those whose length or time changed",
);

/// What `content.plan` answers for arguments it cannot read (as every content command's usage: one text in every
/// front end, the scenario runner's simulator included).
pub const PLAN_USAGE: &str = "content.plan [full=yes]";
/// `content.apply`'s usage.
pub const APPLY_USAGE: &str = "content.apply [plan=<id>] [full=yes]";
/// `content.rollback`'s usage.
pub const ROLLBACK_USAGE: &str = "content.rollback <version>";
/// `content.overlay`'s usage.
pub const OVERLAY_USAGE: &str =
    "content.overlay [clear=yes] [drop_plan=yes] [files=<JSON object: path → text or null>]";

/// The content commands, as every front end registers them (`docs/spec/toolkit/commands.md` §7): `content.status`,
/// `content.plan`, `content.apply` (`$reload`), `content.rollback`, `content.check`, and `content.overlay`
/// (development only, D54). The scenario runner's simulator registers the same, so a script's `$` line is parsed and
/// its role checked as live.
#[must_use]
pub fn content_specs() -> [Spec; 6] {
    let access = |role, changes_state| Access { role, changes_state };
    [
        spec(
            "content.status",
            &[],
            "The content the world runs: its version and digest, its folder and the folder's git commit, maps, portals \
             and grid bytes; the versions kept (with their pins), the staged plan, the overlay, the watcher and the \
             last changes.",
            &[],
            access(Role::GameMaster, false),
            Availability::Always,
        ),
        spec(
            "content.plan",
            &[],
            "The dry run of the folder (and the overlay): what would change, per part, and what that touches in the \
             live world (instances, players, readers, reconcilers, saved characters). Changes nothing; stages the \
             plan, which `content.apply plan=<id>` commits as shown.",
            const { &[FULL] },
            access(Role::Administrator, false),
            Availability::Always,
        ),
        spec(
            "content.apply",
            &["reload"],
            "Applies the folder (and the overlay), or the staged plan `plan`: prepares it, shows what it touches, \
             commits it to every shard and waits until each reconciled; answers the report, or the refusal (then \
             nothing changed).",
            const {
                &[
                    Param::optional("plan", ParamKind::Integer, "a plan content.plan staged"),
                    FULL,
                ]
            },
            access(Role::Administrator, true),
            Availability::Always,
        ),
        spec(
            "content.rollback",
            &[],
            "Brings back an earlier version (one content.status lists) through the same pipeline: a new version with \
             its digest; answers the report, or the refusal.",
            const {
                &[Param::required(
                    "version",
                    ParamKind::Integer,
                    "the version to bring back",
                )]
            },
            access(Role::Administrator, true),
            Availability::Always,
        ),
        spec(
            "content.check",
            &[],
            "Runs every server-side checker on every shard: whether the state the reconcilers keep agrees with the \
             version the shard runs. Answers the violations (none when the world agrees).",
            &[],
            access(Role::GameMaster, false),
            Availability::Always,
        ),
        spec(
            "content.overlay",
            &[],
            "Lays files over the content folder until cleared (development): `files` maps a path of the folder \
             (content.toml, world.toml, maps/<name>.toml, portals/<name>.toml, the game data: \
             items|cards|skills|monsters/<nn>.toml, upgrades/<file>.toml, classes.toml, formula.toml, bcards.toml, \
             texts/<lang>/<table>.txt) to the file's text, or to null to hide \
             the folder's file; grids/<n>.txt is a drawing of client map n's grid ('.' walkable, '#' blocked, one line \
             per row). Applies nothing: content.apply does. drop_plan=yes drops the staged plan as well. Answers the \
             overlay's paths, or the paths refused (then nothing changed).",
            const {
                &[
                    Param::optional(
                        "clear",
                        ParamKind::Choice(&["yes", "no"]),
                        "yes: clear the overlay first (the folder's files count again)",
                    ),
                    Param::optional(
                        "drop_plan",
                        ParamKind::Choice(&["yes", "no"]),
                        "yes: drop the staged plan too (what a test's reset does)",
                    ),
                    Param::optional(
                        "files",
                        ParamKind::Json,
                        "path → the file's text, or null to remove it; grids/<n>.txt is a grid drawing",
                    ),
                ]
            },
            access(Role::Administrator, true),
            Availability::Development,
        ),
    ]
}

/// A content command with its arguments read: what every front end runs (the server's handlers, the simulator's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentCall {
    Status,
    Check,
    /// `content.plan`.
    Plan {
        full: bool,
    },
    /// `content.apply`: the staged plan `plan`, or the folder.
    Apply {
        plan: Option<PlanId>,
        full: bool,
    },
    /// `content.rollback`.
    Rollback {
        to: ContentVersion,
    },
    /// `content.overlay`.
    Overlay {
        clear: bool,
        drop_plan: bool,
        files: Option<Value>,
    },
}

impl ContentCall {
    /// Reads the keyed arguments `args` (`game_api::Args`) of the content command named `name` (dotted).
    ///
    /// # Errors
    /// [`CommandError::Usage`] with the command's usage when they do not read; [`CommandError::Unknown`] for a name
    /// that is not a content command.
    pub fn read(name: &str, args: &str) -> Result<Self, CommandError> {
        let usage = match name {
            "content.status" | "content.check" => "",
            "content.plan" => PLAN_USAGE,
            "content.apply" => APPLY_USAGE,
            "content.rollback" => ROLLBACK_USAGE,
            "content.overlay" => OVERLAY_USAGE,
            _ => return Err(CommandError::Unknown),
        };
        let args = Args::new(args);
        let yes = |key| match args.get(key) {
            None | Some("no") => Ok(false),
            Some("yes") => Ok(true),
            Some(_) => Err(CommandError::Usage(usage)),
        };
        let bad = |_| CommandError::Usage(usage);
        Ok(match name {
            "content.status" => Self::Status,
            "content.check" => Self::Check,
            "content.plan" => Self::Plan { full: yes("full")? },
            "content.apply" => {
                let full = yes("full")?;
                Self::Apply {
                    plan: args.number::<u64>("plan").map_err(bad)?.map(PlanId::new),
                    full,
                }
            }
            "content.rollback" => Self::Rollback {
                to: ContentVersion::new(args.required_number::<u64>("version").map_err(bad)?),
            },
            _ => Self::Overlay {
                clear: yes("clear")?,
                drop_plan: yes("drop_plan")?,
                files: args
                    .get("files")
                    .map(serde_json::from_str::<Value>)
                    .transpose()
                    .map_err(|_| CommandError::Usage(usage))?,
            },
        })
    }
}

/// Adds the content commands.
pub(crate) fn register_content(shared: &Arc<Shared>, commands: &mut CommandsBuilder) {
    let [status_spec, plan, apply, rollback, check_spec, overlay] = content_specs();
    content(commands, shared, status_spec, status);
    content(commands, shared, plan, |shared, call| reload(shared, call, Mode::Plan));
    content(commands, shared, apply, |shared, call| {
        reload(shared, call, Mode::Apply)
    });
    content(commands, shared, rollback, |shared, call| {
        reload(shared, call, Mode::Rollback)
    });
    content(commands, shared, check_spec, |shared, _| check(shared));
    content(commands, shared, overlay, |shared, call| async move {
        match ContentCall::read("content.overlay", &call.args)? {
            ContentCall::Overlay {
                clear,
                drop_plan,
                files,
            } => Ok(apply_overlay(
                &mut shared.content.versions(),
                clear,
                drop_plan,
                files.as_ref(),
            )),
            _ => Err(CommandError::Unknown),
        }
    });
}

/// Registers a content command: its handler gets the runtime's state and the whole call (who calls, for the log).
fn content<F, Fut>(commands: &mut CommandsBuilder, shared: &Arc<Shared>, spec: HostSpec, run: F)
where
    F: Fn(Arc<Shared>, HostCall) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Value, CommandError>> + Send + 'static,
{
    let shared = Arc::clone(shared);
    let handler = move |call: HostCall| -> HostFuture {
        let answer = run(Arc::clone(&shared), call);
        Box::pin(async move { answer.await.map(|value| value.to_string()) })
    };
    commands.host(OWNER, spec, Arc::new(handler));
}

/// Which reload a command asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Plan,
    Apply,
    Rollback,
}

/// The caller's name in the change log.
fn caller_name(caller: &Caller) -> String {
    match caller {
        Caller::Operator => "operator".into(),
        Caller::Player(player) => player.name.to_string(),
    }
}

/// `content.plan`, `content.apply`, `content.rollback`: one reload under the service's lock.
async fn reload(shared: Arc<Shared>, call: HostCall, mode: Mode) -> Result<Value, CommandError> {
    let name = match mode {
        Mode::Plan => "content.plan",
        Mode::Apply => "content.apply",
        Mode::Rollback => "content.rollback",
    };
    let (wanted, origin) = match ContentCall::read(name, &call.args)? {
        ContentCall::Plan { full } | ContentCall::Apply { plan: None, full } => {
            (Wanted::Folder { full, quiet: None }, Origin::Apply)
        }
        ContentCall::Apply { plan: Some(plan), .. } => (Wanted::Staged(plan), Origin::Apply),
        ContentCall::Rollback { to } => (Wanted::Rollback(to), Origin::Rollback { to }),
        _ => return Err(CommandError::Unknown),
    };
    let Some(service) = shared.content.service.try_take() else {
        return Err(CommandError::Refused(CONTENT_BUSY));
    };
    let asker = Asker {
        origin,
        caller: caller_name(&call.caller),
    };
    let (_, answer) = service::reload(&shared, service, wanted, &asker, mode == Mode::Plan).await;
    Ok(answer)
}

/// Asks every shard at once, each answer awaited until one deadline `wait` from now: per shard, its answer, or why
/// there is none (busy, gone, or not in time: a stalled shard does not hold the call).
async fn ask_all<T: Send + 'static>(
    shared: &Arc<Shared>,
    wait: Duration,
    task: impl Fn(&mut ShardHost) -> T + Clone + Send + 'static,
) -> Vec<Result<T, String>> {
    let asks: Vec<_> = (0..shared.hub.shards.len())
        .map(|shard| {
            let host = Arc::clone(shared);
            let task = task.clone();
            async move {
                host.hub
                    .ask(shard, move |host| (task(host), std::time::Instant::now()))
                    .await
            }
        })
        .collect();
    service::gather(asks, tokio::time::Instant::now() + wait)
        .await
        .into_iter()
        .map(|gathered| match gathered {
            Gathered::Answered(answer) => answer.map_err(|error| error.to_string()),
            Gathered::Failed => Err(RuntimeError::ShardGone.to_string()),
            Gathered::Late => Err(format!("did not answer within {} ms", wait.as_millis())),
        })
        .collect()
}

/// What a shard's checkers found, with the version they checked and whether reconcile work was still queued.
struct Checked {
    version: ContentVersion,
    pending: usize,
    violations: Vec<shard::Violation>,
}

/// `content.check`: every checker on every shard, all at once within one deadline. The answer is labelled with the
/// version the host ran when the check was asked: a shard that checked another (a commit on its way), or whose
/// reconcile work for the last commit is still queued (its state is being repaired), is `unchecked`, not a verdict.
async fn check(shared: Arc<Shared>) -> Result<Value, CommandError> {
    let version = shared.content.current().version();
    let answers = ask_all(&shared, shared.content.config.waits.ask, |host| Checked {
        version: host.shard.content().version(),
        pending: host.shard.reconciles_pending(),
        violations: host.shard.check_content(),
    })
    .await;
    let mut violations = Vec::new();
    let mut unchecked = Vec::new();
    for (shard, answer) in answers.into_iter().enumerate() {
        match answer {
            Ok(checked) if checked.version != version => unchecked.push(json!({
                "shard": shard,
                "why": format!("it runs version {}, not {version}: a commit is on its way", checked.version),
            })),
            Ok(checked) if checked.pending > 0 => unchecked.push(json!({
                "shard": shard,
                "why": format!("{} reconcile item(s) of the last commit are still queued", checked.pending),
            })),
            Ok(checked) => violations.extend(checked.violations.into_iter().map(|violation| {
                json!({
                    "shard": shard,
                    "system": violation.system,
                    "part": report::part_key(violation.part),
                    "message": violation.message,
                })
            })),
            Err(why) => unchecked.push(json!({ "shard": shard, "why": why })),
        }
    }
    Ok(json!({
        "version": version.get(),
        "violations": violations,
        "unchecked": unchecked,
    }))
}

/// `content.status`.
async fn status(shared: Arc<Shared>, _: HostCall) -> Result<Value, CommandError> {
    let commit = service::folder_commit(&shared).await;
    // The pins of every shard, asked at once (a shard that does not answer in time is listed: its pins are not known).
    let answers = ask_all(&shared, shared.content.config.waits.ask, |host| {
        host.shard.pins().collect::<Vec<_>>()
    })
    .await;
    let mut pins = Vec::new();
    let mut unanswered = Vec::new();
    for (shard, answer) in answers.into_iter().enumerate() {
        match answer {
            Ok(found) => pins.extend(found.into_iter().map(|pin| (shard, pin))),
            Err(_) => unanswered.push(shard),
        }
    }
    // Everything of the versions under one lock: one version's answer, even while a commit runs.
    let (current, versions, plan, overlay, applied) = {
        let versions = shared.content.versions();
        let list: Vec<Value> = versions
            .list()
            .into_iter()
            .map(|info| {
                let (origin, to) = origin_name(info.origin);
                let held: Vec<Value> = pins
                    .iter()
                    .filter(|(_, pin)| pin.version == info.version)
                    .map(|(shard, pin)| {
                        let mut value = report::pin(pin);
                        if let Value::Object(value) = &mut value {
                            value.insert("shard".into(), json!(shard));
                        }
                        value
                    })
                    .collect();
                json!({
                    "version": info.version.get(),
                    "digest": hex(info.digest),
                    "origin": origin,
                    "rollback_to": to,
                    "at_ms": info.at_ms,
                    "retained": info.retained,
                    "pins": held,
                })
            })
            .collect();
        let plan = versions.staged().map(|(plan, prepared)| {
            json!({
                "plan": plan.get(),
                "version": prepared.content().version().get(),
                "files": report::files(prepared.changes()),
                "diff": prepared.diff().to_string(),
            })
        });
        (
            Arc::clone(versions.current()),
            list,
            plan,
            report::files(versions.overlay()),
            report::files(versions.applied_overlay()),
        )
    };
    let watcher = shared.content.watcher().map(|watcher| {
        json!({
            "looks": watcher.looks,
            "reloads": watcher.reloads,
            "waiting": watcher.waiting,
            "reloading": watcher.reloading,
        })
    });
    let recent = shared.content.log.recent();
    let (dropped, failed) = shared.content.log.unwritten();
    let changes: Vec<Value> = recent
        .iter()
        .skip(recent.len().saturating_sub(STATUS_CHANGES))
        .cloned()
        .collect();
    Ok(json!({
        "version": current.version().get(),
        "digest": hex(current.digest()),
        "folder": shared.content.config.folder.as_ref().map(|folder| folder.display().to_string()),
        "commit": commit.map(|commit| json!({ "commit": commit.commit, "ref": commit.reference })),
        "maps": current.maps().len(),
        "portals": current.portals().len(),
        "grid_bytes": current.grid_bytes(),
        "data": report::data(&current),
        "coverage": report::coverage(&current),
        "texts": report::texts(&current),
        "versions": versions,
        "pins_unknown": unanswered,
        "plan": plan,
        "overlay": overlay,
        "overlay_applied": applied,
        "watcher": watcher,
        "reloading": shared.content.service.running(),
        "changes": changes,
        "changes_kept": KEPT,
        "log": json!({ "dropped": dropped, "failed": failed }),
    }))
}
