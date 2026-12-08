//! Simulators on the synthetic content's corridor (map 3: cells 1 to 38 on rows 1 to 3, a pillar on (20, 2)) and its
//! wall (map 8: a wall on column 11 from row 1 to row 10, open below) and its thick wall (map 9: columns 10 to 12 from
//! row 1 to row 6, open below), their characters and logins.

use content::{CellPos, Content};
use game_api::{Ctx, PacketError, PlayerKey, Registrar, RegistryBuilder, Request, Role};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, HostEvent, Login, Region, SessionId, SimConfig, Simulator};

pub const CORRIDOR: MapId = MapId::new(3);
pub const SAFE_ROOM: MapId = MapId::new(4);
pub const WALL: MapId = MapId::new(8);
pub const THICK_WALL: MapId = MapId::new(9);
pub const CH1: ChannelId = ChannelId::new(1);

/// A mage (speed 13) on (1, 1).
pub const MAGE: u64 = 1;
/// A swordsman (speed 14) on (1, 2).
pub const SWORDSMAN: u64 = 2;
/// An archer (speed 15) on (1, 3).
pub const ARCHER: u64 = 3;
/// A swordsman on (38, 2), who watches the others.
pub const WATCHER: u64 = 4;
/// A swordsman on the wall map, on (10, 2), west of the wall.
pub const CLIMBER: u64 = 5;
/// A swordsman on the thick wall map, on (9, 4), west of the wall.
pub const THICK_CLIMBER: u64 = 6;

/// The synthetic content, loaded once.
pub fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    });
    Arc::clone(content)
}

/// Character `n` of the corridor (see the constants), saved (version 1) at the start of its row, its specialist points
/// refilled today.
fn character(n: u64) -> CharacterRecord {
    let (class, cell) = match n {
        MAGE => (Class::Mage, CellPos::new(1, 1)),
        SWORDSMAN => (Class::Swordsman, CellPos::new(1, 2)),
        ARCHER => (Class::Archer, CellPos::new(1, 3)),
        CLIMBER => (Class::Swordsman, CellPos::new(10, 2)),
        THICK_CLIMBER => (Class::Swordsman, CellPos::new(9, 4)),
        _ => (Class::Swordsman, CellPos::new(38, 2)),
    };
    let map = match n {
        CLIMBER => WALL,
        THICK_CLIMBER => THICK_WALL,
        _ => CORRIDOR,
    };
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
        cell,
        items: Default::default(),
        // Refilled today: its entry changes no points, so only what a test does marks it for a save.
        progress: Box::new(game_api::ProgressRecord {
            points: game_api::PointPool {
                refilled_day: testkit::sim::FIRST_DAY,
                ..game_api::PointPool::default()
            },
            ..game_api::ProgressRecord::default()
        }),
        save_version: 1,
    }
}

/// Account `n` plays character `n` on channel 1.
pub fn login(n: u64) -> Login {
    Login {
        account: AccountId::new(n),
        role: Role::Player,
        character: CharacterId::new(n),
        channel: CH1,
        region: Region::English,
    }
}

/// The wall map (map 8, 24 × 14): a wall on column 11 from row 1 to row 10, open below it on rows 11 and 12.
pub const WALL_DRAWING: &str = "\
########################
#..........#...........#
#..........#...........#
#..........#...........#
#..........#...........#
#..........#...........#
#..........#...........#
#..........#...........#
#..........#...........#
#..........#...........#
#..........#...........#
#......................#
#......................#
########################
";

/// The thick wall map (map 9, 24 × 10): a wall on columns 10 to 12 from row 1 to row 6, open below it on rows 7 and 8.
pub const THICK_DRAWING: &str = "\
########################
#.........###..........#
#.........###..........#
#.........###..........#
#.........###..........#
#.........###..........#
#.........###..........#
#......................#
#......................#
########################
";

/// The synthetic content with the wall map added (`maps/wall.toml`, `grids/8.bin`), prepared once as a change of it:
/// the synthetic set itself stays as every other test and scenario knows it.
pub fn wall_content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let grid = content::Grid::from_text(WALL_DRAWING).expect("the wall's drawing");
        let thick = content::Grid::from_text(THICK_DRAWING).expect("the thick wall's drawing");
        let mut changes = content::ChangeSet::new();
        changes
            .write(
                "maps/wall.toml",
                b"[[map]]\nid = 8\nname_id = 1008\nmusic = 8\nflags = [\"base\"]\n".as_slice(),
            )
            .write("grids/8.bin", grid.to_bytes())
            .write(
                "maps/thick_wall.toml",
                b"[[map]]\nid = 9\nname_id = 1009\nmusic = 9\nflags = [\"base\"]\n".as_slice(),
            )
            .write("grids/9.bin", thick.to_bytes());
        let prepared = content::prepare(&self::content(), changes).expect("the wall map is a valid change");
        Arc::new(prepared.into_content())
    });
    Arc::clone(content)
}

/// The game's systems on [`wall_content`], the characters stored.
pub fn wall_game() -> Simulator {
    let mut sim = Simulator::with_game(wall_content(), SimConfig::default()).expect("the game's registry builds");
    store_heroes(&mut sim);
    sim
}

/// The game's systems (presence and movement among them), `seed`, the corridor's characters.
pub fn game(seed: u64) -> Simulator {
    let config = SimConfig {
        seed,
        ..SimConfig::default()
    };
    let mut sim = Simulator::with_game(content(), config).expect("the game's registry builds");
    store_heroes(&mut sim);
    sim
}

/// Movement alone and a probe that stands for the systems of later tasks: `go <map> <x> <y>` changes maps
/// (portals), `hide` makes the player an invisible game master (a command). No map join packets: presence is not
/// in it.
pub fn with_probe() -> Simulator {
    let mut builder = RegistryBuilder::new();
    builder.add(system_movement::NAME, system_movement::register);
    builder.add("probe", probe);
    let registry = Arc::new(builder.build().expect("movement and the probe register"));
    let mut sim = Simulator::new(content(), registry, &SimConfig::default());
    store_heroes(&mut sim);
    sim
}

fn store_heroes(sim: &mut Simulator) {
    for n in [MAGE, SWORDSMAN, ARCHER, WATCHER, CLIMBER, THICK_CLIMBER] {
        sim.store_mut().insert(character(n));
    }
}

fn probe(r: &mut Registrar<'_>) {
    r.packet("go", go);
    r.packet("hide", hide);
}

fn go(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1).map(str::parse::<u16>);
    let (Some(Ok(map)), Some(Ok(x)), Some(Ok(y))) = (words.next(), words.next(), words.next()) else {
        return Err(PacketError::NotNow);
    };
    ctx.request(Request::ChangeMap {
        player,
        map: MapId::new(map),
        cell: Some(CellPos::new(x, y)),
    });
    Ok(())
}

fn hide(ctx: &mut Ctx<'_>, player: PlayerKey, _: &str) -> Result<(), PacketError> {
    let hidden = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    hidden.flags.invisible = true;
    Ok(())
}

/// Enters characters `ns` in order and drops what they received on the way in.
pub fn enter(sim: &mut Simulator, ns: &[u64]) -> Vec<SessionId> {
    let sessions: Vec<_> = ns.iter().map(|&n| sim.enter(login(n)).unwrap()).collect();
    for &session in &sessions {
        sim.received(session).unwrap();
    }
    sessions
}

/// The player of a session.
pub fn player(sim: &Simulator, session: SessionId) -> &game_api::Player {
    let world = sim.shard(0).expect("one shard").world();
    let key = world.player_by_session(session).expect("in the world");
    world.player(key).expect("in the world")
}

/// Where a session's player stands.
pub fn position(sim: &Simulator, session: SessionId) -> (MapId, CellPos) {
    let at = player(sim, session).location().expect("on a map");
    (at.map, at.cell)
}

/// How many client packets a handler refused (`PacketError`) so far.
pub fn refused(sim: &Simulator) -> u64 {
    sim.shard(0).expect("one shard").stats().refused_packets
}

/// The saves the store took, by character, in order.
pub fn saves(sim: &Simulator) -> Vec<(CharacterId, u64)> {
    sim.events()
        .iter()
        .filter_map(|event| match *event {
            HostEvent::Saved {
                character,
                version,
                applied: true,
            } => Some((character, version)),
            _ => None,
        })
        .collect()
}

/// Sends one line from a session.
pub fn send(sim: &mut Simulator, session: SessionId, line: &str) {
    sim.send(session, &[line]).unwrap();
}
