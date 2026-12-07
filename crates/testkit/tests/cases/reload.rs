//! Live reload in the simulator (`docs/spec/content/reload.md` §4–5): the game's systems on the synthetic content, a
//! change set prepared as the host prepares it, committed to every shard (`Simulator::commit_content`), and one test
//! per row of the reconcile table: what the players' clients get and where the players stand afterwards.

use content::reload::ContentPart;
use content::{CellFlags, CellPos, ChangeSet, Content, Grid, probe};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, HostEvent, Login, Region, Role, SessionId, SimConfig, Simulator, run_twice};

const TOWN: MapId = MapId::new(1);
const FIELD: MapId = MapId::new(2);
const CORRIDOR: MapId = MapId::new(3);
const SAFE_ROOM: MapId = MapId::new(4);
const TWIN: MapId = MapId::new(5);
const CH1: ChannelId = ChannelId::new(1);

fn synthetic() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    });
    Arc::clone(content)
}

fn game() -> Simulator {
    Simulator::with_game(synthetic(), SimConfig::default()).expect("the game's systems register")
}

/// `Hero<n>`, a level-1 character of `class` saved (version 1) on `cell` of `map`.
fn record(n: u64, class: Class, map: MapId, cell: (u16, u16)) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: format!("Hero{n}").into(),
        class,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 1,
        job_level: 1,
        hero_level: 0,
        hp: 221,
        mp: 60,
        map,
        cell: CellPos::new(cell.0, cell.1),
        items: Default::default(),
        progress: Default::default(),
        save_version: 1,
    }
}

/// Stores and enters `Hero<n>` (a swordsman) with `role`; drops what it received on the way in.
fn place_as(sim: &mut Simulator, n: u64, map: MapId, cell: (u16, u16), role: Role) -> SessionId {
    enter(sim, record(n, Class::Swordsman, map, cell), role)
}

fn place(sim: &mut Simulator, n: u64, map: MapId, cell: (u16, u16)) -> SessionId {
    place_as(sim, n, map, cell, Role::Player)
}

fn enter(sim: &mut Simulator, record: CharacterRecord, role: Role) -> SessionId {
    let character = record.id;
    sim.store_mut().insert(record);
    let login = Login {
        account: AccountId::new(character.get()),
        role,
        character,
        channel: CH1,
        region: Region::English,
    };
    let session = sim.enter(login).unwrap();
    sim.received(session).unwrap();
    session
}

fn player(sim: &Simulator, session: SessionId) -> &game_api::Player {
    let world = sim.shard(0).unwrap().world();
    world.player(world.player_by_session(session).unwrap()).unwrap()
}

fn position(sim: &Simulator, session: SessionId) -> (MapId, (u16, u16)) {
    let at = player(sim, session).location().unwrap();
    (at.map, (at.cell.x, at.cell.y))
}

/// Prepares `changes` against the simulator's version and commits it to every shard; the new version.
fn commit(sim: &mut Simulator, current: &Content, changes: ChangeSet) -> Arc<Content> {
    let prepared = content::prepare(current, changes).expect("the change set is valid");
    let (content, diff, _) = prepared.into_parts();
    let content = Arc::new(content);
    sim.commit_content(Arc::clone(&content), Arc::new(diff)).unwrap();
    content
}

/// A text file of the version, edited.
fn edit(content: &Content, path: &str, from: &str, to: &str) -> ChangeSet {
    let text = String::from_utf8(content.source().file(path).unwrap().to_vec()).unwrap();
    assert!(text.contains(from), "{path} holds {from:?}");
    let mut changes = ChangeSet::new();
    changes.write(path, text.replacen(from, to, 1).into_bytes());
    changes
}

/// The grid file of a client map with `cells` blocked.
fn block(content: &Content, client_map: u16, cells: &[(u16, u16)]) -> ChangeSet {
    let path = content::grid_path(MapId::new(client_map));
    let mut bytes = content.source().file(&path).unwrap().to_vec();
    let width = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    for &(x, y) in cells {
        bytes[Grid::HEADER_LEN + usize::from(y) * width + usize::from(x)] |= CellFlags::NOT_WALKABLE;
    }
    let mut changes = ChangeSet::new();
    changes.write(path, bytes);
    changes
}

/// Drops what the sessions received so far (the others' arrivals).
fn quiet(sim: &mut Simulator, sessions: &[SessionId]) {
    for &session in sessions {
        sim.received(session).unwrap();
    }
}

/// The headers of the lines a session received since the last call.
fn headers(sim: &mut Simulator, session: SessionId) -> Vec<String> {
    sim.received(session)
        .unwrap()
        .iter()
        .map(|line| line.split(' ').next().unwrap_or_default().to_owned())
        .collect()
}

/// The (system, part, queued, ran) of the last commit's reconcile on shard 0.
fn reconciled(sim: &Simulator) -> Vec<(&'static str, ContentPart, u64, u64)> {
    let report = sim.shard(0).unwrap().reconcile_report().unwrap();
    assert!(report.settled());
    report
        .counts
        .iter()
        .map(|count| (count.system, count.part, count.queued, count.ran))
        .collect()
}

#[test]
fn a_blocked_cell_puts_its_player_on_the_nearest_walkable_cell_and_the_map_sees_it_there() {
    let mut sim = game();
    let standing = place(&mut sim, 1, TOWN, (10, 6));
    let walker = place(&mut sim, 2, TOWN, (15, 6));
    let master = place_as(&mut sim, 3, TOWN, (10, 7), Role::GameMaster);
    let bystander = place(&mut sim, 4, TOWN, (12, 10));
    let twin = place(&mut sim, 5, TWIN, (10, 6));
    quiet(&mut sim, &[standing, walker, master, bystander]);
    sim.send(walker, &["walk 18 6 0 14"]).unwrap();
    sim.command(
        CH1,
        "player.invisible",
        "state=on player=Hero3",
        testkit::sim::CommandCaller::Operator,
    )
    .unwrap()
    .unwrap();
    for session in [standing, walker, master, bystander, twin] {
        sim.received(session).unwrap();
    }
    assert!(player(&sim, walker).last_walk.is_some(), "a walk in flight");

    // The cells under the standing player, the game master, the walker's target, and (on the same grid, drawn as the
    // town) the twin's player.
    let current = synthetic();
    commit(&mut sim, &current, block(&current, 1, &[(10, 6), (10, 7), (18, 6)]));

    // Ring 1 around (10, 6): (10, 5) is in the lower row. Around (18, 6): (18, 5). Around (10, 7): (10, 6) and
    // (10, 8)'s row... (10, 6) is blocked now, so (9, 7) in its row, the lower column.
    assert_eq!(position(&sim, standing), (TOWN, (10, 5)));
    assert_eq!(position(&sim, walker), (TOWN, (18, 5)));
    assert_eq!(position(&sim, master), (TOWN, (9, 7)));
    assert_eq!(position(&sim, bystander), (TOWN, (12, 10)), "a walkable cell is kept");
    assert_eq!(position(&sim, twin), (TWIN, (10, 5)));
    assert!(
        player(&sim, walker).last_walk.is_none(),
        "the walk in flight ends where the player is put"
    );

    // `tp` to the map (the linked map hears it), the invisible game master's to itself alone.
    let bystander_got = sim.received(bystander).unwrap();
    assert_eq!(bystander_got, ["tp 1 1 10 5 0", "tp 1 2 18 5 0", "tp 1 5 10 5 0"]);
    assert_eq!(
        sim.received(master).unwrap(),
        ["tp 1 1 10 5 0", "tp 1 2 18 5 0", "tp 1 3 9 7 0", "tp 1 5 10 5 0"]
    );
    assert_eq!(headers(&mut sim, twin), ["tp", "tp", "tp"]);

    assert_eq!(
        reconciled(&sim),
        [
            ("engine", ContentPart::MapGrid, 2, 2),
            ("monsters", ContentPart::MapGrid, 2, 2)
        ],
        "the town and its twin, for the players and for the monsters and NPCs"
    );
    assert!(sim.check_content().is_empty());
    // Nothing else moved: no map change, no save.
    assert!(!sim.events().iter().any(|e| matches!(e, HostEvent::Fault(_))));
}

#[test]
fn the_players_of_a_removed_map_go_to_the_safe_place_without_a_new_portal_cooldown() {
    let mut sim = game();
    let first = place(&mut sim, 1, CORRIDOR, (5, 2));
    let second = place(&mut sim, 2, CORRIDOR, (10, 2));
    let elsewhere = place(&mut sim, 3, TOWN, (12, 6));
    sim.advance(10_000).unwrap();
    quiet(&mut sim, &[first, second, elsewhere]);
    let changed_at = player(&sim, first).map_changed_at();

    let current = synthetic();
    let removal = probe::remove_map(&current, CORRIDOR).unwrap();
    commit(&mut sim, &current, removal);

    assert_eq!(position(&sim, first), (SAFE_ROOM, (3, 3)));
    assert_eq!(position(&sim, second), (SAFE_ROOM, (3, 3)));
    assert_eq!(position(&sim, elsewhere), (TOWN, (12, 6)));
    // A reload is not the player's action: its portal cooldown runs on from its last map change.
    assert_eq!(player(&sim, first).map_changed_at(), changed_at);
    // No `c_map` of the map left: the version has no name for it any more.
    let got = headers(&mut sim, first);
    assert_eq!(got.first().map(String::as_str), Some("mapout"), "{got:?}");
    assert!(got.contains(&"at".to_owned()));
    // Saved where they stand now.
    assert_eq!(
        sim.store().position(CharacterId::new(1)),
        Some((SAFE_ROOM, CellPos::new(3, 3)))
    );
    // The town's portal into the corridor went with it: the town is cleared and drawn again (its portal, its NPC and
    // its shop's sign).
    assert_eq!(headers(&mut sim, elsewhere), ["mapclear", "gp", "in", "shop"]);
    assert_eq!(
        reconciled(&sim),
        [
            ("engine", ContentPart::MapGrid, 1, 1),
            ("portals", ContentPart::Portals, 2, 2),
            ("monsters", ContentPart::MapGrid, 1, 1)
        ],
        "the corridor's instance, then the town's and the corridor's; the corridor's for its monsters"
    );
    assert!(sim.check_content().is_empty());

    // The removed map's instance is empty: it winds down.
    sim.advance(301_000).unwrap();
    let world = sim.shard(0).unwrap().world();
    assert!(world.base_instance(CH1, CORRIDOR).is_none());
}

#[test]
fn a_map_drawn_as_another_client_map_is_joined_again_where_its_players_stand() {
    let mut sim = game();
    let open = place(&mut sim, 1, TWIN, (12, 6));
    // Walkable on the town's grid, blocked on grid 6.
    let walled = place(&mut sim, 2, TWIN, (8, 4));
    let town = place(&mut sim, 3, TOWN, (3, 2));
    quiet(&mut sim, &[open, walled, town]);

    // Grid 6, which no map used, is not in the version: the change carries it.
    let current = synthetic();
    let mut changes = edit(
        &current,
        "maps/maps.toml",
        "id = 5\nclient_map = 1",
        "id = 5\nclient_map = 6",
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
    changes.write("grids/6.bin", std::fs::read(root.join("grids/6.bin")).unwrap());
    commit(&mut sim, &current, changes);

    assert_eq!(position(&sim, open), (TWIN, (12, 6)));
    assert_eq!(position(&sim, walled), (TWIN, (8, 3)));
    let got = sim.received(open).unwrap();
    let at = got.iter().find(|line| line.starts_with("at ")).unwrap();
    assert!(at.starts_with("at 1 6 12 6 "), "the client loads client map 6: {at}");
    // The town hears its twin's players leave and come back (the maps are linked).
    let heard = headers(&mut sim, town);
    assert_eq!(heard.iter().filter(|h| *h == "out").count(), 2, "{heard:?}");
    assert_eq!(heard.iter().filter(|h| *h == "in").count(), 2, "{heard:?}");
    assert!(sim.check_content().is_empty());
}

#[test]
fn portals_added_or_changed_are_drawn_and_a_portal_gone_clears_the_map() {
    let mut sim = game();
    let field = place(&mut sim, 1, FIELD, (5, 9));
    let field_too = place(&mut sim, 2, FIELD, (6, 9));
    let town = place(&mut sim, 3, TOWN, (12, 6));
    quiet(&mut sim, &[field, field_too, town]);

    // Added on the field, and portal 4 disabled: one `gp` each, to the field alone.
    let current = synthetic();
    let mut changes = edit(
        &current,
        "portals/portals.toml",
        "to_map = 4\ntype = -1",
        "to_map = 4\ntype = -1\ndisabled = true\n\n[[portal]]\nid = 20\nmap = 2\nx = 3\ny = 3\nto_map = 1\nto_x = 3\nto_y = 2\ntype = -1",
    );
    let added = commit(&mut sim, &current, core::mem::take(&mut changes));
    assert_eq!(sim.received(field).unwrap(), ["gp 30 18 4 -1 4 1", "gp 3 3 1 -1 20 0"]);
    assert_eq!(headers(&mut sim, field_too), ["gp", "gp"]);
    assert!(headers(&mut sim, town).is_empty());
    assert_eq!(reconciled(&sim), [("portals", ContentPart::Portals, 1, 1)]);

    // Portal 20 moved to another cell: the field is cleared and drawn again, to each of its players.
    let moved = commit(
        &mut sim,
        &added,
        edit(
            &added,
            "portals/portals.toml",
            "x = 3\ny = 3\nto_map = 1",
            "x = 4\ny = 3\nto_map = 1",
        ),
    );
    assert_eq!(
        headers(&mut sim, field),
        ["mapclear", "gp", "gp", "gp", "in", "in", "in", "in", "shop"],
        "mapclear to the instance, then each player its gp list, the field's three monsters, its NPC and its sign"
    );
    assert_eq!(
        headers(&mut sim, field_too),
        ["mapclear", "gp", "gp", "gp", "in", "in", "in", "in", "shop"]
    );

    // Removed: the same.
    let removed = edit(
        &moved,
        "portals/portals.toml",
        "\n\n[[portal]]\nid = 20\nmap = 2\nx = 4\ny = 3\nto_map = 1\nto_x = 3\nto_y = 2\ntype = -1",
        "",
    );
    commit(&mut sim, &moved, removed);
    assert_eq!(
        headers(&mut sim, field),
        ["mapclear", "gp", "gp", "in", "in", "in", "in", "shop"]
    );
    assert!(headers(&mut sim, town).is_empty());
    // Nobody moved, nothing was saved.
    assert_eq!(position(&sim, field), (FIELD, (5, 9)));
}

#[test]
fn a_new_base_speed_reaches_every_player_of_the_class_with_cond() {
    let mut sim = game();
    let swordsman = place(&mut sim, 1, TOWN, (12, 6));
    let mage = enter(&mut sim, record(2, Class::Mage, TOWN, (13, 6)), Role::Player);
    let elsewhere = place(&mut sim, 3, FIELD, (5, 9));
    quiet(&mut sim, &[swordsman, mage, elsewhere]);

    let current = synthetic();
    commit(
        &mut sim,
        &current,
        edit(&current, "world.toml", "swordsman = 14", "swordsman = 20"),
    );

    assert_eq!(sim.received(swordsman).unwrap(), ["cond 1 1 0 0 20"]);
    assert_eq!(sim.received(elsewhere).unwrap(), ["cond 1 3 0 0 20"]);
    assert!(sim.received(mage).unwrap().is_empty());
    assert_eq!(player(&sim, swordsman).speed, 20);
    assert_eq!(player(&sim, mage).speed, 13);
    // The stats system's reconciler (D70), once per open instance: the town and the field.
    assert_eq!(
        reconciled(&sim),
        [("stats", ContentPart::BaseSpeed, 2, 2)],
        "once per open instance"
    );
    assert!(sim.check_content().is_empty());
}

#[test]
fn attributes_and_settings_are_read_at_use_and_send_nothing_at_the_commit() {
    let mut sim = game();
    let walker = place(&mut sim, 1, TOWN, (21, 6));
    sim.advance(10_000).unwrap();
    let current = synthetic();
    let mut changes = edit(
        &current,
        "maps/maps.toml",
        "id = 2\nname_id = 1002\nmusic = 2",
        "id = 2\nname_id = 1002\nmusic = 77",
    );
    changes.layer(&edit(
        &current,
        "world.toml",
        "cooldown_ms = 2000",
        "cooldown_ms = 30000",
    ));
    commit(&mut sim, &current, changes);
    assert!(sim.received(walker).unwrap().is_empty());
    assert_eq!(
        reconciled(&sim),
        [("engine", ContentPart::MapAttributes, 1, 1)],
        "the engine's links, once for the shard: no link changed, nothing sent"
    );

    // The field's new music at the next join; then the new cooldown at the next `preq`.
    sim.advance(21_000).unwrap();
    sim.send(walker, &["preq"]).unwrap();
    assert_eq!(position(&sim, walker).0, FIELD);
    let got = sim.received(walker).unwrap();
    let at = got.iter().find(|line| line.starts_with("at ")).unwrap();
    assert!(at.ends_with(" 77 -1"), "{at}");
    sim.advance(10_000).unwrap();
    sim.send(walker, &["walk 2 10 0 14"]).unwrap();
    sim.advance(5_000).unwrap();
    sim.received(walker).unwrap();
    sim.send(walker, &["preq"]).unwrap();
    assert_eq!(
        position(&sim, walker).0,
        FIELD,
        "15 s after its map change: within the new 30 s cooldown"
    );
}

#[test]
fn a_reload_runs_the_same_twice() {
    let transcript = run_twice(game, |sim| {
        let current = synthetic();
        let one = place(sim, 1, TOWN, (10, 6));
        place(sim, 2, FIELD, (5, 9));
        let focus = probe::focus(&current, Class::Swordsman).unwrap();
        for part in ContentPart::ALL {
            let changes = probe::mutation(part, &current, &focus).unwrap();
            let next = content::prepare(&current, changes).unwrap();
            let (next, diff, _) = next.into_parts();
            sim.commit_content(Arc::new(next), Arc::new(diff))?;
            // And back.
            let back = content::Diff::between(sim.shard(0).unwrap().content(), &current);
            sim.commit_content(Arc::clone(&current), Arc::new(back))?;
        }
        sim.send(one, &["walk 11 6 0 14"])?;
        Ok(())
    })
    .unwrap();
    assert!(!transcript.render().is_empty());
}

#[test]
fn the_players_of_a_removed_linked_map_leave_the_view_of_its_survivor() {
    let mut sim = game();
    let town = place(&mut sim, 1, TOWN, (12, 6));
    let twin = place(&mut sim, 2, TWIN, (10, 6));
    let master = place_as(&mut sim, 3, TWIN, (12, 10), Role::GameMaster);
    sim.command(
        CH1,
        "player.invisible",
        "state=on player=Hero3",
        testkit::sim::CommandCaller::Operator,
    )
    .unwrap()
    .unwrap();
    quiet(&mut sim, &[town, twin, master]);

    // The twin goes, and with it the town's link: the town still draws the twin's players.
    let current = synthetic();
    commit(&mut sim, &current, probe::remove_map(&current, TWIN).unwrap());

    assert_eq!(position(&sim, twin).0, SAFE_ROOM);
    // The twin's player leaves the town's view; the invisible game master was never in it.
    assert_eq!(sim.received(town).unwrap(), ["out 1 2"]);
    assert!(sim.check_content().is_empty());
}

/// The town's and its twin's links taken out, both ways.
fn unlinked(content: &Content) -> ChangeSet {
    let text = String::from_utf8(content.source().file("maps/maps.toml").unwrap().to_vec()).unwrap();
    assert!(text.contains("\nlinked = 5") && text.contains("\nlinked = 1"));
    let text = text.replacen("\nlinked = 5", "", 1).replacen("\nlinked = 1", "", 1);
    let mut changes = ChangeSet::new();
    changes.write("maps/maps.toml", text.into_bytes());
    changes
}

/// Council P3A r2 (D41): a link a commit removes or adds is reconciled at once, both ways: each side's players get
/// the `out` of the other's, then, linked again, the `in` (effect shown) and the `cl` of the other's; an invisible game
/// master is never shown, but sees.
#[test]
fn a_link_removed_then_added_again_is_drawn_both_ways() {
    let mut sim = game();
    let town = place(&mut sim, 1, TOWN, (12, 6));
    let twin = place(&mut sim, 2, TWIN, (10, 6));
    let master = place_as(&mut sim, 3, TOWN, (12, 10), Role::GameMaster);
    sim.command(
        CH1,
        "player.invisible",
        "state=on player=Hero3",
        testkit::sim::CommandCaller::Operator,
    )
    .unwrap()
    .unwrap();
    quiet(&mut sim, &[town, twin, master]);

    let first = synthetic();
    let apart = commit(&mut sim, &first, unlinked(&first));
    assert_eq!(sim.received(town).unwrap(), ["out 1 2"]);
    assert_eq!(
        sim.received(twin).unwrap(),
        ["out 1 1"],
        "the game master was never shown"
    );
    assert_eq!(sim.received(master).unwrap(), ["out 1 2"]);
    // Apart now: the twin does not hear the town.
    sim.send(town, &["walk 13 6 0 14"]).unwrap();
    assert!(sim.received(twin).unwrap().is_empty());
    quiet(&mut sim, &[town, master]);

    commit(&mut sim, &apart, ChangeSet::between(apart.source(), first.source()));
    let drawn = |lines: Vec<String>| -> Vec<String> {
        lines
            .iter()
            .map(|line| line.split(' ').take(5).collect::<Vec<_>>().join(" "))
            .collect()
    };
    assert_eq!(drawn(sim.received(town).unwrap()), ["in 1 Hero2 - 2", "cl 2 1 0"]);
    assert_eq!(drawn(sim.received(master).unwrap()), ["in 1 Hero2 - 2", "cl 2 1 0"]);
    assert_eq!(drawn(sim.received(twin).unwrap()), ["in 1 Hero1 - 1", "cl 1 1 0"]);
    let report = sim.shard(0).unwrap().reconcile_report().unwrap();
    assert!(report.settled() && report.faults == 0);
    assert!(sim.check_content().is_empty());
}

/// Lines no session sends.
struct NoLines;

impl shard::PacketQueues for NoLines {
    fn take(&mut self, _: SessionId, _: &mut shard::PacketBatch) {}
}

/// Council P3A r2: a reload that blocks a whole large map under a step's worth of players moves them all to safety in
/// that step at little cost: the grid knows it has no walkable cell, so no player's landing scans it, nor its rejoin
/// (before, this step took more than a minute). The engine alone, on one shard.
#[test]
fn a_large_map_blocked_whole_under_a_steps_players_is_left_in_one_cheap_step() {
    let grid = |c: char| vec![c.to_string().repeat(1024); 512].join("\n");
    let base = |id: u16| content::MapDoc {
        flags: vec![content::MapFlag::Base],
        ..content::MapDoc::new(id, 1000 + u32::from(id), u32::from(id))
    };
    let build = |town: &str| {
        content::ContentBuilder::new(content::testing::world_doc(2, (0, 0)))
            .grid(1, Grid::from_text(town).unwrap())
            .grid(2, Grid::from_text("..\n..").unwrap())
            .map(base(1))
            .map(base(2))
            .build()
            .unwrap()
    };
    let config = shard::ShardConfig {
        index: 0,
        channels: vec![CH1],
        seed: 7,
        tick_ms: 100,
        wall_start_us: 0,
    };
    let registry = Arc::new(game_api::RegistryBuilder::new().build().unwrap());
    let mut shard = shard::Shard::new(config, Arc::new(build(&grid('.'))), registry);
    let now = world::GameTime::ZERO;
    let players = u16::try_from(shard::RECONCILE_BUDGET).unwrap();
    for n in 0..players {
        let character = record(u64::from(n) + 1, Class::Swordsman, TOWN, (n, 0));
        let enter = shard::Inbound::Enter {
            session: SessionId::new(u64::from(n) + 1),
            account: AccountId::new(u64::from(n) + 1),
            role: Role::Player,
            character,
            save_floor: 0,
            channel: CH1,
            region: Region::English,
        };
        shard.handle(enter, now, &mut NoLines);
    }
    let blocked = build(&grid('#'));
    let current = shard.content();
    let changes = ChangeSet::between(current.source(), blocked.source());
    let (next, diff, _) = content::prepare(current, changes).unwrap().into_parts();
    let commit = shard::Commit {
        content: Arc::new(next),
        diff: Arc::new(diff),
    };

    let started = std::time::Instant::now();
    shard.handle(shard::Inbound::Commit(commit), now, &mut NoLines);
    shard.run_reconciles(now);
    let took = started.elapsed();
    assert_eq!(shard.reconciles_pending(), 0, "one step");
    let world = shard.world();
    for n in 1..=u64::from(players) {
        let player = world.player_by_character(CharacterId::new(n)).unwrap();
        assert_eq!(
            world.player(player).unwrap().location().map(|at| at.map),
            Some(FIELD),
            "player {n}"
        );
    }
    assert!(took < std::time::Duration::from_secs(10), "the step took {took:?}");
}
