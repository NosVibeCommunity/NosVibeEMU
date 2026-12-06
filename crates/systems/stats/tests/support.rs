//! A simulator on the synthetic content with the game's systems, and level-1 adventurers to enter it.

use content::{CellPos, Content};
use game_api::Role;
use game_api::items::{ItemInstance, ItemPlace, ItemsSnapshot};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum, MapId};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, CommandCaller, Login, Region, SessionId, SimConfig, Simulator};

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

/// Item `n` (numbered above the simulator's own) of `vnum`.
pub fn item(n: u64, vnum: u32) -> ItemInstance {
    ItemInstance::new(ItemInstanceId::new(100_000 + n), ItemVnum::new(vnum), 1)
}

/// A level-`level` adventurer `Hero<n>` on (12, 6) of the town, carrying `items`.
pub fn hero(n: u64, level: u8, items: Vec<(ItemPlace, ItemInstance)>) -> CharacterRecord {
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
        hp: 221,
        mp: 60,
        map: MapId::new(1),
        cell: CellPos::new(12, 6),
        items: Box::new(ItemsSnapshot {
            items,
            ..ItemsSnapshot::default()
        }),
        progress: Default::default(),
        save_version: 1,
    }
}

/// The game's systems with `records` stored and entered, in order; what they received on entering is dropped.
pub fn entered(records: Vec<CharacterRecord>) -> (Simulator, Vec<SessionId>) {
    entered_on(content(), records)
}

/// [`entered`] on `content`.
pub fn entered_on(content: Arc<Content>, records: Vec<CharacterRecord>) -> (Simulator, Vec<SessionId>) {
    let mut sim = Simulator::with_game(content, SimConfig::default()).expect("the game's registry builds");
    let mut sessions = Vec::new();
    for record in records {
        let n = record.id.get();
        sim.store_mut().insert(record);
        let login = Login {
            account: AccountId::new(n),
            role: Role::Player,
            character: CharacterId::new(n),
            channel: CH1,
            region: Region::English,
        };
        sessions.push(sim.enter(login).expect("the character enters"));
    }
    for &session in &sessions {
        sim.received(session).expect("the session is open");
    }
    (sim, sessions)
}

/// Runs a command as the operator and returns its answer, or the refusal's text.
pub fn operator(sim: &mut Simulator, name: &str, args: &str) -> Result<String, String> {
    sim.command(CH1, name, args, CommandCaller::Operator)
        .expect("the shard answers")
        .map_err(|error| error.to_string())
}

/// The lines of a received batch that start with `header`.
pub fn headed<'a>(lines: &'a [String], header: &str) -> Vec<&'a str> {
    lines
        .iter()
        .filter(|line| line.split(' ').next() == Some(header))
        .map(String::as_str)
        .collect()
}
