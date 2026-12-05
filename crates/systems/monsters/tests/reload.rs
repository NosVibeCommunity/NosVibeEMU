//! Reloads of living monsters (`docs/spec/monsters/entities.md` §7): placements moved, removed and added, a monster
//! definition changed, a grid blocking a monster's cell.

use crate::support::{CH1, FIELD, commit, content, enter, game, with, world};
use content::CellFlags;
use content::{ChangeSet, Grid};
use ids::SpawnId;
use std::sync::Arc;
use testkit::sim::CommandCaller;

/// Placement 1 moved, placement 2 removed while their monsters live: the moved one is replaced (`out`, then `in` with
/// a new ID, without the effect), the removed one leaves (`out`); the third keeps its ID.
#[test]
fn a_placement_moved_or_removed_under_its_living_monster() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (10, 10));
    let first = content();
    let moved = commit(&mut sim, &first, "spawns/2.toml", "x = 15\ny = 8", "x = 16\ny = 8");
    assert_eq!(
        sim.received(hero).unwrap(),
        [
            "out 3 1",
            "in 3 1 5 16 8 2 100 100 0 0 0 -1 1 0 0 - 0 -1 0 0 0 0 0 0 0 0"
        ]
    );
    commit(
        &mut sim,
        &moved,
        "spawns/2.toml",
        "[[monster]]\nid = 2\nvnum = 1\nx = 20\ny = 15\ndir = 4\n\n",
        "",
    );
    assert_eq!(sim.received(hero).unwrap(), ["out 3 2"]);
    let instance = world(&sim).base_instance(CH1, FIELD).unwrap();
    let ids: Vec<_> = world(&sim)
        .monsters(instance)
        .map(|(_, m)| (m.spawn().map(SpawnId::get), m.client_id().get()))
        .collect();
    assert_eq!(ids, [(Some(1), 5), (Some(3), 3)]);
    assert!(sim.check_content().is_empty(), "{:?}", sim.check_content());
}

/// A placement added to an open map comes to life with the appearing effect; one removed while its monster is dead
/// takes its respawn off the list.
#[test]
fn a_placement_added_appears_and_a_removed_dead_one_never_comes_back() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (10, 10));
    sim.send(hero, &["kill 3 1"]).unwrap();
    sim.received(hero).unwrap();
    let first = content();
    let added = commit(
        &mut sim,
        &first,
        "spawns/2.toml",
        "[[npc]]",
        "[[monster]]\nid = 9\nvnum = 1\nx = 5\ny = 5\n\n[[npc]]",
    );
    assert_eq!(
        with(&sim.received(hero).unwrap(), "in 3 "),
        ["in 3 1 5 5 5 2 100 100 0 0 0 -1 0 0 0 - 0 -1 0 0 0 0 0 0 0 0"]
    );
    commit(
        &mut sim,
        &added,
        "spawns/2.toml",
        "[[monster]]\nid = 3\nvnum = 1\nx = 12\ny = 3\nmoves = false\nrespawn = 50\n\n",
        "",
    );
    let instance = world(&sim).base_instance(CH1, FIELD).unwrap();
    assert!(world(&sim).instance(instance).unwrap().respawns().is_empty());
    sim.advance(10_000).unwrap();
    assert!(with(&sim.received(hero).unwrap(), "in 3 ").is_empty());
    assert!(sim.check_content().is_empty(), "{:?}", sim.check_content());
}

/// A monster definition whose HP changed: its living monsters keep their ID, cell and share of HP, rescaled to the
/// new maximum (rounded up); nothing is sent.
#[test]
fn a_changed_definition_rescales_the_living_monsters_hp() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (10, 10));
    let instance = world(&sim).base_instance(CH1, FIELD).unwrap();
    let old_max = world(&sim).monsters(instance).next().unwrap().1.hp;
    sim.send(hero, &[&format!("hurt 1 {}", old_max / 3)]).unwrap();
    sim.received(hero).unwrap();
    let changed = commit(&mut sim, &content(), "monsters/00.toml", "hp = 40", "hp = 400");
    let new_max = rules::stats::MonsterSheet::of(changed.monster(ids::MonsterVnum::new(1)).unwrap()).max_hp;
    assert!(new_max > old_max);
    let hp: Vec<_> = world(&sim)
        .monsters(instance)
        .map(|(_, m)| (m.client_id().get(), m.hp))
        .collect();
    let share = (u64::from(old_max / 3) * u64::from(new_max)).div_ceil(u64::from(old_max));
    assert_eq!(hp, [(1, u32::try_from(share).unwrap()), (2, new_max), (3, new_max)]);
    assert!(sim.received(hero).unwrap().is_empty());
    assert!(sim.check_content().is_empty(), "{:?}", sim.check_content());
}

/// A grid change that blocks the cell a monster walked to puts it on the nearest walkable cell, and the instance sees
/// it there (`tp`). (Validation refuses a grid that blocks a placement's own cell.)
#[test]
fn a_blocked_cell_moves_its_monster_to_the_nearest_walkable_cell() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (10, 10));
    sim.send(hero, &["place 1 15 9"]).unwrap();
    let first = content();
    // The field is drawn as itself: its own grid.
    let path = content::grid_path(FIELD);
    let mut bytes = first.source().file(&path).unwrap().to_vec();
    let width = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    bytes[Grid::HEADER_LEN + 9 * width + 15] |= CellFlags::NOT_WALKABLE;
    let mut changes = ChangeSet::new();
    changes.write(path, bytes);
    let (next, diff, _) = content::prepare(&first, changes).unwrap().into_parts();
    sim.commit_content(Arc::new(next), Arc::new(diff)).unwrap();
    let tp = with(&sim.received(hero).unwrap(), "tp 3 1 ");
    assert_eq!(tp.len(), 1, "{tp:?}");
    let instance = world(&sim).base_instance(CH1, FIELD).unwrap();
    let (_, monster) = world(&sim).monsters(instance).next().unwrap();
    let cell = monster.cell();
    assert_ne!((cell.x, cell.y), (15, 9));
    assert!(cell.x.abs_diff(15) <= 1 && cell.y.abs_diff(9) <= 1, "{cell:?}");
    assert!(sim.check_content().is_empty(), "{:?}", sim.check_content());
}

/// A game master's monster has no placement to keep its spawn cell walkable: a grid change that blocks it moves the
/// monster and the cell it returns to, both onto walkable cells.
#[test]
fn a_blocked_spawn_cell_of_a_game_masters_monster_moves_with_it() {
    let mut sim = game();
    enter(&mut sim, 1, FIELD, (10, 10));
    sim.command(CH1, "monster.spawn", "vnum=1 player=Hero1", CommandCaller::Operator)
        .unwrap()
        .unwrap();
    let instance = world(&sim).base_instance(CH1, FIELD).unwrap();
    let (key, spawned) = world(&sim)
        .monsters(instance)
        .find(|(_, monster)| monster.spawn().is_none())
        .unwrap();
    let home = spawned.spawn_cell;
    assert_eq!(home, spawned.cell());
    let first = content();
    let path = content::grid_path(FIELD);
    let mut bytes = first.source().file(&path).unwrap().to_vec();
    let width = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    bytes[Grid::HEADER_LEN + usize::from(home.y) * width + usize::from(home.x)] |= CellFlags::NOT_WALKABLE;
    let grid = Grid::parse(&bytes).unwrap();
    let mut changes = ChangeSet::new();
    changes.write(path, bytes);
    let (next, diff, _) = content::prepare(&first, changes).unwrap().into_parts();
    sim.commit_content(Arc::new(next), Arc::new(diff)).unwrap();
    let monster = world(&sim).monster(key).unwrap();
    assert_ne!(monster.spawn_cell, home);
    assert!(grid.is_walkable(monster.spawn_cell), "{:?}", monster.spawn_cell);
    assert!(grid.is_walkable(monster.cell()), "{:?}", monster.cell());
    assert!(sim.check_content().is_empty(), "{:?}", sim.check_content());
}

/// `entities.md` §6 (council P5A, Z10): a redraw of the field (a portal of it moved: `mapclear`, then every entity
/// again) writes each monster's `in 3` and the NPC's `in 2` once for the whole instance, not once per player: a
/// second player adds only its own portal packets. Each player still gets the same lines.
#[test]
fn a_redraw_writes_the_monsters_and_npcs_once_for_the_instance() {
    let first = content();
    let redraw = |players: u64| {
        let mut sim = game();
        let sessions: Vec<_> = (1..=players)
            .map(|n| enter(&mut sim, n, FIELD, (10, 10)).0)
            .collect();
        for &session in &sessions {
            sim.received(session).unwrap();
        }
        let before = world(&sim).packets_packed();
        commit(&mut sim, &first, "portals/portals.toml", "x = 1\ny = 10", "x = 1\ny = 11");
        let packed = world(&sim).packets_packed() - before;
        let lines: Vec<Vec<String>> = sessions.iter().map(|&s| sim.received(s).unwrap()).collect();
        (packed, lines)
    };
    let (one, alone) = redraw(1);
    let (two, both) = redraw(2);
    let entities = |lines: &[String]| {
        lines
            .iter()
            .filter(|line| line.starts_with("in 3 ") || line.starts_with("in 2 "))
            .count()
    };
    assert_eq!(entities(&alone[0]), 4, "three monsters and the NPC: {alone:?}");
    assert_eq!(both[0], both[1], "every player gets the same redraw");
    assert_eq!(entities(&both[1]), 4);
    let portals = alone[0].iter().filter(|line| line.starts_with("gp ")).count() as u64;
    assert!(portals > 0, "{alone:?}");
    assert_eq!(two - one, portals, "a second player adds only its portals");
}
