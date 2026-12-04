//! The server's commands (`docs/spec/toolkit/commands.md`, "Server"): `fixture.apply`, `content.status`, and the
//! command set of each mode, on the real world's runtime and the in-memory store.

use control::{CallError, Control, Mode};
use ids::CharacterSlot;
use packets::world::map::MapArrival;
use persistence::{AccountStatus, MemoryStore, Repositories, Role};
use serde_json::{Value, json};
use server::admin::{ServerState, build_control};
use server::logs::LogRing;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use testkit::client;
use testkit::harness::{WorldServer, test_config, test_hasher};

const WAIT: Duration = Duration::from_secs(30);

fn on_memory<F: Future<Output = ()> + Send + 'static>(case: impl FnOnce(Repositories) -> F) {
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

struct World {
    server: WorldServer,
    control: Arc<Control>,
    repos: Repositories,
}

async fn world(repos: Repositories, mode: Mode) -> World {
    let registry = Arc::new(server::commands::registry().unwrap());
    let mut config = test_config();
    config.creation_cooldown = Duration::ZERO;
    let runtime_config = WorldServer::world_config(&config);
    let server = WorldServer::start(config, repos.clone(), Arc::clone(&registry), &runtime_config)
        .await
        .unwrap();
    let state = ServerState {
        content: server.runtime.content(),
        content_path: PathBuf::from("synthetic-content"),
        repos: repos.clone(),
        hasher: test_hasher(),
        logs: LogRing::new(),
        dispatch: server.runtime.dispatch(),
        sessions: Arc::clone(server.server.lobby.sessions()),
    };
    let control = build_control(mode, &registry, &server.runtime, state).unwrap();
    World { server, control, repos }
}

impl World {
    async fn call(&self, command: &str, args: Value) -> Result<Value, CallError> {
        let Value::Object(args) = args else { panic!() };
        let answer = self.control.call_json(command, &args).await?;
        Ok(serde_json::from_str(&answer).unwrap())
    }
}

fn fixture(role: &str, map: u16, x: u16, y: u16) -> Value {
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
async fn signed_out(world: &World, account: ids::AccountId) {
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

#[test]
fn production_has_no_development_commands_and_mcp_runs_the_others() {
    on_memory(|repos| async move {
        let world = world(repos, Mode::Production).await;
        for command in ["fixture.apply", "packets.inject", "time.freeze", "time.advance"] {
            assert!(world.control.commands().get(command).is_none(), "{command}");
        }
        // Decision D32: the others run (here a teleport of nobody: not found, not refused).
        assert!(matches!(
            world.call("player.teleport", json!({ "player": "x", "map": 1 })).await,
            Err(CallError::Command(game_api::CommandError::NotFound(_)))
        ));
        let status = world.call("content.status", json!({})).await.unwrap();
        assert_eq!((&status["version"], &status["maps"]), (&json!(1), &json!(4)));
        world.server.stop().await;
    });
}
