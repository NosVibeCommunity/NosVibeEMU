//! The monsters' AI on the field (`docs/spec/monsters/ai.md`): wander, notice, chase around a wall, attack at the
//! basic attack's rhythm, attention running out, the way home, a hit engaging a monster, the walking NPC; and the
//! reference server's distance, notice zone and step batch.
//!
//! The synthetic `[ai]` constants (invented): idle thinks every 800 ms, chase batches every 700, retries after 300,
//! wander within 3 cells, attention 10 s, chase speed 125 %, a batch 50 % of the speed. Monster 1: speed 10 (12
//! chasing, batches of 5 and 6 cells), notice range 5, hostile, melee range 1, cooldown 10 and cast 2 tenths (an
//! attack every 2.4 s), `basic_hit_chance` 5 (always), skill 1 at 10 %.

use crate::support::{CH1, FIELD, blocked_grid, commit, commit_files, content, edit, enter, game, with, world};
use content::CellPos;
use game_api::{AiState, Entity, MapInstanceId, Monster, MonsterKey};
use system_monsters::ai::{Reach, attack_times, batch, distance, in_zone, reach_of};
use testkit::sim::{SessionId, Simulator};

fn field(sim: &Simulator) -> MapInstanceId {
    world(sim).base_instance(CH1, FIELD).expect("the field is open")
}

/// The monster of the field the client knows by `id`.
fn monster(sim: &Simulator, id: u32) -> (MonsterKey, Monster) {
    world(sim)
        .monsters(field(sim))
        .find(|(_, m)| m.client_id().get() == id)
        .map(|(key, m)| (key, *m))
        .unwrap_or_else(|| panic!("monster {id} lives"))
}

/// The cells `mv 3 <id> x y speed` moved monster `id` to, with the speeds, in `lines`.
fn moves(lines: &[String], id: u32) -> Vec<(CellPos, u8)> {
    let prefix = format!("mv 3 {id} ");
    with(lines, &prefix)
        .iter()
        .map(|line| {
            let n: Vec<u16> = line[prefix.len()..].split(' ').map(|w| w.parse().unwrap()).collect();
            (CellPos::new(n[0], n[1]), u8::try_from(n[2]).unwrap())
        })
        .collect()
}

/// Advances `ms` in ticks of 100 ms, collecting what `session` received.
fn run(sim: &mut Simulator, session: SessionId, ms: u64) -> Vec<String> {
    let mut lines = Vec::new();
    for _ in 0..ms / 100 {
        sim.advance(100).unwrap();
        lines.extend(sim.received(session).unwrap());
    }
    lines
}

const fn at(x: u16, y: u16) -> CellPos {
    CellPos::new(x, y)
}

/// The reference server's numbers: the octile distance rounded down, the notice zone (a square with cut corners from
/// radius 2 on), the step batch (`⌈speed × 0.4⌉` on the real content's 40 %).
#[test]
fn distance_zone_and_batch_follow_the_reference_server() {
    assert_eq!(distance(at(0, 0), at(3, 0)), 3);
    assert_eq!(distance(at(0, 0), at(1, 1)), 1, "√2 rounded down");
    assert_eq!(distance(at(0, 0), at(2, 2)), 2, "2.83 rounded down");
    assert_eq!(distance(at(0, 0), at(3, 4)), 5, "3√2 + 1 = 5.24");
    // Radius 1: the whole square.
    assert!(in_zone(at(5, 5), at(6, 6), 1));
    // Radius 4: dx + dy below 8, so the corner (4, 4) is out, (4, 3) in.
    assert!(!in_zone(at(0, 0), at(4, 4), 4));
    assert!(in_zone(at(0, 0), at(4, 3), 4));
    // Radius 8: dx + dy at most 12.
    assert!(in_zone(at(0, 0), at(8, 4), 8));
    assert!(!in_zone(at(0, 0), at(8, 5), 8));
    assert!(!in_zone(at(0, 0), at(9, 0), 8));
    let mut ai = *content().progression().ai();
    ai.step_batch_percent = 40;
    assert_eq!(batch(10, &ai), 4);
    assert_eq!(batch(15, &ai), 6);
    assert_eq!(batch(11, &ai), 5, "4.4 rounded up");
    assert_eq!(batch(1, &ai), 1);
    assert_eq!(batch(0, &ai), 1, "at least one cell");
}

/// Nobody near: a moving monster wanders, never more than the wander radius from its spawn on either axis, at its own
/// speed; one placed standing never moves.
/// `ai.md` §4 (council P5A, Z4): a skill's reach follows the reference server's effective range by its target, hit and
/// affected kinds, for each shape the client's own monster skills have.
#[test]
fn a_skills_reach_follows_its_target_and_hit_kinds() {
    use content::{SkillAffects, SkillHit, SkillTarget};
    let shaped = reach_of;
    // Aimed at a target: its range; with no range, its area.
    assert_eq!(
        shaped(SkillTarget::Target, SkillHit::TargetOnly, SkillAffects::Enemies, 6, 0),
        Reach::Cells(6)
    );
    assert_eq!(
        shaped(
            SkillTarget::Target,
            SkillHit::EnemiesInArea,
            SkillAffects::Enemies,
            0,
            3
        ),
        Reach::Cells(3)
    );
    // Around itself (the client's 464, 465, 620, 622, 1201, 1309: range 50, area 4–5): its area, not 50.
    assert_eq!(
        shaped(SkillTarget::User, SkillHit::EnemiesInArea, SkillAffects::Enemies, 50, 4),
        Reach::Cells(4)
    );
    // A buff on itself (407–409, 430, 436, 481, 556: range 0, area 0): cast in place, never a chase.
    assert_eq!(
        shaped(
            SkillTarget::User,
            SkillHit::TargetOnly,
            SkillAffects::BuffForAllies,
            0,
            0
        ),
        Reach::Anywhere
    );
    assert_eq!(
        shaped(SkillTarget::User, SkillHit::TargetOnly, SkillAffects::Enemies, 0, 0),
        Reach::Anywhere
    );
    // Enemies in an area of range 0 around itself: in place too.
    assert_eq!(
        shaped(SkillTarget::User, SkillHit::EnemiesInArea, SkillAffects::Enemies, 0, 5),
        Reach::Anywhere
    );
    // A buff for allies never walks, whatever its range.
    assert_eq!(
        shaped(
            SkillTarget::Target,
            SkillHit::TargetOnly,
            SkillAffects::BuffForAllies,
            3,
            0
        ),
        Reach::Anywhere
    );
    assert!(Reach::Cells(4).holds(4) && !Reach::Cells(4).holds(5) && Reach::Anywhere.holds(u32::MAX));
}

/// `ai.md` §4: the attack's rhythm and the wait after it, from the basic attack's cast time and cooldown in tenths;
/// values no validated content holds saturate instead of overflowing.
#[test]
fn attack_times_follow_the_reference_server_and_saturate() {
    // Cast 2, cooldown 10: the rhythm (2 + 2 + 20) × 100 = 2400, the wait max(200, 400) + 200 = 600.
    assert_eq!(attack_times(2, 10), (2_400, 600));
    // Nothing: the floors, 800 and 200.
    assert_eq!(attack_times(0, 0), (800, 200));
    assert_eq!(attack_times(u64::MAX, u64::MAX), (u64::MAX, u64::MAX));
    assert_eq!(attack_times(i64::MAX as u64, 0).0, u64::MAX);
}

#[test]
fn an_idle_monster_wanders_near_its_spawn_and_a_standing_one_stays() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (2, 18));
    let lines = run(&mut sim, hero, 30_000);
    let walked = moves(&lines, 2);
    assert!(walked.len() >= 5, "it wandered: {walked:?}");
    for (cell, speed) in &walked {
        assert!(
            cell.x.abs_diff(20) <= 3 && cell.y.abs_diff(15) <= 3,
            "{cell} is near (20, 15)"
        );
        assert_eq!(*speed, 10, "its own speed");
    }
    assert!(moves(&lines, 3).is_empty(), "placement 3 stands still");
    assert!(with(&lines, "eff ").is_empty(), "nobody was noticed");
}

/// A hostile monster notices a player in its notice zone (the mark over it, to that player), chases at 125 % of its
/// speed and, next to the player, attacks: its basic attack (or its skill), every 2.4 s at most.
#[test]
fn a_hostile_monster_notices_chases_and_attacks() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (10, 9));
    let lines = run(&mut sim, hero, 1_000);
    assert_eq!(
        with(&lines, "eff "),
        ["eff 3 1 5000"],
        "monster 1 noticed the hero: {lines:?}"
    );
    let chase = moves(&lines, 1);
    assert!(!chase.is_empty());
    assert!(
        chase.iter().all(|&(_, speed)| speed == 12),
        "chasing at 125 %: {chase:?}"
    );
    let lines = run(&mut sim, hero, 10_000);
    let (_, m) = monster(&sim, 1);
    assert!(distance(m.cell(), at(10, 9)) <= 1, "next to the hero: {}", m.cell());
    assert_ne!(m.cell(), at(10, 9), "never on the hero's cell");
    assert!(
        matches!(
            m.ai,
            AiState::Attacking {
                target: Entity::Player(_),
                ..
            }
        ),
        "{:?}",
        m.ai
    );
    let attacks = with(&lines, "attacked 1 ");
    assert!(attacks.len() >= 3, "{lines:?}");
    // At most one attack every 2.4 s: four in ten seconds at most.
    assert!(attacks.len() <= 5, "{attacks:?}");
    assert!(
        attacks.iter().all(|a| a == "attacked 1 0" || a == "attacked 1 1"),
        "{attacks:?}"
    );
}

/// The wall of column 11 (rows 3 to 6) stands between the hero and the monster: the monster walks around it, every
/// cell it reaches walkable, and ends next to the hero.
#[test]
fn a_chase_goes_around_a_wall() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (9, 5));
    sim.send(hero, &["place 1 13 5"]).unwrap();
    let lines = run(&mut sim, hero, 8_000);
    let content = content();
    let grid = content::View::<system_monsters::Reads>::new(&content)
        .grid(FIELD)
        .unwrap();
    let path = moves(&lines, 1);
    assert!(!path.is_empty(), "{lines:?}");
    assert!(path.iter().all(|(cell, _)| grid.is_walkable(*cell)), "{path:?}");
    let (_, m) = monster(&sim, 1);
    assert!(
        distance(m.cell(), at(9, 5)) <= 1,
        "around the wall to the hero: {path:?}"
    );
}

/// A chase batch that would end on the hero's cell ends on a cell one allowed step from it (D86: no corner cutting).
/// The hero stands at (5, 5) with (6, 5) and (5, 6) blocked: (6, 6) is open but only through that corner, so no
/// monster ends there. The other neighbours but (5, 4) are blocked too, so the redirect has one choice and the test
/// does not rest on a draw.
#[test]
fn a_chaser_redirected_off_its_target_does_not_cut_a_corner() {
    let mut sim = game();
    let blocked = [(4, 4), (6, 4), (4, 5), (6, 5), (4, 6), (5, 6)];
    let first = content();
    commit_files(&mut sim, &first, vec![blocked_grid(&first, FIELD, &blocked)]);
    let (hero, _) = enter(&mut sim, 1, FIELD, (5, 5));
    sim.send(hero, &["place 1 5 1", "place 2 6 1"]).unwrap();
    let lines = run(&mut sim, hero, 8_000);
    for id in [1, 2] {
        let path = moves(&lines, id);
        assert!(!path.is_empty(), "monster {id} chases: {lines:?}");
        assert!(
            path.iter().all(|&(cell, _)| cell != at(6, 6) && cell != at(5, 5)),
            "monster {id}: {path:?}"
        );
    }
    let (_, m) = monster(&sim, 1);
    assert_eq!(
        m.cell(),
        at(5, 4),
        "beside the hero, on the one cell a step reaches it from"
    );
}

/// A hit engages even a monster that cannot walk; out of reach, its attention runs out after 10 s and it goes home
/// (where it stands already): idle again, with the HP it had (nothing restores them).
#[test]
fn a_hit_engages_and_attention_runs_out() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (2, 18));
    sim.send(hero, &["hurt 3 7", "hit 3"]).unwrap();
    run(&mut sim, hero, 500);
    let (_, m) = monster(&sim, 3);
    assert!(
        matches!(
            m.ai,
            AiState::Chasing {
                target: Entity::Player(_),
                ..
            }
        ),
        "{:?}",
        m.ai
    );
    run(&mut sim, hero, 9_000);
    assert!(matches!(monster(&sim, 3).1.ai, AiState::Chasing { .. }));
    run(&mut sim, hero, 2_000);
    let (_, m) = monster(&sim, 3);
    assert_eq!(m.ai, AiState::Idle);
    assert_eq!(m.hp, 7, "HP is not restored");
    assert_eq!(m.cell(), at(12, 3));
}

/// A chaser whose target leaves the map goes back to its spawn cell at its chase speed, then is idle there.
#[test]
fn a_monster_whose_target_left_walks_home() {
    let mut sim = game();
    let (stays, _) = enter(&mut sim, 2, FIELD, (2, 18));
    let (hero, _) = enter(&mut sim, 1, FIELD, (10, 9));
    run(&mut sim, hero, 3_000);
    let (_, m) = monster(&sim, 1);
    assert_ne!(m.cell(), at(15, 8), "it left its spawn");
    sim.disconnect(hero).unwrap();
    let lines = run(&mut sim, stays, 6_000);
    let home = moves(&lines, 1);
    assert!(
        home.iter().take(2).all(|&(_, speed)| speed == 12),
        "home at chase speed: {home:?}"
    );
    let (_, m) = monster(&sim, 1);
    assert!(matches!(m.ai, AiState::Idle | AiState::Returning { .. }), "{:?}", m.ai);
    assert!(
        home.iter().any(|&(cell, _)| cell == at(15, 8)),
        "it reached its spawn: {home:?}"
    );
}

/// `ai.md` §3 (council P5A, Z3): a monster remembers every player who hits it and follows the nearest it may keep;
/// when that one leaves the map, it turns to the other instead of going home.
#[test]
fn a_monster_follows_the_nearest_attacker_and_turns_to_the_other_when_it_leaves() {
    let mut sim = game();
    // Monster 3 stands still on (12, 3); the near hero one cell away, the far one four.
    let (near, _) = enter(&mut sim, 1, FIELD, (13, 4));
    let (far, _) = enter(&mut sim, 2, FIELD, (12, 7));
    sim.send(far, &["hit 3"]).unwrap();
    sim.send(near, &["hit 3"]).unwrap();
    run(&mut sim, near, 1_000);
    let (key, m) = monster(&sim, 3);
    let attackers: Vec<Entity> = world(&sim).attackers(key).iter().map(|a| a.entity).collect();
    assert_eq!(attackers.len(), 2, "both are remembered: {attackers:?}");
    let near_key = m.ai.target().expect("engaged");
    assert!(attackers.contains(&near_key));
    assert_eq!(
        attackers.iter().position(|&a| a == near_key),
        Some(1),
        "the near one hit second"
    );
    sim.disconnect(near).unwrap();
    run(&mut sim, far, 1_000);
    let (key, m) = monster(&sim, 3);
    let target = m.ai.target().expect("still engaged: the far one is left");
    assert_ne!(target, near_key);
    assert_eq!(world(&sim).attackers(key).len(), 1, "the one gone is forgotten");
}

/// `ai.md` §3 (council P5A, Z12): a monster that notices a player on its way home shows no mark (`eff`); nor does
/// one of the races "other" and "fixed".
#[test]
fn the_notice_mark_is_not_shown_on_the_way_home_nor_by_the_races_other_and_fixed() {
    let mut sim = game();
    // The second hero waits far from every monster, out of their notice zones.
    let (far, _) = enter(&mut sim, 2, FIELD, (28, 2));
    let (hero, _) = enter(&mut sim, 1, FIELD, (3, 18));
    sim.received(hero).unwrap();
    // Monster 1 put next to the first hero, far from its spawn (15, 8): it notices it, with the mark.
    sim.send(hero, &["place 1 4 18"]).unwrap();
    let lines = run(&mut sim, hero, 1_000);
    assert_eq!(with(&lines, "eff 3 1 "), ["eff 3 1 5000"]);
    sim.disconnect(hero).unwrap();
    // On its way home, it is put next to the second hero, whom it notices: no mark.
    let mut turned = false;
    for _ in 0..30 {
        sim.advance(100).unwrap();
        if matches!(monster(&sim, 1).1.ai, AiState::Returning { .. }) {
            turned = true;
            break;
        }
    }
    assert!(turned, "monster 1 goes home");
    sim.send(far, &["place 1 27 3"]).unwrap();
    let lines = run(&mut sim, far, 1_500);
    let (_, m) = monster(&sim, 1);
    assert!(
        matches!(m.ai, AiState::Chasing { .. } | AiState::Attacking { .. }),
        "{:?}",
        m.ai
    );
    assert!(with(&lines, "eff 3 1 ").is_empty(), "{lines:?}");

    // Monster 1 made of the race "other": it notices without the mark.
    let mut sim = game();
    commit(
        &mut sim,
        &content(),
        "monsters/00.toml",
        "race = { race = 2, sub = 1 }",
        "race = { race = 7, sub = 1 }",
    );
    let (hero, _) = enter(&mut sim, 1, FIELD, (10, 9));
    let lines = run(&mut sim, hero, 1_000);
    assert!(matches!(
        monster(&sim, 1).1.ai,
        AiState::Chasing { .. } | AiState::Attacking { .. }
    ));
    assert!(with(&lines, "eff 3 1 ").is_empty(), "{lines:?}");
}

/// `ai.md` §1 (council P5A, Z11): a warm instance's monsters stand; when a player comes back, the thinks that fell due
/// meanwhile are spread over one idle think instead of all running in the first tick.
#[test]
fn thinks_are_spread_again_when_a_warm_field_wakes() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (2, 18));
    run(&mut sim, hero, 2_000);
    sim.disconnect(hero).unwrap();
    // Warm for 5 s: nothing ticks, every think falls due.
    sim.advance(5_000).unwrap();
    let instance = field(&sim);
    let now = sim.now();
    assert!(world(&sim).monsters(instance).all(|(_, m)| m.next_think <= now));
    let (back, _) = enter(&mut sim, 2, FIELD, (2, 18));
    let now = sim.now();
    let thinks: Vec<_> = world(&sim)
        .monsters(instance)
        .map(|(_, m)| m.next_think)
        .chain(
            world(&sim)
                .npcs(instance)
                .filter(|(_, n)| n.moves)
                .map(|(_, n)| n.next_think),
        )
        .collect();
    assert!(
        thinks.iter().all(|&at| at >= now && at < now.plus_millis(800)),
        "{thinks:?} at {now:?}"
    );
    let mut distinct = thinks.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert!(distinct.len() > 1, "spread, not in step: {thinks:?}");
    let _ = back;
}

/// A walking NPC wanders around its cell like an idle monster, never noticing anyone.
#[test]
fn a_walking_npc_wanders() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (16, 3));
    let lines = run(&mut sim, hero, 20_000);
    let walked: Vec<String> = with(&lines, "mv 2 4 ");
    assert!(!walked.is_empty(), "{lines:?}");
    for line in &walked {
        let n: Vec<u16> = line[7..].split(' ').map(|w| w.parse().unwrap()).collect();
        assert!(n[0].abs_diff(16) <= 3 && n[1].abs_diff(1) <= 3, "{line}");
        assert_eq!(n[2], 4, "its own speed");
    }
}

/// The same seed and the same messages give the same monsters, cell for cell (`AGENTS.md` §1.6).
#[test]
fn the_ai_is_deterministic() {
    let play = || {
        let mut sim = game();
        let (hero, _) = enter(&mut sim, 1, FIELD, (10, 9));
        run(&mut sim, hero, 15_000)
    };
    assert_eq!(play(), play());
}

/// `ai.md` §4 (PR #14, D1): a monster draws only among the skills it can use now. Monster 1 made to hold skill 210
/// (range 5, no MP cost, a 60 s cooldown): it casts it from up to 5 cells, then, the skill cooling down, walks in and
/// basic-attacks instead of standing at the skill's reach.
#[test]
fn a_monster_whose_skill_cools_down_walks_in_and_basic_attacks() {
    let mut sim = game();
    let current = content();
    let files = vec![
        edit(
            &current,
            "monsters/00.toml",
            "skills = [{ skill = 1, chance = 10 }]",
            "skills = [{ skill = 210, chance = 100 }]",
        ),
        edit(
            &current,
            "skills/00.toml",
            "range = 5\ncooldown = 10\nmp_cost = 10000",
            "range = 5\ncooldown = 600\nmp_cost = 0",
        ),
    ];
    commit_files(&mut sim, &current, files);
    let (hero, _) = enter(&mut sim, 1, FIELD, (10, 9));
    let lines = run(&mut sim, hero, 12_000);
    let attacks = with(&lines, "attacked 1 ");
    assert_eq!(
        attacks.iter().filter(|a| *a == "attacked 1 210").count(),
        1,
        "the skill once, then its cooldown: {attacks:?}"
    );
    assert!(
        attacks.iter().any(|a| a == "attacked 1 0"),
        "then the basic attack: {attacks:?}"
    );
    let (_, m) = monster(&sim, 1);
    assert!(distance(m.cell(), at(10, 9)) <= 1, "it walked in: {}", m.cell());
}

/// A monster casting stands still: a hit during its cast brings its think forward, but it neither walks nor attacks
/// until the cast lands (PR #14's review; `ai.md` §4).
#[test]
fn a_monster_casting_stands_still_when_hit() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, 1, FIELD, (2, 18));
    let (_, before) = monster(&sim, 1);
    sim.send(hero, &["casting 1 3000", "hit 1"]).unwrap();
    let lines = run(&mut sim, hero, 2_500);
    assert!(
        moves(&lines, 1).is_empty(),
        "no step while casting: {:?}",
        moves(&lines, 1)
    );
    assert!(with(&lines, "attacked 1 ").is_empty(), "no new attack while casting");
    assert_eq!(monster(&sim, 1).1.cell(), before.cell());
}
