//! A simulator with the game's systems on the synthetic content; heroes in the town (map 1, no monsters)
//! or on the field (map 2) next to monster 1 (placement 1 on (15, 8)).

use content::{CellPos, Content};
use game_api::ProgressRecord;
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId, SkillVnum};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, CommandCaller, Login, Region, Role, SessionId, SimConfig, Simulator};

pub const TOWN: MapId = MapId::new(1);
pub const FIELD: MapId = MapId::new(2);
pub const CH1: ChannelId = ChannelId::new(1);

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

/// A level-`level` adventurer `Hero<n>` with `hp` HP and 500 MP, knowing skills 200 to 204, on `cell` of `map`.
pub fn hero(n: u64, level: u8, hp: u32, map: MapId, cell: (u16, u16)) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: format!("Hero{n}").into(),
        class: Class::Adventurer,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level,
        job_level: 1,
        hero_level: 0,
        hp,
        mp: 500,
        map,
        cell: CellPos::new(cell.0, cell.1),
        items: Box::default(),
        progress: Box::new(ProgressRecord {
            skills: (200..=204).map(SkillVnum::new).collect(),
            ..ProgressRecord::default()
        }),
        save_version: 1,
    }
}

/// Puts `record` in the store and enters it; its session.
pub fn enter(sim: &mut Simulator, record: CharacterRecord) -> SessionId {
    let id = record.id;
    sim.store_mut().insert(record);
    let session = sim
        .enter(Login {
            account: AccountId::new(id.get()),
            role: Role::GameMaster,
            character: id,
            channel: CH1,
            region: Region::English,
        })
        .unwrap();
    sim.received(session).unwrap();
    session
}

/// Runs a command as the operator on channel 1; its answer.
pub fn command(sim: &mut Simulator, name: &str, args: &str) -> String {
    sim.command(CH1, name, args, CommandCaller::Operator)
        .unwrap()
        .unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

/// The lines of `lines` that start with `prefix`.
pub fn with(lines: &[String], prefix: &str) -> Vec<String> {
    lines.iter().filter(|line| line.starts_with(prefix)).cloned().collect()
}

/// Hero `n`'s player row.
pub fn player(sim: &Simulator, n: u64) -> &game_api::Player {
    let world = sim.shard(0).expect("one shard").world();
    world
        .player(world.player_by_character(CharacterId::new(n)).expect("the hero"))
        .expect("its row")
}

/// The cards running on hero `n`, in the order they landed.
pub fn cards(sim: &Simulator, n: u64) -> Vec<u16> {
    player(sim, n)
        .effects
        .as_deref()
        .map(|effects| effects.buffs().iter().map(|buff| buff.card.get()).collect())
        .unwrap_or_default()
}
