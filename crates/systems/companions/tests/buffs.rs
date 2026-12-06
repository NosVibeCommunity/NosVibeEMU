//! Buffs on companions (`docs/spec/companions/combat.md`, `docs/spec/combat/buffs.md`): a mate's buffs run out and
//! tick as a player's, its sheet follows them, its gauges list them. The synthetic cards: 1 (bad, attack −5, 5 s),
//! 3 (a bleeding: 3 HP every 2 s for 10 s), 5 (cannot move, 3 s).

use crate::support::{PET, TOWN, command, companion, enter, hero_with, mate_of, record, send, with, world};
use game_api::{Companion, CompanionRef};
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
    let key = record(sim, 0, 1, CompanionRef::pet(0))
        .and_then(Companion::mate)
        .unwrap();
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

/// A buff on a pet rebuilds its sheet: its HP within the new maxima, `pst` and, when what it shows changed, its window
/// and `cond`. A hold (card 5) shows in `cond` and keeps `ptctl` from moving it until it ends; a stun (card 7) keeps
/// `suctl` from attacking (its `cond` again).
///
/// Source: reference server, a mate's buffs (its statistics refreshed, its `cond` with `CanMove` and `CanAttack`), the
/// `ptctl` (may move) and `suctl` (`CanAttack`) handlers.
#[test]
fn a_pets_buffs_rebuild_its_sheet_and_hold_it() {
    let mut sim = crate::support::game();
    let pet = Companion::new(CompanionRef::pet(0), PET, 6, 7, 1000, (100_000, 50), None, true, 0);
    let (session, _) = enter(&mut sim, hero_with(1, TOWN, (5, 5), vec![pet], Vec::new()));
    let (id, cell) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    let key = record(&sim, 0, 1, CompanionRef::pet(0))
        .and_then(Companion::mate)
        .unwrap();
    let speed = world(&sim, 0).mate_sheet(key).unwrap().vitals().speed;
    let attack = |sim: &Simulator| world(sim, 0).mate_sheet(key).unwrap().main().min;
    let before = attack(&sim);
    sim.received(session).unwrap();

    command(&mut sim, "buff.apply", "card=4 mate=pet player=Hero1");
    let lines = sim.received(session).unwrap();
    assert_eq!(attack(&sim), before + 10);
    let hp_max = u32::try_from(world(&sim, 0).mate_sheet(key).unwrap().vitals().hp_max).unwrap();
    assert_eq!(
        record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().hp,
        hp_max,
        "within the maxima"
    );
    assert_eq!(with(&lines, &format!("pst 2 {id} ")).len(), 1, "{lines:?}");
    assert_eq!(with(&lines, "sc_p ").len(), 1, "{lines:?}");

    command(&mut sim, "buff.apply", "card=5 mate=pet player=Hero1");
    let lines = sim.received(session).unwrap();
    assert_eq!(
        with(&lines, "cond 2 "),
        [format!("cond 2 {id} 0 1 {speed}")],
        "{lines:?}"
    );
    let to = content::CellPos::new(cell.x + 2, cell.y);
    let lines = send(&mut sim, session, &[&format!("ptctl 1 1 {id} {} {}", to.x, to.y)]);
    assert_eq!(
        with(&lines, "cond 2 "),
        [format!("cond 2 {id} 0 1 {speed}")],
        "{lines:?}"
    );
    assert_eq!(mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap().1, cell, "held");
    sim.advance(3_100).unwrap();
    let lines = sim.received(session).unwrap();
    assert_eq!(
        with(&lines, "cond 2 "),
        [format!("cond 2 {id} 0 0 {speed}")],
        "{lines:?}"
    );
    send(&mut sim, session, &[&format!("ptctl 1 1 {id} {} {}", to.x, to.y)]);
    assert_eq!(mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap().1, to);

    let answer = command(&mut sim, "monster.spawn", "vnum=31 moves=no player=Hero1");
    let monster: String = answer
        .split_once("\"id\":")
        .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect())
        .unwrap();
    command(&mut sim, "buff.apply", "card=7 mate=pet player=Hero1");
    sim.received(session).unwrap();
    let lines = send(&mut sim, session, &[&format!("suctl 0 1 {id} 3 {monster}")]);
    assert!(with(&lines, "su ").is_empty(), "{lines:?}");
    assert_eq!(
        with(&lines, "cond 2 "),
        [format!("cond 2 {id} 1 0 {speed}")],
        "{lines:?}"
    );
}
