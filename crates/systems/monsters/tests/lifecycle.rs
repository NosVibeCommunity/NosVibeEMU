//! Monsters coming to life, leaving and coming back (`docs/spec/monsters/entities.md` §5–6).

use crate::support::{CH1, FIELD, TOWN, content, enter, game, with, world};
use game_api::MapInstanceId;
use rules::stats::MonsterSheet;
use testkit::sim::{CommandCaller, Simulator};

const MONSTER_1: &str = "in 3 1 1 15 8 2 100 100 0 0 0 -1 1 0 0 - 0 -1 0 0 0 0 0 0 0 0";
const MONSTER_2: &str = "in 3 1 2 20 15 4 100 100 0 0 0 -1 1 0 0 - 0 -1 0 0 0 0 0 0 0 0";
const MONSTER_3: &str = "in 3 1 3 12 3 2 100 100 0 0 0 -1 1 0 0 - 0 -1 0 0 0 0 0 0 0 0";
const NPC: &str = "in 2 2 4 16 1 0 100 100 7 0 0 -1 1 0 -1 @ 0 -1 0 0 0 0 0 0 0 0 0 0 0";
/// The field NPC's shop sign, after its `in` (D135).
const SIGN: &str = "shop 2 4 1 1 2 Synthetic Teacher";

fn field_instance(sim: &Simulator) -> MapInstanceId {
    world(sim).base_instance(CH1, FIELD).expect("the field is open")
}

/// The field's join ends with its three monsters (client IDs 1–3 in placement order, full HP, without the appearing
/// effect) then its NPC (ID 4, dialog 7) and its shop's sign, after the players present.
#[test]
fn a_join_lists_the_monsters_then_the_npcs_after_the_players() {
    let mut sim = game();
    enter(&mut sim, 2, FIELD, (10, 10));
    let (_, lines) = enter(&mut sim, 1, FIELD, (11, 10));
    assert_eq!(lines[lines.len() - 5..], [MONSTER_1, MONSTER_2, MONSTER_3, NPC, SIGN]);
    let player = lines.iter().position(|l| l.starts_with("in 1 ")).unwrap();
    assert!(player < lines.len() - 5, "the players present come first: {lines:?}");
    let instance = field_instance(&sim);
    let (_, monster) = world(&sim).monsters(instance).next().unwrap();
    let def = sim.shard(0).unwrap().content().monster(monster.vnum).unwrap();
    assert_eq!(monster.hp, MonsterSheet::of(def).max_hp, "full HP: its kind's maximum");
    assert!(sim.check_content().is_empty());
}

/// A monster that leaves for good is told to the instance (`out`); its placement comes back after its respawn time,
/// with a new client ID and the appearing effect (`in` field 12 is `0`), on its spawn cell with full HP.
#[test]
fn a_despawned_monster_comes_back_after_its_respawn_time() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (10, 10));
    sim.send(hero, &["hurt 3 7", "kill 3 1"]).unwrap();
    // The AI's packets (`mv`, `eff`) come and go around these: only entities appearing and leaving are read here.
    assert_eq!(with(&sim.received(hero).unwrap(), "out 3"), ["out 3 3"]);
    assert_eq!(field_instance(&sim).slab_key().index(), 0);
    assert_eq!(world(&sim).instance(field_instance(&sim)).unwrap().respawns().len(), 1);
    // Placement 3 has its own respawn time: 50 tenths of a second.
    sim.advance(4_900).unwrap();
    assert!(
        with(&sim.received(hero).unwrap(), "in 3").is_empty(),
        "not before its time"
    );
    sim.advance(200).unwrap();
    assert_eq!(
        with(&sim.received(hero).unwrap(), "in 3"),
        ["in 3 1 5 12 3 2 100 100 0 0 0 -1 0 0 0 - 0 -1 0 0 0 0 0 0 0 0"]
    );
    assert!(sim.check_content().is_empty());

    // Placement 1 takes its monster's own time (none written: 0), so it is back at the next tick.
    sim.send(hero, &["kill 1 1"]).unwrap();
    assert_eq!(with(&sim.received(hero).unwrap(), "out 3"), ["out 3 1"]);
    sim.advance(100).unwrap();
    assert_eq!(
        with(&sim.received(hero).unwrap(), "in 3 1 6 15 8 "),
        ["in 3 1 6 15 8 2 100 100 0 0 0 -1 0 0 0 - 0 -1 0 0 0 0 0 0 0 0"]
    );

    // Without a respawn the placement stays empty: the checker says so.
    sim.send(hero, &["kill 2 0"]).unwrap();
    assert_eq!(with(&sim.received(hero).unwrap(), "out 3"), ["out 3 2"]);
    sim.advance(60_000).unwrap();
    assert!(with(&sim.received(hero).unwrap(), "in 3").is_empty());
    let violations = sim.check_content();
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(
        violations[0].message.contains("monster 2 of map 2 has neither"),
        "{violations:?}"
    );
}

/// A warm map does not tick: a respawn due while nobody stands on it comes back at its first tick once a player is
/// there again, after the join that listed the living ones (D82).
#[test]
fn a_warm_map_keeps_its_monsters_and_brings_back_what_fell_due_when_it_wakes() {
    let mut sim = game();
    // Next to the field's portal back to town, on (1, 10).
    let (hero, _) = enter(&mut sim, 1, FIELD, (1, 10));
    let instance = field_instance(&sim);
    sim.send(hero, &["kill 3 1"]).unwrap();
    sim.advance(2_000).unwrap();
    sim.send(hero, &["preq"]).unwrap();
    sim.received(hero).unwrap();
    assert_eq!(
        world(&sim).instance(instance).map(|map| map.players().len()),
        Some(0),
        "the field is warm"
    );
    sim.advance(10_000).unwrap();
    assert_eq!(
        world(&sim).monsters(instance).count(),
        2,
        "nothing comes back while it is warm"
    );
    assert_eq!(world(&sim).instance(instance).unwrap().respawns().len(), 1);

    // Back through the town's portal to the field, on (22, 6).
    sim.send(hero, &["walk 22 6 0 14"]).unwrap();
    sim.advance(5_000).unwrap();
    sim.send(hero, &["preq"]).unwrap();
    let join = sim.received(hero).unwrap();
    assert_eq!(field_instance(&sim), instance, "the same instance, kept warm");
    assert_eq!(with(&join, "in 3 ").len(), 2, "the living ones: {join:?}");
    sim.advance(100).unwrap();
    assert_eq!(
        with(&sim.received(hero).unwrap(), "in 3 "),
        ["in 3 1 5 12 3 2 100 100 0 0 0 -1 0 0 0 - 0 -1 0 0 0 0 0 0 0 0"]
    );
}

/// `monster.spawn` puts monsters that stand for no placement around a player, shown with the appearing effect; they
/// never come back, and the placements' checker does not count them.
#[test]
fn a_game_masters_monsters_appear_around_the_player_and_never_respawn() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, TOWN, (12, 6));
    let answer = sim
        .command(
            CH1,
            "monster.spawn",
            "vnum=1 amount=2 player=Hero1",
            CommandCaller::Operator,
        )
        .unwrap()
        .unwrap();
    assert!(answer.starts_with("{\"monsters\":[{\"id\":2,"), "{answer}");
    assert!(answer.contains("],\"vnum\":1,\"name\":"), "{answer}");
    assert!(answer.ends_with(",\"player\":\"Hero1\",\"map\":1}"), "{answer}");
    let shown = with(&sim.received(hero).unwrap(), "in 3 1 ");
    assert_eq!(shown.len(), 2);
    assert!(
        shown.iter().all(|line| line.contains(" -1 0 0 0 - ")),
        "with the effect: {shown:?}"
    );
    let instance = world(&sim).base_instance(CH1, TOWN).unwrap();
    for (_, monster) in world(&sim).monsters(instance) {
        assert_eq!(monster.spawn(), None);
        let cell = monster.cell();
        assert!(
            cell.x.abs_diff(12) <= 3 && cell.y.abs_diff(6) <= 3,
            "around the player: {cell:?}"
        );
    }
    sim.send(hero, &["kill 2 1"]).unwrap();
    assert_eq!(sim.received(hero).unwrap(), ["out 3 2"]);
    assert!(world(&sim).instance(instance).unwrap().respawns().is_empty());
    assert!(sim.check_content().is_empty());

    let unknown = sim
        .command(CH1, "monster.spawn", "vnum=999 player=Hero1", CommandCaller::Operator)
        .unwrap();
    assert!(unknown.is_err(), "{unknown:?}");
    let too_many = sim
        .command(
            CH1,
            "monster.spawn",
            "vnum=1 amount=51 player=Hero1",
            CommandCaller::Operator,
        )
        .unwrap();
    assert!(too_many.is_err(), "{too_many:?}");
}

/// A recording carries each instance's monsters (with their AI's state, rhythm and route), NPCs, client ID counter and
/// respawns (format 8): written as text, it reads back and replays (the shard restored from it brings the placement
/// back at the same tick, with the same ID, and its monsters wander the same).
#[test]
fn a_recording_carries_the_monsters_and_replays_a_respawn() {
    let mut sim = game();
    // Far from every monster's notice: the test system's answer to an attack is not in the game the replay runs.
    let (hero, _) = enter(&mut sim, 1, FIELD, (2, 18));
    sim.send(hero, &["hurt 2 9", "kill 3 1"]).unwrap();
    sim.received(hero).unwrap();
    sim.shard_mut(0).unwrap().start_recording().unwrap();
    sim.advance(5_100).unwrap();
    assert_eq!(
        with(&sim.received(hero).unwrap(), "in 3 ").len(),
        1,
        "the respawn, recorded"
    );
    let recording = sim.shard_mut(0).unwrap().stop_recording().unwrap();
    let text = recording.to_text();
    assert!(
        text.contains("\nmonster key=1#0 vnum=1 spawn=monster:2 id=2 cell="),
        "{text}"
    );
    assert!(text.contains(" hp=9 "), "{text}");
    assert!(text.contains("\nnpc key=0#0 vnum=2 spawn=npc:2 id=4 "), "{text}");
    assert!(text.contains("\nrespawn due=5000 spawn=monster:3\n"), "{text}");
    assert!(text.contains(" next_id=5 free_monsters=2#1 "), "{text}");
    let read = testkit::replay::Recording::from_text(&text).unwrap_or_else(|e| panic!("{e}"));
    let replayed = testkit::replay::replay(&read, content()).unwrap_or_else(|e| panic!("{e}"));
    assert!(replayed.packets > 0);
}

/// `recorder.md` §4 (council P5A, Z3): a monster's attackers are part of the snapshot: a recording started while a
/// monster remembers a hit carries the list, and a replay restores it (its AI then follows the same player).
#[test]
fn a_recording_carries_a_monsters_attackers() {
    let mut sim = game();
    // Monster 3 stands still; the hero stands out of its reach and out of every notice zone, and hits it.
    let (hero, _) = enter(&mut sim, 1, FIELD, (2, 18));
    sim.send(hero, &["hit 3"]).unwrap();
    sim.advance(100).unwrap();
    sim.received(hero).unwrap();
    sim.shard_mut(0).unwrap().start_recording().unwrap();
    sim.advance(2_000).unwrap();
    sim.received(hero).unwrap();
    let recording = sim.shard_mut(0).unwrap().stop_recording().unwrap();
    let text = recording.to_text();
    assert!(text.contains(" attackers=player:"), "{text}");
    let read = testkit::replay::Recording::from_text(&text).unwrap_or_else(|e| panic!("{e}"));
    let replayed = testkit::replay::replay(&read, content()).unwrap_or_else(|e| panic!("{e}"));
    assert!(replayed.packets > 0);
}
