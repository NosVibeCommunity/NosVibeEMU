//! Simulators on the synthetic content (the town, map 1, with portals on (22, 6) to the field and (1, 6) to the
//! corridor; the field, map 2, with portals on (1, 10) back to town and (30, 18) to a random cell of the safe room),
//! or on content built for a test; characters and logins.

use content::{CellPos, Content, ContentBuilder, Grid, MapDoc, MapFlag, PortalDoc};
use game_api::{Ctx, PacketError, PlayerKey, Registrar, RegistryBuilder, Role};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::Path;
use std::sync::{Arc, OnceLock};

content::declare_reads!(
    /// What the tests read of the grid to check a destination: `portals` itself does not read it (the engine checks a
    /// destination cell when it moves the player).
    pub struct GridReads {
        MapGrid: ReadAtUse,
    }
);
use testkit::sim::{CharacterRecord, HostEvent, Login, Region, SessionId, SimConfig, Simulator};

pub const TOWN: MapId = MapId::new(1);
pub const FIELD: MapId = MapId::new(2);
pub const CORRIDOR: MapId = MapId::new(3);
pub const SAFE_ROOM: MapId = MapId::new(4);
pub const CH1: ChannelId = ChannelId::new(1);
/// The portal cooldown of the world settings, in milliseconds.
pub const COOLDOWN: u64 = 2000;

/// The synthetic content, loaded once.
pub fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    });
    Arc::clone(content)
}

/// Two open maps of 12 × 8 cells, 1 and 2, with portals of every kind a test needs, all on map 1:
///
/// | ID | cell | type | leads to |
/// |---|---|---|---|
/// | 1 | (2, 2) | ordinary | map 1, (9, 5): the same map |
/// | 2 | (5, 2) | raid (8) | map 2, (1, 1) |
/// | 3 | (6, 2) | ordinary | map 2, (2, 2): behind portal 2 for a player within reach of both |
/// | 4 | (2, 6) | ordinary, disabled | map 2, (3, 3) |
/// | 5 | (9, 6) | shop teleport (20) | map 2, (4, 4) |
pub fn built() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let open = "............\n".repeat(8);
        let base = |id| MapDoc {
            flags: vec![MapFlag::Base],
            ..MapDoc::new(id, 2000 + u32::from(id), 0)
        };
        let portal = |id, (x, y), kind, (to_x, to_y)| PortalDoc {
            id,
            map: 1,
            x,
            y,
            to_map: if id == 1 { 1 } else { 2 },
            to_x: Some(to_x),
            to_y: Some(to_y),
            kind,
            disabled: id == 4,
        };
        let content = ContentBuilder::new(content::testing::world_doc(1, (1, 1)))
            .grid(1, Grid::from_text(&open).unwrap())
            .grid(2, Grid::from_text(&open).unwrap())
            .map(base(1))
            .map(base(2))
            .portal(portal(1, (2, 2), -1, (9, 5)))
            .portal(portal(2, (5, 2), 8, (1, 1)))
            .portal(portal(3, (6, 2), -1, (2, 2)))
            .portal(portal(4, (2, 6), -1, (3, 3)))
            .portal(portal(5, (9, 6), 20, (4, 4)))
            .build()
            .expect("the test content is valid");
        Arc::new(content)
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
        progress: Default::default(),
        save_version: 1,
    }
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

/// The game's systems on the synthetic content, `seed`.
pub fn game(seed: u64) -> Simulator {
    game_on(content(), seed)
}

/// The game's systems on `content`, `seed`.
pub fn game_on(content: Arc<Content>, seed: u64) -> Simulator {
    let config = SimConfig {
        seed,
        ..SimConfig::default()
    };
    Simulator::with_game(content, config).expect("the game's registry builds")
}

/// The server's systems (the game's and the world's commands, `player.teleport` among them) on the synthetic content,
/// `seed`.
pub fn server(seed: u64) -> Simulator {
    let config = SimConfig {
        seed,
        ..SimConfig::default()
    };
    let registry = testkit::replay::server_registry().expect("the server's systems register");
    Simulator::new(content(), Arc::new(registry), &config)
}

/// Portals alone and a probe: `hide` makes the player an invisible game master (the command that does it comes with
/// the game master commands). No other map join packet than `gp`: presence is not in it.
pub fn with_probe(content: Arc<Content>) -> Simulator {
    let mut builder = RegistryBuilder::new();
    builder.add(system_portals::NAME, system_portals::register);
    builder.add("probe", |r: &mut Registrar<'_>| r.packet("hide", hide));
    let registry = Arc::new(builder.build().expect("portals and the probe register"));
    Simulator::new(content, registry, &SimConfig::default())
}

fn hide(ctx: &mut Ctx<'_>, player: PlayerKey, _: &str) -> Result<(), PacketError> {
    ctx.player_mut(player).ok_or(PacketError::NotNow)?.flags.invisible = true;
    Ok(())
}

/// Stores `Hero<n>` on `cell` of `map`, enters it as a player and drops what it received on the way in.
pub fn place(sim: &mut Simulator, n: u64, map: MapId, cell: (u16, u16)) -> SessionId {
    place_as(sim, n, map, cell, Role::Player)
}

/// [`place`] with a role.
pub fn place_as(sim: &mut Simulator, n: u64, map: MapId, cell: (u16, u16), role: Role) -> SessionId {
    sim.store_mut().insert(character(n, map, CellPos::new(cell.0, cell.1)));
    let session = sim.enter(login_as(n, role)).unwrap();
    sim.received(session).unwrap();
    session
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

/// Sends `preq` from a session.
pub fn preq(sim: &mut Simulator, session: SessionId) {
    sim.send(session, &["preq"]).unwrap();
}

/// The headers of a session's lines received since the last call.
pub fn headers(sim: &mut Simulator, session: SessionId) -> Vec<String> {
    sim.received(session)
        .unwrap()
        .iter()
        .map(|line| line.split(' ').next().unwrap_or_default().to_owned())
        .collect()
}
