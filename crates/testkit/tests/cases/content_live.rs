//! The content service on the real world's runtime with the game's systems and a client over TCP
//! (`docs/spec/content/reload.md` §4–6): the overlay blocks the cell a player stands on, `content.apply` commits it,
//! the shard's reconcile moves the player and its client gets `tp`, the report names the work each shard did, and the
//! checkers find the world in agreement with the new version.

use crate::support::{CLOSE_WAIT, on_memory};
use control::{CommandsBuilder, Control, Mode};
use ids::{ChannelId, MapId};
use persistence::Repositories;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use testkit::harness::{WorldServer, test_config};

const TOWN: MapId = MapId::new(1);
const ONE: ChannelId = ChannelId::new(1);

#[test]
fn a_blocked_cell_under_a_player_is_reconciled_and_reported() {
    on_memory(a_blocked_cell_under_a_player_is_reconciled_and_reported_on);
}

async fn call(control: &Control, command: &str, args: Value) -> Value {
    let Value::Object(args) = args else {
        panic!("arguments are an object")
    };
    let answer = control
        .call_json(command, &args)
        .await
        .unwrap_or_else(|e| panic!("{command}: {e:?}"));
    serde_json::from_str(&answer).unwrap()
}

async fn a_blocked_cell_under_a_player_is_reconciled_and_reported_on(repos: Repositories) {
    let mut config = test_config();
    config.creation_cooldown = Duration::ZERO;
    let world = WorldServer::world_config(&config);
    let mut builder = game::builder();
    builder.add(runtime::WORLD_COMMANDS, runtime::register_world_commands);
    let registry = Arc::new(builder.build().unwrap());
    let server = WorldServer::start(config, repos, Arc::clone(&registry), &world)
        .await
        .unwrap();
    let mut commands = CommandsBuilder::new(Mode::Development);
    commands.shard_commands(&registry);
    server.runtime.register_commands(&mut commands);
    let control = Control::new(commands.build().unwrap(), server.runtime.dispatch());

    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    // Off the start cell, which the content must keep walkable.
    let (map, cell) = (TOWN, content::CellPos::new(14, 6));
    call(
        &control,
        "player.teleport",
        json!({ "player": "aliceHero", "x": cell.x, "y": cell.y }),
    )
    .await;
    client.wait_for("tp", CLOSE_WAIT).await.unwrap();
    let players = server.runtime.inspect(ONE).await.unwrap().players;
    assert_eq!(players[0].position, Some((map, cell)));

    // The town's grid (client map 1) as the synthetic content draws it, with the player's cell blocked.
    let current = server.runtime.content().current();
    let drawing = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content/drawings/1.txt"),
    )
    .unwrap();
    assert_eq!(
        content::Grid::from_text(&drawing).unwrap().to_bytes(),
        **current.source().file("grids/1.bin").unwrap(),
        "the drawing is the grid"
    );
    let mut rows: Vec<Vec<char>> = drawing.lines().map(|row| row.chars().collect()).collect();
    rows[usize::from(cell.y)][usize::from(cell.x)] = '#';
    let drawing: String = rows.iter().map(|row| row.iter().collect::<String>() + "\n").collect();
    let overlay = call(
        &control,
        "content.overlay",
        json!({ "files": { "grids/1.txt": drawing } }),
    )
    .await;
    assert_eq!(overlay["overlay"][0]["path"], "grids/1.bin", "{overlay}");

    let answer = call(&control, "content.apply", json!({})).await;
    assert_eq!(answer["result"], "applied", "{answer}");
    assert_eq!(
        answer["diff"]["parts"]["map_grid"]["changed"],
        json!([1, 5]),
        "the town and its twin"
    );
    let impact = &answer["impact"][0];
    assert_eq!(impact["on_blocked_cells"].as_array().unwrap().len(), 1, "{answer}");
    let shard = &answer["shards"][0];
    assert_eq!(shard["state"], "settled", "{answer}");
    let grid_items = shard["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["system"] == "engine" && item["part"] == "map_grid")
        .unwrap();
    assert_eq!(
        (grid_items["queued"].clone(), grid_items["ran"].clone()),
        (json!(1), json!(1)),
        "one open instance of a touched map: the town on channel 1"
    );

    // The client was told where it stands now; the world agrees with the new version.
    let tp = client.wait_for("tp", CLOSE_WAIT).await.unwrap();
    let players = server.runtime.inspect(ONE).await.unwrap().players;
    let (_, moved) = players[0].position.unwrap();
    assert_ne!(moved, cell);
    assert!(tp.ends_with(&format!(" {} {} 0", moved.x, moved.y)), "{tp}");
    let check = call(&control, "content.check", json!({})).await;
    assert_eq!(check["violations"], json!([]), "{check}");

    // Cleared and applied again: back to the start's grid.
    call(&control, "content.overlay", json!({ "clear": "yes" })).await;
    let back = call(&control, "content.apply", json!({})).await;
    assert_eq!(
        (back["result"].clone(), back["version"].clone()),
        (json!("applied"), json!(3))
    );
    assert_eq!(back["digest"], format!("{:016x}", current.digest()));
    client.close().await;
    server.stop().await;
}
