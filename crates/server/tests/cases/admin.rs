//! The server's commands (`docs/spec/toolkit/commands.md`, "Server"): `fixture.apply`, and the command set of each
//! mode (`runtime`'s `content.status` among them), on the real world's runtime and the in-memory store.

use control::{CallError, Control, Mode};
use ids::CharacterSlot;
use packets::world::map::MapArrival;
use persistence::{
    AccountStatus, Character, CharacterRepository, CharacterSnapshot, CreateCharacterError, MemoryStore, NewCharacter,
    ReplaceAccount, ReplaceCharactersError, Replaced, RepoFuture, Repositories, Role, SaveCharacterError, Timestamp,
};
use serde_json::{Value, json};
use server::admin::{ServerState, build_control};
use server::logs::LogRing;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use testkit::client;
use testkit::harness::{WorldServer, test_config, test_hasher};

pub(super) const WAIT: Duration = Duration::from_secs(30);

pub(super) fn on_memory<F: Future<Output = ()> + Send + 'static>(case: impl FnOnce(Repositories) -> F) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        if let Err(e) = tokio::spawn(case(MemoryStore::repositories())).await {
            std::panic::resume_unwind(e.into_panic());
        }
    });
}

pub(super) struct World {
    pub(super) server: WorldServer,
    pub(super) control: Arc<Control>,
    pub(super) repos: Repositories,
}

pub(super) async fn world(repos: Repositories, mode: Mode) -> World {
    world_with(repos, mode, |_| {}).await
}

/// The same, with the lobby's configuration changed by `adjust`.
async fn world_with(repos: Repositories, mode: Mode, adjust: impl FnOnce(&mut lobby::LobbyConfig)) -> World {
    let registry = Arc::new(server::commands::registry().unwrap());
    let mut config = test_config();
    config.creation_cooldown = Duration::ZERO;
    adjust(&mut config);
    let runtime_config = WorldServer::world_config(&config);
    let server = WorldServer::start(config, repos.clone(), Arc::clone(&registry), &runtime_config)
        .await
        .unwrap();
    let state = ServerState {
        content: server.runtime.content(),
        repos: repos.clone(),
        hasher: test_hasher(),
        logs: LogRing::new(),
        dispatch: server.runtime.dispatch(),
        world_sessions: server.runtime.sessions(),
        sessions: Arc::clone(server.server.lobby.sessions()),
    };
    let control = build_control(mode, &registry, &server.runtime, state).unwrap();
    World { server, control, repos }
}

impl World {
    pub(super) async fn call(&self, command: &str, args: Value) -> Result<Value, CallError> {
        let Value::Object(args) = args else { panic!() };
        let answer = self.control.call_json(command, &args).await?;
        Ok(serde_json::from_str(&answer).unwrap())
    }
}

pub(super) fn fixture(role: &str, map: u16, x: u16, y: u16) -> Value {
    json!({ "fixture": {
        "account": "fixed",
        "password": "secret",
        "role": role,
        "characters": [{ "slot": 0, "name": "Fixed", "class": "martial_artist", "level": 90, "map": map, "x": x, "y": y }],
    } })
}

#[test]
fn a_fixture_puts_an_account_and_its_character_where_it_says() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Development).await;
        let applied = world.call("fixture.apply", fixture("gm", 2, 3, 10)).await.unwrap();
        assert_eq!(applied["created"], json!(true));
        let account = ids::AccountId::new(applied["account"].as_u64().unwrap());
        let stored = world
            .repos
            .characters
            .character_in_slot(account, CharacterSlot::new(0))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (stored.stats.level, stored.class, stored.save_version),
            (90, ids::Class::MartialArtist, 1)
        );
        let found = world.repos.accounts.find_by_id(account).await.unwrap().unwrap();
        assert_eq!((found.role, found.status), (Role::GameMaster, AccountStatus::Active));

        // The character enters where the fixture put it, with the fixture's password.
        let granted = world
            .server
            .server
            .login("fixed", "secret")
            .await
            .unwrap()
            .granted()
            .unwrap();
        let (mut client, list) = world
            .server
            .server
            .enter_with(&granted, "fixed", "secret", 1)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        client.enter_world(0).await.unwrap();
        let at: MapArrival = client::decode(&client.wait_for("at", WAIT).await.unwrap()).unwrap();
        assert_eq!((at.map.get(), at.x, at.y), (2, 3, 10));

        // Not while it plays.
        assert!(matches!(
            world.call("fixture.apply", fixture("gm", 1, 12, 6)).await,
            Err(CallError::Command(game_api::CommandError::Refused(_)))
        ));
        client.close().await;
        signed_out(&world, account).await;
        // Applied again: the same account, a new character in the slot.
        let again = world.call("fixture.apply", fixture("gm", 1, 12, 6)).await.unwrap();
        assert_eq!(
            (&again["created"], &again["account"]),
            (&json!(false), &applied["account"])
        );
        assert_ne!(
            again["characters"][0]["character"],
            applied["characters"][0]["character"]
        );
        // Another role than the account's: refused.
        assert!(world.call("fixture.apply", fixture("admin", 1, 12, 6)).await.is_err());
        // A wall, a missing map, a bad class: refused before anything is written.
        assert!(world.call("fixture.apply", fixture("gm", 1, 0, 0)).await.is_err());
        assert!(world.call("fixture.apply", fixture("gm", 999, 1, 1)).await.is_err());
        let unknown = json!({ "fixture": { "account": "fixed", "extra": 1 } });
        assert!(world.call("fixture.apply", unknown).await.is_err());
        world.server.stop().await;
    });
}

/// Waits until the account has no session in the lobby (its final save is answered).
pub(super) async fn signed_out(world: &World, account: ids::AccountId) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while world.server.server.lobby.sessions().get(account).is_some() {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The names in the slots of `account`.
async fn names(world: &World, account: ids::AccountId) -> Vec<(u8, String)> {
    let list = world.repos.characters.list_characters(account).await.unwrap();
    list.iter()
        .map(|c| (c.slot.get(), c.name.as_str().to_owned()))
        .collect()
}

/// Council G1 and G2: a fixture is checked whole and written in one step, so a refusal leaves everything as it was;
/// it is refused while the account has a session (here on the character screen) and applies once it is gone.
#[test]
fn a_fixture_is_all_or_nothing_and_waits_for_the_accounts_sessions() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Development).await;
        let with = |account: &str, characters: Value| json!({ "fixture": { "account": account, "password": "secret", "characters": characters } });
        let refused = |answer: Result<Value, CallError>| {
            assert!(
                matches!(answer, Err(CallError::Command(game_api::CommandError::Refused(_)))),
                "{answer:?}"
            );
        };
        let applied = world
            .call("fixture.apply", with("fixed", json!([{ "slot": 0, "name": "Fixed" }])))
            .await
            .unwrap();
        let fixed = ids::AccountId::new(applied["account"].as_u64().unwrap());
        world
            .call("fixture.apply", with("other", json!([{ "slot": 0, "name": "Taken" }])))
            .await
            .unwrap();

        // A replacement whose name another account keeps: slot 0 is not emptied, slot 1 not filled.
        refused(
            world
                .call(
                    "fixture.apply",
                    with(
                        "fixed",
                        json!([{ "slot": 0, "name": "Renamed" }, { "slot": 1, "name": "taken" }]),
                    ),
                )
                .await,
        );
        assert_eq!(names(&world, fixed).await, [(0, "Fixed".to_owned())]);
        // A new account whose character cannot be stored: the account is not created.
        refused(
            world
                .call(
                    "fixture.apply",
                    with(
                        "fresh",
                        json!([{ "slot": 0, "name": "Fresh" }, { "slot": 1, "name": "TAKEN" }]),
                    ),
                )
                .await,
        );
        let fresh = persistence::LoginName::new("fresh").unwrap();
        assert_eq!(world.repos.accounts.find_by_login(&fresh).await.unwrap(), None);
        // One name twice, without case: refused before anything is written.
        refused(
            world
                .call(
                    "fixture.apply",
                    with(
                        "fixed",
                        json!([{ "slot": 0, "name": "Twin" }, { "slot": 1, "name": "TWIN" }]),
                    ),
                )
                .await,
        );
        assert_eq!(names(&world, fixed).await, [(0, "Fixed".to_owned())]);

        // Signed in and on the character screen (a client that read the list): refused; applied once it left.
        let granted = world
            .server
            .server
            .login("fixed", "secret")
            .await
            .unwrap()
            .granted()
            .unwrap();
        let (client, list) = world
            .server
            .server
            .enter_with(&granted, "fixed", "secret", 1)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        refused(
            world
                .call("fixture.apply", with("fixed", json!([{ "slot": 0, "name": "Again" }])))
                .await,
        );
        assert_eq!(names(&world, fixed).await, [(0, "Fixed".to_owned())]);
        client.close().await;
        signed_out(&world, fixed).await;
        world
            .call("fixture.apply", with("fixed", json!([{ "slot": 0, "name": "Again" }])))
            .await
            .unwrap();
        assert_eq!(names(&world, fixed).await, [(0, "Again".to_owned())]);
        world.server.stop().await;
    });
}

/// A character store whose saves wait for a permit of `gate` while `holding`.
struct HeldSaves {
    inner: Arc<dyn CharacterRepository>,
    holding: AtomicBool,
    gate: tokio::sync::Semaphore,
}

impl CharacterRepository for HeldSaves {
    fn list_characters(&self, account: ids::AccountId) -> RepoFuture<'_, Vec<Character>> {
        self.inner.list_characters(account)
    }

    fn character_in_slot(&self, account: ids::AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        self.inner.character_in_slot(account, slot)
    }

    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        self.inner.create_character(character)
    }

    fn delete_character(
        &self,
        account: ids::AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<ids::CharacterId>> {
        self.inner.delete_character(account, slot, now)
    }

    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError> {
        Box::pin(async move {
            if self.holding.load(Ordering::Acquire) {
                self.gate.acquire().await.unwrap().forget();
            }
            self.inner.save_character(snapshot, version).await
        })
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

    fn count_on_maps<'a>(&'a self, maps: &'a [ids::MapId]) -> RepoFuture<'a, Vec<(ids::MapId, u64)>> {
        self.inner.count_on_maps(maps)
    }
}

/// Council J3: the lobby let a session go whose final save still waits (the leave bound passed); the world holds it
/// as leaving, which `players.list` no longer shows. A fixture of the account is refused until the save is answered,
/// so it never soft-deletes the row under the pending save.
#[test]
fn a_fixture_waits_for_a_leaving_sessions_final_save() {
    on_memory(|repos| async move {
        let held = Arc::new(HeldSaves {
            inner: Arc::clone(&repos.characters),
            holding: AtomicBool::new(false),
            gate: tokio::sync::Semaphore::new(0),
        });
        let repos = Repositories {
            accounts: Arc::clone(&repos.accounts),
            characters: Arc::clone(&held) as Arc<dyn CharacterRepository>,
            items: Arc::clone(&repos.items),
            realm: Arc::clone(&repos.realm),
        };
        let world = world_with(repos, Mode::Development, |config| {
            config.timeouts.leave = Duration::from_secs(1);
        })
        .await;
        let applied = world.call("fixture.apply", fixture("gm", 2, 3, 10)).await.unwrap();
        let account = ids::AccountId::new(applied["account"].as_u64().unwrap());
        let granted = world
            .server
            .server
            .login("fixed", "secret")
            .await
            .unwrap()
            .granted()
            .unwrap();
        let (mut client, _) = world
            .server
            .server
            .enter_with(&granted, "fixed", "secret", 1)
            .await
            .unwrap();
        client.enter_world(0).await.unwrap();
        client.wait_for("at", WAIT).await.unwrap();
        // The database hangs: the map change's save waits, and the exit's final save waits for it.
        held.holding.store(true, Ordering::Release);
        world
            .call(
                "player.teleport",
                json!({ "player": "Fixed", "map": 1, "x": 12, "y": 6 }),
            )
            .await
            .unwrap();
        client.close().await;
        // The lobby lets the session go after its leave bound; the world still holds it, leaving.
        signed_out(&world, account).await;
        assert_eq!(world.call("players.list", json!({})).await.unwrap(), json!([]));
        let refused = world.call("fixture.apply", fixture("gm", 1, 12, 6)).await;
        assert!(
            matches!(refused, Err(CallError::Command(game_api::CommandError::Refused(_)))),
            "{refused:?}"
        );
        assert_eq!(names(&world, account).await, [(0, "Fixed".to_owned())]);
        let before = world
            .repos
            .characters
            .character_in_slot(account, CharacterSlot::new(0))
            .await
            .unwrap()
            .unwrap();

        // The save is answered: the session is gone, and the fixture applies.
        held.holding.store(false, Ordering::Release);
        held.gate.add_permits(8);
        let deadline = tokio::time::Instant::now() + WAIT;
        let again = loop {
            match world.call("fixture.apply", fixture("gm", 1, 12, 6)).await {
                Ok(again) => break again,
                Err(_) if tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(error) => panic!("{error}"),
            }
        };
        assert_ne!(again["characters"][0]["character"], json!(before.id.get()));
        world.server.stop().await;
    });
}

#[test]
fn production_has_no_development_commands_and_mcp_runs_the_others() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Production).await;
        for command in ["fixture.apply", "packets.inject", "time.freeze", "time.advance"] {
            assert!(world.control.commands().get(command).is_none(), "{command}");
        }
        // The manual clock is refused in production (owner, 2026-12-04; D32): no front end knows its commands, so a
        // call is an unknown command, never a clock change.
        for (command, args) in [
            ("time.freeze", json!({ "state": "on" })),
            ("time.advance", json!({ "ms": 1000 })),
        ] {
            assert!(
                matches!(world.call(command, args).await, Err(CallError::Unknown)),
                "{command}"
            );
        }
        // Decision D32: the others run (here a teleport of nobody: not found, not refused).
        assert!(matches!(
            world.call("player.teleport", json!({ "player": "x", "map": 1 })).await,
            Err(CallError::Command(game_api::CommandError::NotFound(_)))
        ));
        let status = world.call("content.status", json!({})).await.unwrap();
        assert_eq!((&status["version"], &status["maps"]), (&json!(1), &json!(6)));
        world.server.stop().await;
    });
}
