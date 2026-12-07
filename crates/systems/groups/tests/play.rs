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
    let mut record = place_record(n);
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

/// Review R1-4: groups are channel-local even on a shard that runs several channels: an invitation to a player of the
/// other channel is nothing, and so is the acceptance of an invitation made before the channels parted.
#[test]
fn players_of_two_channels_on_one_shard_are_never_grouped() {
    let mut sim = Simulator::with_game(
        content(),
        SimConfig {
            channels: vec![ChannelId::new(1), ChannelId::new(2)],
            shards: 1,
            ..SimConfig::default()
        },
    )
    .expect("the game's registry builds");
    let one = place(&mut sim, 1, false, &[]);
    let mut record_two = place_record(2);
    record_two.cell = CellPos::new(12, 6);
    sim.store_mut().insert(record_two);
    let two = sim
        .enter(Login {
            account: AccountId::new(2),
            role: Role::Player,
            character: CharacterId::new(2),
            channel: ChannelId::new(2),
            region: Region::English,
        })
        .unwrap();
    sim.received(two).unwrap();
    assert_eq!(sim.shard_count(), 1, "one shard runs both channels");
    sim.send(one, &["pjoin 1 2"]).unwrap();
    assert!(with(&sim.received(two).unwrap(), "dlg").is_empty(), "never asked");
    assert!(with(&sim.received(one).unwrap(), "info").is_empty());
    sim.send(two, &["pjoin 3 1"]).unwrap();
    assert!(world(&sim).social().groups.is_empty());
}

/// Review R1-10: at the acceptance the checks speak from the accepter's side: an accepter who blacklisted the inviter
/// meanwhile is told the inviter is on its blacklist (not that it was blocked).
#[test]
fn an_accepter_blacklisting_the_inviter_is_told_so() {
    let mut sim = sim();
    let inviter = place(&mut sim, 1, false, &[]);
    let accepter = place(&mut sim, 2, false, &[]);
    sim.send(inviter, &["pjoin 1 2"]).unwrap();
    assert_eq!(with(&sim.received(accepter).unwrap(), "dlg").len(), 1);
    sim.send(accepter, &["blins 1"]).unwrap();
    sim.advance(100).unwrap();
    sim.received(accepter).unwrap();
    sim.send(accepter, &["pjoin 3 1"]).unwrap();
    assert_eq!(
        with(&sim.received(accepter).unwrap(), "info"),
        ["info This player is on your blacklist."]
    );
    assert!(world(&sim).social().groups.is_empty());
}

/// Review R1-11: an invited player who blocks group invitations since (`gop 5 0`) cannot accept the invitation it had.
#[test]
fn an_accepter_blocking_invitations_since_is_not_grouped() {
    let mut sim = sim();
    let inviter = place(&mut sim, 1, false, &[]);
    let accepter = place(&mut sim, 2, false, &[]);
    sim.send(inviter, &["pjoin 1 2"]).unwrap();
    sim.received(accepter).unwrap();
    sim.send(accepter, &["gop 5 0", "pjoin 3 1"]).unwrap();
    assert!(world(&sim).social().groups.is_empty());
    assert!(with(&sim.received(inviter).unwrap(), "pinit").is_empty());
}

/// PR #20 review: group invitations fail closed until both players' saved blacklists have arrived from the realm.
#[test]
fn group_invite_is_refused_before_blacklist_is_ready() {
    let mut builder = game_api::RegistryBuilder::new();
    builder.add(system_groups::NAME, system_groups::register);
    let registry = Arc::new(builder.build().expect("groups registry builds"));
    let mut sim = Simulator::new(content(), registry, &SimConfig::default());
    let inviter = place(&mut sim, 1, false, &[]);
    let target = place(&mut sim, 2, false, &[]);
    let target_key = world(&sim).player_by_character(CharacterId::new(2)).unwrap();
    assert!(!world(&sim).social().blacklist_ready(target_key));
    sim.send(inviter, &["pjoin 1 2"]).unwrap();
    assert!(with(&sim.received(target).unwrap(), "dlg").is_empty());
    assert!(world(&sim).social().invitations.is_empty());
}

/// `Hero<n>`'s record in town, as [`place`] stores it.
fn place_record(n: u64) -> CharacterRecord {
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
        map: MapId::new(1),
        cell: CellPos::new(10 + u16::try_from(n).unwrap(), 6),
        items: Default::default(),
        progress: Default::default(),
        save_version: 1,
    }
}
