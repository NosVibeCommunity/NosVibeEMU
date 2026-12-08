//! Who sees whom (`docs/spec/world/visibility.md`): one, two and three clients, leaving, map changes, invisible game
//! masters, maps idling out, and the same run twice.

use crate::support::{game, headers, login, login_as, new_character, with_probe};
use game_api::Role;
use testkit::sim::{Simulator, run_twice};

/// `Hero<n>`'s `in` as a client receives it, standing on `(x, y)`: `effect` is the entry effect field.
fn hero_in(n: u64, x: u16, y: u16, effect: u8) -> String {
    format!(
        "in 1 Hero{n} - {n} {x} {y} 2 0 0 0 0 1 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 100 100 0 -1 0 0 0 0 {effect} 0 0 0 \
         -1 - 0 0 0 0 0 1 0 0|0|0 0 0 100 0 0"
    )
}

/// The lines after the world entry's skill list, mate slots, pockets, gold, specialist points and quick bars, the map join's eleven and the town's two portals (`gp`, the portals
/// system), without the monsters' and NPCs' `in` and the NPCs' shop signs (the monsters system: `in 3`, `in 2`,
/// `shop 2`).
fn after_join(sim: &mut Simulator, session: testkit::sim::SessionId) -> Vec<String> {
    let lines = sim.received(session).unwrap();
    assert_eq!(
        headers(&lines)[..26],
        [
            "ski", "exts", "sc_p_stc", "inv", "inv", "inv", "inv", "inv", "inv", "gold", "sp", "qslot", "qslot",
            "c_info", "c_mode", "equip", "lev", "stat", "at", "cond", "eq", "c_map", "sc", "pairy", "gp", "gp"
        ]
    );
    lines[26..]
        .iter()
        .filter(|line| {
            !line.starts_with("in 2 ")
                && !line.starts_with("in 3 ")
                && !line.starts_with("shop 2 ")
                // The friend lists the realm sends after the entry (the friends system's).
                && *line != "finit"
                && *line != "blinit"
        })
        .cloned()
        .collect()
}

#[test]
fn two_clients_see_each_other_arrive_and_leave() {
    let mut sim = game(1);
    let a = sim.enter(login(1)).unwrap();
    assert!(after_join(&mut sim, a).is_empty(), "nobody to see on an empty map");

    let b = sim.enter(login(2)).unwrap();
    // The newcomer gets those present, with the entry effect; those present get the newcomer, without.
    assert_eq!(after_join(&mut sim, b), [hero_in(1, 11, 6, 0)]);
    assert_eq!(sim.received(a).unwrap(), [hero_in(2, 12, 6, 1)]);

    sim.disconnect(b).unwrap();
    assert_eq!(sim.received(a).unwrap(), ["out 1 2"]);
}

#[test]
fn a_third_client_sees_the_others_in_the_order_they_came() {
    let mut sim = game(1);
    let a = sim.enter(login(1)).unwrap();
    let b = sim.enter(login(2)).unwrap();
    sim.received(a).unwrap();
    sim.received(b).unwrap();

    let c = sim.enter(login(3)).unwrap();
    assert_eq!(after_join(&mut sim, c), [hero_in(1, 11, 6, 0), hero_in(2, 12, 6, 0)]);
    assert_eq!(sim.received(a).unwrap(), [hero_in(3, 13, 6, 1)]);
    assert_eq!(sim.received(b).unwrap(), [hero_in(3, 13, 6, 1)]);

    sim.disconnect(a).unwrap();
    assert_eq!(sim.received(b).unwrap(), ["out 1 1"]);
    assert_eq!(sim.received(c).unwrap(), ["out 1 1"]);
}

#[test]
fn a_map_change_is_an_out_on_the_old_map_and_an_in_on_the_new() {
    let mut sim = with_probe();
    let a = sim.enter(login(1)).unwrap();
    let b = sim.enter(login(2)).unwrap();
    let c = sim.enter(login(3)).unwrap();
    for session in [a, b, c] {
        sim.received(session).unwrap();
    }

    sim.send(b, &["go 2 5 5"]).unwrap();
    assert_eq!(sim.received(a).unwrap(), ["out 1 2"]);
    assert_eq!(sim.received(c).unwrap(), ["out 1 2"]);
    let lines = sim.received(b).unwrap();
    assert_eq!(
        lines.len(),
        8,
        "the leave pair and the join of the empty field (presence's slots): {lines:?}"
    );

    sim.send(c, &["go 2 6 5"]).unwrap();
    assert_eq!(sim.received(a).unwrap(), ["out 1 3"]);
    assert_eq!(sim.received(b).unwrap(), [hero_in(3, 6, 5, 1)]);
    assert_eq!(sim.received(c).unwrap()[8..], [hero_in(2, 5, 5, 0)]);
}

#[test]
fn an_invisible_game_master_is_in_no_ones_view_but_sees_everyone() {
    let mut sim = with_probe();
    let a = sim.enter(login(1)).unwrap();
    let g = sim.enter(login_as(2, Role::GameMaster)).unwrap();
    sim.received(a).unwrap();
    sim.received(g).unwrap();

    // Hiding is a command's business (`out` then); here it hides and leaves for the field: no `out`.
    sim.send(g, &["hide", "go 2 5 5"]).unwrap();
    assert!(sim.received(a).unwrap().is_empty());
    sim.received(g).unwrap();

    // A player arriving does not see it; it sees the player.
    sim.send(a, &["go 2 6 5"]).unwrap();
    assert_eq!(
        sim.received(a).unwrap().len(),
        8,
        "the leave pair and the join, no `in`"
    );
    assert_eq!(sim.received(g).unwrap(), [hero_in(1, 6, 5, 1)]);

    // Leaving the world, it is not seen to go.
    sim.disconnect(g).unwrap();
    assert!(sim.received(a).unwrap().is_empty());

    // A game master who is not hidden is seen like anyone, with its flag.
    let v = sim.enter(login_as(3, Role::GameMaster)).unwrap();
    sim.send(v, &["go 2 3 3"]).unwrap();
    let lines = sim.received(a).unwrap();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("in 1 Hero3 - 3 3 3 2 2 "), "{}", lines[0]);
}

#[test]
fn a_map_nobody_stands_on_idles_out_after_the_configured_time() {
    let mut sim = game(1);
    let a = sim.enter(login(1)).unwrap();
    sim.disconnect(a).unwrap();
    let instances = |sim: &Simulator| sim.shard(0).unwrap().world().instance_count();
    assert_eq!(instances(&sim), 1, "warm");

    // Someone comes and goes in between: the map stays for the idle time after the last one left.
    sim.advance(100_000).unwrap();
    let b = sim.enter(login(2)).unwrap();
    sim.advance(50_000).unwrap();
    sim.disconnect(b).unwrap();
    sim.advance(299_999).unwrap();
    assert_eq!(instances(&sim), 1);
    sim.advance(1).unwrap();
    assert_eq!(instances(&sim), 0);
}

#[test]
fn the_same_visits_twice_give_the_same_transcript() {
    let make = || {
        let mut sim = with_probe();
        for n in 5..=6 {
            sim.store_mut().insert(new_character(n));
        }
        sim
    };
    let visits = |sim: &mut Simulator| {
        let a = sim.enter(login(1))?;
        let fresh = sim.enter(login(5))?;
        let g = sim.enter(login_as(2, Role::GameMaster))?;
        sim.send(a, &["go 4"])?;
        sim.send(g, &["hide", "go 4"])?;
        let other = sim.enter(login(6))?;
        sim.send(other, &["go 4"])?;
        sim.advance(400_000)?;
        sim.disconnect(fresh)?;
        sim.send(a, &["go 1"])?;
        sim.shutdown()
    };
    let transcript = run_twice(make, visits).unwrap();
    let text = transcript.render();
    assert!(text.contains("< mapout"), "{text}");
    assert!(text.contains("< in 1 Hero6"), "{text}");
}

/// `Hero<n>`'s `in` with the game master flag (`2`).
fn game_master_in(n: u64, x: u16, y: u16, effect: u8) -> String {
    hero_in(n, x, y, effect).replacen(&format!(" {x} {y} 2 0 "), &format!(" {x} {y} 2 2 "), 1)
}

#[test]
fn a_game_master_hides_with_its_command_and_shows_again() {
    use testkit::sim::CommandCaller;
    let mut sim = game(1);
    let a = sim.enter(login(1)).unwrap();
    let g = sim.enter(login_as(2, Role::GameMaster)).unwrap();
    sim.received(a).unwrap();
    sim.received(g).unwrap();
    let run = |sim: &mut Simulator, args: &str| {
        sim.command(crate::support::CH1, "player.invisible", args, CommandCaller::Operator)
            .unwrap()
    };

    // Hiding: the game master gets its new look (`eq`, mode 6), the others its `out`.
    assert_eq!(
        run(&mut sim, "state=on player=hero2"),
        Ok(r#"{"player":"Hero2","invisible":true,"text":"Hero2 is now invisible."}"#.to_owned())
    );
    assert_eq!(sim.received(a).unwrap(), ["out 1 2"]);
    let look = sim.received(g).unwrap();
    assert_eq!(headers(&look), ["eq"]);
    assert!(look[0].starts_with("eq 2 6 "), "{}", look[0]);

    // Asked again, nothing changes and nobody is told.
    assert_eq!(
        run(&mut sim, "state=on player=Hero2"),
        Ok(r#"{"player":"Hero2","invisible":true,"text":"Hero2 is now invisible."}"#.to_owned())
    );
    assert!(sim.received(a).unwrap().is_empty() && sim.received(g).unwrap().is_empty());

    // Showing (no state: the other): every session of the map gets its `in` with the appearing effect, itself too.
    assert_eq!(
        run(&mut sim, "player=Hero2"),
        Ok(r#"{"player":"Hero2","invisible":false,"text":"Hero2 is visible again."}"#.to_owned())
    );
    assert_eq!(sim.received(a).unwrap(), [game_master_in(2, 12, 6, 0)]);
    let shown = sim.received(g).unwrap();
    assert_eq!(headers(&shown), ["eq", "in"]);
    assert!(shown[0].starts_with("eq 2 2 "), "{}", shown[0]);
    assert_eq!(shown[1], game_master_in(2, 12, 6, 0));

    // Only a game master turns invisible; an unknown name is not found.
    assert_eq!(
        run(&mut sim, "state=on player=Hero1"),
        Err(game_api::CommandError::Refused("only a game master turns invisible"))
    );
    assert_eq!(
        run(&mut sim, "player=Nobody"),
        Err(game_api::CommandError::NotFound("player"))
    );
}

/// Linked maps (`visibility.md` §1; owner, 2026-12-04): the town (1) and its twin (5) on the synthetic content. Each
/// side gets the other's players at its map join (`in`, then the `cl` that draws them as invisible), their moves
/// (`mv`, `rest`, `dir`, `tp`) and their departure (`out`), both ways; portals' `gp` stays on its map.
#[test]
fn the_players_of_linked_maps_see_each_other_both_ways() {
    use crate::support::character;
    use content::CellPos;
    use ids::MapId;
    let mut sim = game(1);
    let twin = MapId::new(5);
    sim.store_mut().insert(character(5, twin, CellPos::new(12, 6)));
    let town = sim.enter(login(1)).unwrap();
    assert!(after_join(&mut sim, town).is_empty(), "the twin is empty");

    let sea = sim.enter(login(5)).unwrap();
    let lines = sim.received(sea).unwrap();
    assert_eq!(
        headers(&lines)[..24],
        [
            "ski", "exts", "sc_p_stc", "inv", "inv", "inv", "inv", "inv", "inv", "gold", "sp", "qslot", "qslot",
            "c_info", "c_mode", "equip", "lev", "stat", "at", "cond", "eq", "c_map", "sc", "pairy"
        ],
        "no gp: the twin has no portals, and the town's are not sent across"
    );
    assert_eq!(
        lines[24..],
        [
            hero_in(1, 11, 6, 0),
            "cl 1 1 0".to_owned(),
            "finit".to_owned(),
            "blinit".to_owned()
        ],
        "{lines:#?}"
    );
    // Across the link the joiner's `in` shows the effect (field `0`), as the joiner gets theirs (council B R10).
    assert_eq!(
        sim.received(town).unwrap(),
        [hero_in(5, 12, 6, 0), "cl 5 1 0".to_owned()]
    );

    // Moves cross both ways.
    let walk = |x: u16, y: u16| format!("walk {x} {y} {} 14", packets::movement::Walk::check_of(x, y));
    sim.send(sea, &[&walk(13, 6)]).unwrap();
    assert_eq!(sim.received(town).unwrap(), ["mv 1 5 13 6 14"]);
    assert_eq!(
        sim.received(sea).unwrap(),
        ["cond 1 5 0 0 14"],
        "the walker's own answer"
    );
    sim.send(town, &[&walk(10, 6)]).unwrap();
    assert_eq!(sim.received(sea).unwrap(), ["mv 1 1 10 6 14"]);
    sim.received(town).unwrap();
    sim.received(sea).unwrap();
    sim.send(sea, &["rest 1 1 5"]).unwrap();
    assert_eq!(sim.received(town).unwrap(), ["rest 1 5 1"]);
    assert_eq!(
        sim.received(sea).unwrap(),
        ["rest 1 5 1"],
        "the map, the sitter included"
    );
    sim.send(town, &["dir 3 1 1"]).unwrap();
    assert_eq!(sim.received(sea).unwrap(), ["dir 1 1 3"]);
    // A walk too far is put back with `tp` to the map: across too.
    sim.received(town).unwrap();
    sim.send(town, &[&walk(50, 6)]).unwrap();
    assert_eq!(sim.received(sea).unwrap(), ["tp 1 1 10 6 0"]);

    // Leaving: `out` across.
    sim.disconnect(town).unwrap();
    assert_eq!(sim.received(sea).unwrap(), ["out 1 1"]);
}

/// An invisible game master stays hidden across the link: no `in`, `cl` or move of it reaches the other map, and it
/// still sees the players there.
#[test]
fn an_invisible_game_master_stays_hidden_across_the_link() {
    use crate::support::character;
    use content::CellPos;
    use ids::MapId;
    use testkit::sim::CommandCaller;
    let mut sim = game(1);
    let twin = MapId::new(5);
    sim.store_mut().insert(character(5, twin, CellPos::new(12, 6)));
    let master = sim.enter(login_as(1, Role::GameMaster)).unwrap();
    sim.command(
        crate::support::CH1,
        "player.invisible",
        "state=on player=Hero1",
        CommandCaller::Operator,
    )
    .unwrap()
    .unwrap();
    sim.received(master).unwrap();

    let sea = sim.enter(login(5)).unwrap();
    let lines = sim.received(sea).unwrap();
    assert!(
        !lines.iter().any(|l| l.starts_with("in ") || l.starts_with("cl ")),
        "{lines:?}"
    );
    assert_eq!(
        sim.received(master).unwrap(),
        [hero_in(5, 12, 6, 0), "cl 5 1 0".to_owned()]
    );

    let walk = format!("walk 10 6 {} 14", packets::movement::Walk::check_of(10, 6));
    sim.send(master, &[&walk]).unwrap();
    sim.send(master, &["rest 1 1 1", "dir 3 1 1"]).unwrap();
    assert!(
        sim.received(sea).unwrap().is_empty(),
        "nothing of the game master crosses"
    );
    sim.disconnect(master).unwrap();
    assert!(sim.received(sea).unwrap().is_empty(), "nor its departure");
}

/// Y7: a player's `in` shows its HP and MP in percent of the sheet's maxima, rounded down, at least 1 while any is
/// left, at most 100 (reference server: `in`'s percentages); a sheet not built yet shows 100.
#[test]
fn the_hp_and_mp_percentages_are_of_the_sheets_maxima() {
    use system_presence::visibility::percent;
    assert_eq!(percent(0, 500), 0);
    assert_eq!(percent(1, 500), 1, "at least 1 while any is left");
    assert_eq!(percent(221, 266), 83);
    assert_eq!(percent(500, 500), 100);
    assert_eq!(percent(9_801, 2_722), 100, "above the maximum");
    assert_eq!(percent(221, 0), 100, "no sheet yet");
    assert_eq!(percent(0, 0), 0);
    assert_eq!(percent(u32::MAX, 1), 100);
}

/// Review R1-13: `in` shows a family's faction (3 angel, 4 demon) on a map of the factions only, never a game
/// master's.
///
/// Source: reference server, the player `in` (its faction on Act 4's faction maps, a game master's 0).
#[test]
fn the_faction_shows_on_the_factions_maps_only() {
    use game_api::social::FamilySummary;
    use system_presence::visibility::faction_shown;
    let mut angel = FamilySummary::new(ids::FamilyId::new(1), "Hearth", 1, 0);
    angel.faction = 1;
    let mut demon = angel.clone();
    demon.faction = 2;
    assert_eq!(faction_shown(Some(&angel), false, true), 3);
    assert_eq!(faction_shown(Some(&demon), false, true), 4);
    assert_eq!(faction_shown(Some(&angel), false, false), 0);
    assert_eq!(faction_shown(Some(&angel), true, true), 0);
    assert_eq!(faction_shown(None, false, true), 0);
}
