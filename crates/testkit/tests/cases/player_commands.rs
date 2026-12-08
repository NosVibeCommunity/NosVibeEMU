//! A player's own commands by name (`$pinv`, `$fl`, `$bl`): the target is found on the caller's channel only, as the
//! reference server's `pinv`, `fl` and `bl` find the session of that name on the channel, however the channels map to
//! shards (council R1-8: two channels on one shard).

use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use testkit::harness::synthetic_content;
use testkit::sim::{CharacterRecord, CommandCaller, Login, Region, Role, SimConfig, Simulator};

const CH1: ChannelId = ChannelId::new(1);
const CH2: ChannelId = ChannelId::new(2);

fn character(n: u64, name: &str) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: name.into(),
        class: Class::Swordsman,
        gender: Gender::Female,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 1,
        job_level: 1,
        hero_level: 0,
        hp: 221,
        mp: 60,
        map: MapId::new(1),
        cell: content::CellPos::new(10 + u16::try_from(n).unwrap(), 6),
        items: Box::default(),
        progress: Box::default(),
        save_version: 1,
    }
}

fn login(n: u64, channel: ChannelId) -> Login {
    Login {
        account: AccountId::new(n),
        role: Role::Player,
        character: CharacterId::new(n),
        channel,
        region: Region::English,
    }
}

#[test]
fn a_name_is_found_on_the_callers_channel_only() {
    let config = SimConfig {
        channels: vec![CH1, CH2],
        shards: 1,
        ..SimConfig::default()
    };
    let mut sim = Simulator::with_game(synthetic_content(), config).unwrap();
    sim.store_mut().insert(character(1, "Ada"));
    sim.store_mut().insert(character(2, "Bo"));
    sim.store_mut().insert(character(3, "Cy"));
    let ada = sim.enter(login(1, CH1)).unwrap();
    let bo = sim.enter(login(2, CH2)).unwrap();
    let cy = sim.enter(login(3, CH1)).unwrap();
    assert_eq!(sim.shard_index(CH1), sim.shard_index(CH2), "one shard");
    for session in [ada, bo, cy] {
        sim.received(session).unwrap();
    }
    for command in ["group.invite", "friend.add", "friend.block"] {
        let answer = sim
            .command(CH1, command, "name=Bo", CommandCaller::Session(ada))
            .unwrap()
            .unwrap();
        assert_eq!(
            answer, r#"{"found":false,"text":""}"#,
            "{command}: Bo plays on channel 2"
        );
        assert!(
            sim.received(ada)
                .unwrap()
                .iter()
                .any(|line| line == "msg 0 User not found!"),
            "{command}"
        );
        assert!(sim.received(bo).unwrap().is_empty(), "{command}: Bo hears nothing");
    }
    let answer = sim
        .command(CH1, "group.invite", "name=Cy", CommandCaller::Session(ada))
        .unwrap()
        .unwrap();
    assert_eq!(answer, r#"{"found":true,"text":""}"#, "Cy is on Ada's channel");
}
