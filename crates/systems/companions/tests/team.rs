//! The team at entry, seen by the others, and `n_run 4` (send back, summon) (`entities.md` §3, §5).

use crate::support::{
    PET, TOWN, at, command, companion, enter, enter_as, game, hero, mate_of, mates_in, player, record, send, team, with,
};
use game_api::CompanionRef;

/// At entry the windows come in the companions' slot (`sc_p_stc`, each pet's `sc_p`, each partner's `sc_n`); at the
/// map join the team stands next to its owner (partner at x − 1, pet at x + 1, both at y + 1), and the owner gets
/// their `in 2` after the players', its control of each (`ctl`, `cond`), its windows again with the mates' IDs and
/// the party list (`pinit`, then `pst`).
#[test]
fn the_team_joins_its_owner_at_entry() {
    let mut sim = game();
    let (_, lines) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    let stc = at(&lines, "sc_p_stc");
    assert_eq!(lines[stc], "sc_p_stc 0 0");
    assert!(at(&lines, "exts") < stc && stc < at(&lines, "inv "));
    // The entry's windows name the team members by their kennel numbers: the map has not placed them yet.
    assert_eq!(
        lines[stc + 1].split(' ').take(4).collect::<Vec<_>>(),
        ["sc_p", "0", "1", "1879048448"]
    );
    assert_eq!(
        lines[stc + 2].split(' ').take(4).collect::<Vec<_>>(),
        ["sc_p", "1", "1", "1879048449"]
    );
    assert_eq!(
        lines[stc + 3].split(' ').take(4).collect::<Vec<_>>(),
        ["sc_n", "0", "30", "1879048192"]
    );

    let (partner, partner_cell) = mate_of(&sim, 0, 1, CompanionRef::partner(0)).expect("the partner stands");
    let (pet, pet_cell) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).expect("the pet stands");
    assert_eq!(
        ((partner_cell.x, partner_cell.y), (pet_cell.x, pet_cell.y)),
        ((4, 6), (6, 6))
    );
    assert!(
        mate_of(&sim, 0, 1, CompanionRef::pet(1)).is_none(),
        "the kennel stays home"
    );

    let mate_in = |id: u32, vnum: u32, x: u16, y: u16, hp: u8, mp: u8, kind: u8| {
        format!("in 2 {vnum} {id} {x} {y} 2 {hp} {mp} 0 0 3 1 1 0 -1 @ {kind} -1 0 0 0 0 0 0 0 0 0 0 0")
    };
    let ins = mates_in(&lines);
    assert_eq!(ins[0], mate_in(partner, 30, 4, 6, 17, 20, 1));
    assert_eq!(ins[1], mate_in(pet, 1, 6, 6, 66, 100, 2));
    assert_eq!(
        with(&lines, "ctl "),
        [format!("ctl 2 {partner} 3 0"), format!("ctl 2 {pet} 3 0")]
    );
    assert_eq!(
        with(&lines, "cond 2 "),
        [format!("cond 2 {partner} 0 0 10"), format!("cond 2 {pet} 0 0 10")]
    );
    let clear = at(&lines, "p_clear");
    assert!(at(&lines, "ctl ") < clear && clear < at(&lines, "pinit"));
    assert_eq!(
        lines[clear + 1].split(' ').take(4).collect::<Vec<_>>(),
        ["sc_p", "0", "1", &pet.to_string()]
    );
    assert_eq!(
        with(&lines, "pinit"),
        [format!(
            "pinit 2 2|{partner}|0|8|Mossback|-1|30|1|0|1|0 2|{pet}|1|6|Mossback|-1|1|1|0|1|0"
        )]
    );
    assert_eq!(
        with(&lines, "pst "),
        [
            format!("pst 2 {partner} 0 17 20 100 50 0 0 0 "),
            // The pet's 50 MP cut to its most (33) when placed.
            format!("pst 2 {pet} 1 66 100 100 33 0 0 0 ")
        ]
    );
    assert!(at(&lines, "pinit") < at(&lines, "pst "));
}

/// A player already there gets the joiner's mates after the joiner's `in`; one joining later gets them after the
/// players'. Without companions, a joiner gets no party list and no window but `sc_p_stc`.
#[test]
fn the_others_see_the_team() {
    let mut sim = game();
    let (two, lines) = enter(&mut sim, hero(2, TOWN, (8, 5), Vec::new()));
    assert!(with(&lines, "pinit").is_empty() && with(&lines, "p_clear").is_empty());
    assert_eq!(with(&lines, "sc_"), ["sc_p_stc 0 0"]);
    let (_, _) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    let seen = sim.received(two).unwrap();
    let hero1 = at(&seen, "in 1 Hero1");
    let mates = mates_in(&seen);
    assert_eq!(mates.len(), 2, "{seen:?}");
    assert!(hero1 < at(&seen, "in 2 "));

    let (_, lines) = enter(&mut sim, hero(3, TOWN, (9, 5), Vec::new()));
    assert_eq!(mates_in(&lines), mates);
    assert!(at(&lines, "in 1 Hero1") < at(&lines, "in 2 "));
    // Not its mates: no control for the others.
    assert!(with(&lines, "ctl ").is_empty());
}

/// `n_run 4 4` asks, `n_run 4 5` starts the 3 s bar, `n_run 4 6` once it is over sends the mate back (`out 2` to the
/// map, the messages, the window and party list again); too early it does nothing. A kennel companion is summoned
/// the same way (`n_run 4 7`, then `n_run 4 9`), by its window number; another of its kind in the team refuses.
#[test]
fn n_run_sends_back_and_summons() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    let (two, _) = enter(&mut sim, hero(2, TOWN, (8, 5), Vec::new()));
    sim.received(one).unwrap();
    let (pet, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();

    let lines = send(&mut sim, one, &[&format!("n_run 4 4 3 {pet}")]);
    assert_eq!(
        lines,
        [format!(
            "qna #n_run^4^5^3^{pet} Do you want to send your NosMate back to the Miniland?"
        )]
    );
    let lines = send(&mut sim, one, &[&format!("n_run 4 5 3 {pet}")]);
    assert_eq!(lines, [format!("delay 3000 10 #n_run^4^6^3^{pet}")]);
    sim.advance(2_900).unwrap();
    sim.received(one).unwrap();
    assert!(
        send(&mut sim, one, &[&format!("n_run 4 6 3 {pet}")]).is_empty(),
        "the bar is not over"
    );
    sim.advance(100).unwrap();
    sim.received(one).unwrap();
    sim.received(two).unwrap();
    let lines = send(&mut sim, one, &[&format!("n_run 4 6 3 {pet}")]);
    assert_eq!(with(&lines, "out "), [format!("out 2 {pet}")]);
    assert_eq!(
        with(&lines, "say "),
        ["say 1 1 11 Your NosMate has returned to the Miniland."]
    );
    assert_eq!(
        with(&lines, "msg "),
        ["msg 0 Your NosMate has returned to the Miniland."]
    );
    assert_eq!(with(&lines, "pinit").len(), 1);
    // Its skill leaves the bar (reference: the mate leave team event).
    assert_eq!(with(&lines, "petski"), ["petski -2"]);
    assert_eq!(with(&lines, "pet_cool2"), ["pet_cool2  0 0 0"]);
    assert_eq!(with(&sim.received(two).unwrap(), "out "), [format!("out 2 {pet}")]);
    let pet0 = record(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    assert!(!pet0.in_team && pet0.mate().is_none());
    // The same answer again: the bar was used.
    assert!(send(&mut sim, one, &[&format!("n_run 4 6 3 {pet}")]).is_empty());

    // Pet 1 from the kennel, by its window number.
    let kennel = 0x7000_0000_u32 + 256 + 1;
    let lines = send(&mut sim, one, &[&format!("n_run 4 7 3 {kennel}")]);
    assert_eq!(lines, [format!("delay 3000 11 #n_run^4^9^3^{kennel}")]);
    sim.advance(3_000).unwrap();
    sim.received(one).unwrap();
    let lines = send(&mut sim, one, &[&format!("n_run 4 9 3 {kennel}")]);
    let (summoned, cell) = mate_of(&sim, 0, 1, CompanionRef::pet(1)).expect("on the map");
    assert_eq!((cell.x, cell.y), (6, 6));
    assert_eq!(mates_in(&lines).len(), 1);
    assert_eq!(with(&lines, "ctl "), [format!("ctl 2 {summoned} 3 0")]);
    // Its skill on the bar (pet monster 1 has none: `petski -2`, reference), with its cooldown.
    assert_eq!(with(&lines, "petski"), ["petski -2"]);
    assert_eq!(mates_in(&sim.received(two).unwrap()).len(), 1);

    // Pet 0 now: another pet is in the team.
    let kennel0 = 0x7000_0000_u32 + 256;
    let lines = send(&mut sim, one, &[&format!("n_run 4 7 3 {kennel0}")]);
    assert_eq!(
        lines,
        [
            "say 1 1 11 Your NosMate is already in the team.",
            "msg 0 Your NosMate is already in the team."
        ]
    );
}

/// A companion above its owner's level is refused at the summon's end (`PET_SHOUTMESSAGE_HIGHER_LEVEL`).
#[test]
fn a_summon_above_the_owners_level_is_refused() {
    let mut sim = game();
    let mut record = hero(1, TOWN, (5, 5), vec![companion(CompanionRef::pet(0), PET, 9, false)]);
    record.level = 5;
    let (one, _) = enter_as(&mut sim, record, testkit::sim::Role::Player);
    let kennel = 0x7000_0000_u32 + 256;
    send(&mut sim, one, &[&format!("n_run 4 7 3 {kennel}")]);
    sim.advance(3_000).unwrap();
    sim.received(one).unwrap();
    let lines = send(&mut sim, one, &[&format!("n_run 4 9 3 {kennel}")]);
    assert_eq!(lines, ["msg 0 Your NosMate's level is higher than yours!"]);
    assert!(
        !player(&sim, 1)
            .companions()
            .unwrap()
            .get(CompanionRef::pet(0))
            .unwrap()
            .in_team
    );
}

/// Every kennel number fits the client's signed 32-bit entity IDs, and stays far above the client IDs an instance
/// gives.
#[test]
fn kennel_numbers_fit_a_signed_entity_id() {
    use game_api::CompanionKind;
    use system_companions::look::kennel_id;
    for kind in CompanionKind::ALL {
        let last = kennel_id(CompanionRef::new(kind, u8::MAX));
        assert!(i32::try_from(last).is_ok(), "{kind:?}: {last}");
    }
    assert!(kennel_id(CompanionRef::partner(0)) >= 0x1000_0000);
}

/// An idle player with a team is not saved again: the ticks that read its team's live state (the cooldowns' check,
/// the regeneration at full HP and MP) do not mark its progress, as for a player without one.
#[test]
fn an_idle_player_with_a_team_is_not_saved_again() {
    let mut sim = game();
    enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    enter(&mut sim, hero(2, TOWN, (9, 5), Vec::new()));
    // Its mates regenerate to their maxima, and the first saves pass.
    sim.advance(700_000).unwrap();
    let version =
        |sim: &testkit::sim::Simulator, n: u64| sim.store().get(ids::CharacterId::new(n)).unwrap().save_version;
    let before = (version(&sim, 1), version(&sim, 2));
    sim.advance(900_000).unwrap();
    assert_eq!((version(&sim, 1), version(&sim, 2)), before);
}

/// An invisible game master's mates are hidden as itself: turning invisible, the others get their `out 2`; a player
/// joining its map then gets none of their `in 2`; turning visible again, the others get their `in 2`. It keeps seeing
/// its own mates.
#[test]
fn an_invisible_game_masters_mates_are_hidden_with_it() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    let (two, _) = enter(&mut sim, hero(2, TOWN, (8, 5), Vec::new()));
    let (partner, _) = mate_of(&sim, 0, 1, CompanionRef::partner(0)).unwrap();
    let (pet, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    sim.received(one).unwrap();
    command(&mut sim, "player.invisible", "state=on player=Hero1");
    let seen = sim.received(two).unwrap();
    let mut outs = with(&seen, "out 2 ");
    outs.sort();
    let mut expected = vec![format!("out 2 {partner}"), format!("out 2 {pet}")];
    expected.sort();
    assert_eq!(outs, expected, "{seen:?}");
    assert!(with(&sim.received(one).unwrap(), "out 2 ").is_empty());

    let (three, lines) = enter(&mut sim, hero(3, TOWN, (9, 5), Vec::new()));
    assert!(mates_in(&lines).is_empty(), "{lines:?}");

    command(&mut sim, "player.invisible", "state=off player=Hero1");
    for session in [two, three] {
        let seen = sim.received(session).unwrap();
        assert_eq!(mates_in(&seen).len(), 2, "{seen:?}");
    }
    assert!(mates_in(&sim.received(one).unwrap()).is_empty());
}
