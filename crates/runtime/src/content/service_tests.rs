//! The content service over the real runtime (`docs/spec/content/reload.md` §4, §6): two shards on a copy of the
//! synthetic content in a scratch folder, the commands through the command set, and the commit's ordering, admission
//! and settling seen from the shard threads.

use super::service::CommitRefused;
use crate::config::{ClockMode, RuntimeConfig};
use crate::host::{Envelope, ShardHost};
use crate::hub::ShardState;
use crate::runtime::Runtime;
use content::{ChangeSet, Content, ContentVersion, Origin};
use control::{CallError, CommandsBuilder, Control, Mode};
use game_api::{Access, CommandError, CommandSpec, Reach, Registrar, RegistryBuilder, Role};
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot, MapId};
use persistence::{
    Character, CharacterRepository, CharacterSnapshot, CreateCharacterError, NewCharacter, ReplaceAccount,
    ReplaceCharactersError, Replaced, RepoFuture, Repositories, SaveCharacterError, Timestamp,
};
use serde_json::{Value, json};
use shard::CommandCaller;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
use world::GameTime;

const SYNTHETIC: &str = "../../synthetic-content";
const WAIT: Duration = Duration::from_secs(10);

/// A copy of the synthetic content's files in a scratch folder, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nosvibe-service-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join(SYNTHETIC);
        for folder in ["", "maps", "portals", "grids"] {
            fs::create_dir_all(root.join(folder)).unwrap();
            for entry in fs::read_dir(from.join(folder)).unwrap() {
                let entry = entry.unwrap();
                let name = entry.file_name();
                let text = name.to_string_lossy();
                if entry.file_type().unwrap().is_file() && (text.ends_with(".toml") || text.ends_with(".bin")) {
                    fs::copy(entry.path(), root.join(folder).join(&name)).unwrap();
                }
            }
        }
        Self(root)
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }

    /// Replaces `from` by `to` in `file`, which must hold it.
    fn edit(&self, file: &str, from: &str, to: &str) {
        let text = self.read(file);
        assert!(text.contains(from), "{file} holds {from}");
        self.write(file, &text.replacen(from, to, 1));
    }

    /// Writes a change set's files into the folder.
    fn apply(&self, changes: &ChangeSet) {
        for (path, bytes) in changes.iter() {
            match bytes {
                Some(bytes) => fs::write(self.0.join(path), &**bytes).unwrap(),
                None => fs::remove_file(self.0.join(path)).unwrap(),
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A panic payload whose drop panics again: it escapes the shard core and poisons the shard.
struct Bomb;

impl Drop for Bomb {
    fn drop(&mut self) {
        panic!("the engine broke");
    }
}

/// A system with a `bomb` command that poisons the shard it runs on.
fn bomb(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "bomb",
        summary: "breaks the engine",
        aliases: &[],
        params: &[],
        reach: Reach::Every,
        access: Access {
            role: Role::Administrator,
            changes_state: true,
        },
        handler: |_, _| std::panic::panic_any(Bomb),
    });
}

/// The characters' store, answering `count_on_maps` from a fixed list (the store's own query is `persistence`'s,
/// tested there in both backends); the rest is the in-memory store's.
struct Saved {
    inner: Arc<dyn CharacterRepository>,
    on: Vec<(MapId, u64)>,
}

impl CharacterRepository for Saved {
    fn list_characters(&self, account: AccountId) -> RepoFuture<'_, Vec<Character>> {
        self.inner.list_characters(account)
    }

    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        self.inner.character_in_slot(account, slot)
    }

    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        self.inner.create_character(character)
    }

    fn delete_character(
        &self,
        account: AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>> {
        self.inner.delete_character(account, slot, now)
    }

    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError> {
        self.inner.save_character(snapshot, version)
    }

    fn replace_characters(
        &self,
        account: ReplaceAccount,
        characters: Vec<NewCharacter>,
        save_version: u64,
        now: Timestamp,
    ) -> RepoFuture<'_, Replaced, ReplaceCharactersError> {
        self.inner.replace_characters(account, characters, save_version, now)
    }

    fn count_on_maps<'a>(&'a self, maps: &'a [MapId]) -> RepoFuture<'a, Vec<(MapId, u64)>> {
        let counts = self.on.iter().copied().filter(|(map, _)| maps.contains(map)).collect();
        Box::pin(std::future::ready(Ok(counts)))
    }
}

/// Two shards (channels 1 and 2) on the folder's content, the manual clock, the content commands.
struct World {
    tokio: tokio::runtime::Runtime,
    runtime: Option<Runtime>,
    control: Arc<Control>,
    folder: Folder,
}

impl World {
    fn start(name: &str) -> Self {
        Self::start_with(name, |_| {}, Vec::new())
    }

    fn start_with(name: &str, adjust: impl FnOnce(&mut RuntimeConfig), saved: Vec<(MapId, u64)>) -> Self {
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let folder = Folder::new(name);
        let content = content::load(&folder.0).unwrap();
        let mut registry = RegistryBuilder::new();
        registry.add("bomb", bomb);
        let registry = registry.build().unwrap();
        let mut config = RuntimeConfig::new(vec![ChannelId::new(1), ChannelId::new(2)]);
        config.clock = ClockMode::Manual;
        config.content.folder = Some(folder.0.clone());
        adjust(&mut config);
        let memory = persistence::MemoryStore::repositories();
        let repos = Repositories {
            accounts: memory.accounts,
            characters: Arc::new(Saved {
                inner: memory.characters,
                on: saved,
            }),
        };
        let runtime = Runtime::start(
            &config,
            Arc::new(content),
            Arc::new(registry),
            &repos,
            tokio.handle().clone(),
        )
        .unwrap();
        let mut commands = CommandsBuilder::new(Mode::Development);
        runtime.register_commands(&mut commands);
        let control = Arc::new(Control::new(commands.build().unwrap(), runtime.dispatch()));
        Self {
            tokio,
            runtime: Some(runtime),
            control,
            folder,
        }
    }

    fn runtime(&self) -> &Runtime {
        self.runtime.as_ref().unwrap()
    }

    fn call(&self, command: &str, args: Value) -> Result<Value, CallError> {
        let Value::Object(args) = args else {
            panic!("arguments are an object")
        };
        let answer = self.tokio.block_on(self.control.call_json(command, &args))?;
        Ok(serde_json::from_str(&answer).unwrap())
    }

    fn ok(&self, command: &str, args: Value) -> Value {
        self.call(command, args).unwrap_or_else(|e| panic!("{command}: {e:?}"))
    }

    /// The version the host runs.
    fn version(&self) -> u64 {
        self.runtime().shared.content.current().version().get()
    }

    /// The version each shard runs.
    fn shard_versions(&self) -> Vec<u64> {
        (0..2)
            .map(|shard| {
                self.tokio
                    .block_on(
                        self.runtime()
                            .shared
                            .hub
                            .ask(shard, |host| host.shard.content().version().get()),
                    )
                    .unwrap()
            })
            .collect()
    }

    /// Holds `shard`'s thread inside a task until the returned sender is dropped.
    fn stall(&self, shard: usize) -> mpsc::Sender<()> {
        let (release, wait) = mpsc::channel::<()>();
        let (taken, started) = mpsc::channel();
        let task = Box::new(move |_: &mut ShardHost| {
            let _ = taken.send(());
            let _ = wait.recv();
        });
        self.runtime()
            .shared
            .hub
            .send_admitted(shard, Envelope::Task(task))
            .unwrap();
        started.recv_timeout(WAIT).unwrap();
        release
    }

    fn changes(&self) -> Vec<Value> {
        self.runtime().shared.content.log.recent()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            self.tokio.block_on(runtime.shutdown(deadline));
        }
    }
}

/// A change of the portal cooldown (world settings: no reconcile, every map touched).
fn cooldown(world: &World, ms: u32) {
    let text = world.folder.read("world.toml");
    let line = text.lines().find(|line| line.starts_with("cooldown_ms")).unwrap();
    world.folder.edit("world.toml", line, &format!("cooldown_ms = {ms}"));
}

/// A commit reaches both shards: the host and every shard run the new version, each shard says it settled with what
/// it reconciled, and the change log has the line.
#[test]
fn an_apply_commits_to_every_shard_and_reports_each() {
    let world = World::start("apply");
    let first_digest = world.runtime().shared.content.current().digest();
    cooldown(&world, 2500);
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(
        (answer["version"].clone(), answer["previous"].clone()),
        (json!(2), json!(1))
    );
    assert_eq!(answer["origin"], "apply");
    assert_eq!(answer["caller"], "operator");
    assert_eq!(
        answer["files"],
        json!([{ "path": "world.toml", "bytes": world.folder.read("world.toml").len() }])
    );
    assert_eq!(answer["diff"]["parts"]["world_settings"]["maps"], "all");
    assert_eq!(answer["warnings"], json!([]));
    let shards = answer["shards"].as_array().unwrap();
    assert_eq!(shards.len(), 2);
    for (index, shard) in shards.iter().enumerate() {
        assert_eq!(
            (shard["shard"].clone(), shard["state"].clone()),
            (json!(index), json!("settled")),
            "{shard}"
        );
        assert_eq!(shard["faults"], 0);
    }
    for stage in ["read", "parse", "validate", "diff", "plan", "commit"] {
        assert!(answer["timings_us"][stage].is_u64(), "{stage}: {answer}");
    }
    assert_eq!(world.version(), 2);
    assert_eq!(world.shard_versions(), [2, 2]);
    assert_ne!(world.runtime().shared.content.current().digest(), first_digest);
    let changes = world.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(
        (changes[0]["result"].clone(), changes[0]["version"].clone()),
        (json!("applied"), json!(2))
    );
    assert_eq!(changes[0]["files"][0]["path"], "world.toml");

    // `content.status` names the versions kept, the folder, the change; `content.check` finds nothing wrong.
    let status = world.ok("content.status", json!({}));
    assert_eq!(status["version"], 2);
    let versions: Vec<_> = status["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["version"].clone())
        .collect();
    assert_eq!(versions, [json!(2), json!(1)]);
    assert_eq!(status["folder"], world.folder.0.display().to_string());
    assert_eq!(status["changes"].as_array().unwrap().len(), 1);
    assert_eq!(
        (status["plan"].clone(), status["watcher"].clone()),
        (Value::Null, Value::Null)
    );
    assert_eq!(
        world.ok("content.check", json!({})),
        json!({ "version": 2, "violations": [], "unchecked": [] })
    );

    // Nothing changed since: no commit, no line.
    assert_eq!(
        world.ok("content.apply", json!({})),
        json!({ "result": "unchanged", "version": 2 })
    );
    assert_eq!(world.changes().len(), 1);
}

/// D39: a commit sent between two clock changes is taken by every shard between them, at the time of the first, even
/// while the shards are held and all three wait in their inboxes.
#[test]
fn a_commit_between_two_clock_changes_takes_effect_between_them() {
    let world = World::start("order");
    let shared = &world.runtime().shared;
    cooldown(&world, 2500);
    let mut changes = ChangeSet::new();
    changes.write("world.toml", world.folder.read("world.toml").into_bytes());
    let prepared = content::prepare(&shared.content.current(), changes).unwrap();
    let held = [world.stall(0), world.stall(1)];
    let first = shared.advance_clock(1000).unwrap();
    let Ok(sent) = shared.commit_content(prepared, Origin::Apply, 0) else {
        panic!("the commit is admitted");
    };
    let second = shared.advance_clock(1000).unwrap();
    // The host switched when it sent the commit; the shards take it when they get to it.
    assert_eq!(world.version(), 2);
    drop(held);
    world.tokio.block_on(async {
        assert_eq!(first.settled().await.unwrap(), GameTime::from_millis(1000));
        for done in sent.done {
            let run = tokio::time::timeout(WAIT, done.unwrap()).await.unwrap().unwrap();
            let report = run.report.unwrap();
            assert_eq!(report.version, ContentVersion::new(2));
            assert_eq!(
                report.at,
                GameTime::from_millis(1000),
                "taken after the first change, before the second"
            );
        }
        assert_eq!(second.settled().await.unwrap(), GameTime::from_millis(2000));
    });
    assert_eq!(world.shard_versions(), [2, 2]);
}

/// A shard with no room in its inbox refuses the commit: nothing changes, on the host or on any shard, and the
/// refusal is logged. Once the shard catches up, the same change applies.
#[test]
fn a_busy_shard_refuses_the_commit_and_nothing_changes() {
    let world = World::start_with("busy", |config| config.inbox_limit = 1, Vec::new());
    cooldown(&world, 2500);
    let held = world.stall(1);
    // The held thread took the stall; the next message from the outside fills its one place.
    world
        .runtime()
        .shared
        .hub
        .send_admitted(1, Envelope::Task(Box::new(|_| {})))
        .unwrap();
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "refused", "{answer}");
    assert!(answer["reason"].as_str().unwrap().contains("busy"), "{answer}");
    assert_eq!(answer["version"], 1);
    assert_eq!(world.version(), 1);
    assert_eq!(world.runtime().shared.content.versions().list().len(), 1);
    let changes = world.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["result"], "refused");
    drop(held);
    assert_eq!(world.shard_versions(), [1, 1]);
    // Shard 0's place was given back: the same change applies now.
    assert_eq!(world.ok("content.apply", json!({}))["result"], "applied");
    assert_eq!(world.shard_versions(), [2, 2]);
}

/// The commit cannot fail once sent: a poisoned shard is reported `gone`, the other one commits and settles.
#[test]
fn a_poisoned_shard_is_reported_gone_and_the_other_commits() {
    let world = World::start("poisoned");
    let poisoned = world.tokio.block_on(world.runtime().command(
        ChannelId::new(2),
        "bomb",
        "",
        CommandCaller::Operator,
    ));
    assert!(poisoned.is_err(), "{poisoned:?}");
    assert_eq!(world.runtime().shared.hub.shards[1].state(), ShardState::Poisoned);
    cooldown(&world, 2500);
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(answer["impact"][1]["state"], "gone");
    assert_eq!(answer["shards"][0]["state"], "settled");
    assert_eq!(answer["shards"][1]["state"], "gone");
    let warnings = answer["warnings"].as_array().unwrap();
    assert!(
        warnings.iter().any(|w| w.as_str().unwrap().contains("shard 1 is gone")),
        "{answer}"
    );
    assert_eq!(world.version(), 2);
}

/// A refused folder changes nothing and says file and reason; its dry run is refused the same way and not logged.
#[test]
fn a_refused_change_set_changes_nothing() {
    let world = World::start("refused");
    let digest = world.runtime().shared.content.current().digest();
    world.folder.edit("portals/portals.toml", "to_map = 2", "to_map = 99");
    let plan = world.ok("content.plan", json!({}));
    assert_eq!(plan["result"], "refused", "{plan}");
    assert!(world.changes().is_empty(), "a dry run is not a change: no line");
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "refused", "{answer}");
    assert_eq!(answer["reason"], "the content is refused");
    let problems = answer["problems"].as_array().unwrap();
    assert!(!problems.is_empty());
    assert!(problems.iter().all(|p| p["file"] == "portals/portals.toml"), "{answer}");
    assert_eq!(world.version(), 1);
    assert_eq!(world.runtime().shared.content.current().digest(), digest);
    assert_eq!(world.shard_versions(), [1, 1]);
    let changes = world.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["result"], "refused");
    assert_eq!(changes[0]["problems"], answer["problems"]);
}

/// A dry run changes nothing and stages its plan; `content.apply plan=<id>` commits exactly what it showed, whatever
/// the folder says by then; a plan is committed once.
#[test]
fn a_dry_run_changes_nothing_and_its_plan_commits_as_shown() {
    let world = World::start("plan");
    cooldown(&world, 2500);
    let plan = world.ok("content.plan", json!({}));
    assert_eq!(plan["result"], "planned", "{plan}");
    assert_eq!(plan["plan"], 1);
    assert_eq!(plan["version"], 2);
    let impact = plan["impact"].as_array().unwrap();
    assert_eq!(impact.len(), 2);
    assert!(impact.iter().all(|shard| shard["state"] == "answered"), "{plan}");
    assert_eq!(
        plan["readers"],
        json!([{ "part": "world_settings", "readers": [{ "system": "engine", "policy": "read_at_use" }], "reconcilers": [] }])
    );
    assert_eq!(world.version(), 1);
    assert_eq!(world.shard_versions(), [1, 1]);
    assert!(world.changes().is_empty());
    assert_eq!(world.ok("content.status", json!({}))["plan"]["plan"], 1);

    cooldown(&world, 3000);
    let answer = world.ok("content.apply", json!({ "plan": 1 }));
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(
        answer["digest"], plan["digest"],
        "what the plan showed, not the folder's later edit"
    );
    assert_eq!(world.shard_versions(), [2, 2]);
    let again = world.ok("content.apply", json!({ "plan": 1 }));
    assert_eq!(again["result"], "refused");
    assert_eq!(again["reason"], "there is no staged plan 1");
    // The folder's later edit is a change of its own.
    assert_eq!(world.ok("content.apply", json!({}))["version"], 3);
}

/// A rollback is a new version with the old one's digest, through the same pipeline; a version not kept is refused.
#[test]
fn a_rollback_brings_back_an_earlier_version() {
    let world = World::start("rollback");
    let first = world.runtime().shared.content.current().digest();
    cooldown(&world, 2500);
    assert_eq!(world.ok("content.apply", json!({}))["version"], 2);
    let answer = world.ok("content.rollback", json!({ "version": 1 }));
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(
        (answer["version"].clone(), answer["previous"].clone()),
        (json!(3), json!(2))
    );
    assert_eq!(answer["digest"], format!("{first:016x}"));
    assert_eq!(
        (answer["origin"].clone(), answer["rollback_to"].clone()),
        (json!("rollback"), json!(1))
    );
    assert_eq!(world.shard_versions(), [3, 3]);
    let refused = world.ok("content.rollback", json!({ "version": 9 }));
    assert_eq!(refused["result"], "refused");
    assert!(
        refused["reason"].as_str().unwrap().contains("not retained"),
        "{refused}"
    );
    assert_eq!(world.changes().len(), 3);
}

/// One reload at a time: a command that finds the service's lock taken is refused, and nothing runs.
#[test]
fn a_second_reload_is_refused_as_busy() {
    let world = World::start("lock");
    cooldown(&world, 2500);
    let held = world.runtime().shared.content.reloading.try_lock().unwrap();
    for command in ["content.apply", "content.plan"] {
        assert!(
            matches!(
                world.call(command, json!({})),
                Err(CallError::Command(CommandError::Refused(_)))
            ),
            "{command}"
        );
    }
    assert!(world.ok("content.status", json!({}))["reloading"].as_bool().unwrap());
    drop(held);
    assert_eq!(world.version(), 1);
    assert_eq!(world.ok("content.apply", json!({}))["result"], "applied");
}

/// The owner's answer (plan, last section): a release may remove a map characters are saved on; the dry run says how
/// many, as a warning, and the apply goes on.
#[test]
fn removing_a_map_warns_about_the_characters_saved_on_it() {
    const CORRIDOR: MapId = MapId::new(3);
    let world = World::start_with("saved", |_| {}, vec![(CORRIDOR, 2), (MapId::new(2), 7)]);
    let removal = content::probe::remove_map(&world.runtime().shared.content.current(), CORRIDOR).unwrap();
    world.folder.apply(&removal);
    let plan = world.ok("content.plan", json!({}));
    assert_eq!(plan["result"], "planned", "{plan}");
    assert_eq!(plan["saved"], json!([{ "map": 3, "characters": 2 }]));
    assert_eq!(plan["diff"]["parts"]["map_grid"]["removed"], json!([3]));
    let warnings = plan["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{plan}");
    assert!(
        warnings[0]
            .as_str()
            .unwrap()
            .starts_with("2 character(s) are saved on map 3")
    );
    let answer = world.ok("content.apply", json!({ "plan": plan["plan"].clone() }));
    assert_eq!(answer["result"], "applied", "{answer}");
    assert!(world.runtime().shared.content.current().map(CORRIDOR).is_none());
}

/// The change log's file gets one line per change; `content.status` shows the last ones.
#[test]
fn the_change_log_file_gets_a_line_per_change() {
    let log = std::env::temp_dir().join(format!("nosvibe-service-log-{}.jsonl", std::process::id()));
    let _ = fs::remove_file(&log);
    let path = log.clone();
    let world = World::start_with("log", move |config| config.content.log = Some(path), Vec::new());
    cooldown(&world, 2500);
    world.ok("content.apply", json!({}));
    world.folder.edit("portals/portals.toml", "to_map = 2", "to_map = 99");
    world.ok("content.apply", json!({}));
    let lines: Vec<Value> = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let _ = fs::remove_file(&log);
    let results: Vec<_> = lines.iter().map(|line| line["result"].clone()).collect();
    assert_eq!(results, [json!("applied"), json!("refused")]);
    assert!(lines[0]["stages_us"]["commit"].is_u64());
}

/// The watcher applies an edit of the folder by itself (origin `watch`), well within 2 s at a short look interval.
#[test]
fn the_watcher_applies_an_edit() {
    let world = World::start_with(
        "watch",
        |config| {
            config.content.watch = true;
            config.content.watch_ms = 20;
        },
        Vec::new(),
    );
    let deadline = std::time::Instant::now() + WAIT;
    // Its first look counts as a change, which finds nothing to apply.
    while world.ok("content.status", json!({}))["watcher"]["reloads"].as_u64() < Some(1) {
        assert!(std::time::Instant::now() < deadline, "the watcher looks");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(world.version(), 1);
    cooldown(&world, 2500);
    while world.version() < 2 {
        assert!(std::time::Instant::now() < deadline, "the watcher applies the edit");
        std::thread::sleep(Duration::from_millis(10));
    }
    let changes = world.changes();
    assert_eq!(
        (changes[0]["origin"].clone(), changes[0]["caller"].clone()),
        (json!("watch"), json!("watcher"))
    );
    // The commit reached the shards (their settling is the watcher's reload's, which may still run).
    while world.shard_versions() != [2, 2] {
        assert!(std::time::Instant::now() < deadline, "the shards take the commit");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The commit is refused once the world stops, and a commit refused as stale changes nothing.
#[test]
fn a_commit_is_refused_while_the_world_stops_or_when_stale() {
    let world = World::start("stopping");
    let shared = &world.runtime().shared;
    let current: Arc<Content> = shared.content.current();
    let mut changes = ChangeSet::new();
    cooldown(&world, 2500);
    changes.write("world.toml", world.folder.read("world.toml").into_bytes());
    let prepared = content::prepare(&current, changes.clone()).unwrap();
    let again = content::prepare(&current, changes).unwrap();
    assert!(shared.commit_content(prepared, Origin::Apply, 0).is_ok());
    // Prepared against version 1, the current is 2.
    assert!(matches!(
        shared.commit_content(again, Origin::Apply, 0),
        Err(CommitRefused::Stale(_))
    ));
    assert_eq!(world.version(), 2);
    shared.hub.begin_stop();
    let next = content::prepare(&shared.content.current(), ChangeSet::new()).unwrap();
    assert!(matches!(
        shared.commit_content(next, Origin::Apply, 0),
        Err(CommitRefused::Stopping)
    ));
    assert_eq!(world.version(), 2);
}
