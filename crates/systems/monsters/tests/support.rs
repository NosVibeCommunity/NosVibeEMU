//! Simulators on the synthetic content: the town (map 1) with one NPC (placement 1 on (20, 2)); the field (map 2)
//! with three monsters of kind 1 (placements 1 on (15, 8), 2 on (20, 15), 3 on (12, 3), which stands still and comes
//! back 5 s after it dies) and an NPC with dialog 7 (placement 2 on (16, 1)). A test system adds `kill <id> <respawn>`
//! (the despawn combat will raise), `hurt <id> <hp>`, `place <id> <x> <y>`, `npchome <id> <x> <y>` and `hit <id>`.

use content::{CellPos, ChangeSet, Content};
use game_api::{ClientId, Ctx, Entity, EntityKind, Event, PacketError, Player, PlayerKey, Registrar, Role};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, Login, Region, SessionId, SimConfig, Simulator};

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

/// The server's systems (the game's and the world's commands, through the probe's registry) and the test system on
/// `content`.
pub fn game_on(content: Arc<Content>) -> Simulator {
    let test: game_api::Register = |r: &mut Registrar<'_>| {
        r.packet("kill", kill);
        r.packet("hurt", hurt);
        r.packet("place", place);
        r.packet("hit", hit);
        r.packet("casting", casting);
        r.packet("npchome", npc_home);
        r.on(game_api::EventKind::MonsterAttacks, attacked);
    };
    let registry = testkit::probe::registry(&[("test", test)]).expect("the game and the test system register");
    Simulator::new(content, Arc::new(registry), &SimConfig::default())
}

/// The game's systems and the test system on the synthetic content.
pub fn game() -> Simulator {
    game_on(content())
}

/// The monster of the player's instance the client knows by `id`.
fn monster_of(ctx: &Ctx<'_>, player: PlayerKey, id: u32) -> Option<game_api::MonsterKey> {
    let instance = ctx.player(player).and_then(Player::instance)?;
    match ctx
        .world()
        .entity_by_client_id(instance, EntityKind::Monster, ClientId::new(id))?
    {
        Entity::Monster(key) => Some(key),
        _ => None,
    }
}

/// `kill <client id> <respawn 0|1>`: the monster leaves (`DespawnMonster`), as combat will raise it after a death.
fn kill(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1);
    let id = words.next().and_then(|w| w.parse().ok()).ok_or(PacketError::NotNow)?;
    let respawn = words.next() == Some("1");
    let monster = monster_of(ctx, player, id).ok_or(PacketError::NotNow)?;
    ctx.emit(Event::DespawnMonster { monster, respawn });
    Ok(())
}

/// `hurt <client id> <hp>`: sets a monster's HP (combat's damage path comes with task 5.6).
fn hurt(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1);
    let id = words.next().and_then(|w| w.parse().ok()).ok_or(PacketError::NotNow)?;
    let hp = words.next().and_then(|w| w.parse().ok()).ok_or(PacketError::NotNow)?;
    let monster = monster_of(ctx, player, id).ok_or(PacketError::NotNow)?;
    ctx.monster_mut(monster).ok_or(PacketError::NotNow)?.hp = hp;
    Ok(())
}

/// `place <client id> <x> <y>`: moves a monster (the AI's walk comes with task 5.3).
fn place(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let numbers: Vec<u32> = line.split(' ').skip(1).filter_map(|w| w.parse().ok()).collect();
    let [id, x, y] = numbers[..] else {
        return Err(PacketError::NotNow);
    };
    let monster = monster_of(ctx, player, id).ok_or(PacketError::NotNow)?;
    let cell = CellPos::new(u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0));
    ctx.move_monster(monster, cell).map_err(|_| PacketError::NotNow)
}

/// `npchome <client id> <x> <y>`: sets an NPC's spawn cell (as a placement on a cell blocked when it came to life
/// would), without moving it.
fn npc_home(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let numbers: Vec<u32> = line.split(' ').skip(1).filter_map(|w| w.parse().ok()).collect();
    let [id, x, y] = numbers[..] else {
        return Err(PacketError::NotNow);
    };
    let instance = ctx
        .player(player)
        .and_then(Player::instance)
        .ok_or(PacketError::NotNow)?;
    let Some(Entity::Npc(key)) = ctx
        .world()
        .entity_by_client_id(instance, EntityKind::Npc, ClientId::new(id))
    else {
        return Err(PacketError::NotNow);
    };
    let cell = CellPos::new(u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0));
    ctx.npc_mut(key).ok_or(PacketError::NotNow)?.spawn_cell = cell;
    Ok(())
}

/// `hit <client id>`: the player hit a monster (`Damaged`, as combat will raise it).
fn hit(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let id = line
        .split(' ')
        .nth(1)
        .and_then(|w| w.parse().ok())
        .ok_or(PacketError::NotNow)?;
    let monster = monster_of(ctx, player, id).ok_or(PacketError::NotNow)?;
    ctx.emit(Event::Damaged {
        target: Entity::Monster(monster),
        attacker: Entity::Player(player),
        amount: 1,
    });
    Ok(())
}

/// `casting <client id> <ms>`: the monster starts casting skill 1 at its target for `ms` (as combat does in task 5.6).
fn casting(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1).map(|w| w.parse::<u64>().ok());
    let (Some(Some(id)), Some(Some(ms))) = (words.next(), words.next()) else {
        return Err(PacketError::NotNow);
    };
    let monster = monster_of(ctx, player, u32::try_from(id).unwrap_or(0)).ok_or(PacketError::NotNow)?;
    let ends = ctx.now().plus_millis(ms);
    let skill = ids::SkillVnum::new(1);
    ctx.monster_mut(monster).ok_or(PacketError::NotNow)?.cast = Some(game_api::MonsterCast::new(skill, false, ends));
    Ok(())
}

/// On `MonsterAttacks`: the target player is told `attacked <monster client id> <skill or 0>` (combat answers it in
/// task 5.6).
fn attacked(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::MonsterAttacks { monster, target, skill } = *event else {
        return;
    };
    let (Some(monster), Entity::Player(player)) = (ctx.monster(monster).copied(), target) else {
        return;
    };
    let skill = skill.map_or(0, |skill| skill.get());
    ctx.send_text(player, &format!("attacked {} {skill}", monster.client_id().get()));
}

/// A level-1 swordsman `Hero<n>` saved (version 1) on `cell` of `map`, with far more HP than its sheet's maximum: the
/// combat system answers the monsters' attacks (task 5.6), and the hero outlives every test of the AI.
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
        hp: 1_000_000,
        mp: 60,
        map,
        cell,
        items: Default::default(),
        progress: Default::default(),
        save_version: 1,
    }
}

/// Account `n` plays character `n` on channel 1 with `role`.
pub fn login_as(n: u64, role: Role) -> Login {
    Login {
        account: AccountId::new(n),
        role,
        character: CharacterId::new(n),
        channel: CH1,
        region: Region::English,
    }
}

/// Stores `Hero<n>` on `cell` of `map` and enters it; what it received on the way in.
pub fn enter(sim: &mut Simulator, n: u64, map: MapId, cell: (u16, u16)) -> (SessionId, Vec<String>) {
    sim.store_mut().insert(character(n, map, CellPos::new(cell.0, cell.1)));
    let session = sim.enter(login_as(n, Role::Player)).unwrap();
    let mut lines = sim.received(session).unwrap();
    // The friend lists the realm sends after the entry (the friends system's, task 8.3).
    lines.retain(|line| line != "finit" && line != "blinit");
    (session, lines)
}

/// The lines of `lines` that start with `prefix`.
pub fn with(lines: &[String], prefix: &str) -> Vec<String> {
    lines.iter().filter(|line| line.starts_with(prefix)).cloned().collect()
}

/// The world of the only shard.
pub fn world(sim: &Simulator) -> &game_api::World {
    sim.shard(0).expect("one shard").world()
}

/// A content version made by editing a text file of `content`, committed; the new version.
pub fn commit(sim: &mut Simulator, current: &Content, path: &str, from: &str, to: &str) -> Arc<Content> {
    let text = String::from_utf8(current.source().file(path).unwrap().to_vec()).unwrap();
    assert!(text.contains(from), "{path} holds {from:?}");
    let mut changes = ChangeSet::new();
    changes.write(path, text.replacen(from, to, 1).into_bytes());
    let prepared = content::prepare(current, changes).expect("the change set is valid");
    let (content, diff, _) = prepared.into_parts();
    let content = Arc::new(content);
    sim.commit_content(Arc::clone(&content), Arc::new(diff)).unwrap();
    content
}

/// Commits the whole files `files` (path, bytes) over `current`.
pub fn commit_files(sim: &mut Simulator, current: &Content, files: Vec<(String, Vec<u8>)>) -> Arc<Content> {
    let mut changes = ChangeSet::new();
    for (path, bytes) in files {
        changes.write(path, bytes);
    }
    let prepared = content::prepare(current, changes).expect("the change set is valid");
    let (content, diff, _) = prepared.into_parts();
    let content = Arc::new(content);
    sim.commit_content(Arc::clone(&content), Arc::new(diff)).unwrap();
    content
}

/// `current`'s file `path` with `from` replaced by `to` (which it must hold).
pub fn edit(current: &Content, path: &str, from: &str, to: &str) -> (String, Vec<u8>) {
    let text = String::from_utf8(current.source().file(path).unwrap().to_vec()).unwrap();
    assert!(text.contains(from), "{path} holds {from:?}");
    (path.to_owned(), text.replacen(from, to, 1).into_bytes())
}

/// `current`'s grid of `map` with the cells `blocked` made not walkable.
pub fn blocked_grid(current: &Content, map: MapId, blocked: &[(u16, u16)]) -> (String, Vec<u8>) {
    let path = content::grid_path(map);
    let mut bytes = current.source().file(&path).unwrap().to_vec();
    let width = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    for &(x, y) in blocked {
        bytes[content::Grid::HEADER_LEN + usize::from(y) * width + usize::from(x)] |= content::CellFlags::NOT_WALKABLE;
    }
    (path, bytes)
}
