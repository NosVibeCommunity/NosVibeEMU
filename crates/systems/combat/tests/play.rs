//! Skills, hits, deaths and regeneration in the simulator (`docs/spec/combat/`). The hero stands on (14, 8) of the
//! field, next to monster 1; its far more HP than its maximum let it outlive the monster's attacks.

use crate::support::{CH1, FIELD, TOWN, command, enter, game, hero, player, with};
use ids::{Class, HairStyle};

/// A hero next to monster 1 with HP to spare.
fn fighter(sim: &mut testkit::sim::Simulator) -> testkit::sim::SessionId {
    enter(sim, hero(1, 1, 1_000_000, FIELD, (14, 8))).0
}

/// Source: reference server, the skill handler and the hit (`ct`, then `su` with the skill's cooldown, hit animation
/// and effect; `cancel 0 0 1` while it cools down; `sr` when it is over).
#[test]
fn a_skill_hits_a_monster_then_cools_down() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    sim.send(hero, &["u_s 0 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "ct "), ["ct 1 1 3 1 -1 -1 200"], "{lines:?}");
    let hits = with(&lines, "su 1 1 3 1 200 5 10 4007 0 0 ");
    assert_eq!(hits.len(), 1, "{lines:?}");
    sim.send(hero, &["u_s 0 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "cancel "), ["cancel 0 0 1"], "cooling down: {lines:?}");
    sim.advance(600).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "sr "), ["sr 0"], "{lines:?}");
    sim.send(hero, &["u_s 0 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "su 1 1 3 1 200 ").len(), 1, "usable again: {lines:?}");
}

/// Source: reference server, the skill handler's checks (the skill learned by its cast ID, the target an enemy in
/// reach).
#[test]
fn a_use_without_the_skill_or_the_reach_is_cancelled() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    for line in ["u_s 9 3 1", "u_s 0 3 2", "u_s 0 1 1", "u_s 4 3 1"] {
        sim.send(hero, &[line]).unwrap();
        let lines = sim.received(hero).unwrap();
        assert_eq!(with(&lines, "cancel "), ["cancel 0 0 1"], "{line}: {lines:?}");
        assert!(with(&lines, "su 1 ").is_empty(), "{line}: {lines:?}");
    }
}

/// Skill 203 takes 1 s to cast and costs 20 MP: `ct` and `stat` at once, the hit when the cast is over.
#[test]
fn a_cast_time_holds_the_hit_back() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    sim.send(hero, &["u_s 3 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "ct "), ["ct 1 1 3 1 21 4100 203"], "{lines:?}");
    assert!(with(&lines, "su 1 1 ").is_empty(), "{lines:?}");
    assert_eq!(player(&sim, 1).mp, 480);
    sim.send(hero, &["u_s 0 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "cancel "), ["cancel 0 0 1"], "casting: {lines:?}");
    sim.advance(1_000).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "su 1 1 3 1 203 ").len(), 1, "{lines:?}");
}

/// The `su` hit mode of a line.
fn mode(line: &str) -> i8 {
    line.split(' ').nth(14).unwrap().parse().unwrap()
}

/// Skill 202 is aimed at its caster and hits the enemies within 3 cells: it shows on the caster first (`su` on
/// itself, no damage, mode -2: the client draws the area's hit there), then monster 1 in an area's hit modes.
///
/// Source: reference server, the hit's processing (a skill aimed at its user hitting the enemies around: `su` of the
/// caster on itself, "no damage, fail", before the first target; every target in an area's modes).
#[test]
fn an_area_skill_hits_the_enemies_around() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    sim.send(hero, &["u_s 2 1 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    let all = with(&lines, "su 1 1 ");
    assert_eq!(all.len(), 2, "{lines:?}");
    assert!(all[0].starts_with("su 1 1 1 1 202 "), "on the caster first: {all:?}");
    assert_eq!((mode(&all[0]), all[0].split(' ').nth(13)), (-2, Some("0")), "{all:?}");
    assert!(all[1].starts_with("su 1 1 3 1 202 "), "{all:?}");
    assert!([4, 5, 6].contains(&mode(&all[1])), "{all:?}");
}

/// Skill 212 hits the enemies within 6 cells of the monster aimed at: monster 1 first, in a single hit's modes (the
/// client draws the skill's hit on it), then monster 3 in an area's.
///
/// Source: reference server, the hit's processing (the main target put first among the enemies in range; the first
/// target's hit modes 0, 1, 3, the others' 5, 4, 6).
#[test]
fn an_area_skill_aimed_at_a_monster_hits_it_first() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    command(&mut sim, "skill.learn", "skill=212 player=Hero1");
    sim.received(hero).unwrap();
    sim.send(hero, &["u_s 7 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "ct "), ["ct 1 1 3 1 -1 -1 212"], "{lines:?}");
    let hits = with(&lines, "su 1 1 ");
    assert_eq!(hits.len(), 2, "{lines:?}");
    assert!(hits[0].starts_with("su 1 1 3 1 212 10 21 4018 0 0 "), "{hits:?}");
    assert!([0, 1, 3].contains(&mode(&hits[0])), "{hits:?}");
    assert!(hits[1].starts_with("su 1 1 3 3 212 "), "{hits:?}");
    assert!([4, 5, 6].contains(&mode(&hits[1])), "{hits:?}");
}

/// Skill 213 is used on a cell (`u_as`): `ct_n` with its cast animation and effect, `bs` with its hit animation and
/// effect on the cell, then `su` on monster 3 (within 2 cells), the first target of a skill on a cell (5 a hit, 1 a
/// miss, 3 a crit). On an empty cell, `bs` alone.
///
/// Source: reference server, a skill used on a position (`ct_n`; on its first target `bs`, alone without targets;
/// the first target's hit modes).
#[test]
fn a_skill_on_a_cell_lands_there() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    command(&mut sim, "skill.learn", "skill=213 player=Hero1");
    sim.received(hero).unwrap();
    sim.send(hero, &["u_as 8 12 4"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "ct_n "), ["ct_n 1 1 3 -1 22 4019 213"], "{lines:?}");
    assert_eq!(with(&lines, "bs "), ["bs 1 1 12 4 213 10 23 4020 0 0 1"], "{lines:?}");
    let hits = with(&lines, "su 1 1 ");
    assert_eq!(hits.len(), 1, "{lines:?}");
    assert!(hits[0].starts_with("su 1 1 3 3 213 10 23 4020 0 0 "), "{hits:?}");
    assert!([5, 1, 3].contains(&mode(&hits[0])), "{hits:?}");
    sim.advance(1_000).unwrap();
    sim.received(hero).unwrap();
    sim.send(hero, &["u_as 8 18 8"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "bs "), ["bs 1 1 18 8 213 10 23 4020 0 0 1"], "{lines:?}");
    assert!(with(&lines, "su 1 1 ").is_empty(), "{lines:?}");
}

/// `monster.kill` takes its HP through the damage path: `die` to the map, its attacker record kept the damage
/// (`Died` with the first damager), then it leaves (`out`) and its placement respawns.
#[test]
fn a_killed_monster_dies_and_leaves() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    let answer = command(&mut sim, "monster.kill", "radius=1 player=Hero1");
    assert_eq!(answer, "{\"player\":\"Hero1\",\"killed\":[1]}");
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "die "), ["die 3 1 1 1"], "{lines:?}");
    assert_eq!(with(&lines, "out 3 1"), ["out 3 1"], "{lines:?}");
}

/// Source: reference server, the revival (the dialog after the delay, a free revival in place up to the free level
/// with full HP and MP, `revive` to the map); the synthetic `[revive]`: the dialog after 1.5 s, free up to level 3.
#[test]
fn a_dead_hero_is_asked_and_revives_in_place() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, hero(1, 1, 100, FIELD, (14, 8)));
    command(&mut sim, "player.kill", "player=Hero1");
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "die "), ["die 1 1 1 1"], "{lines:?}");
    assert!(player(&sim, 1).fight.is_dead());
    sim.send(hero, &["walk 13 8 0 11"]).unwrap();
    assert!(
        with(&sim.received(hero).unwrap(), "mv ").is_empty(),
        "the dead do not walk"
    );
    sim.advance(1_500).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(
        with(&lines, "dlg "),
        ["dlg #revival^0 #revival^1 Do you want to revive? It will be free until level 3."],
        "{lines:?}"
    );
    sim.send(hero, &["revival 0"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "revive "), ["revive 1 1 0"], "{lines:?}");
    let p = player(&sim, 1);
    let vitals = p.stats.sheet.vitals();
    assert!(!p.fight.is_dead());
    assert_eq!(
        (i64::from(p.hp), i64::from(p.mp)),
        (i64::from(vitals.hp_max), i64::from(vitals.mp_max))
    );
    assert_eq!(p.location().map(|at| at.cell), Some(content::CellPos::new(14, 8)));
}

/// The town's dead revive without a dialog (the synthetic save point of map 1, as the reference server's NosVille):
/// at the save point once the dialog's delay is over, with half the maxima.
#[test]
fn the_town_revives_its_dead_without_a_dialog() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, hero(1, 1, 100, TOWN, (20, 20)));
    command(&mut sim, "player.kill", "player=Hero1");
    sim.advance(1_500).unwrap();
    let lines = sim.received(hero).unwrap();
    assert!(with(&lines, "dlg ").is_empty(), "{lines:?}");
    assert_eq!(with(&lines, "revive "), ["revive 1 1 0"], "{lines:?}");
    let p = player(&sim, 1);
    let hp_max = u32::try_from(p.stats.sheet.vitals().hp_max).unwrap();
    assert_eq!(p.hp, hp_max / 2);
    let at = p.location().unwrap();
    assert!(at.cell.x.abs_diff(12) <= 1 && at.cell.y.abs_diff(6) <= 1, "{at:?}");
    assert_eq!(with(&lines, "tp 1 1 ").len(), 1, "moved on its own map: {lines:?}");
}

/// Without an answer the hero revives at its map's save point when the forced delay is over: the field's is on the
/// town (map 1, (12, 6)), with 1 HP and 1 MP.
#[test]
fn a_dead_hero_without_an_answer_revives_at_the_save_point() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    command(&mut sim, "player.kill", "player=Hero1");
    sim.advance(20_100).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "revive "), ["revive 1 1 0"], "{lines:?}");
    let p = player(&sim, 1);
    assert!(!p.fight.is_dead());
    let at = p.location().unwrap();
    assert_eq!(at.map, TOWN, "{lines:?}");
    assert!(at.cell.x.abs_diff(12) <= 1 && at.cell.y.abs_diff(6) <= 1, "{at:?}");
    assert_eq!((p.hp.min(1), p.mp.min(1)), (1, 1));
}

/// A hero below its maximum HP regenerates every 2 s standing (the synthetic `[regeneration]`), `stat` each time,
/// up to the maximum and no further.
#[test]
fn a_hurt_hero_regenerates_to_its_maximum() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    let max = u32::try_from(player(&sim, 1).stats.sheet.vitals().hp_max).unwrap();
    sim.advance(2_000).unwrap();
    let after = player(&sim, 1).hp;
    assert!(after > 100, "regenerated: {after}");
    assert!(!with(&sim.received(hero).unwrap(), "stat ").is_empty());
    sim.advance(600_000).unwrap();
    let p = player(&sim, 1);
    assert_eq!(p.hp, max);
    assert_eq!(p.fight.regen_at, None, "nothing due at the maximum");
}

/// `ski` names the base skills, then the learned ones by cast ID with the passive one last; `skill.learn` sends it
/// again.
#[test]
fn the_skill_list_follows_the_learned_skills() {
    let mut sim = game();
    let (hero, lines) = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    assert_eq!(with(&lines, "ski "), ["ski 0 200 201 200 201 202 203 204"], "{lines:?}");
    command(&mut sim, "skill.learn", "skill=forget vnum=202 player=Hero1");
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "ski "), ["ski 0 200 201 200 201 203 204"], "{lines:?}");
}

/// A learned upgrade (1804: `upgrade_of` 200, MP 3, cooldown 5, range 2) changes every cast of its skill: the basic
/// attack 200 costs its MP, cools down longer and reaches farther. The upgrade itself, sharing cast ID 0, is never the
/// skill cast (council P7A N5).
///
/// Source: reference server, the upgraded skill of a cast (the upgrades' costs, cooldowns, ranges and BCards added to
/// the skill's).
#[test]
fn a_learned_upgrade_changes_its_skills_casts() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    let mp = player(&sim, 1).mp;
    sim.send(hero, &["u_s 0 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "su 1 1 3 1 200 5 ").len(), 1, "{lines:?}");
    assert_eq!(player(&sim, 1).mp, mp);
    command(&mut sim, "skill.learn", "skill=1804 player=Hero1");
    sim.advance(2_000).unwrap();
    sim.received(hero).unwrap();
    let mp = player(&sim, 1).mp;
    sim.send(hero, &["u_s 0 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert!(with(&lines, "cancel ").is_empty(), "{lines:?}");
    assert_eq!(with(&lines, "su 1 1 3 1 200 10 ").len(), 1, "{lines:?}");
    assert_eq!(player(&sim, 1).mp, mp - 3);
}

/// A skill's effects and its learned upgrades' together pass the old one-skill limit of 10: none is dropped. The
/// basic attack 200 with three upgrades of it (a reload: 1804 and 1805 with five slots of BCard 3.1 each, 1806 last
/// with skill 209's proc, card 1 at 100 %): the proc, the 11th effect or later, still rolls (PR #18 F1).
///
/// Source: reference server, the upgraded skill of a cast (every upgrade's BCards added to the skill's).
#[test]
fn every_effect_of_a_skill_and_its_upgrades_reaches_the_hit() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    let base = crate::support::content();
    let path = "skills/01.toml";
    let text = String::from_utf8(base.source().file(path).unwrap().to_vec()).unwrap();
    let five = r#"effects = [{ bcard = "3.1", first = 1 }, { bcard = "3.1", first = 1 }, { bcard = "3.1", first = 1 }, { bcard = "3.1", first = 1 }, { bcard = "3.1", first = 1 }]"#;
    let upgrade = |id: u16, kind: u8, effects: &str| {
        format!(
            "\n[[skill]]\nid = {id}\nname = 1\nkind = \"upgrade\"\ncast_id = 0\nclass = 0\nupgrade_of = 200\nupgrade_type = {kind}\n{effects}\n"
        )
    };
    let from = r#"effects = [{ bcard = "3.1", first = 5, cast = 0 }]"#;
    assert!(text.contains(from));
    let mut edited = text.replacen(from, five, 1);
    edited.push_str(&upgrade(1805, 1, five));
    edited.push_str(&upgrade(
        1806,
        2,
        r#"effects = [{ bcard = "25.1", first = 100, second = 1, cast = 3 }]"#,
    ));
    let mut changes = content::ChangeSet::new();
    changes.write(path, edited.into_bytes());
    let (content, diff, _) = content::prepare(&base, changes).expect("valid").into_parts();
    sim.commit_content(std::sync::Arc::new(content), std::sync::Arc::new(diff))
        .unwrap();
    for skill in [1804, 1805, 1806] {
        command(&mut sim, "skill.learn", &format!("skill={skill} player=Hero1"));
    }
    sim.received(hero).unwrap();
    let answer = command(&mut sim, "combat.explain", "attacker=Hero1 target=1 skill=200");
    assert!(answer.contains("{\"kind\":\"proc\""), "{answer}");
}

/// A row saved before skills were saved (`extra` version 2) knows no skill, but the class's base skills are always
/// known (plan D89): its basic attack hits.
#[test]
fn a_row_without_learned_skills_uses_its_base_skills() {
    let mut sim = game();
    let mut record = hero(1, 1, 1_000_000, FIELD, (14, 8));
    record.progress.skills = Vec::new();
    record.save_version = 2;
    let (hero, _) = enter(&mut sim, record);
    sim.send(hero, &["u_s 0 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert!(with(&lines, "cancel ").is_empty(), "{lines:?}");
    assert_eq!(with(&lines, "su 1 1 3 1 200 ").len(), 1, "{lines:?}");
}

/// Skill 205 hits a special area: the monster aimed at first (not an area's hit modes), then the enemies within 6
/// cells of it (monster 3 on (12, 3)) in an area's, unless the first hit missed.
///
/// Source: reference server, the hit processing of a special area (the main target set first, then the enemies
/// around it within the skill's area; a miss on the main target stops the others) and the `su` hit modes (the first
/// target's as a single hit's).
#[test]
fn a_special_area_hits_its_target_then_the_enemies_around() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    command(&mut sim, "skill.learn", "skill=205 player=Hero1");
    sim.received(hero).unwrap();
    sim.send(hero, &["u_s 5 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    let hits = with(&lines, "su 1 1 3 ");
    let mode = |line: &str| line.split(' ').nth(14).unwrap().parse::<i8>().unwrap();
    assert!(
        hits.first().is_some_and(|line| line.starts_with("su 1 1 3 1 205 ")),
        "{lines:?}"
    );
    assert!([0, 1, 3].contains(&mode(&hits[0])), "{hits:?}");
    if mode(&hits[0]) == 1 {
        assert_eq!(hits.len(), 1, "a miss stops the others: {hits:?}");
    } else {
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(hits[1].starts_with("su 1 1 3 3 205 "), "{hits:?}");
        assert!([4, 5, 6].contains(&mode(&hits[1])), "{hits:?}");
    }
}

/// Skill 206 aims at "self or target"; cast on its caster it works as a skill aimed at its user: `su` on itself
/// without damage (mode -1) and its effects aimed at the target on itself (card 4).
///
/// Source: reference server, a buff skill on its caster (`su` with the "no damage, success" mode, its effects run
/// on the caster).
#[test]
fn a_self_or_target_skill_cast_on_its_caster_buffs_it() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    command(&mut sim, "skill.learn", "skill=206 player=Hero1");
    sim.received(hero).unwrap();
    sim.send(hero, &["u_s 6 1 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    let hits = with(&lines, "su 1 1 1 1 206 ");
    assert_eq!(hits.len(), 1, "{lines:?}");
    assert_eq!(hits[0].split(' ').nth(14), Some("-1"), "{hits:?}");
    assert_eq!(with(&lines, "bf 1 1 0.4."), ["bf 1 1 0.4.50 1"], "{lines:?}");
}

/// An area around its user that hits no one shows on its caster once, with the "no damage, fail" mode (-2).
///
/// Source: reference server, a hit without targets (`su` of the caster on itself, mode -2).
#[test]
fn a_self_skill_that_hits_no_one_shows_without_damage() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    sim.send(hero, &["u_s 2 1 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    let hits = with(&lines, "su 1 1 1 1 202 ");
    assert_eq!(hits.len(), 1, "{lines:?}");
    assert_eq!(hits[0].split(' ').nth(14), Some("-2"), "{hits:?}");
}

/// A cast in progress is cancelled when its caster is stunned before it lands (card 7, cannot attack): `cancel`, no
/// hit, no cooldown (the skill is usable once the stun is over).
///
/// Source: plan ("a cast in progress is cancelled by a state that stops casting"); reference server, a cancelled cast
/// (`cancel`, no hit, no cooldown).
#[test]
fn a_stun_cancels_a_cast_in_progress() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    sim.send(hero, &["u_s 3 3 1"]).unwrap();
    sim.received(hero).unwrap();
    command(&mut sim, "buff.apply", "card=7 player=Hero1");
    sim.advance(1_000).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(with(&lines, "cancel "), ["cancel 0 0 1"], "{lines:?}");
    assert!(with(&lines, "su 1 1 3 1 203 ").is_empty(), "{lines:?}");
    let p = player(&sim, 1);
    assert!(p.fight.cast.is_none());
    assert!(p.fight.cooldowns.is_empty(), "{:?}", p.fight.cooldowns);
}

/// A hero at its full HP and MP that pays a skill's MP regenerates it: the cost arms the regeneration.
///
/// Source: reference server, the character's regeneration (it runs whenever HP or MP is below its maximum).
#[test]
fn a_skill_paid_from_full_mp_regenerates() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, hero(1, 1, 100, TOWN, (12, 6)));
    command(&mut sim, "player.heal", "player=Hero1");
    sim.advance(2_000).unwrap();
    let full = player(&sim, 1).mp;
    assert_eq!(player(&sim, 1).fight.regen_at, None, "nothing due at the maxima");
    sim.send(hero, &["u_s 2 1 1"]).unwrap();
    assert_eq!(player(&sim, 1).mp, full - 15);
    assert!(player(&sim, 1).fight.regen_at.is_some(), "armed by the cost");
    sim.advance(60_000).unwrap();
    assert_eq!(player(&sim, 1).mp, full);
}

/// Every player of a crowded map gets its per-tick work: 300 hurt heroes in the town all regenerate.
#[test]
fn every_player_of_a_crowded_map_regenerates() {
    let mut sim = game();
    for n in 1..=300 {
        enter(&mut sim, hero(n, 1, 100, TOWN, (12, 6)));
    }
    sim.advance(2_000).unwrap();
    let world = sim.shard(0).expect("one shard").world();
    let hurt = world.players().filter(|(_, p)| p.hp == 100).count();
    assert_eq!(hurt, 0, "every hero regenerated");
}

/// Spawns one monster of `vnum` that stands still next to Hero1; its client ID.
fn spawn_next_to_hero(sim: &mut testkit::sim::Simulator, vnum: u32) -> u32 {
    let answer = command(sim, "monster.spawn", &format!("vnum={vnum} moves=no player=Hero1"));
    let digits: String = answer
        .split_once("\"id\":")
        .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect())
        .unwrap_or_default();
    digits.parse().unwrap_or_else(|_| panic!("{answer}"))
}

/// A monster's skill with a cast time (207: a debuff, 1 s, card 1 on its target) is cast like a player's: `ct` at
/// once, then after its cast time its target shows it without damage (`su` mode -1) and takes the card; the monster
/// spends its MP.
///
/// Source: reference server, monster fight (the cast packet, the cast's end `cast_time × 100` ms on) and the debuff
/// path (`su` without damage, the skill's effects on the target).
#[test]
fn a_monster_casts_a_debuff_with_a_cast_time() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, hero(1, 1, 1_000_000, TOWN, (12, 6)));
    let id = spawn_next_to_hero(&mut sim, 30);
    sim.received(hero).unwrap();
    let mut cast = Vec::new();
    for _ in 0..40 {
        sim.advance(100).unwrap();
        let lines = sim.received(hero).unwrap();
        cast = with(&lines, &format!("ct 3 {id} 1 1 "));
        if !cast.is_empty() {
            assert!(
                with(&lines, &format!("su 3 {id} ")).is_empty(),
                "not before its cast time: {lines:?}"
            );
            break;
        }
    }
    assert_eq!(cast, [format!("ct 3 {id} 1 1 22 4101 207")]);
    sim.advance(1_000).unwrap();
    let lines = sim.received(hero).unwrap();
    let hits = with(&lines, &format!("su 3 {id} 1 1 207 "));
    assert_eq!(hits.len(), 1, "{lines:?}");
    assert_eq!(hits[0].split(' ').nth(14), Some("-1"), "{hits:?}");
    assert_eq!(with(&lines, "bf 1 1 0.1."), ["bf 1 1 0.1.50 3"], "{lines:?}");
}

/// A monster's skill aimed at itself that buffs allies (208: card 4) lands on the monster: `su` on itself without
/// damage, the card on it, no hit on the player.
///
/// Source: reference server, monster fight (a skill aimed at itself targets the monster) and the buff path.
#[test]
fn a_monster_buffs_itself() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, hero(1, 1, 1_000_000, TOWN, (12, 6)));
    let id = spawn_next_to_hero(&mut sim, 31);
    sim.received(hero).unwrap();
    let mut lines = Vec::new();
    for _ in 0..40 {
        sim.advance(100).unwrap();
        lines = sim.received(hero).unwrap();
        if !with(&lines, &format!("su 3 {id} 3 {id} 208 ")).is_empty() {
            break;
        }
    }
    let hits = with(&lines, &format!("su 3 {id} 3 {id} 208 "));
    assert_eq!(hits.len(), 1, "{lines:?}");
    assert_eq!(hits[0].split(' ').nth(14), Some("-1"), "{hits:?}");
    assert!(with(&lines, &format!("su 3 {id} 1 1 208 ")).is_empty(), "{lines:?}");
    let world = sim.shard(0).expect("one shard").world();
    let (key, _) = world
        .instances()
        .flat_map(|(instance, _)| world.monsters(instance))
        .find(|(_, m)| m.client_id().get() == id)
        .expect("the monster");
    let cards: Vec<u16> = world
        .effects(game_api::Entity::Monster(key))
        .map(|effects| effects.buffs().iter().map(|buff| buff.card.get()).collect())
        .unwrap_or_default();
    assert_eq!(cards, [4]);
}

/// A monster whose kind regenerates MP (`ai.behaviour` 1024) gets 1 % of its maximum back every 3 s once it spent
/// some: monster 30 casts its debuff (30 MP; its next cast waits 5 s for its cooldown).
///
/// Source: reference server, a monster's mana regeneration.
#[test]
fn a_monster_regenerates_its_mp() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, hero(1, 1, 1_000_000, TOWN, (12, 6)));
    let id = spawn_next_to_hero(&mut sim, 30);
    let mp = |sim: &testkit::sim::Simulator| {
        let world = sim.shard(0).expect("one shard").world();
        world
            .instances()
            .flat_map(|(instance, _)| world.monsters(instance))
            .find(|(_, m)| m.client_id().get() == id)
            .map(|(_, m)| m.mp)
            .expect("the monster")
    };
    let full = mp(&sim);
    for _ in 0..40 {
        sim.advance(100).unwrap();
        if !with(&sim.received(hero).unwrap(), &format!("su 3 {id} 1 1 207 ")).is_empty() {
            break;
        }
    }
    let spent = mp(&sim);
    assert!(spent < full, "it cast its skill: {spent} of {full}");
    sim.advance(3_000).unwrap();
    assert_eq!(mp(&sim), spent + full / 100, "1 % every 3 s");
}

/// A skill's card cast on "every target around" (cast type 3; skill 209: card 1) lands on the monster it hits.
///
/// Source: reference server, a skill's BCards of cast type 3 run on each of its targets.
#[test]
fn a_skill_card_for_every_target_lands_on_the_monster_hit() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    command(&mut sim, "skill.learn", "skill=209 player=Hero1");
    sim.received(hero).unwrap();
    sim.send(hero, &["u_s 9 3 1"]).unwrap();
    let lines = sim.received(hero).unwrap();
    let hits = with(&lines, "su 1 1 3 1 209 ");
    assert_eq!(hits.len(), 1, "{lines:?}");
    assert_ne!(hits[0].split(' ').nth(14), Some("1"), "the hit landed: {hits:?}");
    let world = sim.shard(0).expect("one shard").world();
    let cards: Vec<u16> = world
        .instances()
        .flat_map(|(instance, _)| world.monsters(instance))
        .filter(|(_, m)| m.client_id().get() == 1)
        .filter_map(|(key, _)| world.effects(game_api::Entity::Monster(key)))
        .flat_map(|effects| effects.buffs().iter().map(|buff| buff.card.get()))
        .collect();
    assert_eq!(cards, [1]);
}

/// A buffed monster's fighter holds its overlay's always-on critical damage and fairy element (card 8: +50, +30),
/// which the pipeline reads from the fighter, not from its layers.
#[test]
fn a_buffed_monster_fights_with_its_critical_damage_and_fairy_element() {
    let mut sim = game();
    fighter(&mut sim);
    command(&mut sim, "buff.apply", "card=8 monster=1 player=Hero1");
    let world = sim.shard(0).expect("one shard").world();
    let (key, m) = world
        .instances()
        .flat_map(|(instance, _)| world.monsters(instance))
        .find(|(_, m)| m.client_id().get() == 1)
        .expect("monster 1");
    let content = crate::support::content();
    let sheet = rules::stats::MonsterSheet::of(content.monster(m.vnum).expect("its kind"));
    let plain = system_combat::hit::monster_fighter(&sheet, m.hp);
    let mut buffed = system_combat::hit::monster_fighter(&sheet, m.hp);
    let effects = world.effects(game_api::Entity::Monster(key)).expect("its buffs");
    system_combat::hit::with_buffs(&mut buffed, effects, content::AttackKind::Melee);
    assert_eq!(buffed.attack.crit_damage, plain.attack.crit_damage + 50);
    assert_eq!(buffed.element_rate, plain.element_rate + 30);
}

/// Under `cannot_die` (card 20, BCard 39.1) damage stops at 1 HP: a hero and a monster outlive their kill commands,
/// which go through the damage path.
///
/// Source: BCard 39.1 (cannot die; verified, `docs/spec/combat/effects.md`).
#[test]
fn cannot_die_stops_the_damage_at_one_hp() {
    let mut sim = game();
    fighter(&mut sim);
    command(&mut sim, "buff.apply", "card=20 player=Hero1");
    command(&mut sim, "player.kill", "player=Hero1");
    let p = player(&sim, 1);
    assert_eq!(p.hp, 1);
    assert!(!p.fight.is_dead());
    command(&mut sim, "buff.apply", "card=20 monster=1 player=Hero1");
    assert_eq!(
        command(&mut sim, "monster.kill", "radius=1 player=Hero1"),
        "{\"player\":\"Hero1\",\"killed\":[]}"
    );
    let world = sim.shard(0).expect("one shard").world();
    let hp = world
        .instances()
        .flat_map(|(instance, _)| world.monsters(instance))
        .find(|(_, m)| m.client_id().get() == 1)
        .map(|(_, m)| m.hp);
    assert_eq!(hp, Some(1));
}

/// `combat.explain` names each always-on modifier with its decode row's mark, its source and its client text, Step 0's
/// too: the hero's courage (card 21, BCard 17.1: morale +5) at the hit roll.
///
/// Source: plan §8.2, D93 (every modifier with its source and client text).
#[test]
fn explain_names_each_modifier_with_its_source_and_text() {
    let mut sim = game();
    fighter(&mut sim);
    command(&mut sim, "buff.apply", "card=21 player=Hero1");
    let answer = command(&mut sim, "combat.explain", "attacker=Hero1 target=1 skill=200");
    let expected = "{\"step\":\"hit\",\"side\":\"attacker\",\"layer\":0,\"index\":";
    let at = answer.find(expected).unwrap_or_else(|| panic!("{answer}"));
    let modifier = &answer[at..answer[at..].find('}').map_or(answer.len(), |end| at + end + 1)];
    assert!(
        modifier.contains("\"target\":\"morale\",\"value\":5,\"via\":\"total\""),
        "{modifier}"
    );
    assert!(modifier.contains("\"verification\":\"verified"), "{modifier}");
    assert!(
        modifier.contains("\"source\":\"buff 21\",\"text\":\"Morale is increased by 5.\""),
        "{modifier}"
    );
}

/// A proc's roll names what rolled, like a modifier: skill 209's card for every target it hits (BCard 25.1: card 1
/// with a 100 % chance), whose text names the card it causes.
///
/// Source: plan §8.2, D93 (every modifier and roll); `docs/spec/combat/trace.md` §1.
#[test]
fn explain_names_the_source_and_text_of_a_proc_roll() {
    let mut sim = game();
    fighter(&mut sim);
    let answer = command(&mut sim, "combat.explain", "attacker=Hero1 target=1 skill=209");
    let at = answer.find("{\"kind\":\"proc\"").unwrap_or_else(|| panic!("{answer}"));
    let roll = &answer[at..answer[at..].find('}').map_or(answer.len(), |end| at + end + 1)];
    assert!(
        roll.contains("\"source\":\"skill 209\",\"text\":\"With a 100% chance, causes [Sore Arm].\""),
        "{roll}"
    );
}

/// A player killed by a monster: `die` names the monster by its client ID, which only its instance knows, so it goes
/// to the instance and not to a linked map (the town's twin, map 5).
#[test]
fn a_death_by_a_monster_is_told_on_its_instance_only() {
    let mut sim = game();
    let (town, _) = enter(&mut sim, hero(1, 1, 1, TOWN, (12, 6)));
    let (twin, _) = enter(&mut sim, hero(2, 1, 100, ids::MapId::new(5), (12, 6)));
    let answer = command(&mut sim, "monster.spawn", "vnum=1 player=Hero1");
    let id: u32 = answer
        .split_once("\"id\":")
        .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect::<String>())
        .and_then(|digits| digits.parse().ok())
        .unwrap_or_else(|| panic!("{answer}"));
    sim.received(town).unwrap();
    sim.received(twin).unwrap();
    let mut died = Vec::new();
    for _ in 0..100 {
        sim.advance(100).unwrap();
        died = with(&sim.received(town).unwrap(), "die 1 1 ");
        if !died.is_empty() {
            break;
        }
    }
    assert_eq!(died, [format!("die 1 1 3 {id}")]);
    assert!(with(&sim.received(twin).unwrap(), "die ").is_empty());
}

/// Spawns one monster of `vnum` that stands still next to Hero1; its client ID and cell.
fn spawn_still(sim: &mut testkit::sim::Simulator, vnum: u32) -> (u32, (u16, u16)) {
    let answer = command(sim, "monster.spawn", &format!("vnum={vnum} moves=no player=Hero1"));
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

/// Moves Hero1 in town to the first walkable cell of `cells`.
fn teleport_hero(sim: &mut testkit::sim::Simulator, cells: &[(u16, u16)]) {
    let moved = cells.iter().any(|&(x, y)| {
        sim.command(
            crate::support::CH1,
            "player.teleport",
            &format!("x={x} y={y} player=Hero1"),
            testkit::sim::CommandCaller::Operator,
        )
        .unwrap()
        .is_ok()
    });
    assert!(moved, "none of {cells:?} takes the hero");
}

/// A monster whose drawn skill (210: range 5, more MP than it has) cannot be used falls back on its basic attack, whose reach (1
/// cell) is checked too: the hero 3 cells away takes nothing; next to it, the basic attack lands (`su` skill 0).
///
/// Source: reference server, monster fight (an unusable skill is replaced by the basic attack before the range
/// check).
#[test]
fn a_basic_attack_replacing_a_skill_needs_its_own_reach() {
    let mut sim = crate::support::server();
    let (hero, _) = enter(&mut sim, hero(1, 1, 1_000_000, TOWN, (12, 6)));
    let (id, (x, y)) = spawn_still(&mut sim, 32);
    teleport_hero(&mut sim, &[(x + 3, y), (x - 3, y), (x, y + 3), (x, y - 3)]);
    sim.received(hero).unwrap();
    for _ in 0..30 {
        sim.advance(100).unwrap();
        let lines = sim.received(hero).unwrap();
        assert!(
            with(&lines, &format!("su 3 {id} ")).is_empty(),
            "out of reach: {lines:?}"
        );
    }
    teleport_hero(&mut sim, &[(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
    let mut hit = false;
    for _ in 0..30 {
        sim.advance(100).unwrap();
        hit |= !with(&sim.received(hero).unwrap(), &format!("su 3 {id} 1 1 0 ")).is_empty();
    }
    assert!(hit, "in reach, the basic attack lands");
}

/// A monster's skill aimed at a player that hits the enemies in an area (211: area 2) hits its target, then the other
/// players around it, each once.
///
/// Source: reference server, the skill's execution (the targets of "enemies in area": every enemy within its area of
/// the target, the target among them).
#[test]
fn a_monster_area_skill_aimed_at_a_player_hits_it_and_those_around() {
    let mut sim = game();
    let (hero, _) = enter(&mut sim, hero(1, 1, 1_000_000, TOWN, (12, 6)));
    let (id, _) = spawn_still(&mut sim, 33);
    sim.received(hero).unwrap();
    let mut hits = Vec::new();
    for _ in 0..30 {
        sim.advance(100).unwrap();
        hits = with(&sim.received(hero).unwrap(), &format!("su 3 {id} 1 1 211 "));
        if !hits.is_empty() {
            break;
        }
    }
    assert_eq!(hits.len(), 1, "a lone target is hit: {hits:?}");
    assert!(
        [0, 1, 3].contains(&mode(&hits[0])),
        "the target in a single hit's modes: {hits:?}"
    );
    let (second, _) = enter(&mut sim, crate::support::hero(2, 1, 1_000_000, TOWN, (12, 6)));
    sim.received(hero).unwrap();
    sim.received(second).unwrap();
    let mut lines = Vec::new();
    for _ in 0..30 {
        sim.advance(100).unwrap();
        lines = sim.received(hero).unwrap();
        if !with(&lines, &format!("su 3 {id} 1 ")).is_empty() {
            break;
        }
    }
    let skill = with(&lines, &format!("su 3 {id} 1 "));
    let targets: Vec<&str> = skill.iter().filter_map(|line| line.split(' ').nth(4)).collect();
    assert_eq!(skill.len(), 2, "{lines:?}");
    assert!(
        skill.iter().all(|line| line.split(' ').nth(5) == Some("211")),
        "{skill:?}"
    );
    assert!(targets.contains(&"1") && targets.contains(&"2"), "{skill:?}");
}

/// The target window answers only for a player the asker sees: Hero2, an invisible game master, gets no `st`; seen
/// again, it does.
///
/// Source: `docs/spec/world/visibility.md` §4 (an invisible game master is in no one's view).
#[test]
fn the_target_window_hides_an_invisible_game_master() {
    let mut sim = game();
    let (asker, _) = enter(&mut sim, hero(1, 1, 1_000, TOWN, (12, 6)));
    enter(&mut sim, hero(2, 1, 1_000, TOWN, (12, 7)));
    command(&mut sim, "player.invisible", "state=on player=Hero2");
    sim.received(asker).unwrap();
    sim.send(asker, &["ncif 1 2"]).unwrap();
    assert!(with(&sim.received(asker).unwrap(), "st ").is_empty());
    command(&mut sim, "player.invisible", "state=off player=Hero2");
    sim.received(asker).unwrap();
    sim.send(asker, &["ncif 1 2"]).unwrap();
    assert_eq!(with(&sim.received(asker).unwrap(), "st 1 2 ").len(), 1);
}

/// `player.class 1` (`$class 1`): Hero1 becomes a swordsman. Its skills become the swordsman's three class change
/// skills (220, 221 and 235; the passive 204 needs no level of the class and goes), its own quick bar is emptied; it
/// gets `eq`, the effects and the message, `c_mode`, `ski`, `qslot`, `stat` and `lev`, never `c_info`, at full HP of
/// the new sheet; Hero2 beside it sees its new `in` and the effects.
///
/// Source: reference server, the class change (`eq`, effects 8 and 196 around the message, `c_mode`, `in` to the
/// others, effects 6 and 198, the skills and quick list, no `c_info`); the owner's play test 6 (2026-12-06: `c_info`
/// put the view at cell 1×1 and emptied the map).
#[test]
fn a_game_master_changes_a_class() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, 10, 100, TOWN, (12, 6)));
    let (other, _) = enter(&mut sim, hero(2, 10, 100, TOWN, (12, 7)));
    sim.send(one, &["qset 1 0 3 1 0"]).unwrap();
    assert_eq!(player(&sim, 1).progress().quick_of(0).len(), 1);
    let max_before = player(&sim, 1).stats.sheet.vitals().hp_max;
    sim.received(one).unwrap();
    sim.received(other).unwrap();

    let answer = command(&mut sim, "player.class", "class=1 player=Hero1");
    assert_eq!(
        answer,
        "{\"player\":\"Hero1\",\"class\":\"swordsman\",\"code\":1,\"from\":\"adventurer\",\"job\":1}"
    );
    let p = player(&sim, 1);
    assert_eq!(p.appearance.class, Class::Swordsman);
    let skills: Vec<u16> = p.progress().skills().iter().map(|s| s.get()).collect();
    assert_eq!(skills, [220, 221, 235]);
    assert!(p.progress().quick_of(0).is_empty(), "its quick bar is emptied");
    let max = p.stats.sheet.vitals().hp_max;
    assert_ne!(max, max_before, "the sheet is the swordsman's");
    assert_eq!(i64::from(p.hp), i64::from(max), "full HP after the new maxima");

    let lines = sim.received(one).unwrap();
    // No `c_info`: the client takes it for a map entry and resets its map (play test 6).
    assert!(with(&lines, "c_info ").is_empty(), "{lines:?}");
    assert_eq!(
        with(&lines, "msg "),
        ["msg 0 Your class has been changed."],
        "{lines:?}"
    );
    assert_eq!(
        with(&lines, "eff "),
        ["eff 1 1 8", "eff 1 1 196", "eff 1 1 6", "eff 1 1 198"],
        "{lines:?}"
    );
    let at = |prefix: &str| lines.iter().position(|line| line.starts_with(prefix)).unwrap();
    assert!(at("eq ") < at("eff 1 1 8") && at("eff 1 1 196") < at("c_mode ") && at("c_mode ") < at("eff 1 1 6"));
    // The synthetic content has none of the swordsman's skills: `ski` names the base skills alone.
    assert_eq!(with(&lines, "ski "), ["ski 0 220 221"], "{lines:?}");
    assert_eq!(with(&lines, "qslot ").len(), 2, "{lines:?}");
    for prefix in ["stat ", "lev ", "eq ", "c_mode "] {
        assert!(!with(&lines, prefix).is_empty(), "{prefix}: {lines:?}");
    }
    let others = sim.received(other).unwrap();
    assert_eq!(with(&others, "eff 1 1 ").len(), 4, "{others:?}");
    let seen = with(&others, "in 1 Hero1 ");
    assert_eq!(seen.len(), 1, "{seen:?}");
    // `in 1 <name> - <id> <x> <y> <dir> <gm> <gender> <hair> <colour> <class> …`
    assert_eq!(seen[0].split(' ').nth(12), Some("1"), "{seen:?}");
}

/// A change to adventurer by name caps the job level at 20 and resets a hair style above 1; an unknown class is a
/// usage error.
///
/// Source: reference server, the class change (the adventurer's job level and hair style).
#[test]
fn a_change_to_adventurer_caps_the_job_level_and_hair() {
    let mut sim = game();
    let mut record = hero(1, 30, 100, TOWN, (12, 6));
    record.class = Class::Mage;
    record.job_level = 35;
    record.hair_style = HairStyle::new(4);
    let (session, _) = enter(&mut sim, record);
    let answer = command(&mut sim, "player.class", "class=adventurer player=Hero1");
    assert_eq!(
        answer,
        "{\"player\":\"Hero1\",\"class\":\"adventurer\",\"code\":0,\"from\":\"mage\",\"job\":20}"
    );
    let p = player(&sim, 1);
    assert_eq!((p.levels.job, p.appearance.hair_style), (20, HairStyle::new(0)));
    let skills: Vec<u16> = p.progress().skills().iter().map(|s| s.get()).collect();
    assert_eq!(skills, [200, 201, 209]);
    let refused = sim
        .command(
            CH1,
            "player.class",
            "class=7 player=Hero1",
            testkit::sim::CommandCaller::Operator,
        )
        .unwrap();
    assert!(refused.is_err(), "{refused:?}");
    // The final save writes the class and hair style.
    sim.disconnect(session).unwrap();
    let stored = sim.store_mut().get(ids::CharacterId::new(1)).unwrap();
    assert_eq!(
        (stored.class, stored.hair_style, stored.job_level),
        (Class::Adventurer, HairStyle::new(0), 20)
    );
}

/// Skill 214, a debuff around its caster within 8 cells (a taunt's shape), deals no damage: `su` of the caster on
/// itself (mode -2), then `su` without damage on each enemy (mode 5) with card 1, card 4 on the caster; monster 3,
/// 5 cells away, is drawn to 1 cell of the hero (`guri 3`, the push smoke) and takes the hero as a target (`eff 3 3
/// 5000`).
///
/// Source: reference server, the debuff path (no damage; `su` -2 on the caster of a skill aimed at its user, 5 on
/// each target; the BCards on each target) and the "draws enemies" effect (40.2: the cell 1 from the caster on the
/// line, `guri 3`, the push smoke 212, the puller among the monster's targets with its "targeted" effect); owner's
/// play test 6 (2026-12-06: the taunt dealt damage and drew no one).
#[test]
fn a_taunt_draws_the_enemies_around_without_damage() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    command(&mut sim, "skill.learn", "skill=214 player=Hero1");
    sim.received(hero).unwrap();
    let full = monster_of(&sim, 3).1.hp;
    sim.send(hero, &["u_s 10 1 1"]).unwrap();
    sim.advance(200).unwrap();
    let lines = sim.received(hero).unwrap();
    let shown = with(&lines, "su 1 1 ");
    assert!(
        shown.first().is_some_and(|line| line.starts_with("su 1 1 1 1 214 ")),
        "{lines:?}"
    );
    assert_eq!(mode(&shown[0]), -2, "{shown:?}");
    assert!(
        shown.iter().all(|line| line.split(' ').nth(13) == Some("0")),
        "no damage: {shown:?}"
    );
    let on_three: Vec<_> = shown
        .iter()
        .filter(|line| line.starts_with("su 1 1 3 3 214 "))
        .collect();
    assert_eq!(on_three.len(), 1, "{shown:?}");
    assert_eq!(mode(on_three[0]), 5, "{shown:?}");
    assert_eq!(with(&lines, "guri 3 3 3 "), ["guri 3 3 3 14 7 3 8 2 -1 0"], "{lines:?}");
    assert_eq!(with(&lines, "eff 3 3 "), ["eff 3 3 5000", "eff 3 3 212"], "{lines:?}");
    let (key, m) = monster_of(&sim, 3);
    assert_eq!((m.cell().x, m.cell().y), (14, 7));
    assert_eq!(m.hp, full, "no damage");
    let world = sim.shard(0).expect("one shard").world();
    let cards: Vec<u16> = world
        .effects(game_api::Entity::Monster(key))
        .expect("its buffs")
        .buffs()
        .iter()
        .map(|buff| buff.card.get())
        .collect();
    assert_eq!(cards, [1], "card 1 on the target");
    assert!(
        world
            .attackers(key)
            .iter()
            .any(|a| matches!(a.entity, game_api::Entity::Player(_))),
        "the hero is its target"
    );
    assert_eq!(
        with(&lines, "bf 1 1 0.4."),
        ["bf 1 1 0.4.50 1"],
        "card 4 on the caster: {lines:?}"
    );
}

/// The monster of a client ID on the field.
fn monster_of(sim: &testkit::sim::Simulator, id: u32) -> (game_api::MonsterKey, game_api::Monster) {
    let world = sim.shard(0).expect("one shard").world();
    world
        .instances()
        .flat_map(|(instance, _)| world.monsters(instance))
        .find(|(_, m)| m.client_id().get() == id)
        .map(|(key, m)| (key, *m))
        .expect("the monster")
}

/// Council P7B U9: the dragon blessing's extra hit. With card 28 (BCard 54.3: 100 %, 50 %), a skill's hit (cast ID 1)
/// on monster 30 takes another half of its damage through the damage path and gives the attacker the blessing's
/// breath (card 29, `[blessing] card` `breath`); a basic attack (cast ID 0) gives neither.
///
/// Source: reference server, the dragon blessing's hit after a processed hit.
#[test]
fn the_dragon_blessing_hits_again_and_gives_its_breath() {
    let mut sim = game();
    let hero = fighter(&mut sim);
    command(&mut sim, "buff.apply", "card=28 player=Hero1");
    let (id, _) = spawn_still(&mut sim, 30);
    let full = monster_of(&sim, id).1.hp;
    sim.received(hero).unwrap();
    sim.send(hero, &[&format!("u_s 1 3 {id}")]).unwrap();
    let lines = sim.received(hero).unwrap();
    let hit = with(&lines, &format!("su 1 1 3 {id} 201 "));
    assert_eq!(hit.len(), 1, "{lines:?}");
    let damage: u32 = hit[0].split(' ').nth(13).unwrap().parse().unwrap();
    assert!(damage > 0, "{hit:?}");
    let (_, m) = monster_of(&sim, id);
    assert_eq!(m.hp, full - damage - damage / 2, "the hit and the dragon's half of it");
    let world = sim.shard(0).expect("one shard").world();
    let key = world.player_by_character(ids::CharacterId::new(1)).expect("Hero1");
    let cards: Vec<u16> = world
        .effects(game_api::Entity::Player(key))
        .expect("its buffs")
        .buffs()
        .iter()
        .map(|buff| buff.card.get())
        .collect();
    assert!(cards.contains(&29), "the breath: {cards:?}");

    // A basic attack on another monster: no extra hit.
    let (other, _) = spawn_still(&mut sim, 30);
    let full = monster_of(&sim, other).1.hp;
    sim.received(hero).unwrap();
    sim.advance(2_000).unwrap();
    sim.received(hero).unwrap();
    sim.send(hero, &[&format!("u_s 0 3 {other}")]).unwrap();
    let lines = sim.received(hero).unwrap();
    let hit = with(&lines, &format!("su 1 1 3 {other} 200 "));
    assert_eq!(hit.len(), 1, "{lines:?}");
    let damage: u32 = hit[0].split(' ').nth(13).unwrap().parse().unwrap();
    assert_eq!(monster_of(&sim, other).1.hp, full - damage, "no extra hit");
}
