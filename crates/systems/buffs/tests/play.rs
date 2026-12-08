//! Buffs in the simulator (`docs/spec/combat/buffs.md`). The synthetic cards: 1 (group 1, level 1, bad, attack −5,
//! 5 s), 3 (a bleeding: 3 HP every 2 s for 10 s), 4 (group 1, level 2, attack +10, 5 s), 5 (cannot move, 3 s),
//! 6 (saved: +100 maximum HP for an hour).

use crate::support::{CH1, FIELD, TOWN, cards, command, enter, game, hero, player, with};
use effects::StatId;
use ids::{AccountId, CharacterId};
use packets::movement::Walk;
use testkit::sim::{Login, Region, Role};

/// Source: reference server, the buff packet (`bf 1 <id> 0.<card>.<tenths> <caster level>` when it lands, time 0
/// when it ends) and a buff's duration (tenths of a second).
#[test]
fn a_card_lands_on_the_sheet_then_runs_out() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    let before = player(&sim, 1).stats.sheet.total(StatId::AttackFlatAll);
    let answer = command(&mut sim, "buff.apply", "card=4 player=Hero1");
    assert_eq!(
        answer,
        r#"{"card":4,"name":"Strong Arm","landing":"landed","text":"Strong Arm (4) on Hero1: landed."}"#
    );
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "bf "), ["bf 1 1 0.4.50 1"], "{lines:?}");
    assert_eq!(player(&sim, 1).stats.sheet.total(StatId::AttackFlatAll), before + 10);
    sim.advance(4_900).unwrap();
    assert_eq!(cards(&sim, 1), [4]);
    sim.advance(200).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "bf "), ["bf 1 1 0.4.0 1"], "{lines:?}");
    assert!(cards(&sim, 1).is_empty());
    assert_eq!(player(&sim, 1).stats.sheet.total(StatId::AttackFlatAll), before);
}

/// Source: catalogue §2.1 R1; reference server, the buff add handler (a higher level of the group stays; the same
/// card starts over; another card of the group takes the place of the one running).
#[test]
fn a_group_keeps_one_card_the_highest_level() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    assert!(command(&mut sim, "buff.apply", "card=1 player=Hero1").contains("landed"));
    sim.advance(1_000).unwrap();
    sim.received(hero).unwrap();
    assert!(command(&mut sim, "buff.apply", "card=4 player=Hero1").contains("replaced"));
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "bf "), ["bf 1 1 0.1.0 1", "bf 1 1 0.4.50 1"], "{lines:?}");
    assert!(command(&mut sim, "buff.apply", "card=1 player=Hero1").contains("outranked"));
    assert_eq!(cards(&sim, 1), [4]);
    sim.advance(2_000).unwrap();
    assert!(command(&mut sim, "buff.apply", "card=4 player=Hero1").contains("renewed"));
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "bf "), ["bf 1 1 0.4.50 1"], "{lines:?}");
    // Started over: still running after the first one's time.
    sim.advance(4_000).unwrap();
    assert_eq!(cards(&sim, 1), [4]);
}

/// Source: reference server, a periodic BCard acts on the first tick after its buff landed and then every
/// `interval × 2` seconds; the buff ends before a tick due at its end (expiry first).
#[test]
fn a_bleeding_takes_hp_every_two_seconds_until_it_ends() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    assert!(command(&mut sim, "buff.apply", "card=3 player=Hero1").contains("landed"));
    sim.advance(100).unwrap();
    assert_eq!(player(&sim, 1).hp, 97);
    sim.advance(2_000).unwrap();
    assert_eq!(player(&sim, 1).hp, 94);
    sim.advance(7_900).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(
        with(&lines, "bf ").last().map(String::as_str),
        Some("bf 1 1 0.3.0 1"),
        "{lines:?}"
    );
    assert_eq!(player(&sim, 1).hp, 85, "five ticks of 3");
}

/// Source: reference server, `cond` (the "cannot move" state) and the walk handler (a held character is put back).
#[test]
fn a_hold_stops_walking_until_it_ends() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    let speed = player(&sim, 1).speed;
    command(&mut sim, "buff.apply", "card=5 player=Hero1");
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "cond "), [format!("cond 1 1 0 1 {speed}")], "{lines:?}");
    let walk = format!("walk 13 6 {} {speed}", Walk::check_of(13, 6));
    sim.send(hero, &[walk.as_str()]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "tp "), ["tp 1 1 12 6 0"], "{lines:?}");
    sim.advance(3_100).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "cond "), [format!("cond 1 1 0 0 {speed}")], "{lines:?}");
    sim.send(hero, &[walk.as_str()]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert!(with(&lines, "tp ").is_empty(), "{lines:?}");
}

/// Source: reference server, a death removes the buffs but those kept at death (the one-hour item buffs).
#[test]
fn a_death_ends_every_buff_but_the_kept_ones() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    command(&mut sim, "buff.apply", "card=4 player=Hero1");
    command(&mut sim, "buff.apply", "card=6 player=Hero1");
    sim.received(hero).unwrap();
    command(&mut sim, "player.kill", "player=Hero1");
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "bf "), ["bf 1 1 0.4.0 1"], "{lines:?}");
    assert_eq!(cards(&sim, 1), [6]);
}

/// Source: reference server, a buff kept on logout is saved with its time left and created again at the next entry
/// (plan D97: `characters.extra` version 3).
#[test]
fn a_saved_buff_comes_back_after_a_relog_with_its_time_left() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    let max = player(&sim, 1).stats.sheet.vitals().hp_max;
    command(&mut sim, "buff.apply", "card=6 player=Hero1");
    assert_eq!(player(&sim, 1).stats.sheet.vitals().hp_max, max + 100);
    command(&mut sim, "buff.apply", "card=4 player=Hero1");
    sim.advance(60_000).unwrap();
    sim.disconnect(hero).unwrap();
    let stored = sim.store().get(CharacterId::new(1)).expect("saved");
    let saved: Vec<_> = stored
        .progress
        .buffs
        .iter()
        .map(|buff| (buff.card.get(), buff.remaining_ms))
        .collect();
    assert_eq!(saved, [(6, 3_540_000)]);
    let again = sim
        .enter(Login {
            account: AccountId::new(1),
            role: Role::GameMaster,
            character: CharacterId::new(1),
            channel: CH1,
            region: Region::English,
        })
        .unwrap();
    let lines = sim.received(again).unwrap();
    assert_eq!(with(&lines, "bf "), ["bf 1 1 0.6.35400 1"], "{lines:?}");
    assert_eq!(cards(&sim, 1), [6], "the unsaved card did not come back");
    assert_eq!(player(&sim, 1).stats.sheet.vitals().hp_max, max + 100);
}

/// A card on a monster joins its overlay (D88), which the hit reads, and its `st` (`ncif`) lists it.
///
/// Source: reference server, the status packet (each running effect as `<card>.<caster level>`).
#[test]
fn a_monster_buff_makes_its_overlay_and_shows_in_st() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 7, 100_000, FIELD, (14, 8)));
    let answer = command(&mut sim, "buff.apply", "card=4 monster=1 player=Hero1");
    assert_eq!(
        answer,
        r#"{"card":4,"name":"Strong Arm","landing":"landed","text":"Strong Arm (4) on monster 1: landed."}"#
    );
    let world = sim.shard(0).unwrap().world();
    let (key, _) = world
        .instances()
        .flat_map(|(id, _)| world.buffed_monsters(id))
        .next()
        .expect("a buffed monster");
    let effects = world.effects(game_api::Entity::Monster(key)).expect("its buffs");
    let overlay = effects.overlay.as_deref().expect("its overlay");
    assert_eq!(overlay.total(StatId::AttackFlatAll), 10);
    sim.received(hero).unwrap();
    sim.send(hero, &["ncif 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    let st = with(&lines, "st 3 1 ");
    assert!(st.first().is_some_and(|line| line.ends_with(" 0 4.7")), "{lines:?}");
    sim.advance(5_100).unwrap();
    let world = sim.shard(0).unwrap().world();
    assert!(
        world
            .effects(game_api::Entity::Monster(key))
            .is_some_and(game_api::Effects::is_empty)
    );
}

/// A card's start effect rolls its chance (card 22: card 1 with a 10 % chance when it lands): over 40 landings it
/// fires some times, not every time.
///
/// Source: reference server, a BCard's handler rolls its chance (25.1: "with a chance, causes").
#[test]
fn a_start_effect_rolls_its_chance() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    let mut fired = 0;
    for _ in 0..40 {
        command(&mut sim, "buff.apply", "card=22 player=Hero1");
        let lines = sim.received(hero).unwrap();
        if !with(&lines, "bf 1 1 0.1.").is_empty() {
            fired += 1;
            command(&mut sim, "buff.apply", "card=clear player=Hero1");
            sim.received(hero).unwrap();
        }
    }
    assert!((1..40).contains(&fired), "{fired} of 40");
}

/// A side effect that acts once (a loss of HP) acts when its delay is over (card 23: 1 s), or at once without a delay
/// (card 24): 30 HP each time, once.
///
/// Source: reference server, the BCard tick system (the second BCards executed once when their delay is over) and the
/// buff add handler.
#[test]
fn a_side_effect_acts_once_when_it_starts() {
    let mut sim = game();
    enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    command(&mut sim, "buff.apply", "card=23 player=Hero1");
    sim.advance(900).unwrap();
    assert_eq!(player(&sim, 1).hp, 100, "not before its delay");
    sim.advance(200).unwrap();
    assert_eq!(player(&sim, 1).hp, 70);
    sim.advance(500).unwrap();
    assert_eq!(player(&sim, 1).hp, 70, "once");
    command(&mut sim, "buff.apply", "card=24 player=Hero1");
    assert_eq!(player(&sim, 1).hp, 40);
}

/// A running buff keeps its copy of its card (§1): card 23's delayed loss of 30 HP stays 30 when a reload makes it 80
/// before the delay is over.
///
/// Source: `docs/spec/combat/buffs.md` §1 (a running buff keeps a copy of its card's effects).
#[test]
fn a_delayed_side_effect_acts_as_its_buff_landed_after_a_reload() {
    let mut sim = game();
    enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    command(&mut sim, "buff.apply", "card=23 player=Hero1");
    let current = crate::support::content();
    let path = "cards/00.toml";
    let text = String::from_utf8(current.source().file(path).expect("the cards").to_vec()).unwrap();
    let (from, to) = (
        "id = 23\nname = 13\nlevel = 1\ngroup = 23\nduration = 50\ndisposition = \"bad\"\nside_effects = [{ bcard = \"22.1\", first = -30 }]",
        "id = 23\nname = 13\nlevel = 1\ngroup = 23\nduration = 50\ndisposition = \"bad\"\nside_effects = [{ bcard = \"22.1\", first = -80 }]",
    );
    assert!(text.contains(from), "card 23 as the test knows it");
    let mut changes = content::ChangeSet::new();
    changes.write(path, text.replacen(from, to, 1).into_bytes());
    let (content, diff, _) = content::prepare(&current, changes)
        .expect("the change set is valid")
        .into_parts();
    sim.commit_content(std::sync::Arc::new(content), std::sync::Arc::new(diff))
        .unwrap();
    sim.advance(1_100).unwrap();
    assert_eq!(player(&sim, 1).hp, 70);
}

/// Saved cards (the one-hour item buffs) are out of the group rule: cards 6 and 25 of one group run side by side, and
/// the same card starts over.
///
/// Source: reference server, the buff add handler (the group rule skipped for "big" buffs, the one-hour item buffs).
#[test]
fn saved_cards_of_one_group_run_side_by_side() {
    let mut sim = game();
    enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    command(&mut sim, "buff.apply", "card=6 player=Hero1");
    let answer = command(&mut sim, "buff.apply", "card=25 player=Hero1");
    assert_eq!(
        answer,
        r#"{"card":25,"name":"Vigour II","landing":"landed","text":"Vigour II (25) on Hero1: landed."}"#
    );
    assert_eq!(cards(&sim, 1), [6, 25]);
    let answer = command(&mut sim, "buff.apply", "card=6 player=Hero1");
    assert_eq!(
        answer,
        r#"{"card":6,"name":"Vigour","landing":"renewed","text":"Vigour (6) on Hero1: renewed."}"#
    );
    let mut running = cards(&sim, 1);
    running.sort_unstable();
    assert_eq!(running, [6, 25]);
}

/// A player that left while dead and comes back keeps its saved buffs: card 6 (saved, kept on death) is running
/// again, and its progress still holds it.
#[test]
fn a_saved_buff_survives_a_relog_while_dead() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 1, 100, FIELD, (14, 8)));
    command(&mut sim, "buff.apply", "card=6 player=Hero1");
    command(&mut sim, "player.kill", "player=Hero1");
    assert!(player(&sim, 1).fight.is_dead());
    sim.disconnect(hero).unwrap();
    let stored = sim.store().get(CharacterId::new(1)).expect("saved");
    assert_eq!(stored.progress.buffs.len(), 1, "saved while dead");
    sim.enter(Login {
        account: AccountId::new(1),
        role: Role::GameMaster,
        character: CharacterId::new(1),
        channel: CH1,
        region: Region::English,
    })
    .unwrap();
    assert!(player(&sim, 1).fight.is_dead(), "still dead");
    assert_eq!(cards(&sim, 1), [6]);
    assert_eq!(player(&sim, 1).progress().buffs.len(), 1);
}

/// An idle player's saved buff is saved with its time left at every save, not only when something else changed: ten
/// minutes after card 6 (an hour) landed, its stored time left is fifty minutes.
#[test]
fn an_idle_players_saved_buff_time_is_saved() {
    let mut sim = game();
    let hero = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    sim.advance(10_000).unwrap();
    command(&mut sim, "player.heal", "player=Hero1");
    command(&mut sim, "buff.apply", "card=6 player=Hero1");
    command(&mut sim, "player.heal", "player=Hero1");
    sim.advance(600_000).unwrap();
    sim.disconnect(hero).unwrap();
    let stored = sim.store().get(CharacterId::new(1)).expect("saved");
    let saved: Vec<_> = stored.progress.buffs.iter().map(|buff| buff.remaining_ms).collect();
    assert_eq!(saved, [3_000_000]);
}

/// The content checker rebuilds a player's sheet from all it holds, as the live rebuild does: a hero with a passive
/// skill (204) and a running buff (card 4) is healthy.
#[test]
fn the_checker_sees_passives_and_buffs_in_a_healthy_sheet() {
    let mut sim = game();
    enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    command(&mut sim, "buff.apply", "card=4 player=Hero1");
    let violations = sim.check_content();
    assert!(violations.is_empty(), "{violations:?}");
}
