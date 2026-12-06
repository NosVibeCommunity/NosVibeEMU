//! A simulator with the game's systems on the synthetic content. Heroes are level-30 swordsmen in the town (map 1) or
//! on the field (map 2); their companions are synthetic monsters 1 (a pet, speed 10) and 30 (a partner).

use content::{CellPos, Content};
use game_api::items::{ItemInstance, ItemPlace, ItemsSnapshot};
use game_api::{Companion, CompanionRef, ProgressRecord};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId, MonsterVnum};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, CommandCaller, Login, Region, Role, SessionId, SimConfig, Simulator};

pub const TOWN: MapId = MapId::new(1);
pub const FIELD: MapId = MapId::new(2);
pub const CH1: ChannelId = ChannelId::new(1);
pub const CH2: ChannelId = ChannelId::new(2);

/// The pets' monster (speed 10).
pub const PET: MonsterVnum = MonsterVnum::new(1);
/// The partners' monster.
pub const PARTNER: MonsterVnum = MonsterVnum::new(30);

/// The synthetic content, loaded once.
pub fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    });
    Arc::clone(content)
}

/// The game's systems on the synthetic content.
pub fn game() -> Simulator {
    Simulator::with_game(content(), SimConfig::default()).expect("the game registers")
}

/// The server's systems (the game's and the world's commands, `player.teleport` among them).
pub fn server() -> Simulator {
    let registry = testkit::replay::server_registry().expect("the server's systems register");
    Simulator::new(content(), Arc::new(registry), &SimConfig::default())
}

/// The game's systems on channels 1 and 2, one shard each.
pub fn two_channels() -> Simulator {
    let config = SimConfig {
        channels: vec![CH1, CH2],
        shards: 2,
        ..SimConfig::default()
    };
    Simulator::with_game(content(), config).expect("the game registers")
}

/// A companion record: alive, full loyalty, 100 HP and 50 MP.
pub fn companion(at: CompanionRef, vnum: MonsterVnum, level: u8, in_team: bool) -> Companion {
    Companion::new(at, vnum, level, 7, 1000, (100, 50), None, in_team, 0)
}

/// A level-30 swordsman `Hero<n>` on `cell` of `map` with `companions`.
pub fn hero(n: u64, map: MapId, cell: (u16, u16), companions: Vec<Companion>) -> CharacterRecord {
    hero_with(n, map, cell, companions, Vec::new())
}

/// [`hero`] with items.
pub fn hero_with(
    n: u64,
    map: MapId,
    cell: (u16, u16),
    companions: Vec<Companion>,
    items: Vec<(ItemPlace, ItemInstance)>,
) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: format!("Hero{n}").into(),
        class: Class::Swordsman,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 30,
        job_level: 20,
        hero_level: 0,
        hp: 5000,
        mp: 5000,
        map,
        cell: CellPos::new(cell.0, cell.1),
        items: Box::new(ItemsSnapshot {
            items,
            ..ItemsSnapshot::default()
        }),
        progress: Box::new(ProgressRecord {
            companions,
            ..ProgressRecord::default()
        }),
        save_version: 1,
    }
}

/// A full team (partner 0 and pet 0) and pet 1 in the kennel.
pub fn team() -> Vec<Companion> {
    vec![
        companion(CompanionRef::partner(0), PARTNER, 8, true),
        companion(CompanionRef::pet(0), PET, 6, true),
        companion(CompanionRef::pet(1), PET, 5, false),
    ]
}

/// Hero `n`'s login on `channel`.
pub fn login(n: u64, channel: ChannelId) -> Login {
    Login {
        account: AccountId::new(n),
        role: Role::GameMaster,
        character: CharacterId::new(n),
        channel,
        region: Region::English,
    }
}

/// Puts `record` in the store and enters it on channel 1 as a game master; its session and the lines of its entry.
pub fn enter(sim: &mut Simulator, record: CharacterRecord) -> (SessionId, Vec<String>) {
    enter_as(sim, record, Role::GameMaster)
}

/// [`enter`] with a role.
pub fn enter_as(sim: &mut Simulator, record: CharacterRecord, role: Role) -> (SessionId, Vec<String>) {
    let id = record.id;
    sim.store_mut().insert(record);
    let session = sim
        .enter(Login {
            role,
            ..login(id.get(), CH1)
        })
        .unwrap();
    let lines = sim.received(session).unwrap();
    (session, lines)
}

/// Sends `lines` and answers what the client received.
pub fn send(sim: &mut Simulator, session: SessionId, lines: &[&str]) -> Vec<String> {
    sim.send(session, lines).unwrap();
    sim.received(session).unwrap()
}

/// Runs a command as the operator on channel 1; its answer or its refusal.
pub fn try_command(sim: &mut Simulator, name: &str, args: &str) -> Result<String, String> {
    sim.command(CH1, name, args, CommandCaller::Operator)
        .unwrap()
        .map_err(|e| e.to_string())
}

/// Runs a command as the operator on channel 1; its answer.
pub fn command(sim: &mut Simulator, name: &str, args: &str) -> String {
    try_command(sim, name, args).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

/// The lines of `lines` that start with `prefix`.
pub fn with(lines: &[String], prefix: &str) -> Vec<String> {
    lines.iter().filter(|line| line.starts_with(prefix)).cloned().collect()
}

/// The mates' `in 2` of `lines` (owner kind 3), not the NPCs'.
pub fn mates_in(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.starts_with("in 2 ") && line.split(' ').nth(11) == Some("3"))
        .cloned()
        .collect()
}

/// The index of the first line starting with `prefix`.
pub fn at(lines: &[String], prefix: &str) -> usize {
    lines
        .iter()
        .position(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix:?} in {lines:?}"))
}

/// The world of shard `index`.
pub fn world(sim: &Simulator, index: usize) -> &game_api::World {
    sim.shard(index).expect("the shard").world()
}

/// Hero `n`'s player row on shard 0.
pub fn player(sim: &Simulator, n: u64) -> &game_api::Player {
    player_on(sim, 0, n)
}

/// Hero `n`'s player row on shard `index`.
pub fn player_on(sim: &Simulator, index: usize, n: u64) -> &game_api::Player {
    let world = world(sim, index);
    world
        .player(world.player_by_character(CharacterId::new(n)).expect("the hero"))
        .expect("its row")
}

/// Hero `n`'s companion `at` on shard `index`.
pub fn record(sim: &Simulator, index: usize, n: u64, at: CompanionRef) -> Option<&Companion> {
    player_on(sim, index, n).companions()?.get(at)
}

/// The mate of hero `n`'s companion `at` on shard `index`: its client ID and cell.
pub fn mate_of(sim: &Simulator, index: usize, n: u64, at: CompanionRef) -> Option<(u32, CellPos)> {
    let key = record(sim, index, n, at)?.mate()?;
    let mate = world(sim, index).mate(key)?;
    Some((mate.client_id().get(), mate.cell()))
}

/// The map hero `n`'s companion `at` stands on (shard `index`), with the owner's.
pub fn same_instance(sim: &Simulator, index: usize, n: u64, at: CompanionRef) -> bool {
    let Some(key) = record(sim, index, n, at).and_then(Companion::mate) else {
        return false;
    };
    player_on(sim, index, n).instance() == Some(key.instance())
}

/// Commits a reload of the synthetic content (the version the simulator started on) that replaces, in `file`, the
/// first `from` of each edit by its `to`; the shard's checkers must pass after it.
pub fn reload(sim: &mut Simulator, file: &str, edits: &[(&str, &str)]) {
    let current = content();
    let text = String::from_utf8(current.source().file(file).unwrap().to_vec()).unwrap();
    let mut edited = text;
    for &(from, to) in edits {
        assert!(edited.contains(from), "{from:?} in {file}");
        edited = edited.replacen(from, to, 1);
    }
    let mut changes = content::ChangeSet::new();
    changes.write(file, edited.into_bytes());
    let (next, diff, _) = content::prepare(&current, changes).expect("valid").into_parts();
    sim.commit_content(Arc::new(next), Arc::new(diff)).unwrap();
    let violations = sim.check_content();
    assert!(violations.is_empty(), "{violations:?}");
}
