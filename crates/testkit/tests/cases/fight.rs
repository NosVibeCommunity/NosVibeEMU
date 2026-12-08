//! The fight swarm's pure parts (`testkit::fight`, `docs/spec/toolkit/swarm.md`).

use std::collections::BTreeSet;
use std::time::Duration;
use testkit::fight::{
    Aim, Draws, FightSkill, Place, Rotation, Seen, SkillUse, WalkPacer, around, config_value, draw_buffs,
    listening_inodes, machine_ticks, nearest_walkable, octile, parse_places, read_line, rotation_of, ski_skills,
    source_ip, stat_ticks, status_resident, stroll_cell, target_of, walk_ms,
};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

#[test]
fn a_skill_reads_with_and_without_its_cast_time() {
    assert_eq!(
        FightSkill::parse("202:2:100:4"),
        Ok(FightSkill {
            vnum: 202,
            cast: 2,
            cooldown: 100,
            cast_time: 4,
            on_self: false,
        })
    );
    assert_eq!(FightSkill::parse("200:0:5").map(|s| s.cast_time), Ok(0));
    assert!(FightSkill::parse("200:0").is_err());
    assert!(FightSkill::parse("200:x:5").is_err());
    assert!(FightSkill::parse("200:70000:5").is_err());
}

#[test]
fn a_skill_waits_its_cast_and_cooldown_and_a_tick() {
    let skill = FightSkill::parse("202:2:100:4").unwrap();
    // 0.4 s cast + 10 s cooldown + 150 ms margin.
    assert_eq!(skill.period(), ms(10_550));
    // No other use until the cast lands.
    assert_eq!(skill.busy(), ms(500));
}

#[test]
fn the_rotation_prefers_ready_skills_and_falls_back_to_the_basic_attack() {
    let basic = FightSkill::parse("200:0:6:2").unwrap();
    let strong = FightSkill::parse("202:2:100:4").unwrap();
    let mut rotation = Rotation::new(vec![basic, strong], Duration::ZERO);
    // The skill first.
    assert_eq!(rotation.next(Duration::ZERO), Some(strong));
    // Casting: nothing until it lands.
    assert_eq!(rotation.next(ms(499)), None);
    // Then the basic attack, while the skill cools down.
    assert_eq!(rotation.next(ms(500)), Some(basic));
    assert_eq!(rotation.next(ms(800)), None);
    assert_eq!(rotation.wake(), ms(500 + 950));
    assert_eq!(rotation.next(ms(1450)), Some(basic));
    // The server's `sr` makes the skill ready before its own clock says so.
    rotation.reset(2, ms(2000));
    assert_eq!(rotation.next(ms(2000)), Some(strong));
}

#[test]
fn an_empty_rotation_does_nothing() {
    let mut rotation = Rotation::new(Vec::new(), Duration::ZERO);
    assert_eq!(rotation.next(ms(1000)), None);
}

#[test]
fn server_lines_are_read() {
    assert_eq!(read_line("die 3 2071 1 5"), Seen::Died((3, 2071)));
    assert_eq!(read_line("revive 1 5 0"), Seen::Revived((1, 5)));
    assert_eq!(
        read_line("su 1 5 3 2071 200 6 10 4007 0 0 1 87 1234 0 0"),
        Seen::Hit {
            caster: (1, 5),
            target: (3, 2071),
            hp_percent: 87,
            damage: 1234
        }
    );
    assert_eq!(
        read_line("mv 3 2071 14 9 8"),
        Seen::At {
            entity: (3, 2071),
            x: 14,
            y: 9
        }
    );
    assert_eq!(
        read_line("tp 1 5 12 6 0"),
        Seen::At {
            entity: (1, 5),
            x: 12,
            y: 6
        }
    );
    assert_eq!(read_line("sr 2"), Seen::Ready(2));
    assert_eq!(read_line("cancel 0 0 1"), Seen::Refused);
    // A skill of `-1` (none) does not break the reading.
    assert_eq!(
        read_line("su 3 7 1 5 -1 0 0 0 0 0 1 50 10 0 0"),
        Seen::Hit {
            caster: (3, 7),
            target: (1, 5),
            hp_percent: 50,
            damage: 10
        }
    );
    assert_eq!(read_line("su 1 5"), Seen::Other);
    assert_eq!(read_line("cond 1 5 0 0 11"), Seen::Other);
    assert_eq!(read_line(""), Seen::Other);
}

#[test]
fn octile_distance_matches_the_range_check() {
    assert_eq!(octile((0, 0), (0, 0)), 0);
    assert_eq!(octile((0, 0), (5, 0)), 5);
    assert_eq!(octile((0, 0), (3, 3)), 4);
    assert_eq!(octile((10, 10), (7, 14)), 5);
}

#[test]
fn bots_stand_around_the_target_never_on_it() {
    let mut cells = BTreeSet::new();
    for n in 0..8 {
        let cell = around(10, 10, n, 1);
        assert_ne!(cell, (10, 10));
        assert!(cell.0.abs_diff(10) <= 1 && cell.1.abs_diff(10) <= 1);
        cells.insert(cell);
    }
    // The first eight bots take the eight cells around it.
    assert_eq!(cells.len(), 8);
    assert_eq!(around(10, 10, 8, 1), around(10, 10, 0, 1));
    // At the map's edge the cells stay on the map.
    assert_eq!(around(0, 0, 0, 2), (0, 0));
}

#[test]
fn every_bot_has_its_own_loopback_address() {
    let addresses: BTreeSet<_> = (0..100_000).map(source_ip).collect();
    assert_eq!(addresses.len(), 100_000);
    assert!(addresses.iter().all(std::net::IpAddr::is_loopback));
    assert_eq!(source_ip(0).to_string(), "127.1.0.1");
    assert_eq!(source_ip(250).to_string(), "127.1.1.1");
}

#[test]
fn configuration_values_are_read_by_section() {
    let text = "[server]\nname = \"x\"\n[control]\n# token = \"commented\"\nmcp_bind = \"127.0.0.1:4010\"\n\
                token = \"abc def\" # a comment\n[database]\nmax_connections = 8\nurl = postgres:///db # bare\n";
    assert_eq!(config_value(text, "control", "token").as_deref(), Some("abc def"));
    assert_eq!(
        config_value(text, "control", "mcp_bind").as_deref(),
        Some("127.0.0.1:4010")
    );
    assert_eq!(config_value(text, "database", "url").as_deref(), Some("postgres:///db"));
    assert_eq!(config_value(text, "server", "token"), None);
    assert_eq!(config_value(text, "control", "url"), None);
}

#[test]
fn proc_figures_are_read() {
    // The command name may hold spaces and parentheses; user time 1500, system time 250.
    let stat = "4242 (server (main) x) S 1 2 3 4 5 6 7 8 9 10 1500 250 0 0 20 0 9 0 100 1000 200";
    assert_eq!(stat_ticks(stat), Some(1750));
    assert_eq!(stat_ticks("no parentheses"), None);
    let status = "Name:\tserver\nVmPeak:\t  9000 kB\nVmRSS:\t   54000 kB\nThreads:\t9\n";
    assert_eq!(status_resident(status), Some(54_000 * 1024));
    let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
               0: 00000000:0FA0 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 777 1\n\
               1: 0100007F:0FA0 0100007F:9C40 01 00000000:00000000 00:00000000 00000000  1000        0 888 1\n\
               2: 0100007F:0FA1 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 999 1\n";
    // Port 4000 (0FA0): the listening socket only, not the established one.
    assert_eq!(listening_inodes(tcp, 4000), vec![777]);
    assert_eq!(listening_inodes(tcp, 4001), vec![999]);
    assert!(listening_inodes(tcp, 4002).is_empty());
}

// The boss benchmark's pure parts (`docs/spec/toolkit/swarm.md` §5).

#[test]
fn target_places_read_from_a_flag_or_a_file() {
    let places = parse_places("1:35,62;1:46,56; 1:48,99 ;").unwrap();
    assert_eq!(
        places,
        vec![
            Place { map: 1, x: 35, y: 62 },
            Place { map: 1, x: 46, y: 56 },
            Place { map: 1, x: 48, y: 99 },
        ]
    );
    let file = "# the bosses\n1:79,114\n\n2:60,149 # a comment\n1:95,141;1:71,66\n";
    assert_eq!(parse_places(file).unwrap().len(), 4);
    assert_eq!(parse_places(file).unwrap()[1], Place { map: 2, x: 60, y: 149 });
    assert!(parse_places("").is_err());
    assert!(parse_places("# nothing").is_err());
    assert!(parse_places("1:35").is_err());
    assert!(parse_places("35,62").is_err());
    assert!(parse_places("1:35,x").is_err());
    assert!(parse_places("1:70000,1").is_err());
}

#[test]
fn waves_fill_the_bosses_one_each_then_round_robin() {
    // Waves of 50 over 9 bosses: wave 1 on boss 0, wave 9 on boss 8, wave 10 on boss 0 again.
    assert_eq!(target_of(0, 50, 9), 0);
    assert_eq!(target_of(49, 50, 9), 0);
    assert_eq!(target_of(50, 50, 9), 1);
    assert_eq!(target_of(8 * 50 + 49, 50, 9), 8);
    assert_eq!(target_of(9 * 50, 50, 9), 0);
    assert_eq!(target_of(10 * 50 + 3, 50, 9), 1);
    // A wave of 10 bots on 2 bosses (the smoke run): all on the first.
    assert!((0..10).all(|n| target_of(n, 10, 2) == 0));
    // Degenerate inputs do not divide by zero.
    assert_eq!(target_of(5, 0, 3), 2);
    assert_eq!(target_of(5, 10, 0), 0);
}

#[test]
fn draws_are_the_same_for_a_seed_and_differ_by_bot() {
    let first: Vec<u64> = (0..5)
        .map({
            let mut d = Draws::for_bot(7, 3);
            move |_| d.next_u64()
        })
        .collect();
    let again: Vec<u64> = (0..5)
        .map({
            let mut d = Draws::for_bot(7, 3);
            move |_| d.next_u64()
        })
        .collect();
    assert_eq!(first, again);
    assert_ne!(Draws::for_bot(7, 4).next_u64(), first[0]);
    assert_ne!(Draws::for_bot(8, 3).next_u64(), first[0]);
    let mut d = Draws::new(1);
    for _ in 0..1000 {
        assert!(d.below(6) < 6);
        let v = d.between(3, 5);
        assert!((3..=5).contains(&v));
    }
    assert_eq!(d.below(0), 0);
    assert_eq!(d.pick::<u8>(&[]), None);
}

#[test]
fn buff_draws_take_one_to_all_distinct_cards() {
    let pool = [72, 138, 139, 155, 153, 67, 91, 89, 134, 157];
    let mut sizes = BTreeSet::new();
    for bot in 0..400 {
        let mut draws = Draws::for_bot(1, bot);
        let drawn = draw_buffs(&mut draws, &pool);
        assert!((1..=pool.len()).contains(&drawn.len()));
        let distinct: BTreeSet<u32> = drawn.iter().copied().collect();
        assert_eq!(distinct.len(), drawn.len(), "no card twice: {drawn:?}");
        assert!(drawn.iter().all(|card| pool.contains(card)));
        sizes.insert(drawn.len());
    }
    // Over 400 bots every count from 1 to all appears.
    assert_eq!(sizes.len(), pool.len());
    assert!(draw_buffs(&mut Draws::new(1), &[]).is_empty());
    assert_eq!(draw_buffs(&mut Draws::new(1), &[72]), vec![72]);
}

#[test]
fn the_skill_list_reads_without_its_tattoos() {
    assert_eq!(
        ski_skills("ski 0 1056 1056 1110|9 1056 1057 1058 1062 220 221"),
        vec![1056, 1057, 1058, 1062, 220, 221]
    );
    assert_eq!(ski_skills("ski 0 220 221"), vec![220, 221]);
}

#[test]
fn the_rotation_starts_with_the_basic_attack_and_skips_what_cannot_be_aimed() {
    let lookup = |vnum: u32| -> Option<SkillUse> {
        let (cast, aim) = match vnum {
            1056 => (0, Aim::Target),
            1057 => (1, Aim::Target),
            1062 => (6, Aim::Caster),
            1063 => (7, Aim::No),
            // A second skill of cast 1: the first by number is kept.
            1099 => (1, Aim::Target),
            _ => return None,
        };
        Some(SkillUse {
            cast,
            cooldown: 60,
            cast_time: 2,
            aim,
        })
    };
    let rotation = rotation_of(&[1062, 1099, 1057, 1063, 1056, 5000], lookup);
    let casts: Vec<(u16, u32, bool)> = rotation.iter().map(|s| (s.cast, s.vnum, s.on_self)).collect();
    assert_eq!(casts, vec![(0, 1056, false), (1, 1057, false), (6, 1062, true)]);
    // No basic attack: no rotation.
    assert!(rotation_of(&[1057, 1062], lookup).is_empty());
}

#[test]
fn strolls_stay_around_the_boss_within_a_step_on_walkable_cells() {
    let boss = (50, 50);
    let mut draws = Draws::new(9);
    let mut from = (51, 50);
    for _ in 0..500 {
        let cell = stroll_cell(&mut draws, boss, from, 2, 3, |x, _| x != 48).expect("a cell");
        assert_ne!(cell, boss);
        assert_ne!(cell, from);
        assert!(cell.0.abs_diff(50) <= 2 && cell.1.abs_diff(50) <= 2, "{cell:?}");
        assert!(octile(from, cell) <= 3);
        assert_ne!(cell.0, 48, "not walkable");
        from = cell;
    }
    // Nothing walkable: none.
    assert_eq!(stroll_cell(&mut draws, boss, from, 2, 3, |_, _| false), None);
    // At the map's edge no cell wraps below 0.
    let edge = stroll_cell(&mut Draws::new(2), (0, 0), (1, 1), 2, 3, |_, _| true);
    assert!(edge.is_none_or(|(x, y)| x <= 2 && y <= 2));
}

#[test]
fn walks_are_paced_past_their_end_so_the_budget_never_refuses() {
    // 2 cells straight at speed 14 (2500 ms a cell at speed 1): ⌊2 × 2500 / 14⌋ = 357 ms, the server's measure.
    assert_eq!(walk_ms((10, 10), (12, 10), 14, 2500), 357);
    assert_eq!(walk_ms((10, 10), (10, 10), 14, 2500), 0);
    let mut pacer = WalkPacer::default();
    assert!(pacer.ready(ms(0)));
    pacer.walked(ms(1_000), 357, ms(2_000));
    assert!(!pacer.ready(ms(3_356)));
    assert!(pacer.ready(ms(3_357)));
    // Against the server's budget (`rules::position::WalkBudget`): a walk that starts after the last one ended owes
    // nothing from before, so a long run of paced walks stays at one walk's charge.
    let budget = rules::position::WalkBudget::new(
        rules::position::WalkTolerance::new(
            content::WalkRules {
                base_distance: 5,
                distance_per_10_speed: 4,
                vehicle_margin: 3,
                cell_ms_at_speed_1: 2500,
            },
            14,
            false,
        ),
        14,
        2500,
    );
    let (mut now, mut owed, mut pacer) = (0u64, 0u64, WalkPacer::default());
    let mut draws = Draws::new(3);
    for _ in 0..1000 {
        while !pacer.ready(ms(now)) {
            now += 10;
        }
        let walk = walk_ms((0, 0), (3, 3), 14, 2500);
        owed = budget.charge(now, owed, walk).expect("a paced walk is never refused");
        pacer.walked(ms(now), walk, ms(draws.between(0, 50)));
    }
}

#[test]
fn the_machine_busy_time_leaves_out_idle_and_iowait() {
    let stat = "cpu  100 5 50 800 40 3 2 0 0 0\ncpu0 50 2 25 400 20 1 1 0 0 0\nintr 1\n";
    // Busy: user + nice + system + irq + softirq + steal; total adds idle and iowait.
    assert_eq!(machine_ticks(stat), Some((160, 1000)));
    assert_eq!(machine_ticks("intr 1\n"), None);
}

#[test]
fn an_unwalkable_place_moves_to_the_nearest_walkable_cell() {
    // (95, 122) of the owner's list is not walkable on map 1: the boss stands on the nearest cell that is.
    assert_eq!(nearest_walkable(10, 10, 5, |_, _| true), Some((10, 10)));
    assert_eq!(nearest_walkable(10, 10, 5, |x, y| (x, y) == (12, 9)), Some((12, 9)));
    // The first ring that holds one wins over a farther cell found first in row order.
    assert_eq!(
        nearest_walkable(10, 10, 5, |x, y| (x, y) == (7, 7) || (x, y) == (11, 11)),
        Some((11, 11))
    );
    assert_eq!(nearest_walkable(10, 10, 2, |x, _| x > 20), None);
    // At the map's corner the rings stop at 0.
    assert_eq!(nearest_walkable(0, 0, 3, |x, y| x == 2 && y == 0), Some((2, 0)));
}
