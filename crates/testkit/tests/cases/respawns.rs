//! Respawns that cannot come back (`docs/spec/monsters/entities.md` §5, council P5A Z14): a shard restored from a
//! recording whose field gave its last client ID cannot bring back the monster due; its respawn stays listed, due one
//! idle think later, and is counted, so the placements' checker still finds it.

use content::{CellPos, Content};
use game_api::{Ctx, Entity, EntityKind, Event, PacketError, Player, PlayerKey, Registrar};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId, SpawnId};
use shard::{CharacterRecord, Shard, ShardConfig};
use std::sync::Arc;
use testkit::harness::synthetic_content;
use testkit::sim::{Login, SimConfig, Simulator};

const CH1: ChannelId = ChannelId::new(1);
const FIELD: MapId = MapId::new(2);

/// `kill <client id>`: the monster leaves with its respawn listed (`DespawnMonster`, as combat will raise it).
fn kill(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let id = line
        .split(' ')
        .nth(1)
        .and_then(|w| w.parse().ok())
        .ok_or(PacketError::NotNow)?;
    let instance = ctx
        .player(player)
        .and_then(Player::instance)
        .ok_or(PacketError::NotNow)?;
    let Some(Entity::Monster(monster)) =
        ctx.world()
            .entity_by_client_id(instance, EntityKind::Monster, game_api::ClientId::new(id))
    else {
        return Err(PacketError::NotNow);
    };
    ctx.emit(Event::DespawnMonster { monster, respawn: true });
    Ok(())
}

#[test]
fn a_respawn_that_cannot_come_back_stays_listed_and_is_counted() {
    let content: Arc<Content> = synthetic_content();
    let test: game_api::Register = |r: &mut Registrar<'_>| r.packet("kill", kill);
    let registry = Arc::new(testkit::probe::registry(&[("test", test)]).unwrap());
    let config = SimConfig::default();
    let mut sim = Simulator::new(Arc::clone(&content), Arc::clone(&registry), &config);
    sim.store_mut().insert(CharacterRecord {
        id: CharacterId::new(1),
        name: "Hero1".into(),
        class: Class::Swordsman,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 1,
        job_level: 1,
        hero_level: 0,
        hp: 221,
        mp: 60,
        map: FIELD,
        // Far from every monster's notice.
        cell: CellPos::new(2, 18),
        items: Default::default(),
        progress: Default::default(),
        save_version: 1,
    });
    let hero = sim
        .enter(Login {
            account: AccountId::new(1),
            role: testkit::sim::Role::Player,
            character: CharacterId::new(1),
            channel: CH1,
            region: testkit::sim::Region::English,
        })
        .unwrap();
    // Monster 3 (placement 3, respawn 5 s) leaves; its respawn is due 5 s later.
    sim.send(hero, &["kill 3"]).unwrap();
    sim.received(hero).unwrap();
    sim.start_recording(CH1).unwrap().unwrap();
    let mut recording = sim.stop_recording(CH1).unwrap().unwrap();
    // The field gave its last client ID.
    let field = recording
        .snapshot
        .instances
        .iter_mut()
        .find(|instance| instance.map == FIELD)
        .expect("the field is open");
    assert_eq!(field.population.respawns.len(), 1);
    field.population.next_client_id = 0;
    let shard_config = ShardConfig {
        index: 0,
        channels: config.channels.clone(),
        seed: config.seed,
        tick_ms: config.tick_ms,
        wall_start_us: 0,
    };
    let mut shard = Shard::restore(shard_config, content, registry, &recording.snapshot).unwrap();
    let start = shard.now().as_millis();
    for at in (start..=start + 6_000).step_by(100) {
        let now = world::GameTime::from_millis(at);
        shard.run_due_timers(now);
        shard.tick_active_maps(now);
        shard.flush_output(&mut |_| {});
        let _ = shard.drain_outbound().count();
    }
    let world = shard.world();
    let field = world.base_instance(CH1, FIELD).unwrap();
    let respawns = world.instance(field).unwrap().respawns();
    assert_eq!(respawns.len(), 1, "the respawn is listed again");
    assert_eq!(respawns[0].spawn, SpawnId::monster(3));
    assert!(respawns[0].due.as_millis() > start + 5_000, "{:?}", respawns[0]);
    assert!(world.respawn_retries() >= 1);
    assert!(
        world
            .monsters(field)
            .all(|(_, monster)| monster.spawn() != Some(SpawnId::monster(3)))
    );
    assert!(shard.check_content().is_empty(), "{:?}", shard.check_content());
}
