//! The groups in the simulator on the synthetic content: what a saved character's social state refuses (a muted
//! player's group chat, `gop 5`'s blocked invitations).

use content::CellPos;
use game_api::{Role, World};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, Login, Region, SessionId, SimConfig, Simulator};

fn content() -> Arc<content::Content> {
    static CONTENT: OnceLock<Arc<content::Content>> = OnceLock::new();
    Arc::clone(CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    }))
}

/// `Hero<n>` in town, muted or not, with the social `options` set, entered; what it received on the way in dropped.
fn place(sim: &mut Simulator, n: u64, muted: bool, options: &[u8]) -> SessionId {
    let mut record = CharacterRecord {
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
        map: MapId::new(1),
        cell: CellPos::new(10 + u16::try_from(n).unwrap(), 6),
        items: Default::default(),
        progress: Default::default(),
        save_version: 1,
    };
    if muted {
        // A mute until 2100 (wall-clock microseconds, as `characters.extra` keeps it).
        record.progress.social.muted_until = Some(game_api::items::WallTime(4_102_444_800_000_000));
    }
    for &option in options {
        record.progress.social.set_option(option, true);
    }
    sim.store_mut().insert(record);
    let session = sim
        .enter(Login {
            account: AccountId::new(n),
            role: Role::Player,
            character: CharacterId::new(n),
            channel: ChannelId::new(1),
            region: Region::English,
        })
        .unwrap();
    sim.received(session).unwrap();
    session
}

fn sim() -> Simulator {
    Simulator::with_game(content(), SimConfig::default()).expect("the game's registry builds")
}

fn world(sim: &Simulator) -> &World {
    sim.shard(0).unwrap().world()
}

fn with<'a>(lines: &'a [String], header: &str) -> Vec<&'a str> {
    lines
        .iter()
        .filter(|line| line.split(' ').next() == Some(header))
        .map(String::as_str)
        .collect()
}

/// Groups `inviter` and `invited` (`n` their character numbers), dropping what they received.
fn group(sim: &mut Simulator, inviter: (SessionId, u64), invited: (SessionId, u64)) {
    sim.send(inviter.0, &[&format!("pjoin 1 {}", invited.1)]).unwrap();
    sim.send(invited.0, &[&format!("pjoin 3 {}", inviter.1)]).unwrap();
    sim.received(inviter.0).unwrap();
    sim.received(invited.0).unwrap();
}

/// A muted player's group line is refused with `msg 0` and reaches no one (the references do not check the mute on
/// group chat: a defect, D160).
#[test]
fn a_muted_member_cannot_speak_to_its_group() {
    let mut sim = sim();
    let muted = place(&mut sim, 1, true, &[]);
    let other = place(&mut sim, 2, false, &[]);
    group(&mut sim, (muted, 1), (other, 2));
    assert_eq!(world(&sim).social().groups.len(), 1);
    sim.send(muted, &[";hello"]).unwrap();
    let lines = sim.received(muted).unwrap();
    assert_eq!(with(&lines, "msg"), ["msg 0 You are muted."]);
    assert!(with(&lines, "spk").is_empty());
    assert!(with(&sim.received(other).unwrap(), "spk").is_empty());
    // The other member speaks: both get it.
    sim.send(other, &[";hi"]).unwrap();
    assert_eq!(with(&sim.received(muted).unwrap(), "spk"), ["spk 1 2 3 Hero2 hi"]);
}

/// A player blocking group invitations (`gop 5`) is not asked; the inviter is told (`info`).
#[test]
fn an_invitation_to_a_player_who_blocks_them_is_refused() {
    let mut sim = sim();
    let inviter = place(&mut sim, 1, false, &[]);
    let blocking = place(&mut sim, 2, false, &[5]);
    sim.send(inviter, &["pjoin 1 2"]).unwrap();
    assert_eq!(
        with(&sim.received(inviter).unwrap(), "info"),
        ["info The player blocks group invites."]
    );
    assert!(with(&sim.received(blocking).unwrap(), "dlg").is_empty());
    // An invitation of oneself, or of no one online, is nothing.
    sim.send(inviter, &["pjoin 1 1", "pjoin 1 99"]).unwrap();
    assert!(sim.received(inviter).unwrap().is_empty());
}
