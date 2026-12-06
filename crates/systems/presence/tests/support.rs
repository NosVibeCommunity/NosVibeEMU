//! Simulators on the synthetic content, its characters and logins.

use content::{CellPos, Content};
use game_api::{Ctx, PacketError, PlayerKey, Registrar, RegistryBuilder, Request, Role};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, Login, Region, SessionId, SimConfig, Simulator};

pub const TOWN: MapId = MapId::new(1);
pub const SAFE_ROOM: MapId = MapId::new(4);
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

/// A level-1 swordsman `Hero<n>` saved (version 1) on `cell` of `map`.
pub fn character(n: u64, map: MapId, cell: CellPos) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: format!("Hero{n}").into(),
        class: Class::Swordsman,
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
        // Played before: its specialist points full (the synthetic content's 1,000) and refilled today, so its entry
        // changes nothing to save.
        progress: Box::new(game_api::ProgressRecord {
            points: game_api::PointPool {
                normal: 1000,
                additional: 0,
                refilled_day: testkit::sim::FIRST_DAY,
            },
            ..game_api::ProgressRecord::default()
        }),
        save_version: 1,
    }
}

/// A character the world never saved (version 0), stored where the lobby puts new characters.
pub fn new_character(n: u64) -> CharacterRecord {
    CharacterRecord {
        items: Default::default(),
        progress: Default::default(),
        save_version: 0,
        ..character(n, TOWN, CellPos::new(1, 1))
    }
}

/// Account `n` plays character `n` on channel 1.
pub fn login(n: u64) -> Login {
    login_as(n, Role::Player)
}

/// Account `n`, with `role`, plays character `n` on channel 1.
pub fn login_as(n: u64, role: Role) -> Login {
    Login {
        account: AccountId::new(n),
        role,
        character: CharacterId::new(n),
        channel: CH1,
        region: Region::English,
    }
}

/// The game's systems, `seed`, and characters 1 to 4 saved in the town on (11, 6) to (14, 6).
pub fn game(seed: u64) -> Simulator {
    let config = SimConfig {
        seed,
        ..SimConfig::default()
    };
    let mut sim = Simulator::with_game(content(), config).expect("the game's registry builds");
    store_heroes(&mut sim);
    sim
}

/// Presence and a probe that stands for the systems of later tasks: `go <map> [<x> <y>]` changes maps (portals),
/// `hide` makes the player an invisible game master (a command). Characters 1 to 4 as in [`game`].
pub fn with_probe() -> Simulator {
    let mut builder = RegistryBuilder::new();
    builder.add(system_presence::NAME, system_presence::register);
    builder.add("probe", probe);
    let registry = Arc::new(builder.build().expect("presence and the probe register"));
    let mut sim = Simulator::new(content(), registry, &SimConfig::default());
    store_heroes(&mut sim);
    sim
}

fn store_heroes(sim: &mut Simulator) {
    for n in 1..=4 {
        let x = 10 + u16::try_from(n).expect("a small number");
        sim.store_mut().insert(character(n, TOWN, CellPos::new(x, 6)));
    }
}

fn probe(r: &mut Registrar<'_>) {
    r.packet("go", go);
    r.packet("hide", hide);
}

fn go(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1).map(str::parse::<u16>);
    let map = words.next().and_then(Result::ok).ok_or(PacketError::NotNow)?;
    let cell = match (words.next(), words.next()) {
        (Some(Ok(x)), Some(Ok(y))) => Some(CellPos::new(x, y)),
        _ => None,
    };
    ctx.request(Request::ChangeMap {
        player,
        map: MapId::new(map),
        cell,
    });
    Ok(())
}

fn hide(ctx: &mut Ctx<'_>, player: PlayerKey, _: &str) -> Result<(), PacketError> {
    let hidden = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    hidden.flags.invisible = true;
    Ok(())
}

/// Where a session's player stands.
pub fn position(sim: &Simulator, session: SessionId) -> (MapId, CellPos) {
    let world = sim.shard(0).expect("one shard").world();
    let player = world.player_by_session(session).expect("in the world");
    let at = world.player(player).and_then(|p| p.location()).expect("on a map");
    (at.map, at.cell)
}

/// The headers of lines, in order.
pub fn headers(lines: &[String]) -> Vec<&str> {
    lines.iter().map(|line| line.split(' ').next().unwrap_or("")).collect()
}
