//! Kills, drops, the ground and pickup in the simulator (`docs/spec/rewards/`). The hero stands on (14, 8) of the
//! field, next to monster 1 (level 3, 12 experience, 4 job experience; its drops: item 30 ×2 at 30 %, item 20 at 5 %;
//! the field's: item 30 at 15 %, item 20 ×3 at 0.5 %; gold 4–9 per level at 60 %).

use crate::support::{FIELD, command, enter, game, hero, player, with};
use testkit::sim::{SessionId, Simulator};

fn fighter(sim: &mut Simulator, n: u64, level: u8) -> SessionId {
    enter(sim, hero(n, level, 1_000_000, FIELD, (14, 8))).0
}

/// Kills monsters of kind 1 next to Hero1 until a drop of `vnum` lies on the ground; its `drop` line's words.
fn kill_until_drop(sim: &mut Simulator, session: SessionId, vnum: &str) -> Vec<String> {
    for _ in 0..40 {
        command(sim, "monster.spawn", "vnum=1 moves=no player=Hero1");
        command(sim, "monster.kill", "radius=5 player=Hero1");
        command(sim, "player.heal", "player=Hero1");
        let lines = sim.received(session).unwrap();
        if let Some(line) = lines
            .iter()
            .find(|line| line.starts_with("drop ") && line.split(' ').nth(1) == Some(vnum))
        {
            return line.split(' ').map(str::to_owned).collect();
        }
    }
    panic!("no drop of {vnum} in 40 kills");
}

/// Source: reference server, the experience generation and `lev` ("refresh level"); the synthetic tables.
#[test]
fn a_kill_gives_experience_and_lev() {
    let mut sim = game();
    let session = fighter(&mut sim, 1, 1);
    command(&mut sim, "monster.kill", "radius=1 player=Hero1");
    let lines = sim.received(session).unwrap();
    // 12 × 2 (level 1) of 100; job 4 × 2 of an adventurer's 40.
    assert_eq!(
        with(&lines, "lev "),
        ["lev 1 24 1 8 100 40 0 2 0 0 10000 0"],
        "{lines:?}"
    );
    let p = player(&sim, 1);
    assert_eq!((p.progress().earned.level_xp, p.progress().earned.job_xp), (24, 8));
    // The refill of the first tenths: an effect over the hero, and the heal's `stat`.
    assert_eq!(with(&lines, "eff 1 1 5"), ["eff 1 1 5"], "{lines:?}");
}

/// `player.xp <n> card` on a player not transformed has no card to feed: refused, nothing given.
#[test]
fn card_experience_for_an_untransformed_player_is_refused() {
    let mut sim = game();
    fighter(&mut sim, 1, 1);
    let answer = sim
        .command(
            crate::support::CH1,
            "player.xp",
            "amount=100 kind=card player=Hero1",
            testkit::sim::CommandCaller::Operator,
        )
        .unwrap();
    assert!(answer.is_err(), "{answer:?}");
    let earned = player(&sim, 1).progress().earned;
    assert_eq!((earned.level_xp, earned.job_xp), (0, 0));
}

/// Source: reference server, the level-up handler (`levelup`, the message, the effects to the map, full HP and MP,
/// `lev`).
#[test]
fn enough_experience_levels_up() {
    let mut sim = game();
    let session = fighter(&mut sim, 1, 1);
    sim.received(session).unwrap();
    let answer = command(&mut sim, "player.xp", "amount=130 player=Hero1");
    assert!(
        answer.starts_with("{\"player\":\"Hero1\",\"amount\":130,\"kind\":\"level\",\"level\":2,\"level_xp\":30,"),
        "{answer}"
    );
    let lines = sim.received(session).unwrap();
    assert_eq!(with(&lines, "levelup "), ["levelup 1"], "{lines:?}");
    assert_eq!(
        with(&lines, "msg 0 "),
        ["msg 0 Your level has been increased!"],
        "{lines:?}"
    );
    assert_eq!(with(&lines, "eff 1 1 "), ["eff 1 1 6", "eff 1 1 198"], "{lines:?}");
    assert_eq!(
        with(&lines, "lev "),
        ["lev 2 30 1 0 250 40 0 2 0 0 10000 0"],
        "{lines:?}"
    );
    let p = player(&sim, 1);
    assert_eq!(p.levels.level, 2);
    let maxima = p.stats.sheet.vitals();
    assert_eq!(
        u64::from(p.hp),
        u64::try_from(maxima.hp_max).unwrap(),
        "full HP after the level up"
    );

    let answer = command(&mut sim, "player.level", "level=5 job=3 player=Hero1");
    assert_eq!(answer, "{\"player\":\"Hero1\",\"level\":5,\"job\":3}");
    let lines = sim.received(session).unwrap();
    assert_eq!(
        with(&lines, "lev "),
        ["lev 5 0 3 0 1500 160 0 6 0 0 10000 0"],
        "{lines:?}"
    );
}

/// A drop is its owner's for `owner_ms` (synthetic: 10 s): another's `get` is refused with the reference server's
/// message, then accepted; the item goes into the pocket with an item event, `get` to the instance.
///
/// Source: reference server, the pickup handler (owner-only for 30 s, the message, `get` to the map, `icon`).
#[test]
fn a_drop_is_its_owners_then_anyones() {
    let mut sim = game();
    let hero = fighter(&mut sim, 1, 1);
    let other = fighter(&mut sim, 2, 1);
    let drop = kill_until_drop(&mut sim, hero, "30");
    let (id, owner) = (drop[2].clone(), drop[7].clone());
    assert_eq!(owner, "1", "Hero1's: {drop:?}");
    sim.received(other).unwrap();
    sim.send(other, &[&format!("get 1 2 {id}")]).unwrap();
    let lines = sim.received(other).unwrap();
    assert_eq!(
        with(&lines, "say 1 2 10 "),
        ["say 1 2 10 This item is not yours!"],
        "{lines:?}"
    );
    sim.advance(10_100).unwrap();
    sim.received(hero).unwrap();
    sim.send(other, &[&format!("get 1 2 {id}")]).unwrap();
    let lines = sim.received(other).unwrap();
    assert_eq!(with(&lines, "get "), [format!("get 1 2 {id} 0")], "{lines:?}");
    assert_eq!(with(&lines, "icon "), ["icon 1 2 1 30"], "{lines:?}");
    assert!(
        lines.iter().any(|line| line.starts_with("say 1 2 12 Acquired: ")),
        "{lines:?}"
    );
    assert_eq!(with(&sim.received(hero).unwrap(), "get "), [format!("get 1 2 {id} 0")]);
    let p = player(&sim, 2);
    let held: u32 = p
        .items()
        .items()
        .filter(|(_, item)| item.vnum.get() == 30)
        .map(|(_, item)| u32::from(item.amount))
        .sum();
    assert!(held >= 1, "the item is in a pocket");
    let event = p.items().events().last().expect("an item event").event.clone();
    assert_eq!(&*event.source, "drop 1");
}

/// Gold goes to the character: `gold` and the "acquired" line.
///
/// Source: reference server, the pickup handler's gold.
#[test]
fn gold_from_the_ground_goes_to_the_character() {
    let mut sim = game();
    let hero = fighter(&mut sim, 1, 1);
    let drop = kill_until_drop(&mut sim, hero, "1046");
    let (id, amount) = (drop[2].clone(), drop[5].parse::<u64>().unwrap());
    assert!((12..=27).contains(&amount), "4 to 9 per level 3: {drop:?}");
    sim.send(hero, &[&format!("get 1 1 {id}")]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "gold "), [format!("gold {amount} 0")], "{lines:?}");
    assert_eq!(player(&sim, 1).progress().gold(), amount);
}

/// An item on the ground goes after its lifetime (synthetic: 60 s), `out 9` to the instance; a joiner is listed what
/// lies there (`in 9`).
///
/// Source: reference server, the map's drop system (180 s) and the map join (the drops' `in`).
#[test]
fn ground_items_are_listed_and_go_after_their_lifetime() {
    let mut sim = game();
    let hero = fighter(&mut sim, 1, 1);
    let drop = kill_until_drop(&mut sim, hero, "30");
    let id = drop[2].clone();
    let (_, joined) = enter(&mut sim, hero_at(3));
    assert!(
        joined.iter().any(|line| line.starts_with(&format!("in 9 30 {id} "))),
        "{joined:?}"
    );
    // A minute, the hero kept alive among the monsters.
    let mut lines = Vec::new();
    for _ in 0..61 {
        sim.advance(1_000).unwrap();
        command(&mut sim, "player.heal", "player=Hero1");
        lines.extend(sim.received(hero).unwrap());
    }
    assert!(lines.contains(&format!("out 9 {id}")), "{lines:?}");
    let world = sim.shard(0).unwrap().world();
    let (instance, _) = world.instances().find(|(_, map)| map.map() == FIELD).unwrap();
    assert_eq!(world.ground_items(instance).count(), 0);
}

/// An item out of reach, or a picker that is not the player, is not picked up: nothing is said.
///
/// Source: reference server, the pickup handler (5 cells; the picker's kind).
#[test]
fn a_far_item_is_not_picked_up() {
    let mut sim = game();
    let hero = fighter(&mut sim, 1, 1);
    let drop = kill_until_drop(&mut sim, hero, "30");
    let id = drop[2].clone();
    sim.send(hero, &[&format!("get 1 2 {id}")]).unwrap();
    assert!(with(&sim.received(hero).unwrap(), "get ").is_empty(), "another picker");
    let (far, _) = enter(&mut sim, crate::support::hero(2, 1, 1_000_000, FIELD, (3, 3)));
    sim.advance(10_100).unwrap();
    sim.received(far).unwrap();
    sim.send(far, &[&format!("get 1 2 {id}")]).unwrap();
    let lines = sim.received(far).unwrap();
    assert!(
        with(&lines, "get ").is_empty() && with(&lines, "say ").is_empty(),
        "{lines:?}"
    );
}

fn hero_at(n: u64) -> testkit::sim::CharacterRecord {
    hero(n, 1, 1_000_000, FIELD, (14, 8))
}

/// An adventurer at its highest job level (synthetic: 5) is shown 0 job experience to go, not the other classes'
/// need at that level (800).
///
/// Source: ours, `docs/spec/rewards/experience.md` question 8 (the table by the class; 0 at every highest level).
#[test]
fn an_adventurer_at_its_highest_job_level_needs_nothing_more() {
    let mut sim = game();
    let mut record = hero(1, 1, 1_000, FIELD, (14, 8));
    record.job_level = 5;
    let (_, lines) = enter(&mut sim, record);
    let lev = with(&lines, "lev ");
    assert_eq!(lev.len(), 1, "{lines:?}");
    assert_eq!(lev[0].split(' ').nth(3), Some("5"), "{lev:?}");
    assert_eq!(lev[0].split(' ').nth(6), Some("0"), "{lev:?}");
}

/// Groups `Hero<inviter>` and `Hero<invited>`.
fn group(sim: &mut Simulator, inviter: (SessionId, u64), invited: (SessionId, u64)) {
    sim.send(inviter.0, &[&format!("pjoin 1 {}", invited.1)]).unwrap();
    sim.send(invited.0, &[&format!("pjoin 3 {}", inviter.1)]).unwrap();
    sim.received(inviter.0).unwrap();
    sim.received(invited.0).unwrap();
}

/// Review R1-5: a group sharing with everyone owns the drops of a monster it hit first even when an outsider lands
/// the killing blow: the drop is the first damager's (a member: every member may pick it up at once), not the
/// outsider's.
#[test]
fn an_everyone_groups_first_hit_keeps_the_drop_from_an_outside_killer() {
    let mut sim = game();
    let one = fighter(&mut sim, 1, 1);
    let two = fighter(&mut sim, 2, 1);
    let outsider = fighter(&mut sim, 3, 1);
    group(&mut sim, (one, 1), (two, 2));
    command(&mut sim, "group.sharing", "mode=everyone player=Hero1");
    command(&mut sim, "skill.learn", "skill=200 player=Hero1");
    sim.received(one).unwrap();
    let mut owner = None;
    for _ in 0..60 {
        let spawned = command(&mut sim, "monster.spawn", "vnum=1 moves=no player=Hero1");
        let id: String = spawned
            .split("\"id\":")
            .nth(1)
            .map(|rest| rest.chars().take_while(char::is_ascii_digit).collect())
            .expect("the spawned monster's number");
        sim.send(one, &[&format!("u_s 0 3 {id}")]).unwrap();
        sim.advance(2_000).unwrap();
        command(&mut sim, "monster.kill", "radius=5 player=Hero3");
        command(&mut sim, "player.heal", "player=Hero1");
        let lines = sim.received(outsider).unwrap();
        if let Some(line) = lines
            .iter()
            .find(|line| line.starts_with("drop ") && line.split(' ').nth(1) == Some("30"))
        {
            owner = line.split(' ').nth(7).map(str::to_owned);
            break;
        }
    }
    assert_eq!(owner.as_deref(), Some("1"), "the group's first damager owns it");
}

/// Review R1-9: a group with no `[groups]` row for its size (here three: the table is cut to the row of two) gets the
/// kill unscaled, each living member as alone: a dead member gets nothing, and the owner's teammates are not divided
/// as outsiders.
#[test]
fn a_group_without_a_share_row_gives_the_living_members_their_own_experience() {
    let base = crate::support::content();
    let text = std::str::from_utf8(base.source().file("progression.toml").expect("the progression file"))
        .expect("text")
        .to_owned();
    let cut = text.replace(", { members = 3, level = 52, job = 60 }]", "]");
    assert_ne!(cut, text, "the row of three is in the synthetic content");
    let mut changes = content::ChangeSet::new();
    changes.write("progression.toml", cut.into_bytes());
    let content = std::sync::Arc::new(
        content::prepare(&base, changes)
            .expect("the content without the row of three loads")
            .into_content(),
    );
    assert!(content.progression().group_share(3).is_none());
    let mut sim = testkit::sim::Simulator::with_game(content, testkit::sim::SimConfig::default()).unwrap();
    let one = fighter(&mut sim, 1, 5);
    let two = fighter(&mut sim, 2, 5);
    let three = fighter(&mut sim, 3, 5);
    group(&mut sim, (one, 1), (two, 2));
    group(&mut sim, (one, 1), (three, 3));
    command(&mut sim, "player.kill", "player=Hero3");
    let xp = |sim: &Simulator, n| player(sim, n).progress().earned.level_xp;
    let before: Vec<u64> = (1..=3).map(|n| xp(&sim, n)).collect();
    command(&mut sim, "monster.kill", "radius=1 player=Hero1");
    let gained: Vec<u64> = (1..=3).zip(&before).map(|(n, was)| xp(&sim, n) - was).collect();
    // Level 5 on a level-3 monster of 12 experience, alone and undivided: 12.
    assert_eq!(gained, [12, 12, 0], "each living member as alone, the dead one nothing");
}
