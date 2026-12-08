//! The character's options (`gop`, D158; `docs/spec/social/options.md`): the client's polarity, the message, `stat`
//! with every option, the hidden hat, the realm's copy.

use crate::support::{game, login};
use ids::CharacterId;
use system_presence::options::{OPTIONS, Store, rule_of, stored};

/// The stored value of each option from the client's `on`: options 1 to 5, 16 to 19 inverted, the rest direct.
///
/// Source: reference servers, the character option packet handler (`= !IsActive` for 1 to 5 and 16 to 19).
#[test]
fn each_option_is_stored_with_the_clients_polarity() {
    for rule in &OPTIONS {
        let inverted = matches!(rule.id, 1..=5 | 16..=19);
        assert_eq!(rule.store == Store::Inverted, inverted, "option {}", rule.id);
        assert_eq!(stored(rule.store, true), !inverted, "option {}", rule.id);
    }
    assert!(rule_of(0).is_none() && rule_of(20).is_none());
    assert_eq!(rule_of(8).map(|rule| rule.store), Some(Store::GroupSharing));
}

/// `stat`'s option bits from the stored state (`game_api::Social::stat_bits`): the stored bits, the revivals at 64 and
/// 128, the mouse aim lock inverted at 256, options 18 and 19 at `2^19` and `2^20`.
///
/// Source: reference servers, the `stat` generator.
#[test]
fn stat_carries_every_option() {
    let mut social = game_api::Social::default();
    let both = game_api::AutoRevive::NEW;
    // A new character: quick get up (1024) and the interface (65536); the mouse aim lock off (256).
    assert_eq!(social.stat_bits(both), 1024 + 65536 + 256);
    social.options = 0;
    assert_eq!(social.stat_bits(both), 256);
    for id in [1, 2, 3, 4, 5, 10, 11, 12, 13, 14, 15, 16, 17] {
        let mut one = game_api::Social {
            options: 0,
            ..game_api::Social::default()
        };
        one.set_option(id, true);
        assert_eq!(one.stat_bits(both), 256 | (1 << (id - 1)), "option {id}");
    }
    social.set_option(9, true);
    assert_eq!(social.stat_bits(both), 0);
    social.set_option(18, true);
    social.set_option(19, true);
    assert_eq!(social.stat_bits(both), (1 << 19) | (1 << 20));
    let off = game_api::AutoRevive {
        pets: false,
        partners: false,
    };
    assert_eq!(social.stat_bits(off), 64 | 128 | (1 << 19) | (1 << 20));
}

/// `gop 4 0` blocks whispers: stored, the message in the middle, `stat` with its bit, the realm's directory told; `gop
/// 16 0` hides the hat: the look to the map with the hat `0`; an unknown option does nothing.
#[test]
fn an_option_is_stored_confirmed_and_synced() {
    let mut sim = game(1);
    let a = sim.enter(login(1)).unwrap();
    let b = sim.enter(login(2)).unwrap();
    sim.received(a).unwrap();
    sim.received(b).unwrap();
    sim.send(a, &["gop 4 0"]).unwrap();
    let lines = sim.received(a).unwrap();
    assert_eq!(lines[0], "msg 0 Whispers disabled");
    assert_eq!(lines[1], format!("stat 221 221 60 60 0 {}", 1024 + 65536 + 256 + 8));
    let world = sim.shard(0).unwrap().world();
    let key = world.player_by_character(CharacterId::new(1)).unwrap();
    assert!(world.player(key).unwrap().progress().social().option(4));
    let entry = sim.realm().directory().get(CharacterId::new(1)).unwrap();
    assert_eq!(entry.profile.options & 8, 8, "the realm's copy");
    sim.send(a, &["gop 4 1"]).unwrap();
    assert_eq!(sim.received(a).unwrap()[0], "msg 0 Whispers enabled");

    sim.send(a, &["gop 16 0"]).unwrap();
    let lines = sim.received(a).unwrap();
    assert_eq!(lines[0], "msg 0 Hat is now hidden");
    let eq = sim.received(b).unwrap();
    assert_eq!(eq.len(), 1, "{eq:?}");
    assert!(
        eq[0].starts_with("eq 1 ") && eq[0].contains(" 0.-1.-1.-1.-1.-1.-1.0.-1.-1.-1 "),
        "{eq:?}"
    );
    sim.send(a, &["gop 30 1", "gop 18 1"]).unwrap();
    let lines = sim.received(a).unwrap();
    assert_eq!(lines.len(), 1, "18 stored without a message, 30 ignored: {lines:?}");
    assert!(lines[0].starts_with("stat "));
}
