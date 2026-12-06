//! A card's dashes (`docs/spec/specialists/skills.md` §3): a dash aimed at its caster lands on the cell it names and
//! hits around it; a dash whose target is gone still shows where its caster landed; a cell on a skill that is not a
//! dash is refused. Card 990's skills: 993 (cast 1, self, dash, area 2), 994 (cast 2, a targeted dash with a cast
//! time), 995 (cast 3, self, not a dash). Monster 1 stands on (15, 8) of the field.

use crate::support::{CARD, FIELD, command, enter, game, hero, player, send, transform, with};

/// The words of a line.
fn words(line: &str) -> Vec<&str> {
    line.split(' ').collect()
}

/// A self-aimed dash moves its caster to its cell, hits the enemies around that cell and names it in `su`.
///
/// Source: reference server, the skill handler (the dash's cell checked and kept for a skill on its caster) and the
/// hit processing (the caster moved first, the dash's `su` with its cell).
#[test]
fn a_self_aimed_dash_lands_on_its_cell_and_hits_around_it() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (5, 8)));
    enter(&mut sim, hero(2, None, None, FIELD, (10, 8)));
    transform(&mut sim, one);
    command(&mut sim, "monster.kill", "radius=30 player=Hero1");
    // A monster next to Hero2: within the dash's reach of Hero1 (range 5 + 2), out of the area around Hero1.
    let (id, (x, y)) = spawn_still(&mut sim);
    sim.received(one).unwrap();
    let lines = send(&mut sim, one, &[&format!("u_s 1 1 1 {x} {y}")]);
    let su = with(&lines, "su ");
    // On the caster first (an area around it: no damage, mode -2, the landing cell), then the monster.
    //
    // Source: reference server, the hit's processing (the dash form of `su` on the caster before the first target).
    assert_eq!(su.len(), 2, "{lines:?}");
    let own = words(&su[0]);
    assert_eq!(
        (own[3], own[9], own[10], own[14]),
        ("1", x.to_string().as_str(), y.to_string().as_str(), "-2")
    );
    let su = words(&su[1]);
    assert_eq!(
        (su[3], su[4]),
        ("3", id.to_string().as_str()),
        "the monster hit: {lines:?}"
    );
    assert_eq!(
        (su[9], su[10]),
        (x.to_string().as_str(), y.to_string().as_str()),
        "the landing cell in su"
    );
    let cell = player(&sim, 1).location().unwrap().cell;
    assert_eq!((cell.x, cell.y), (x, y), "the caster moved");
}

/// Spawns monster 1 standing still next to Hero2; its client ID and cell.
fn spawn_still(sim: &mut testkit::sim::Simulator) -> (u32, (u16, u16)) {
    let answer = command(sim, "monster.spawn", "vnum=1 moves=no player=Hero2");
    let field = |name: &str| -> u32 {
        let digits: String = answer
            .split_once(&format!("\"{name}\":"))
            .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect())
            .unwrap_or_default();
        digits.parse().unwrap_or_else(|_| panic!("{answer}"))
    };
    let cell = |n: u32| u16::try_from(n).expect("a cell");
    (field("id"), (cell(field("x")), cell(field("y"))))
}

/// A self-aimed dash that hits no one shows the caster on its new cell (mode -2).
///
/// Source: reference server, a hit without targets (`su` of the caster on itself, mode -2, the dash's cell).
#[test]
fn a_self_aimed_dash_that_hits_no_one_shows_its_cell() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (11, 8)));
    let (two, _) = enter(&mut sim, hero(2, None, None, FIELD, (11, 9)));
    transform(&mut sim, one);
    sim.received(two).unwrap();
    let lines = send(&mut sim, one, &["u_s 1 1 1 7 8"]);
    let su = with(&lines, "su ");
    assert_eq!(su.len(), 1, "{lines:?}");
    let su = words(&su[0]);
    assert_eq!((su[1], su[2], su[3], su[4]), ("1", "1", "1", "1"), "on the caster");
    assert_eq!((su[9], su[10], su[14]), ("7", "8", "-2"));
    let cell = player(&sim, 1).location().unwrap().cell;
    assert_eq!((cell.x, cell.y), (7, 8));
    assert_eq!(with(&sim.received(two).unwrap(), "su ").len(), 1, "the map sees it");
}

/// A dash whose target died during its cast still lands its caster, and the instance sees the cell.
///
/// Source: reference server, the hit processing (the caster moved on the dash's first hit, then `su` of the caster
/// on itself with the cell when no target is left).
#[test]
fn a_dash_whose_target_died_during_the_cast_still_shows_its_cell() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (12, 8)));
    transform(&mut sim, one);
    let lines = send(&mut sim, one, &["u_s 2 3 1 14 8"]);
    assert!(with(&lines, "su ").is_empty(), "casting: {lines:?}");
    command(&mut sim, "monster.kill", "radius=10 player=Hero1");
    sim.received(one).unwrap();
    sim.advance(500).unwrap();
    let lines = sim.received(one).unwrap();
    let su = with(&lines, "su ");
    assert_eq!(su.len(), 1, "{lines:?}");
    let su = words(&su[0]);
    assert_eq!((su[3], su[4]), ("1", "1"), "on the caster");
    assert_eq!((su[9], su[10], su[14]), ("14", "8", "-2"));
    let cell = player(&sim, 1).location().unwrap().cell;
    assert_eq!((cell.x, cell.y), (14, 8));
}

/// A targeted dash sent without its cell does not move its caster, so its target must be within the skill's reach:
/// from afar it is refused (ours: `docs/spec/specialists/skills.md` §3); next to it, it is cast.
#[test]
fn a_targeted_dash_without_a_cell_is_checked_for_reach() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (5, 8)));
    transform(&mut sim, one);
    sim.received(one).unwrap();
    // 994: range 3 (+ 3 for a monster); monster 1 is 10 cells away.
    assert_eq!(send(&mut sim, one, &["u_s 2 3 1"]), ["cancel 0 0 1"]);
    assert!(player(&sim, 1).fight.cast.is_none());
    let (two, _) = enter(&mut sim, hero(2, Some(CARD), None, FIELD, (12, 8)));
    transform(&mut sim, two);
    send(&mut sim, two, &["u_s 2 3 1"]);
    assert!(player(&sim, 2).fight.cast.is_some(), "within reach: cast");
}

/// A cell on a skill aimed at its caster that is not a dash is refused, as on any other skill.
///
/// Source: reference server, the skill handler (cancelled for a cell on a skill other than a dash, after the target
/// is set to the caster).
#[test]
fn a_cell_on_a_self_skill_that_is_not_a_dash_is_refused() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (11, 8)));
    transform(&mut sim, one);
    assert_eq!(send(&mut sim, one, &["u_s 3 1 1 12 8"]), ["cancel 0 0 1"]);
    let cell = player(&sim, 1).location().unwrap().cell;
    assert_eq!((cell.x, cell.y), (11, 8));
    // Without a cell it is used.
    assert_eq!(with(&send(&mut sim, one, &["u_s 3 1 1"]), "su ").len(), 1);
}

/// A forced turn-back (both pools empty on a drain tick) while a card skill is being cast cancels the cast: it never
/// lands with the character's sheet nor sets a cooldown on the character's bar.
///
/// Source: reference server, a cast cancelled (`cancel 0 0 1`; the hit and its cooldown never come).
#[test]
fn a_forced_turn_back_cancels_the_cast_in_progress() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (14, 8)));
    transform(&mut sim, one);
    command(&mut sim, "sp.points", "normal=0 additional=0 player=Hero1");
    sim.received(one).unwrap();
    // 994: a dash with a 0.5 s cast time; the drain's first tick finds both pools empty and turns back.
    send(&mut sim, one, &["u_s 2 3 1 13 8"]);
    sim.advance(100).unwrap();
    let lines = sim.received(one).unwrap();
    assert!(player(&sim, 1).specialist.is_none(), "turned back: {lines:?}");
    assert!(lines.contains(&"cancel 0 0 1".to_owned()), "{lines:?}");
    assert!(player(&sim, 1).fight.cast.is_none());
    sim.advance(1_000).unwrap();
    let lines = sim.received(one).unwrap();
    assert!(with(&lines, "su ").is_empty(), "the cast never lands: {lines:?}");
    assert!(player(&sim, 1).fight.cooldowns.is_empty(), "no cooldown");
    let cell = player(&sim, 1).location().unwrap().cell;
    assert_eq!((cell.x, cell.y), (14, 8), "the dash never moved the caster");
}

/// Turning back forgets the card's running cooldowns and tells the client with `sr` for each, so its slots unlock.
///
/// Source: reference server, every skill cooldown reset (`sr <cast>` for each skill).
#[test]
fn turning_back_resets_the_cooldowns_with_sr() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (14, 8)));
    transform(&mut sim, one);
    command(&mut sim, "sp.points", "normal=0 additional=0 player=Hero1");
    // 993 without a cell: a skill on its caster, cooling down for 3 s.
    send(&mut sim, one, &["u_s 1 1 1"]);
    assert_eq!(player(&sim, 1).fight.cooldowns.len(), 1);
    sim.advance(100).unwrap();
    let lines = sim.received(one).unwrap();
    assert!(player(&sim, 1).specialist.is_none(), "turned back: {lines:?}");
    assert_eq!(with(&lines, "sr "), ["sr 1"]);
    assert!(player(&sim, 1).fight.cooldowns.is_empty());
}

/// A reload that takes a skill out of the card's set while it is being cast cancels the cast: it never lands nor
/// starts a cooldown (as a transformation or a turn-back does).
#[test]
fn a_reload_that_removes_the_skill_being_cast_cancels_it() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (12, 8)));
    transform(&mut sim, one);
    // 994 at monster 1 (3 cells away), a 0.5 s cast.
    send(&mut sim, one, &["u_s 2 3 1"]);
    assert!(player(&sim, 1).fight.cast.is_some(), "casting");
    sim.received(one).unwrap();
    // 994 moves to another card's morph: no longer in this card's set.
    let current = crate::support::content();
    let skills = std::str::from_utf8(current.source().file("skills/00.toml").unwrap()).unwrap();
    let moved = skills.replacen(
        "cast_time = 5\ncooldown = 30\nupgrade_type = 2",
        "cast_time = 5\ncooldown = 30\nupgrade_type = 3",
        1,
    );
    assert_ne!(moved, skills);
    let mut changes = content::ChangeSet::new();
    changes.write("skills/00.toml", moved.into_bytes());
    let (next, diff, _) = content::prepare(&current, changes).unwrap().into_parts();
    sim.commit_content(std::sync::Arc::new(next), std::sync::Arc::new(diff))
        .unwrap();
    let lines = sim.received(one).unwrap();
    assert!(lines.contains(&"cancel 0 0 1".to_owned()), "{lines:?}");
    assert!(player(&sim, 1).fight.cast.is_none());
    sim.advance(1_000).unwrap();
    let lines = sim.received(one).unwrap();
    assert!(with(&lines, "su ").is_empty(), "the cast never lands: {lines:?}");
    assert!(player(&sim, 1).fight.cooldowns.is_empty(), "no cooldown");
}
