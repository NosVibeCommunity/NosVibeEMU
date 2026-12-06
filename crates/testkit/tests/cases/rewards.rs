//! A kill's experience on the full content (`NOSVIBE_FULL_CONTENT`, nightly): the client's monster file holds offsets
//! on a base of the monster's level (`docs/spec/rewards/experience.md` §2, council P5B), so NosVille's monster 333
//! (level 1, no offsets) gives experience.

use game_api::ProgressRecord;
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::Path;
use std::sync::Arc;
use testkit::sim::{CharacterRecord, CommandCaller, Login, Region, Role, SimConfig, Simulator};

content::declare_reads!(
    struct Reads {
        WorldSettings: ReadAtUse,
    }
);

#[test]
#[ignore = "needs the full content (NOSVIBE_FULL_CONTENT); the nightly runs it"]
fn a_nosville_monster_gives_experience_on_the_full_content() {
    let root = std::env::var_os("NOSVIBE_FULL_CONTENT").expect("NOSVIBE_FULL_CONTENT names the full content folder");
    let content = Arc::new(content::load(Path::new(&root)).unwrap_or_else(|e| panic!("the full content: {e}")));
    let start = content.view::<Reads>().world().start();
    let mut sim = Simulator::with_game(content, SimConfig::default()).expect("the game registers");
    let channel = ChannelId::new(1);
    sim.store_mut().insert(CharacterRecord {
        id: CharacterId::new(1),
        name: "Ada".into(),
        class: Class::Adventurer,
        gender: Gender::Female,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 1,
        job_level: 1,
        hero_level: 0,
        hp: 1_000,
        mp: 100,
        map: start.map,
        cell: start.cell,
        items: Box::default(),
        progress: Box::new(ProgressRecord::default()),
        save_version: 1,
    });
    sim.enter(Login {
        account: AccountId::new(1),
        role: Role::GameMaster,
        character: CharacterId::new(1),
        channel,
        region: Region::English,
    })
    .unwrap();
    assert_eq!(start.map, MapId::new(1), "NosVille");
    let command = |sim: &mut Simulator, name: &str, args: &str| {
        sim.command(channel, name, args, CommandCaller::Operator)
            .unwrap()
            .unwrap_or_else(|e| panic!("{name} {args}: {e}"))
    };
    command(&mut sim, "monster.spawn", "vnum=333 moves=no player=Ada");
    let killed = command(&mut sim, "monster.kill", "radius=3 player=Ada");
    assert_ne!(killed, "{\"killed\":[]}", "{killed}");
    let world = sim.shard(0).expect("one shard").world();
    let ada = world
        .player(world.player_by_character(CharacterId::new(1)).expect("Ada"))
        .expect("her row");
    let earned = ada.progress().earned;
    let gained = (
        ada.levels.level > 1 || earned.level_xp > 0,
        ada.levels.job > 1 || earned.job_xp > 0,
    );
    assert_eq!(gained, (true, true), "{:?} {earned:?}", ada.levels);
}
