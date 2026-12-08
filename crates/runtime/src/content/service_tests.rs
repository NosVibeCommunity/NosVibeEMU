//! The content service over the real runtime (`docs/spec/content/reload.md` §4, §6): two shards on a copy of the
//! synthetic content in a scratch folder, the commands through the command set, and the commit's ordering, admission
//! and settling seen from the shard threads.

use super::service::{self, Asker, Candidate, CommitRefused, Ended, Wanted};
use super::watch;
use crate::config::{ClockMode, ContentWaits, RuntimeConfig};
use crate::host::{Envelope, ShardHost};
use crate::hub::ShardState;
use crate::runtime::Runtime;
use content::CellPos;
use content::{ChangeSet, Content, ContentVersion, Origin};
use control::{CallError, CommandsBuilder, Control, Mode};
use game_api::items::NoItemId;
use game_api::{
    Access, ChatForm, CommandError, CommandSpec, Param, ParamKind, Reach, Registrar, RegistryBuilder, Role,
};
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot, ItemInstanceId, ItemVnum, MapId};
use persistence::{
    Character, CharacterRepository, CharacterSnapshot, CreateCharacterError, IdRun, ItemRepository, NewCharacter,
    ReplaceAccount, ReplaceCharactersError, Replaced, RepoFuture, Repositories, SaveCharacterError, StoredItemEvent,
    Timestamp,
};
use serde_json::{Value, json};
use shard::record::Event;
use shard::{CharacterRecord, CommandCaller, Inbound};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
use tokio::sync::Semaphore;
use world::GameTime;

const SYNTHETIC: &str = "../../synthetic-content";
const WAIT: Duration = Duration::from_secs(10);

/// Copies a content folder's files (`.toml`, `.bin`, `.txt`) and folders, but its drawings.
fn copy_content(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let text = name.to_string_lossy();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() && text != "drawings" {
            copy_content(&entry.path(), &to.join(&name));
        } else if kind.is_file() && [".toml", ".bin", ".txt"].iter().any(|end| text.ends_with(end)) {
            fs::copy(entry.path(), to.join(&name)).unwrap();
        }
    }
}

/// A copy of the synthetic content's files in a scratch folder, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nosvibe-service-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join(SYNTHETIC);
        copy_content(&from, &root);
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
        chat: ChatForm::Generic,
        access: Access {
            role: Role::Administrator,
            changes_state: true,
        },
        handler: |_, _| std::panic::panic_any(Bomb),
    });
}

/// A system with a `make vnum=<item>` command, a way items are made: every player on every shard is given one of the
/// item, its number from `Ctx::new_item_id`; each shard answers, per player, `made` or why not (`removing`,
/// `exhausted`).
fn maker(r: &mut Registrar<'_>) {
    const MAKE_PARAMS: &[Param] = &[Param::required("vnum", ParamKind::Integer, "the item")];
    r.command(CommandSpec {
        name: "make",
        summary: "gives everyone an item",
        aliases: &[],
        params: MAKE_PARAMS,
        reach: Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::Administrator,
            changes_state: true,
        },
        handler: |ctx, call| {
            let args = call.args();
            let vnum = args
                .required_number::<u32>("vnum")
                .map_err(|_| CommandError::Usage("make vnum=<item>"))?;
            let vnum = ItemVnum::new(vnum);
            let players: Vec<_> = ctx.world().players().map(|(key, _)| key).collect();
            let mut answers = Vec::new();
            for player in players {
                let answer = match ctx.new_item_id(vnum) {
                    Ok(id) => {
                        let item = world::items::ItemInstance::new(id, vnum, 1);
                        let items = ctx.player_mut(player).map(world::Player::items_mut);
                        match items.map(|items| items.add(item, ids::Pocket::Main, 1)) {
                            Some(Ok(_)) => "made",
                            _ => "full",
                        }
                    }
                    Err(NoItemId::Removing) => "removing",
                    Err(NoItemId::Exhausted) => "exhausted",
                };
                answers.push(format!("\"{answer}\""));
            }
            Ok(format!("[{}]", answers.join(",")))
        },
    });
}

/// A hold on the saved-references query: it says when it starts, then waits for a permit.
struct Gate {
    started: std::sync::Mutex<mpsc::Sender<()>>,
    proceed: Semaphore,
}

impl Gate {
    fn new() -> (Arc<Self>, mpsc::Receiver<()>) {
        let (started, starts) = mpsc::channel();
        let gate = Self {
            started: std::sync::Mutex::new(started),
            proceed: Semaphore::new(0),
        };
        (Arc::new(gate), starts)
    }

    fn open(&self) {
        self.proceed.add_permits(Semaphore::MAX_PERMITS / 2);
    }

    /// Lets one query through.
    fn step(&self) {
        self.proceed.add_permits(1);
    }
}

/// The characters' store, answering `count_on_maps` from a fixed list (the store's own query is `persistence`'s,
/// tested there in both backends), held by a gate if given; the rest is the in-memory store's.
struct Saved {
    inner: Arc<dyn CharacterRepository>,
    on: Vec<(MapId, u64)>,
    gate: Option<Arc<Gate>>,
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

    fn save_characters(&self, parts: [(CharacterSnapshot, u64); 2]) -> RepoFuture<'_, (), persistence::SaveJointError> {
        self.inner.save_characters(parts)
    }

    fn save_character_with(
        &self,
        snapshot: CharacterSnapshot,
        version: u64,
        write: persistence::RealmWrite,
    ) -> RepoFuture<'_, (), SaveCharacterError> {
        self.inner.save_character_with(snapshot, version, write)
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
        let gate = self.gate.clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.started.lock().unwrap().send(());
                gate.proceed.acquire().await.unwrap().forget();
            }
            Ok(counts)
        })
    }
}

/// The items' store, answering `count_by_vnum` from a fixed list (the store's own query is `persistence`'s, tested
/// there in both backends); the rest is the in-memory store's.
struct SavedItems {
    inner: Arc<dyn ItemRepository>,
    on: Vec<(ItemVnum, u64)>,
    gate: Option<Arc<Gate>>,
}

impl ItemRepository for SavedItems {
    fn reserve_item_ids(&self, count: u32) -> RepoFuture<'_, Vec<IdRun>> {
        self.inner.reserve_item_ids(count)
    }

    fn count_by_vnum<'a>(&'a self, vnums: &'a [ItemVnum]) -> RepoFuture<'a, Vec<(ItemVnum, u64)>> {
        let counts = self
            .on
            .iter()
            .copied()
            .filter(|(vnum, _)| vnums.contains(vnum))
            .collect();
        let gate = self.gate.clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.started.lock().unwrap().send(());
                gate.proceed.acquire().await.unwrap().forget();
            }
            Ok(counts)
        })
    }

    fn item_events(&self, item: ItemInstanceId) -> RepoFuture<'_, Vec<StoredItemEvent>> {
        self.inner.item_events(item)
    }

    fn tattoo_events(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredItemEvent>> {
        self.inner.tattoo_events(character)
    }

    fn audit<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<persistence::AuditData>> {
        self.inner.audit(name)
    }

    fn audit_realm(&self) -> RepoFuture<'_, persistence::RealmAuditData> {
        self.inner.audit_realm()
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
        Self::start_gated(name, adjust, saved, None, Vec::new())
    }

    /// A world whose store holds `items` saved instances of each item.
    fn start_with_items(name: &str, adjust: impl FnOnce(&mut RuntimeConfig), items: Vec<(ItemVnum, u64)>) -> Self {
        Self::start_gated(name, adjust, Vec::new(), None, items)
    }

    fn start_gated(
        name: &str,
        adjust: impl FnOnce(&mut RuntimeConfig),
        saved: Vec<(MapId, u64)>,
        gate: Option<Arc<Gate>>,
        saved_items: Vec<(ItemVnum, u64)>,
    ) -> Self {
        Self::start_full(name, adjust, saved, gate, saved_items, None)
    }

    fn start_full(
        name: &str,
        adjust: impl FnOnce(&mut RuntimeConfig),
        saved: Vec<(MapId, u64)>,
        gate: Option<Arc<Gate>>,
        saved_items: Vec<(ItemVnum, u64)>,
        items_gate: Option<Arc<Gate>>,
    ) -> Self {
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let folder = Folder::new(name);
        let content = content::load(&folder.0).unwrap();
        let mut registry = RegistryBuilder::new();
        registry.add("bomb", bomb);
        registry.add("maker", maker);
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
                gate,
            }),
            items: Arc::new(SavedItems {
                inner: memory.items,
                on: saved_items,
                gate: items_gate,
            }),
            realm: memory.realm,
        };
        let runtime = tokio
            .block_on(Runtime::start(
                &config,
                Arc::new(content),
                Arc::new(registry),
                &repos,
                tokio.handle().clone(),
            ))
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

    /// The version each shard runs (a shard whose inbox is still full, just released, is asked again).
    fn shard_versions(&self) -> Vec<u64> {
        let deadline = std::time::Instant::now() + WAIT;
        (0..2)
            .map(|shard| {
                loop {
                    let asked = self.tokio.block_on(
                        self.runtime()
                            .shared
                            .hub
                            .ask(shard, |host| host.shard.content().version().get()),
                    );
                    match asked {
                        Err(crate::runtime::RuntimeError::Busy) if std::time::Instant::now() < deadline => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        asked => break asked.unwrap(),
                    }
                }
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

    /// The staged plan's ID, as `content.status` shows it.
    fn staged(&self) -> Value {
        self.ok("content.status", json!({}))["plan"]["plan"].clone()
    }

    /// The change set that removes the corridor (map 3), written into the folder.
    fn remove_corridor(&self) {
        let removal = content::probe::remove_map(&self.runtime().shared.content.current(), CORRIDOR).unwrap();
        self.folder.apply(&removal);
    }

    /// A character entering `shard` on `map` at `cell` (channel 1 or 2), without a connection: its instance opens.
    fn enter(&self, shard: usize, id: u64, map: MapId, cell: CellPos) {
        self.enter_with(shard, id, map, cell, Vec::new());
    }

    /// [`Self::enter`], carrying an item of each of `vnums` (numbered from `id * 100`) in its main pocket.
    fn enter_with(&self, shard: usize, id: u64, map: MapId, cell: CellPos, vnums: Vec<ItemVnum>) {
        let items = world::items::ItemsSnapshot {
            items: vnums
                .into_iter()
                .zip(0..)
                .map(|(vnum, n)| {
                    let place = world::items::ItemPlace::Pocket(ids::Pocket::Main, n);
                    let instance =
                        world::items::ItemInstance::new(ItemInstanceId::new(id * 100 + u64::from(n)), vnum, 1);
                    (place, instance)
                })
                .collect(),
            ..world::items::ItemsSnapshot::default()
        };
        let channel = ChannelId::new(u8::try_from(shard).unwrap() + 1);
        self.tokio
            .block_on(self.runtime().shared.hub.ask(shard, move |host| {
                let now = host.task_time();
                let character = CharacterRecord {
                    id: CharacterId::new(id),
                    name: format!("probe{id}").into(),
                    class: ids::Class::Adventurer,
                    gender: ids::Gender::Male,
                    hair_style: ids::HairStyle::A,
                    hair_color: ids::HairColor::new(0),
                    level: 1,
                    job_level: 1,
                    hero_level: 0,
                    hp: 100,
                    mp: 100,
                    map,
                    cell,
                    items: Box::new(items),
                    progress: Default::default(),
                    save_version: 0,
                };
                host.handle(
                    Inbound::Enter {
                        session: world::SessionId::new(id),
                        account: AccountId::new(id),
                        role: world::Role::Player,
                        character,
                        save_floor: 0,
                        channel,
                        region: proto::Region::English,
                    },
                    now,
                );
            }))
            .unwrap();
    }
}

const CORRIDOR: MapId = MapId::new(3);

/// Short waits, for the tests that wait them out.
const SHORT: ContentWaits = ContentWaits {
    impact: Duration::from_millis(200),
    settle: Duration::from_millis(200),
    saved: Duration::from_millis(200),
    ask: Duration::from_millis(200),
};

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
    let candidate = Candidate::Prepared(Arc::new(prepared), ChangeSet::new());
    let Ok(sent) = shared.commit_content(candidate, Origin::Apply, 0) else {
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
    let held = world.runtime().shared.content.service.try_take().unwrap();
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
    let world = World::start_with("saved", |_| {}, vec![(CORRIDOR, 2), (MapId::new(2), 7)]);
    world.remove_corridor();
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

/// `reload.md` §2 (D67): removing an item definition with saved instances is a warning in development and refused in
/// production, where nothing changes; without saved instances it is a plain change.
#[test]
fn removing_an_item_with_saved_instances_warns_and_production_refuses_it() {
    let removal_warned = |answer: &Value| {
        answer["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning.as_str().unwrap().starts_with("item 1001 is removed"))
    };
    // Nobody keeps one: removed like any definition.
    let world = World::start_with_items("item-none", |config| config.content.production = true, Vec::new());
    remove_potion(&world);
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(
        answer["removed_items"],
        json!([{ "item": 1001, "saved": 0, "live": 0 }])
    );
    assert!(!removal_warned(&answer), "{answer}");

    let saved = vec![(ItemVnum::new(1001), 3)];
    let world = World::start_with_items("item-dev", |_| {}, saved.clone());
    remove_potion(&world);
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(
        answer["removed_items"],
        json!([{ "item": 1001, "saved": 3, "live": 0 }])
    );
    assert!(removal_warned(&answer), "{answer}");

    let world = World::start_with_items("item-production", |config| config.content.production = true, saved);
    remove_potion(&world);
    let version = world.runtime().shared.content.current().version();
    let plan = world.ok("content.plan", json!({}));
    let warnings = plan["warnings"].as_array().unwrap();
    assert!(
        warnings.iter().any(|warning| warning
            .as_str()
            .unwrap()
            .starts_with("an apply of this plan would be refused")),
        "{plan}"
    );
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "refused", "{answer}");
    assert!(
        answer["reason"]
            .as_str()
            .unwrap()
            .starts_with("production refuses removing item definitions")
    );
    assert_eq!(world.runtime().shared.content.current().version(), version);
}

/// Writes the synthetic content's items without potion 1001.
fn remove_potion(world: &World) {
    let items = world.folder.read("items/01.toml");
    let start = items.find("[[item]]\nid = 1001").unwrap();
    let end = items[start + 1..]
        .find("[[item]]")
        .map_or(items.len(), |at| start + 1 + at);
    world
        .folder
        .write("items/01.toml", &format!("{}{}", &items[..start], &items[end..]));
}

/// Y2: a live instance a shard's player holds counts as one saved: production refuses the removal, and the dry run
/// shows it.
#[test]
fn production_refuses_removing_an_item_a_shard_holds_live() {
    let world = World::start_with_items("item-live", |config| config.content.production = true, Vec::new());
    world.enter_with(1, 7, MapId::new(1), CellPos::new(1, 1), vec![ItemVnum::new(1001)]);
    remove_potion(&world);
    let version = world.runtime().shared.content.current().version();
    let plan = world.ok("content.plan", json!({}));
    assert_eq!(
        plan["removed_items"],
        json!([{ "item": 1001, "saved": 0, "live": 1 }]),
        "{plan}"
    );
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "refused", "{answer}");
    let reason = answer["reason"].as_str().unwrap();
    assert!(
        reason.starts_with("production refuses removing item definitions with instances"),
        "{reason}"
    );
    assert_eq!(world.runtime().shared.content.current().version(), version);
}

/// Y2: an instance made in a shard after the dry run counted none (here while the store counts the saved ones) is
/// counted again at the commit: production refuses, nothing changes.
#[test]
fn an_item_made_between_the_dry_run_and_the_commit_refuses_the_removal() {
    let (gate, starts) = Gate::new();
    let world = World::start_full(
        "item-raced",
        |config| config.content.production = true,
        Vec::new(),
        None,
        Vec::new(),
        Some(Arc::clone(&gate)),
    );
    remove_potion(&world);
    let version = world.runtime().shared.content.current().version();
    let control = Arc::clone(&world.control);
    let apply = world
        .tokio
        .spawn(async move { control.call_json("content.apply", &serde_json::Map::new()).await });
    // The dry run asked the shards (none holds one) and now counts the saved ones: an item is made meanwhile.
    starts.recv_timeout(WAIT).unwrap();
    world.enter_with(0, 8, MapId::new(1), CellPos::new(1, 1), vec![ItemVnum::new(1001)]);
    gate.open();
    let answer: Value = serde_json::from_str(&world.tokio.block_on(apply).unwrap().unwrap()).unwrap();
    assert_eq!(answer["result"], "refused", "{answer}");
    let reason = answer["reason"].as_str().unwrap();
    assert!(reason.contains("1 found at the commit (1 live"), "{reason}");
    assert_eq!(world.runtime().shared.content.current().version(), version);
}

/// PR #12 P3: a production commit that removes an item blocks it in every shard before its last count, so none is
/// made between that count and the commit (a creation then is refused); the commit lifts the block.
#[test]
fn no_removed_item_is_made_between_the_last_count_and_the_commit() {
    let (gate, starts) = Gate::new();
    let world = World::start_full(
        "item-blocked",
        |config| config.content.production = true,
        Vec::new(),
        None,
        Vec::new(),
        Some(Arc::clone(&gate)),
    );
    world.enter_with(0, 8, MapId::new(1), CellPos::new(1, 1), Vec::new());
    remove_potion(&world);
    let control = Arc::clone(&world.control);
    let apply = world
        .tokio
        .spawn(async move { control.call_json("content.apply", &serde_json::Map::new()).await });
    // The dry run's count of the saved instances, then the commit's: by then every shard counted its live ones.
    starts.recv_timeout(WAIT).unwrap();
    gate.step();
    starts.recv_timeout(WAIT).unwrap();
    assert_eq!(make(&world, 0, 1001), json!(["removing"]));
    // Other items are made.
    assert_eq!(make(&world, 0, 1002), json!(["made"]));
    gate.open();
    let answer: Value = serde_json::from_str(&world.tokio.block_on(apply).unwrap().unwrap()).unwrap();
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(world.shard_versions(), [2, 2]);
    // The commit lifted the block (here a rule that does not look at the content makes one: it would be inert).
    assert_eq!(make(&world, 0, 1001), json!(["made"]));
}

/// PR #12 P3: a removal refused at the commit lifts the block in every shard: the item is made again.
#[test]
fn a_removal_refused_at_the_commit_lifts_the_block() {
    let (gate, starts) = Gate::new();
    let world = World::start_full(
        "item-unblocked",
        |config| config.content.production = true,
        Vec::new(),
        None,
        Vec::new(),
        Some(Arc::clone(&gate)),
    );
    world.enter_with(1, 9, MapId::new(1), CellPos::new(1, 1), Vec::new());
    remove_potion(&world);
    let version = world.runtime().shared.content.current().version();
    let control = Arc::clone(&world.control);
    let apply = world
        .tokio
        .spawn(async move { control.call_json("content.apply", &serde_json::Map::new()).await });
    // An instance is made after the dry run's count of the live ones: the commit's count finds it.
    starts.recv_timeout(WAIT).unwrap();
    world.enter_with(0, 8, MapId::new(1), CellPos::new(1, 1), vec![ItemVnum::new(1001)]);
    gate.open();
    let answer: Value = serde_json::from_str(&world.tokio.block_on(apply).unwrap().unwrap()).unwrap();
    assert_eq!(answer["result"], "refused", "{answer}");
    assert_eq!(world.runtime().shared.content.current().version(), version);
    assert_eq!(
        (make(&world, 0, 1001), make(&world, 1, 1001)),
        (json!(["made"]), json!(["made"]))
    );
}

/// Writes the synthetic content without material 1002, a starting item of the adventurer, and without its starting
/// entry: a change the validation accepts (`world.toml` no longer names it).
fn remove_starting_material(world: &World) {
    let items = world.folder.read("items/01.toml");
    let start = items.find("[[item]]\nid = 1002").unwrap();
    let end = items[start + 1..]
        .find("[[item]]")
        .map_or(items.len(), |at| start + 1 + at);
    world
        .folder
        .write("items/01.toml", &format!("{}{}", &items[..start], &items[end..]));
    world.folder.edit(
        "world.toml",
        "[[start.items]]\nclass = \"adventurer\"\nitem = 1002\namount = 6\n\n",
        "",
    );
}

/// The adventurer's starting items as the runtime's gate gives them to the lobby, with its hold.
fn adventurer_start(world: &World) -> Result<lobby::StartingItems, &'static str> {
    world.runtime().gate().starting_items(ids::Class::Adventurer)
}

fn vnums_of(starting: &lobby::StartingItems) -> Vec<u32> {
    starting.items.iter().map(|item| item.values.vnum.get()).collect()
}

/// PR #12 P3: the lobby's character creations are blocked too: between a production commit's last count and the
/// commit, a creation whose starting items name a removed item is refused; others are made; the commit lifts it.
#[test]
fn a_character_creation_naming_a_removed_starting_item_waits_for_the_commit() {
    let (gate, starts) = Gate::new();
    let world = World::start_full(
        "start-blocked",
        |config| config.content.production = true,
        Vec::new(),
        None,
        Vec::new(),
        Some(Arc::clone(&gate)),
    );
    assert!(vnums_of(&adventurer_start(&world).unwrap()).contains(&1002));
    remove_starting_material(&world);
    let control = Arc::clone(&world.control);
    let apply = world
        .tokio
        .spawn(async move { control.call_json("content.apply", &serde_json::Map::new()).await });
    starts.recv_timeout(WAIT).unwrap();
    gate.step();
    starts.recv_timeout(WAIT).unwrap();
    assert_eq!(
        adventurer_start(&world).unwrap_err(),
        "a content change removes a starting item now; try again"
    );
    let martial = world
        .runtime()
        .gate()
        .starting_items(ids::Class::MartialArtist)
        .unwrap();
    assert_eq!(vnums_of(&martial), [901], "not blocked");
    drop(martial);
    gate.open();
    let answer: Value = serde_json::from_str(&world.tokio.block_on(apply).unwrap().unwrap()).unwrap();
    assert_eq!(answer["result"], "applied", "{answer}");
    assert!(
        !vnums_of(&adventurer_start(&world).unwrap()).contains(&1002),
        "the new version's"
    );
}

/// PR #12 P3: a creation that read its starting items before the block is waited for, so it is stored before the
/// commit counts the stored instances: one that does not end in time refuses the commit (and the block is lifted);
/// once it ended, the removal goes through.
#[test]
fn a_removal_waits_for_the_creations_that_read_their_starting_items() {
    let world = World::start_with_items(
        "start-held",
        |config| {
            config.content.production = true;
            config.content.waits.saved = Duration::from_millis(200);
        },
        Vec::new(),
    );
    let held = adventurer_start(&world).unwrap();
    remove_starting_material(&world);
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "refused", "{answer}");
    assert!(
        answer["reason"]
            .as_str()
            .unwrap()
            .starts_with("a character creation did not end within 200 ms"),
        "{answer}"
    );
    // Lifted: a creation reads the version it runs, which still has the material.
    assert!(vnums_of(&adventurer_start(&world).unwrap()).contains(&1002));
    drop(held);
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "applied", "{answer}");
}

/// Sets the test's look at each shard's item block just before it is queued (`service::ItemBlock::set`).
fn hook_blocks(world: &World, hook: impl Fn(usize) + Send + Sync + 'static) {
    *world.runtime().shared.content.before_block.0.lock().unwrap() = Some(Arc::new(hook));
}

/// PR #12 Q1: a shard's block request delayed before it is queued, past the commit count's deadline, refuses the
/// reload; the block must not reach the shard after the reload's lift (it would refuse the item for ever): once the
/// delayed request is done with, the item is made on every shard.
#[test]
fn a_block_delayed_past_a_refused_removal_does_not_outlast_it() {
    let world = World::start_with_items(
        "block-delayed",
        |config| {
            config.content.production = true;
            config.content.waits.impact = Duration::from_millis(500);
        },
        Vec::new(),
    );
    world.enter_with(0, 8, MapId::new(1), CellPos::new(1, 1), Vec::new());
    world.enter_with(1, 9, MapId::new(1), CellPos::new(1, 1), Vec::new());
    remove_potion(&world);
    let version = world.runtime().shared.content.current().version();
    let (delayed, done) = mpsc::channel();
    let delayed = std::sync::Mutex::new(delayed);
    hook_blocks(&world, move |shard| {
        if shard == 1 {
            std::thread::sleep(Duration::from_millis(1000));
            let _ = delayed.lock().unwrap().send(());
        }
    });
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "refused", "{answer}");
    assert!(
        answer["reason"].as_str().unwrap().starts_with("a shard did not count"),
        "{answer}"
    );
    assert_eq!(world.runtime().shared.content.current().version(), version);
    // The delayed request is done with (a request still to be queued then would be by now).
    done.recv_timeout(WAIT).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        (make(&world, 0, 1001), make(&world, 1, 1001)),
        (json!(["made"]), json!(["made"]))
    );
}

/// PR #12 Q1: a removal whose caller is dropped while it waits for the shards' counts leaves no block, neither in the
/// shards (a block request still being queued then must not land after the lift) nor on the lobby's creations.
#[test]
fn a_removal_dropped_while_counting_leaves_no_block() {
    let (gate, starts) = Gate::new();
    let world = World::start_full(
        "block-dropped",
        |config| config.content.production = true,
        Vec::new(),
        None,
        Vec::new(),
        Some(Arc::clone(&gate)),
    );
    world.enter_with(0, 8, MapId::new(1), CellPos::new(1, 1), Vec::new());
    world.enter_with(1, 9, MapId::new(1), CellPos::new(1, 1), Vec::new());
    remove_starting_material(&world);
    let version = world.runtime().shared.content.current().version();
    let (reached, queuing) = mpsc::channel();
    let reached = std::sync::Mutex::new(reached);
    hook_blocks(&world, move |shard| {
        if shard == 1 {
            let _ = reached.lock().unwrap().send(());
            std::thread::sleep(Duration::from_millis(300));
        }
    });
    let shared = Arc::clone(&world.runtime().shared);
    let reload = world.tokio.spawn(async move {
        let held = shared.content.service.take().await;
        let asker = Asker {
            origin: Origin::Apply,
            caller: "operator".into(),
        };
        let wanted = Wanted::Folder {
            full: false,
            quiet: None,
        };
        service::reload(&shared, held, wanted, &asker, false).await
    });
    // The dry run's count of the saved instances: the shards answered the dry run. From now on shard 0 does not
    // answer its count until released, so the reload waits for it.
    starts.recv_timeout(WAIT).unwrap();
    let stalled = world.stall(0);
    gate.open();
    queuing.recv_timeout(WAIT).unwrap();
    reload.abort();
    assert!(world.tokio.block_on(reload).unwrap_err().is_cancelled());
    // Past the hook's delay: a request still to be queued then would be by now.
    std::thread::sleep(Duration::from_millis(400));
    drop(stalled);
    assert_eq!(world.runtime().shared.content.current().version(), version);
    assert!(!world.runtime().shared.content.service.running());
    assert_eq!(
        (make(&world, 0, 1002), make(&world, 1, 1002)),
        (json!(["made"]), json!(["made"]))
    );
    assert!(vnums_of(&adventurer_start(&world).unwrap()).contains(&1002));
}

/// What the test system's `make` answers on `shard` for `vnum`.
fn make(world: &World, shard: u8, vnum: u32) -> Value {
    let channel = ChannelId::new(shard + 1);
    let args = format!("vnum={vnum}");
    let answer = world
        .tokio
        .block_on(world.runtime().command(channel, "make", &args, CommandCaller::Operator))
        .unwrap()
        .unwrap();
    serde_json::from_str(&answer).unwrap()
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
    assert!(world.runtime().shared.content.log.flush(WAIT));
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
    // Each wait has its own deadline: under load one slow step must not eat the next one's time.
    let wait_until = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + WAIT;
        while !done() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    // Its first look counts as a change, which finds nothing to apply. The edit waits for that reload to end: its
    // count goes up when it is asked, not when it is done.
    wait_until("the watcher's first reload ends", &|| {
        let watcher = world.ok("content.status", json!({}))["watcher"].clone();
        watcher["reloads"].as_u64() >= Some(1) && watcher["reloading"] == json!(false)
    });
    assert_eq!(world.version(), 1);
    cooldown(&world, 2500);
    wait_until("the watcher applies the edit", &|| world.version() >= 2);
    // The new version is the host's before the reload logs its line (the line waits for the shards' settling): the
    // log is read once it holds the line, not at the version (council P5A, Z22: under load the log was still empty).
    wait_until("the change log has the watcher's line", &|| !world.changes().is_empty());
    let changes = world.changes();
    assert_eq!(
        (changes[0]["origin"].clone(), changes[0]["caller"].clone()),
        (json!("watch"), json!("watcher"))
    );
    // The commit reached the shards (their settling is the watcher's reload's, which may still run).
    wait_until("the shards take the commit", &|| world.shard_versions() == [2, 2]);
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
    let candidate = |content: &Content, changes: ChangeSet| {
        Candidate::Prepared(Arc::new(content::prepare(content, changes).unwrap()), ChangeSet::new())
    };
    let prepared = candidate(&current, changes.clone());
    let again = candidate(&current, changes);
    assert!(shared.commit_content(prepared, Origin::Apply, 0).is_ok());
    // Prepared against version 1, the current is 2.
    assert!(matches!(
        shared.commit_content(again, Origin::Apply, 0),
        Err((CommitRefused::Stale(_), Some(_)))
    ));
    assert_eq!(world.version(), 2);
    shared.hub.begin_stop();
    let next = candidate(&shared.content.current(), ChangeSet::new());
    assert!(matches!(
        shared.commit_content(next, Origin::Apply, 0),
        Err((CommitRefused::Stopping, Some(_)))
    ));
    assert_eq!(world.version(), 2);
}

/// Reload.md §6 (council P3B, U1): a staged plan commits what it showed, once: a refusal for a busy shard leaves it
/// staged, and the same plan applies once the shard caught up.
#[test]
fn a_plan_refused_for_a_busy_shard_stays_staged_and_applies_on_retry() {
    let world = World::start_with("plan-busy", |config| config.inbox_limit = 1, Vec::new());
    cooldown(&world, 2500);
    let plan = world.ok("content.plan", json!({}));
    assert_eq!(plan["plan"], 1, "{plan}");
    let held = world.stall(1);
    world
        .runtime()
        .shared
        .hub
        .send_admitted(1, Envelope::Task(Box::new(|_| {})))
        .unwrap();
    let refused = world.ok("content.apply", json!({ "plan": 1 }));
    assert_eq!(refused["result"], "refused", "{refused}");
    assert!(refused["reason"].as_str().unwrap().contains("busy"), "{refused}");
    assert_eq!(world.staged(), 1, "the plan stays staged");
    // The refusal is logged with what was shown.
    let changes = world.changes();
    assert_eq!(changes[0]["files"][0]["path"], "world.toml");
    assert_eq!(changes[0]["diff"]["world_settings"], true);
    drop(held);
    assert_eq!(world.shard_versions(), [1, 1]);
    let applied = world.ok("content.apply", json!({ "plan": 1 }));
    assert_eq!(applied["result"], "applied", "{applied}");
    assert_eq!(applied["digest"], plan["digest"]);
    assert_eq!(world.shard_versions(), [2, 2]);
    assert_eq!(world.staged(), Value::Null);
}

/// U1, U5, U16: a shard that does not answer the dry run in time refuses the apply (nothing changes; the refusal is
/// logged with the files and the diff), and the staged plan stays staged; a dry run it does not answer stages nothing.
#[test]
fn an_unanswered_dry_run_refuses_the_apply_and_keeps_the_plan() {
    let world = World::start_with("unanswered", |config| config.content.waits = SHORT, Vec::new());
    cooldown(&world, 2500);
    let plan = world.ok("content.plan", json!({}));
    assert_eq!(plan["plan"], 1, "{plan}");
    let held = world.stall(1);
    let refused = world.ok("content.apply", json!({ "plan": 1 }));
    assert_eq!(refused["result"], "refused", "{refused}");
    assert!(
        refused["reason"].as_str().unwrap().contains("did not answer"),
        "{refused}"
    );
    assert_eq!((world.version(), world.staged()), (1, json!(1)));
    let changes = world.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["files"][0]["path"], "world.toml");
    assert_eq!(changes[0]["diff"]["world_settings"], true);
    // A dry run not answered stages nothing, and the staged plan stays.
    let again = world.ok("content.plan", json!({}));
    assert_eq!(
        (again["result"].clone(), again["plan"].clone()),
        (json!("planned"), Value::Null)
    );
    assert_eq!(again["impact"][1]["state"], "unanswered");
    assert_eq!(world.staged(), 1);
    // A folder apply not answered is refused the same way.
    let folder = world.ok("content.apply", json!({}));
    assert_eq!(folder["result"], "refused", "{folder}");
    drop(held);
    assert_eq!(world.shard_versions(), [1, 1]);
    assert_eq!(world.ok("content.apply", json!({ "plan": 1 }))["result"], "applied");
    assert_eq!(world.shard_versions(), [2, 2]);
}

/// U5: what the shards answered decides, not who holds the candidate: a shard that missed the dry run's deadline and
/// answers while the saved references are counted does not let the apply through.
#[test]
fn a_shard_answering_after_the_deadline_does_not_let_the_apply_through() {
    let (gate, started) = Gate::new();
    let world = World::start_gated(
        "late",
        |config| config.content.waits = ContentWaits { saved: WAIT, ..SHORT },
        Vec::new(),
        Some(Arc::clone(&gate)),
        Vec::new(),
    );
    world.remove_corridor();
    let held = world.stall(1);
    std::thread::scope(|scope| {
        let apply = scope.spawn(|| world.ok("content.apply", json!({})));
        started.recv_timeout(WAIT).unwrap();
        // The shard answers now, during the saved references' query.
        drop(held);
        assert_eq!(world.shard_versions(), [1, 1]);
        gate.open();
        let answer = apply.join().unwrap();
        assert_eq!(answer["result"], "refused", "{answer}");
    });
    assert_eq!(world.version(), 1);
    assert_eq!(world.shard_versions(), [1, 1]);
}

/// U9: the saved references are counted within their wait: a database that does not answer gives `saved: null`
/// with a warning, and the reload goes on (the reload's lock is not held for ever).
#[test]
fn a_database_that_does_not_answer_gives_no_saved_count_and_the_reload_goes_on() {
    let (gate, _started) = Gate::new();
    let world = World::start_gated(
        "slow-db",
        |config| config.content.waits = SHORT,
        vec![(CORRIDOR, 2)],
        Some(gate),
        Vec::new(),
    );
    world.remove_corridor();
    let answer = world.ok("content.apply", json!({}));
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(answer["saved"], Value::Null);
    let warnings = answer["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.as_str().unwrap().contains("could not be counted")),
        "{answer}"
    );
    assert_eq!(world.shard_versions(), [2, 2]);
}

/// U16: a shard that does not settle within the wait is reported `unsettled`, with a warning; the commit stays, and
/// the shard takes it once it catches up.
#[test]
fn a_shard_that_does_not_settle_in_time_is_reported_unsettled_and_the_commit_stays() {
    let (gate, started) = Gate::new();
    let world = World::start_gated(
        "unsettled",
        |config| config.content.waits = ContentWaits { saved: WAIT, ..SHORT },
        Vec::new(),
        Some(Arc::clone(&gate)),
        Vec::new(),
    );
    world.remove_corridor();
    let answer = std::thread::scope(|scope| {
        let apply = scope.spawn(|| world.ok("content.apply", json!({})));
        // The dry run was answered; shard 1 is held before the commit reaches it.
        started.recv_timeout(WAIT).unwrap();
        let held = world.stall(1);
        gate.open();
        let answer = apply.join().unwrap();
        drop(held);
        answer
    });
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(answer["shards"][0]["state"], "settled");
    assert_eq!(answer["shards"][1]["state"], "unsettled");
    assert!(
        answer["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().starts_with("shard 1 did not settle")),
        "{answer}"
    );
    assert_eq!(world.version(), 2);
    assert_eq!(world.shard_versions(), [2, 2]);
}

/// U14 (with the shard's own drop of its queue, council P3A T12): a shard that stops with reconcile work queued
/// answers its commit at once, as stopped, rather than leaving the service to wait for it.
#[test]
fn a_shard_that_stops_with_work_queued_answers_its_commit_at_once() {
    let world = World::start("stops");
    world.enter(0, 1, CORRIDOR, CellPos::new(10, 2));
    let shared = &world.runtime().shared;
    let removal = content::probe::remove_map(&shared.content.current(), CORRIDOR).unwrap();
    let prepared = content::prepare(&shared.content.current(), removal).unwrap();
    let held = world.stall(0);
    let Ok(sent) = shared.commit_content(
        Candidate::Prepared(Arc::new(prepared), ChangeSet::new()),
        Origin::Apply,
        0,
    ) else {
        panic!("the commit is admitted");
    };
    // The stop is taken in the same step as the commit, before its reconcile work ran.
    shared.hub.send(0, Envelope::Message(Inbound::Shutdown)).unwrap();
    drop(held);
    let started = std::time::Instant::now();
    let mut done = sent.done.into_iter();
    let run = world.tokio.block_on(async {
        tokio::time::timeout(WAIT, done.next().unwrap().unwrap())
            .await
            .unwrap()
            .unwrap()
    });
    assert!(started.elapsed() < Duration::from_secs(2), "answered at once");
    let report = run.report.unwrap();
    assert_eq!(report.version, ContentVersion::new(2));
    let queued: u64 = report.counts.iter().map(|count| count.queued).sum();
    assert!(queued > 0, "{report:?}");
    assert_eq!(report.stale, queued, "the items left were dropped as stale: {report:?}");
    let pending = world
        .tokio
        .block_on(shared.hub.ask(0, |host| host.shard.reconciles_pending()))
        .unwrap();
    assert_eq!(pending, 0);
}

/// U13: a commit followed by a clock change: the commit's reconcile work runs at the time before the change, then the
/// change; never at the new time.
#[test]
fn reconcile_work_runs_before_a_clock_change_at_the_old_time() {
    let world = World::start("clock-order");
    world.enter(0, 1, CORRIDOR, CellPos::new(10, 2));
    let shared = &world.runtime().shared;
    world
        .tokio
        .block_on(shared.hub.ask(0, |host| host.shard.start_recording()))
        .unwrap()
        .unwrap();
    let removal = content::probe::remove_map(&shared.content.current(), CORRIDOR).unwrap();
    let prepared = content::prepare(&shared.content.current(), removal).unwrap();
    let held = world.stall(0);
    let Ok(sent) = shared.commit_content(
        Candidate::Prepared(Arc::new(prepared), ChangeSet::new()),
        Origin::Apply,
        0,
    ) else {
        panic!("the commit is admitted");
    };
    let advanced = shared.advance_clock(5000).unwrap();
    drop(held);
    world.tokio.block_on(async {
        for done in sent.done.into_iter().flatten() {
            tokio::time::timeout(WAIT, done).await.unwrap().unwrap();
        }
        assert_eq!(advanced.settled().await.unwrap(), GameTime::from_millis(5000));
    });
    let recording = world
        .tokio
        .block_on(shared.hub.ask(0, |host| host.shard.stop_recording()))
        .unwrap()
        .unwrap();
    let reconciles: Vec<GameTime> = recording
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Reconciles { at } => Some(*at),
            _ => None,
        })
        .collect();
    assert!(!reconciles.is_empty(), "{:?}", recording.events);
    assert!(
        reconciles.iter().all(|&at| at == GameTime::ZERO),
        "the reconcile ran at the commit's time: {reconciles:?}"
    );
}

/// U2: the stop and its messages go under the lock commits take: a shutdown that starts while a commit is being
/// sent waits for it, so every shard takes the commit before its stop.
#[test]
fn a_shutdown_waits_for_a_commit_being_sent() {
    let mut world = World::start("stop-commit");
    cooldown(&world, 2500);
    let held = [world.stall(0), world.stall(1)];
    let runtime = world.runtime.take().unwrap();
    let shared = Arc::clone(&runtime.shared);
    let changing = shared.global_change();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let stopping = world.tokio.spawn(runtime.shutdown(deadline));
    std::thread::sleep(Duration::from_millis(100));
    assert!(!shared.hub.stopping(), "the stop waits for the lock");
    drop(changing);
    // The stop begins once the lock is free; a commit asked after it is refused, nothing changes.
    let deadline = std::time::Instant::now() + WAIT;
    while !shared.hub.stopping() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut changes = ChangeSet::new();
    changes.write("world.toml", world.folder.read("world.toml").into_bytes());
    let prepared = content::prepare(&shared.content.current(), changes).unwrap();
    assert!(matches!(
        shared.commit_content(
            Candidate::Prepared(Arc::new(prepared), ChangeSet::new()),
            Origin::Apply,
            0
        ),
        Err((CommitRefused::Stopping, _))
    ));
    drop(held);
    world.tokio.block_on(stopping).unwrap();
    assert_eq!(shared.content.current().version().get(), 1);
}

/// U2: a commit sent before the stop reaches every shard ahead of the stop's message: each takes it (reports the new
/// version), none ignores it while the host runs it.
#[test]
fn a_commit_sent_before_the_stop_is_taken_by_every_shard() {
    let mut world = World::start("commit-stop");
    world.enter(0, 1, CORRIDOR, CellPos::new(10, 2));
    world.enter(1, 2, CORRIDOR, CellPos::new(10, 2));
    let held = [world.stall(0), world.stall(1)];
    let runtime = world.runtime.take().unwrap();
    let shared = Arc::clone(&runtime.shared);
    let removal = content::probe::remove_map(&shared.content.current(), CORRIDOR).unwrap();
    let prepared = content::prepare(&shared.content.current(), removal).unwrap();
    let Ok(sent) = shared.commit_content(
        Candidate::Prepared(Arc::new(prepared), ChangeSet::new()),
        Origin::Apply,
        0,
    ) else {
        panic!("the commit is admitted");
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let stopping = world.tokio.spawn(runtime.shutdown(deadline));
    drop(held);
    world.tokio.block_on(async {
        for done in sent.done {
            let run = tokio::time::timeout(WAIT, done.unwrap()).await.unwrap().unwrap();
            assert_eq!(run.report.unwrap().version, ContentVersion::new(2));
        }
    });
    world.tokio.block_on(stopping).unwrap();
}

/// U3: the watcher's reload reads the folder only as its quiet look saw it: a folder changed between that look and
/// the lock (or during the rescan) is not read into a version; the watcher waits for quiet again.
#[test]
fn a_watcher_reload_of_a_folder_changed_since_its_quiet_look_reads_nothing() {
    let world = World::start("moved");
    let shared = &world.runtime().shared;
    cooldown(&world, 2500);
    let quiet = watch::look(&world.folder.0);
    // A checkout starts while a manual reload holds the lock: one file of two is changed.
    world
        .folder
        .edit("portals/portals.toml", "x = 22\ny = 6", "x = 21\ny = 6");
    let asker = Asker {
        origin: Origin::Watch,
        caller: "watcher".into(),
    };
    let (ended, answer) = world.tokio.block_on(async {
        let held = shared.content.service.take().await;
        let wanted = Wanted::Folder {
            full: false,
            quiet: Some(quiet),
        };
        service::reload(shared, held, wanted, &asker, false).await
    });
    assert_eq!(ended, Ended::Moved, "{answer}");
    assert_eq!(world.version(), 1);
    assert!(world.changes().is_empty(), "nothing is logged");
    // Quiet again: the whole change.
    let quiet = watch::look(&world.folder.0);
    let (ended, answer) = world.tokio.block_on(async {
        let held = shared.content.service.take().await;
        let wanted = Wanted::Folder {
            full: false,
            quiet: Some(quiet),
        };
        service::reload(shared, held, wanted, &asker, false).await
    });
    assert_eq!(ended, Ended::Applied, "{answer}");
    let files: Vec<_> = answer["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].clone())
        .collect();
    assert_eq!(files, [json!("portals/portals.toml"), json!("world.toml")]);
}

/// U4: a reload the watcher asks for applies the folder's changes only, with the overlay the current version holds:
/// an overlay laid but not applied stays out of it (and the staged dry run of it stays what it showed), and
/// `content.apply` applies it.
#[test]
fn a_watcher_reload_keeps_the_applied_overlay_not_the_one_laid() {
    let world = World::start("watch-overlay");
    let shared = &world.runtime().shared;
    let text = world.folder.read("world.toml");
    let line = text.lines().find(|line| line.starts_with("cooldown_ms")).unwrap();
    let laid = json!({ "world.toml": text.replacen(line, "cooldown_ms = 2500", 1) });
    let overlay = world.ok("content.overlay", json!({ "files": laid }));
    assert_eq!(overlay["overlay"][0]["path"], "world.toml", "{overlay}");
    let plan = world.ok("content.plan", json!({}));
    assert_eq!(plan["plan"], 1, "{plan}");
    let asker = Asker {
        origin: Origin::Watch,
        caller: "watcher".into(),
    };
    let watched = |world: &World| {
        let quiet = watch::look(&world.folder.0);
        world.tokio.block_on(async {
            let held = shared.content.service.take().await;
            let wanted = Wanted::Folder {
                full: false,
                quiet: Some(quiet),
            };
            service::reload(shared, held, wanted, &asker, false).await
        })
    };
    // The watcher's first look: the folder did not change, the overlay laid is not applied.
    let (ended, answer) = watched(&world);
    assert_eq!(ended, Ended::Unchanged, "{answer}");
    assert_eq!((world.version(), world.staged()), (1, json!(1)));
    // A folder edit: the watcher applies it alone.
    world
        .folder
        .edit("portals/portals.toml", "x = 22\ny = 6", "x = 21\ny = 6");
    let (ended, answer) = watched(&world);
    assert_eq!(ended, Ended::Applied, "{answer}");
    assert_eq!(
        answer["files"],
        json!([{ "path": "portals/portals.toml", "bytes": world.folder.read("portals/portals.toml").len() }])
    );
    // content.apply applies the overlay laid; the watcher keeps it from then on.
    let applied = world.ok("content.apply", json!({}));
    assert_eq!(applied["files"][0]["path"], "world.toml", "{applied}");
    world
        .folder
        .edit("portals/portals.toml", "x = 21\ny = 6", "x = 22\ny = 6");
    let (ended, answer) = watched(&world);
    assert_eq!(ended, Ended::Applied, "{answer}");
    assert_eq!(answer["files"][0]["path"], "portals/portals.toml", "{answer}");
    assert_eq!(answer["files"].as_array().unwrap().len(), 1);
    let status = world.ok("content.status", json!({}));
    assert_eq!(status["overlay_applied"], status["overlay"]);
}

/// U8: `content.check` and `content.status` ask every shard at once within one deadline: a stalled shard does not hold
/// them, it is reported (`unchecked`, `pins_unknown`).
#[test]
fn a_stalled_shard_does_not_hold_the_check_or_the_status() {
    let world = World::start_with("check-stalled", |config| config.content.waits = SHORT, Vec::new());
    let held = world.stall(1);
    let started = std::time::Instant::now();
    let check = world.ok("content.check", json!({}));
    assert_eq!(check["violations"], json!([]));
    let unchecked = check["unchecked"].as_array().unwrap();
    assert_eq!(unchecked.len(), 1, "{check}");
    assert_eq!(unchecked[0]["shard"], 1);
    assert!(
        unchecked[0]["why"].as_str().unwrap().contains("did not answer"),
        "{check}"
    );
    let status = world.ok("content.status", json!({}));
    assert_eq!(status["pins_unknown"], json!([1]));
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    drop(held);
}

/// U8: a shard whose reconcile work of the last commit is still queued when it checks is `unchecked`, not a verdict
/// (its state is being repaired); the answer is labelled with the host's version when asked.
#[test]
fn a_shard_still_reconciling_is_unchecked() {
    let world = World::start("check-reconciling");
    world.enter(1, 1, CORRIDOR, CellPos::new(10, 2));
    let shared = &world.runtime().shared;
    let removal = content::probe::remove_map(&shared.content.current(), CORRIDOR).unwrap();
    let prepared = content::prepare(&shared.content.current(), removal).unwrap();
    let held = world.stall(1);
    let Ok(sent) = shared.commit_content(
        Candidate::Prepared(Arc::new(prepared), ChangeSet::new()),
        Origin::Apply,
        0,
    ) else {
        panic!("the commit is admitted");
    };
    let check = std::thread::scope(|scope| {
        let check = scope.spawn(|| world.ok("content.check", json!({})));
        // The check's question waits behind the commit in shard 1's inbox: both are taken in one step, before the
        // reconcile work runs.
        std::thread::sleep(Duration::from_millis(300));
        drop(held);
        check.join().unwrap()
    });
    assert_eq!(check["version"], 2, "{check}");
    let unchecked = check["unchecked"].as_array().unwrap();
    assert_eq!(unchecked.len(), 1, "{check}");
    assert_eq!(unchecked[0]["shard"], 1);
    assert!(
        unchecked[0]["why"].as_str().unwrap().contains("still queued"),
        "{check}"
    );
    world.tokio.block_on(async {
        for done in sent.done.into_iter().flatten() {
            tokio::time::timeout(WAIT, done).await.unwrap().unwrap();
        }
    });
    assert_eq!(
        world.ok("content.check", json!({})),
        json!({ "version": 2, "violations": [], "unchecked": [] })
    );
}

/// Council P3B r2 (W2): envelopes held behind a clock change that waits for a commit's reconcile work run inside a step,
/// before its flush: a command held there is answered without another message waking the shard (the manual clock
/// would let it sleep for ever), and each held envelope keeps its place in the inbox's bound until it runs.
#[test]
fn envelopes_held_behind_a_clock_change_run_in_a_step_and_keep_their_place() {
    let world = World::start("held");
    world.enter(0, 1, CORRIDOR, CellPos::new(10, 2));
    let shared = &world.runtime().shared;
    // A drain of no batches: the clock change waits behind any reconcile work, as behind a reload larger than its cap.
    world
        .tokio
        .block_on(shared.hub.ask(0, |host| host.drain_batches = 0))
        .unwrap();
    let removal = content::probe::remove_map(&shared.content.current(), CORRIDOR).unwrap();
    let prepared = content::prepare(&shared.content.current(), removal).unwrap();
    let held = world.stall(0);
    let Ok(sent) = shared.commit_content(
        Candidate::Prepared(Arc::new(prepared), ChangeSet::new()),
        Origin::Apply,
        0,
    ) else {
        panic!("the commit is admitted");
    };
    let advanced = shared.advance_clock(5000).unwrap();
    // A task behind the clock change reads how many places are still taken when it runs: the command after it holds
    // one.
    let (seen, places) = tokio::sync::oneshot::channel();
    let hub = Arc::clone(&shared.hub);
    shared
        .hub
        .send_admitted(
            0,
            Envelope::Task(Box::new(move |_: &mut ShardHost| {
                let _ = seen.send(hub.shards[0].admitted());
            })),
        )
        .unwrap();
    let (reply, answer) = tokio::sync::oneshot::channel();
    shared
        .hub
        .send_admitted(
            0,
            Envelope::Command {
                name: "no.such.command".into(),
                args: "".into(),
                caller: CommandCaller::Operator,
                line: None,
                reply,
            },
        )
        .unwrap();
    drop(held);
    world.tokio.block_on(async {
        for done in sent.done.into_iter().flatten() {
            tokio::time::timeout(WAIT, done).await.unwrap().unwrap();
        }
        let answered = tokio::time::timeout(WAIT, answer).await;
        assert!(
            matches!(answered, Ok(Ok(Err(CommandError::Unknown)))),
            "the held command is answered: {answered:?}"
        );
        assert_eq!(
            tokio::time::timeout(WAIT, advanced.settled()).await.unwrap().unwrap(),
            GameTime::from_millis(5000)
        );
        assert_eq!(tokio::time::timeout(WAIT, places).await.unwrap().unwrap(), 1);
    });
    assert_eq!(shared.hub.shards[0].admitted(), 0, "every place was given back");
}

/// W10: a thread halted without the stop while its commit's reconcile work is queued (a runtime dropped without
/// `shutdown`) does not report the commit settled: it is dropped, so the service reports the shard `gone`.
#[test]
fn a_shard_halted_with_work_queued_does_not_report_its_commit_settled() {
    let world = World::start("halted");
    world.enter(0, 1, CORRIDOR, CellPos::new(10, 2));
    let shared = &world.runtime().shared;
    let removal = content::probe::remove_map(&shared.content.current(), CORRIDOR).unwrap();
    let prepared = content::prepare(&shared.content.current(), removal).unwrap();
    let held = world.stall(0);
    let Ok(sent) = shared.commit_content(
        Candidate::Prepared(Arc::new(prepared), ChangeSet::new()),
        Origin::Apply,
        0,
    ) else {
        panic!("the commit is admitted");
    };
    shared.hub.send(0, Envelope::Halt).unwrap();
    drop(held);
    let mut done = sent.done.into_iter();
    let run = world
        .tokio
        .block_on(async { tokio::time::timeout(WAIT, done.next().unwrap().unwrap()).await.unwrap() });
    assert!(run.is_err(), "reported gone, not settled: {run:?}");
}

/// W1 (D44): once a commit is admitted, its settling and its change log line are the runtime's: a caller cancelled
/// while a shard settles (the stop cancels the MCP handler) loses its answer, not the line, and the service stays
/// taken until the line is logged; the stop waits for it before the log's last flush.
#[test]
fn a_commit_whose_caller_is_cancelled_is_still_logged() {
    let (gate, started) = Gate::new();
    let log = std::env::temp_dir().join(format!("nosvibe-service-cancelled-{}.jsonl", std::process::id()));
    let _ = fs::remove_file(&log);
    let path = log.clone();
    let mut world = World::start_gated(
        "cancelled",
        move |config| {
            config.content.log = Some(path);
            config.content.waits = ContentWaits {
                saved: WAIT,
                ..ContentWaits::DEFAULT
            };
        },
        Vec::new(),
        Some(Arc::clone(&gate)),
        Vec::new(),
    );
    world.remove_corridor();
    let control = Arc::clone(&world.control);
    let apply = world
        .tokio
        .spawn(async move { control.call_json("content.apply", &serde_json::Map::new()).await });
    // The dry run was answered; shard 1 is held before the commit reaches it, so the settling waits.
    started.recv_timeout(WAIT).unwrap();
    let held = world.stall(1);
    gate.open();
    let deadline = std::time::Instant::now() + WAIT;
    while world.version() < 2 {
        assert!(std::time::Instant::now() < deadline, "the commit is admitted");
        std::thread::sleep(Duration::from_millis(5));
    }
    apply.abort();
    assert!(world.tokio.block_on(apply).unwrap_err().is_cancelled());
    let shared = Arc::clone(&world.runtime().shared);
    assert!(shared.content.service.running(), "the settling holds the service");
    assert!(shared.content.service.try_take().is_none());
    // The stop: shard 1 is let go as it begins.
    let runtime = world.runtime.take().unwrap();
    let stopping = world
        .tokio
        .spawn(runtime.shutdown(tokio::time::Instant::now() + Duration::from_secs(5)));
    drop(held);
    world.tokio.block_on(stopping).unwrap();
    let lines: Vec<Value> = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let _ = fs::remove_file(&log);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(
        (lines[0]["result"].clone(), lines[0]["version"].clone()),
        (json!("applied"), json!(2))
    );
    assert!(!shared.content.service.running());
}

/// W3: answers are gathered against one deadline by when they came, not by when their turn to be looked at came: an
/// answer that came after the deadline is late even when it is ready by the time it is looked at (a runtime thread
/// held past the deadline).
#[test]
fn an_answer_after_the_deadline_is_late_whichever_order_it_is_looked_at() {
    use super::service::{Gathered, gather};
    use crate::runtime::RuntimeError;
    use std::future::Future;
    use std::pin::Pin;
    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let gathered = tokio.block_on(async {
        let start = tokio::time::Instant::now();
        let deadline = start + Duration::from_millis(300);
        // The runtime's one thread is busy from before the deadline to after it.
        tokio::spawn(async move {
            tokio::time::sleep_until(start + Duration::from_millis(200)).await;
            std::thread::sleep(Duration::from_millis(200));
        });
        // The second answer is made 50 ms after the deadline, while the thread is busy: ready when it is read.
        let (send, late) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(350));
            let _ = send.send((2, std::time::Instant::now()));
        });
        type Ask = Pin<Box<dyn Future<Output = Result<(u32, std::time::Instant), RuntimeError>> + Send>>;
        let asks: Vec<Ask> = vec![
            Box::pin(async move {
                tokio::time::sleep_until(start + Duration::from_millis(100)).await;
                Ok((1, std::time::Instant::now()))
            }),
            Box::pin(async move { late.await.map_err(|_| RuntimeError::ShardGone) }),
        ];
        gather(asks, deadline).await
    });
    assert!(
        matches!(gathered[..], [Gathered::Answered(Ok(1)), Gathered::Late]),
        "{gathered:?}"
    );
}

/// W5: an apply that changes nothing still records the overlay it was made with: a cleared overlay whose bytes the
/// folder now holds no longer masks the folder for the watcher.
#[test]
fn an_apply_that_changes_nothing_records_its_overlay() {
    let world = World::start("overlay-unchanged");
    let shared = &world.runtime().shared;
    let text = world.folder.read("world.toml");
    let line = text.lines().find(|line| line.starts_with("cooldown_ms")).unwrap();
    let laid = text.replacen(line, "cooldown_ms = 2500", 1);
    world.ok("content.overlay", json!({ "files": { "world.toml": laid } }));
    assert_eq!(world.ok("content.apply", json!({}))["result"], "applied");
    // The same bytes in the folder, the overlay cleared: nothing changes, and the version holds no overlay any more.
    world.folder.write("world.toml", &laid);
    world.ok("content.overlay", json!({ "clear": "yes" }));
    assert_eq!(world.ok("content.apply", json!({}))["result"], "unchanged");
    let status = world.ok("content.status", json!({}));
    assert_eq!(status["overlay_applied"], json!([]), "{status}");
    // The watcher follows the folder's next edit of the file.
    world
        .folder
        .edit("world.toml", "cooldown_ms = 2500", "cooldown_ms = 2600");
    let quiet = watch::look(&world.folder.0);
    let asker = Asker {
        origin: Origin::Watch,
        caller: "watcher".into(),
    };
    let (ended, answer) = world.tokio.block_on(async {
        let held = shared.content.service.take().await;
        let wanted = Wanted::Folder {
            full: false,
            quiet: Some(quiet),
        };
        service::reload(shared, held, wanted, &asker, false).await
    });
    assert_eq!(ended, Ended::Applied, "{answer}");
    assert_eq!(world.version(), 3);
}

/// W11: the watcher asks again for a reload the world refused for now (a busy shard), once the folder is quiet; only
/// the content's own refusal waits for the folder to change.
#[test]
fn the_watcher_retries_a_reload_the_world_refused_for_now() {
    let world = World::start_with(
        "watch-retry",
        |config| {
            config.content.watch = true;
            config.content.watch_ms = 20;
            config.content.waits = SHORT;
            config.inbox_limit = 1;
        },
        Vec::new(),
    );
    let deadline = std::time::Instant::now() + WAIT;
    while world.runtime().shared.content.watcher().unwrap().reloads < 1 {
        assert!(std::time::Instant::now() < deadline, "the watcher looks");
        std::thread::sleep(Duration::from_millis(10));
    }
    // Shard 1 is held and its one place taken: the commit is refused as busy.
    let held = world.stall(1);
    world
        .runtime()
        .shared
        .hub
        .send_admitted(1, Envelope::Task(Box::new(|_| {})))
        .unwrap();
    cooldown(&world, 2500);
    while world.changes().is_empty() {
        assert!(std::time::Instant::now() < deadline, "the watcher's reload is refused");
        std::thread::sleep(Duration::from_millis(10));
    }
    let refused = world.changes();
    assert_eq!(refused[0]["result"], "refused", "{refused:?}");
    assert_eq!(world.version(), 1);
    drop(held);
    // The version moves at the commit; the change's line comes after the shards settled: wait for the line.
    while world.changes().last().unwrap()["result"] != "applied" {
        assert!(std::time::Instant::now() < deadline, "the watcher asks again");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(world.version(), 2);
}

/// W12: whether a reload runs is a flag the guard sets, read by `content.status` without the service's lock.
#[test]
fn the_status_reads_whether_a_reload_runs_without_the_lock() {
    let world = World::start("status-flag");
    let service = &world.runtime().shared.content.service;
    assert!(!world.ok("content.status", json!({}))["reloading"].as_bool().unwrap());
    let held = service.try_take().unwrap();
    assert!(world.ok("content.status", json!({}))["reloading"].as_bool().unwrap());
    drop(held);
    assert!(!service.running());
    // A status answered between two applies never stands in their way.
    for ms in [2500, 2600, 2700] {
        cooldown(&world, ms);
        let status = world.ok("content.status", json!({}));
        assert!(!status["reloading"].as_bool().unwrap());
        assert_eq!(world.ok("content.apply", json!({}))["result"], "applied");
    }
}
