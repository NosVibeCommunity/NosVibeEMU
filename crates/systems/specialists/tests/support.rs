//! A simulator with the game's systems on the synthetic content and three test items added to a copy of it: a neutral
//! card (look 2, 5 points a tick), a fire card (look 3, 1 point a tick) and a water fairy. Heroes stand in the town
//! (map 1) or on the field (map 2) next to monster 1 (placement 1 on (15, 8)).

use content::{CellPos, Content};
use game_api::ProgressRecord;
use game_api::items::{ItemInstance, ItemPlace, ItemsSnapshot};
use ids::{
    AccountId, ChannelId, CharacterId, Class, EquipSlot, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum,
};
use ids::{MapId, SkillVnum};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, CommandCaller, Login, Region, Role, SessionId, SimConfig, Simulator};

pub const TOWN: MapId = MapId::new(1);
pub const FIELD: MapId = MapId::new(2);
pub const CH1: ChannelId = ChannelId::new(1);

/// The synthetic content's most daily points (`specialists.toml`).
pub const MAX_NORMAL: u32 = 1_000;

/// The neutral card: item morph 2, 5 points a drain tick.
pub const CARD: ItemVnum = ItemVnum::new(990);
/// A character skill cooling down for 60 s, cast ID 9 (not known by [`hero`]: add it).
pub const LONG_COOLDOWN: SkillVnum = SkillVnum::new(996);

/// The fire card: item morph 3, 1 point a drain tick.
pub const FIRE_CARD: ItemVnum = ItemVnum::new(991);
/// A water fairy.
pub const WATER_FAIRY: ItemVnum = ItemVnum::new(992);
/// The synthetic fire fairy.
pub const FIRE_FAIRY: ItemVnum = ItemVnum::new(40);

/// The test items, appended to the synthetic content's first item file.
const ITEMS: &str = r#"
[[item]]
id = 990
name = 8
pocket = "specialist"
kind = "specialist"
slot = "specialist"
morph = 2
specialist = { morph = 1, points = 5, speed = 2 }

[[item]]
id = 991
name = 8
pocket = "specialist"
kind = "specialist"
slot = "specialist"
morph = 3
specialist = { morph = 2, points = 1, element = "fire" }

[[item]]
id = 992
name = 7
pocket = "equipment"
kind = "jewelry"
slot = "fairy"
element = { element = "water", rate = 30, max_rate = 50 }
"#;

/// The test card 990's skills (its item morph 2 is their `upgrade_type`: task 6.3), appended to the synthetic
/// content's skill file: its basic attack (990: a transformed hero casts it to drain), a dash aimed at its caster that
/// hits the enemies around its cell (993), a dash at a target with a cast time (994), a skill on its caster that is not
/// a dash (995); and a character skill cooling down for 60 s (996, cast ID 9: [`LONG_COOLDOWN`]).
const SKILLS: &str = r#"
[[skill]]
id = 990
name = 1
kind = "player"
cast_id = 0
class = 33
range = 1
cooldown = 5
upgrade_type = 2

[[skill]]
id = 993
name = 1
kind = "player"
cast_id = 1
class = 33
attack = "dash"
target = "self"
hit = "enemies_in_area"
range = 5
area = 2
cooldown = 30
upgrade_type = 2

[[skill]]
id = 994
name = 1
kind = "player"
cast_id = 2
class = 33
attack = "dash"
range = 3
cast_time = 5
cooldown = 30
upgrade_type = 2

[[skill]]
id = 995
name = 1
kind = "player"
cast_id = 3
class = 33
target = "self"
cooldown = 30
upgrade_type = 2

[[skill]]
id = 996
name = 1
kind = "player"
cast_id = 9
class = 0
range = 1
cooldown = 600
"#;

/// The synthetic content with the test items, prepared once on top of it (a change set: no file is written).
pub fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        let synthetic = content::load(&root).expect("the synthetic content loads");
        let items = synthetic.source().file("items/00.toml").expect("the first item file");
        let text = format!("{}{ITEMS}", std::str::from_utf8(items).expect("text"));
        let skills = synthetic.source().file("skills/00.toml").expect("the skill file");
        let skills = format!("{}{SKILLS}", std::str::from_utf8(skills).expect("text"));
        let mut changes = content::ChangeSet::new();
        changes.write("items/00.toml", text.into_bytes());
        changes.write("skills/00.toml", skills.into_bytes());
        let prepared = content::prepare(&synthetic, changes).expect("the test items load");
        Arc::new(prepared.into_content())
    });
    Arc::clone(content)
}

/// The game's systems on the test content.
pub fn game() -> Simulator {
    Simulator::with_game(content(), SimConfig::default()).expect("the game registers")
}

/// A level-30 swordsman `Hero<n>` wearing `card` (and `fairy`), knowing skills 200 to 204, on `cell` of `map`.
pub fn hero(n: u64, card: Option<ItemVnum>, fairy: Option<ItemVnum>, map: MapId, cell: (u16, u16)) -> CharacterRecord {
    let mut items = Vec::new();
    if let Some(card) = card {
        items.push((
            ItemPlace::Worn(EquipSlot::Specialist),
            ItemInstance::new(ItemInstanceId::new(n * 10 + 1), card, 1),
        ));
    }
    if let Some(fairy) = fairy {
        items.push((
            ItemPlace::Worn(EquipSlot::Fairy),
            ItemInstance::new(ItemInstanceId::new(n * 10 + 2), fairy, 1),
        ));
    }
    items.sort_by_key(|(place, _)| *place);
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
            skills: (200..=204).map(SkillVnum::new).collect(),
            points: game_api::PointPool {
                normal: MAX_NORMAL,
                additional: 0,
                refilled_day: testkit::sim::FIRST_DAY,
            },
            ..ProgressRecord::default()
        }),
        save_version: 1,
    }
}

/// Puts `record` in the store and enters it; its session and the lines of its entry.
pub fn enter(sim: &mut Simulator, record: CharacterRecord) -> (SessionId, Vec<String>) {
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
    let lines = sim.received(session).unwrap();
    (session, lines)
}

/// Sends `lines` and answers what the client received.
pub fn send(sim: &mut Simulator, session: SessionId, lines: &[&str]) -> Vec<String> {
    sim.send(session, lines).unwrap();
    sim.received(session).unwrap()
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

/// Starts the bar, waits it out and transforms; the lines received.
pub fn transform(sim: &mut Simulator, session: SessionId) -> Vec<String> {
    send(sim, session, &["sl 0"]);
    sim.advance(2_000).unwrap();
    sim.received(session).unwrap();
    send(sim, session, &["sl 1"])
}
