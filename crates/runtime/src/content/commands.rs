//! The content commands (`docs/spec/toolkit/commands.md` §7, `docs/spec/content/reload.md` §6, decision D54):
//! `content.status`, `content.plan`, `content.apply` (`$reload`), `content.rollback`, `content.check`, in every mode;
//! `content.overlay` (development, [`super::source`]).

use super::log::{KEPT, origin_name};
use super::report;
use super::service::{self, Asker, Wanted, hex};
use super::source::register_overlay;
use crate::commands::spec;
use crate::runtime::Shared;
use content::{ContentVersion, Origin, PlanId};
use control::{Availability, Caller, CommandsBuilder, HostCall, HostFuture, HostSpec};
use game_api::{Access, Args, CommandError, Param, ParamKind, Role};
use serde_json::{Value, json};
use std::future::Future;
use std::sync::Arc;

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

/// Adds the content commands.
pub(crate) fn register_content(shared: &Arc<Shared>, commands: &mut CommandsBuilder) {
    let access = |role, changes_state| Access { role, changes_state };
    content(
        commands,
        shared,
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
        status,
    );
    content(
        commands,
        shared,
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
        |shared, call| reload(shared, call, Mode::Plan),
    );
    content(
        commands,
        shared,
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
        |shared, call| reload(shared, call, Mode::Apply),
    );
    content(
        commands,
        shared,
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
        |shared, call| reload(shared, call, Mode::Rollback),
    );
    content(
        commands,
        shared,
        spec(
            "content.check",
            &[],
            "Runs every server-side checker on every shard: whether the state the reconcilers keep agrees with the \
             version the shard runs. Answers the violations (none when the world agrees).",
            &[],
            access(Role::GameMaster, false),
            Availability::Always,
        ),
        |shared, _| check(shared),
    );
    register_overlay(shared, commands);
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
    let usage = match mode {
        Mode::Plan => "content.plan [full=yes]",
        Mode::Apply => "content.apply [plan=<id>] [full=yes]",
        Mode::Rollback => "content.rollback <version>",
    };
    let args = Args::new(&call.args);
    let full = match args.get("full") {
        None | Some("no") => false,
        Some("yes") => true,
        Some(_) => return Err(CommandError::Usage(usage)),
    };
    let bad = |_| CommandError::Usage(usage);
    let (wanted, origin) = match mode {
        Mode::Plan => (Wanted::Folder { full }, Origin::Apply),
        Mode::Apply => match args.number::<u64>("plan").map_err(bad)? {
            Some(plan) => (Wanted::Staged(PlanId::new(plan)), Origin::Apply),
            None => (Wanted::Folder { full }, Origin::Apply),
        },
        Mode::Rollback => {
            let to = ContentVersion::new(args.required_number::<u64>("version").map_err(bad)?);
            (Wanted::Rollback(to), Origin::Rollback { to })
        }
    };
    let Ok(mut reloading) = shared.content.reloading.try_lock() else {
        return Err(CommandError::Refused(CONTENT_BUSY));
    };
    let asker = Asker {
        origin,
        caller: caller_name(&call.caller),
    };
    let (_, answer) = service::reload(&shared, &mut reloading, wanted, &asker, mode == Mode::Plan).await;
    Ok(answer)
}

/// `content.check`: every checker on every shard, in shard order.
async fn check(shared: Arc<Shared>) -> Result<Value, CommandError> {
    let mut violations = Vec::new();
    let mut unchecked = Vec::new();
    for shard in 0..shared.hub.shards.len() {
        match shared.hub.ask(shard, |host| host.shard.check_content()).await {
            Ok(found) => violations.extend(found.into_iter().map(|violation| {
                json!({
                    "shard": shard,
                    "system": violation.system,
                    "part": report::part_key(violation.part),
                    "message": violation.message,
                })
            })),
            Err(error) => unchecked.push(json!({ "shard": shard, "why": error.to_string() })),
        }
    }
    Ok(json!({
        "version": shared.content.current().version().get(),
        "violations": violations,
        "unchecked": unchecked,
    }))
}

/// `content.status`.
async fn status(shared: Arc<Shared>, _: HostCall) -> Result<Value, CommandError> {
    let commit = service::folder_commit(&shared).await;
    // The pins of every shard (a shard that does not answer is listed: its pins are not known).
    let mut pins = Vec::new();
    let mut unanswered = Vec::new();
    for shard in 0..shared.hub.shards.len() {
        match shared
            .hub
            .ask(shard, |host| host.shard.pins().collect::<Vec<_>>())
            .await
        {
            Ok(found) => pins.extend(found.into_iter().map(|pin| (shard, pin))),
            Err(_) => unanswered.push(shard),
        }
    }
    let current = shared.content.current();
    let (versions, plan, overlay) = {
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
        (list, plan, report::files(versions.overlay()))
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
        "versions": versions,
        "pins_unknown": unanswered,
        "plan": plan,
        "overlay": overlay,
        "watcher": watcher,
        "reloading": shared.content.reloading.try_lock().is_err(),
        "changes": changes,
        "changes_kept": KEPT,
    }))
}
