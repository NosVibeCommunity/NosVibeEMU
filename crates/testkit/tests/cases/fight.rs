//! The fight swarm's pure parts (`testkit::fight`, `docs/spec/toolkit/swarm.md`).

use std::collections::BTreeSet;
use std::time::Duration;
use testkit::fight::{
    FightSkill, Rotation, Seen, around, config_value, listening_inodes, octile, read_line, source_ip, stat_ticks,
    status_resident,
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
            cast_time: 4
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
