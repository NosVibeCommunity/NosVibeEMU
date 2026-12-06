//! Emotes (`docs/spec/world/emotes.md`): `guri 10 1 <user> <emote>` plays the emote's effect for the whole map.

use crate::support::{game, login, login_as};
use game_api::Role;
use system_presence::emote::emote_effect;
use testkit::sim::CommandCaller;

/// The client's emote numbers and the effects they play; anything else is no emote.
///
/// Source: reference server, the emote guri handler (973 to 999 + 4099, 1000 + 4116, 9000 to 9028 − 3883).
#[test]
fn each_emote_number_plays_its_effect() {
    assert_eq!(emote_effect(973), Some(5072));
    assert_eq!(emote_effect(984), Some(5083));
    assert_eq!(emote_effect(999), Some(5098));
    assert_eq!(emote_effect(1000), Some(5116));
    assert_eq!(emote_effect(9000), Some(5117));
    assert_eq!(emote_effect(9028), Some(5145));
    for none in [0, 972, 1001, 8999, 9029, -1] {
        assert_eq!(emote_effect(none), None, "{none}");
    }
}

/// The client's emote as the owner's play test 6 sent it (`guri 10 1 <id> 984`): `eff 1 <id> 5083` to the player and
/// everyone on its map. An unknown emote, another player's ID, an invisible game master's emote and the other guri
/// kinds do nothing.
///
/// Source: reference server, the guri handler (nothing while invisible) and its emote handler (the effect on the
/// player to the map); the owner's play test 6 (2026-12-06: the emotes did nothing).
#[test]
fn an_emote_plays_its_effect_for_the_map() {
    let mut sim = game(1);
    let a = sim.enter(login(1)).unwrap();
    let b = sim.enter(login(2)).unwrap();
    sim.received(a).unwrap();
    sim.received(b).unwrap();

    sim.send(a, &["guri 10 1 1 984"]).unwrap();
    assert_eq!(sim.received(a).unwrap(), ["eff 1 1 5083"]);
    assert_eq!(sim.received(b).unwrap(), ["eff 1 1 5083"]);

    sim.send(a, &["guri 10 1 1 5", "guri 10 1 2 984", "guri 5 1 1 50 3", "guri 2"])
        .unwrap();
    assert!(sim.received(a).unwrap().is_empty());
    assert!(sim.received(b).unwrap().is_empty());

    let g = sim.enter(login_as(3, Role::GameMaster)).unwrap();
    sim.command(
        crate::support::CH1,
        "player.invisible",
        "state=on player=hero3",
        CommandCaller::Operator,
    )
    .unwrap()
    .unwrap();
    sim.received(a).unwrap();
    sim.received(g).unwrap();
    sim.send(g, &["guri 10 1 3 984"]).unwrap();
    assert!(sim.received(a).unwrap().is_empty());
    assert!(sim.received(g).unwrap().is_empty());
}
