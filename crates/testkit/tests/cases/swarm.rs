//! The swarm on the real world's runtime: bots enter, read, and act as their behaviour says.

use crate::support::on_memory;
use control::{CommandsBuilder, Control, Mode};
use persistence::{AccountStatus, Repositories, Role};
use serde_json::{Map, Value};
use std::sync::Arc;
use std::time::Duration;
use testkit::harness::{WorldServer, test_config};
use testkit::swarm::{Patrol, Swarm, SwarmConfig};

#[test]
fn bots_enter_one_map_and_walk() {
    on_memory(bots_enter_one_map_and_walk_case);
}

async fn bots_enter_one_map_and_walk_case(repos: Repositories) {
    let registry = Arc::new(testkit::replay::server_registry().unwrap());
    let mut config = test_config();
    config.creation_cooldown = Duration::ZERO;
    let world = WorldServer::world_config(&config);
    let server = WorldServer::start(config, repos, Arc::clone(&registry), &world)
        .await
        .unwrap();
    let mut commands = CommandsBuilder::new(Mode::Development);
    commands.shard_commands(&registry);
    server.runtime.register_commands(&mut commands);
    let control = Control::new(commands.build().unwrap(), server.runtime.dispatch());

    let accounts: Vec<String> = (0..12).map(|n| format!("bot{n:03}")).collect();
    for account in &accounts {
        server
            .server
            .account_with(account, "secret", Role::Player, AccountStatus::Active)
            .await;
    }
    let swarm_config = SwarmConfig {
        login: server.server.login_addr(),
        accounts,
        password: "secret".into(),
        channel: 1,
        ramp: Duration::from_millis(2),
        enter_timeout: Duration::from_secs(20),
    };
    let (swarm, failed) = Swarm::enter(&swarm_config).await;
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(swarm.len(), 12);
    let entered = swarm.report();
    assert_eq!(entered.enter.count(), 12);
    // Every new character starts on the town: one map, every bot sees the others arrive.
    let maps = control.call_json("maps.list", &Map::new()).await.unwrap();
    let maps: Value = serde_json::from_str(&maps).unwrap();
    assert_eq!(maps.as_array().unwrap().len(), 1, "{maps}");
    assert_eq!(maps[0]["players"], Value::from(12));

    // New characters are adventurers (speed 14 in the synthetic content).
    let patrol = Patrol::town(14);
    let before = swarm.report().received;
    let teleports = swarm.report().teleports;
    swarm
        .act(
            Arc::new(patrol.clone()),
            Duration::from_millis(100),
            Duration::from_millis(600),
        )
        .await;
    // The walks are accepted: every bot stands on a cell of the ring.
    let players = control.call_json("players.list", &Map::new()).await.unwrap();
    let players: Value = serde_json::from_str(&players).unwrap();
    for player in players.as_array().unwrap() {
        let cell = (
            u16::try_from(player["x"].as_u64().unwrap()).unwrap(),
            u16::try_from(player["y"].as_u64().unwrap()).unwrap(),
        );
        assert!(patrol.ring.contains(&cell), "{player}");
    }
    let metrics = control.call_json("metrics", &Map::new()).await.unwrap();
    let metrics: Value = serde_json::from_str(&metrics).unwrap();
    assert_eq!(metrics["shards"][0]["refused_packets"], Value::from(0), "{metrics}");
    // Each walk is the walker's `cond` and an `mv` to each of the eleven others: the bots read them all (waiting for
    // the last ones, at most 5 s).
    let shown = |report: &testkit::swarm::SwarmReport| report.received - before >= report.actions * 12;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !shown(&swarm.report()) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let report = swarm.leave().await;
    assert_eq!(report.lost, 0);
    assert!(report.actions >= 12, "{report:?}");
    assert!(shown(&report), "each walk shown to the map: {report:?}");
    // Every walk was accepted: a refused one is a `tp` to the whole map (the walk check, its movement budget and its
    // way search, `docs/spec/world/movement.md` §2).
    assert_eq!(report.teleports, teleports, "walks were refused: {report:?}");
    server.stop().await;
}

/// A login server that accepts and never answers: each bot fails at `enter_timeout`, not at the client's own longer
/// waits (the login's answer alone waits 10 s).
#[test]
fn a_bot_s_whole_entry_ends_at_the_enter_timeout() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let login = listener.local_addr().unwrap();
        // Holds every connection open without a word.
        let silent = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        let config = SwarmConfig {
            login,
            accounts: vec!["bot000".into(), "bot001".into()],
            password: "secret".into(),
            channel: 1,
            ramp: Duration::ZERO,
            enter_timeout: Duration::from_millis(300),
        };
        let started = std::time::Instant::now();
        let (swarm, failed) = Swarm::enter(&config).await;
        let took = started.elapsed();
        silent.abort();
        assert_eq!(swarm.len(), 0);
        assert_eq!(failed.len(), 2);
        assert!(
            failed
                .iter()
                .all(|f| matches!(f.error, testkit::client::ClientError::TimedOut)),
            "{failed:?}"
        );
        assert!(took < Duration::from_secs(3), "the entry took {took:?}");
    });
}
