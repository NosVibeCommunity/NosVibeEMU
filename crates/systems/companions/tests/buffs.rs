//! Buffs on companions (`docs/spec/companions/combat.md`, `docs/spec/combat/buffs.md`): a mate's buffs run out and
//! tick as a player's, its sheet follows them, its gauges list them. The synthetic cards: 1 (bad, attack −5, 5 s),
//! 3 (a bleeding: 3 HP every 2 s for 10 s), 5 (cannot move, 3 s).

use crate::support::{PET, TOWN, command, companion, enter, hero_with, mate_of, record, world};
use game_api::{CompanionRef, Companion};
use testkit::sim::{SessionId, Simulator};

/// Hero1 with a pet in the team.
fn with_pet() -> (Simulator, SessionId, u32) {
    let mut sim = crate::support::game();
    let pet = companion(CompanionRef::pet(0), PET, 6, true);
    let (session, _) = enter(&mut sim, hero_with(1, TOWN, (5, 5), vec![pet], Vec::new()));
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).expect("the pet stands");
    (sim, session, id)
}

/// The cards running on Hero1's pet.
fn pet_cards(sim: &Simulator) -> Vec<u16> {
    let key = record(sim, 0, 1, CompanionRef::pet(0)).and_then(Companion::mate).unwrap();
    world(sim, 0)
        .effects(game_api::Entity::Mate(key))
        .map(|effects| effects.buffs().iter().map(|buff| buff.card.get()).collect())
        .unwrap_or_default()
}

/// A debuff on a pet runs out after its time, and a periodic card ticks on it, as on a player: the map tick visits
/// the buffed mates.
///
/// Source: reference server, the BCard tick system (every battle entity's buffs, mates included).
#[test]
fn a_pets_debuff_runs_out_and_its_bleeding_ticks() {
    let (mut sim, _, _) = with_pet();
    assert!(command(&mut sim, "buff.apply", "card=1 mate=pet player=Hero1").contains("landed"));
    assert_eq!(pet_cards(&sim), [1]);
    sim.advance(4_900).unwrap();
    assert_eq!(pet_cards(&sim), [1]);
    sim.advance(200).unwrap();
    assert!(pet_cards(&sim).is_empty());

    assert!(command(&mut sim, "buff.apply", "card=3 mate=pet player=Hero1").contains("landed"));
    let hp = record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().hp;
    sim.advance(2_100).unwrap();
    assert!(record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().hp < hp);
    sim.advance(10_000).unwrap();
    assert!(pet_cards(&sim).is_empty());
}
