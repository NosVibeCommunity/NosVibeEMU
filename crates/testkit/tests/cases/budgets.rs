//! The budgets measured on every pull request (`docs/spec/toolkit/budgets.md`): allocations on the hot paths, the
//! size estimators in the simulator, maps idling out. Each checks its number against `xtask/budgets.json` and reports
//! it to `xtask mem --sim`. The test binary installs the counting allocator (`tests/main.rs`).

use content::{CellFlags, CellPos, Content};
use game_api::CharacterStats;
use ids::Class;
use ids::{AccountId, ChannelId, CharacterId, MapId};
use rules::stats::{Holder, StatSheet};
use std::sync::Arc;
use testkit::budgets::{
    BENCH_MV, StepBench, WALK_BACK, WALK_EAST, WALK_TOO_FAR, WEAR_SWAP, bench_character, check, report,
};
use testkit::harness::synthetic_content;
use testkit::sim::{Login, Region, Role, SimConfig, Simulator};

const TOWN: MapId = MapId::new(1);
const SQUARE: CellPos = CellPos::new(12, 6);

/// Allocations of the calling thread while `run` runs.
fn allocations(run: impl FnOnce()) -> u64 {
    assert!(
        telemetry::installed(),
        "the test binary installs the counting allocator"
    );
    let before = telemetry::thread_counters();
    run();
    telemetry::thread_counters().since(before).allocations
}

/// `run` `rounds` times after `warm` rounds unmeasured; allocations per round.
fn per_round(warm: u32, rounds: u32, mut run: impl FnMut(u32)) -> f64 {
    for n in 0..warm {
        run(n);
    }
    let total = allocations(|| {
        for n in 0..rounds {
            run(warm + n);
        }
    });
    total as f64 / f64::from(rounds)
}

/// An inbound packet no system handles: the queue, the header lookup, the counters.
#[test]
fn an_inbound_packet_allocates_nothing_after_warm_up() {
    let mut bench = StepBench::new(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    let per_packet = per_round(100, 1000, |n| {
        let line = if n % 2 == 0 {
            "bench_unknown 13 6"
        } else {
            "bench_unknown 12 6"
        };
        bench.send(1, &[line]);
    });
    assert_eq!(
        bench.shard().stats().unknown_packets,
        1100,
        "{:?}",
        bench.shard().stats()
    );
    check("inbound_packet_allocations", per_packet).unwrap();
}

/// Movement's `walk` (`docs/spec/world/movement.md` §6): ten players walk one cell and back, each accepted walk
/// answered with `cond` and shown to the nine others as `mv`; one walk in fifty is too far, answered with `cond` and
/// `tp` to the map. Plan §11: no allocation per `walk` or `mv` once warm.
#[test]
fn a_walk_allocates_nothing_after_warm_up() {
    let mut bench = StepBench::new(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    let per_walk = per_round(100, 1000, |n| {
        let session = 1 + u64::from(n % 10);
        let line = match (n % 50, n % 20) {
            (49, _) => WALK_TOO_FAR,
            (_, 0..10) => WALK_EAST,
            _ => WALK_BACK,
        };
        bench.send(session, &[line]);
    });
    let stats = bench.shard().stats();
    assert_eq!((stats.packets, stats.refused_packets), (1100, 0), "{stats:?}");
    let world = bench.shard().world();
    let walked = world.players().filter(|(_, player)| player.last_walk.is_some()).count();
    assert_eq!(walked, 10, "every player's walks were accepted");
    check("walk_allocations", per_walk).unwrap();
}

/// A walk-shaped packet handled, the player moved and `mv` broadcast to the nine others of its map: the engine's
/// parse, dispatch, encode-once and per-session append (with the bench system; movement's own `walk` joins with batch B).
#[test]
fn a_move_broadcast_allocates_nothing_after_warm_up() {
    let mut bench = StepBench::new(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    let a = format!("{BENCH_MV} 13 6 1 11");
    let b = format!("{BENCH_MV} 12 6 1 11");
    let per_broadcast = per_round(100, 1000, |n| {
        let session = 1 + u64::from(n % 10);
        bench.send(session, &[if n % 20 < 10 { &a } else { &b }]);
    });
    assert!(bench.shard().stats().packets >= 1100, "{:?}", bench.shard().stats());
    assert_eq!(bench.shard().stats().refused_packets, 0);
    check("mv_broadcast_allocations", per_broadcast).unwrap();
}

/// A player entity and a crowded map instance, estimated by `heap_bytes()` (plan §11: ≤ 1 KB, ≤ 16 KB).
#[test]
fn a_player_and_a_crowded_map_fit_their_budgets() {
    let bench = StepBench::new(synthetic_content(), 100, TOWN, SQUARE).unwrap();
    let world = bench.shard().world();
    assert_eq!(world.player_count(), 100);
    let player = world
        .players()
        .filter_map(|(key, _)| world.player_bytes(key))
        .max()
        .unwrap();
    let (instance, _) = world.instances().next().unwrap();
    let instance = world.instance_bytes(instance).unwrap();
    check("player_entity_bytes", player as f64).unwrap();
    check("map_instance_bytes", instance as f64).unwrap();
}

/// A map nobody visits costs nothing in the world: its grid is the content's, shared.
#[test]
fn cold_maps_cost_nothing() {
    let content = synthetic_content();
    let bench = StepBench::new(Arc::clone(&content), 0, TOWN, SQUARE).unwrap();
    assert!(content.maps().len() > 1);
    let cold = bench.shard().world().heap_bytes();
    check("cold_map_bytes", cold as f64).unwrap();
}

/// A version kept beside the current one after one portal changed costs only what it does not share with it
/// (`docs/spec/toolkit/budgets.md` §8, decision D53): the portals' file, its document, the portals' table and the index
/// of portals by map; every map, grid and the world settings are shared.
#[test]
fn a_retained_version_shares_all_but_what_changed() {
    let first = synthetic_content();
    let portals = std::str::from_utf8(first.source().file("portals/portals.toml").unwrap()).unwrap();
    let edited = portals.replacen("type = -1", "type = -1\ndisabled = true", 1);
    let mut changes = content::ChangeSet::new();
    changes.write("portals/portals.toml", edited.into_bytes());
    let next = content::prepare(&first, changes).unwrap().into_content();
    assert_eq!(
        next.portals().len(),
        first.portals().len(),
        "one portal changed, none added"
    );
    let unshared = first.unshared_bytes(&next);
    assert!(
        unshared > 0 && unshared + first.grid_bytes() <= first.heap_bytes(),
        "{unshared} of {}: the grids are shared",
        first.heap_bytes()
    );
    report("content_version_heap_bytes", first.heap_bytes() as f64);
    check("content_version_unshared_bytes", unshared as f64).unwrap();
}

/// A version kept beside the current one after one item changed costs one chunk (D58, D71): the items file of that
/// item, its chunk (its definitions' nested lists counted) and the item table's chunk list; every other chunk, table
/// and grid is shared (`docs/spec/toolkit/budgets.md` §8).
#[test]
fn a_retained_version_after_an_item_change_costs_one_chunk() {
    let first = synthetic_content();
    let items = std::str::from_utf8(first.source().file("items/00.toml").unwrap()).unwrap();
    let edited = items.replacen("price = 55", "price = 56", 1);
    assert_ne!(edited, items, "the sword's price is in items/00.toml");
    let mut changes = content::ChangeSet::new();
    changes.write("items/00.toml", edited.into_bytes());
    let next = content::prepare(&first, changes).unwrap().into_content();
    assert!(
        next.items().shares_chunk(first.items(), 1),
        "the other items file is shared"
    );
    let unshared = first.unshared_bytes(&next);
    assert!(
        unshared > 0 && unshared + first.grid_bytes() <= first.heap_bytes(),
        "{unshared} of {}",
        first.heap_bytes()
    );
    check("content_version_unshared_bytes_item", unshared as f64).unwrap();
}

/// The first walkable cell of a map, row by row.
fn walkable_cell(content: &Content, map: MapId) -> CellPos {
    let grid = content.view::<runtime::HostReads>().grid(map).unwrap();
    let index = grid
        .cells()
        .iter()
        .position(|&cell| CellFlags::new(cell).is_walkable())
        .unwrap();
    let width = usize::from(grid.width());
    CellPos::new(
        u16::try_from(index % width).unwrap(),
        u16::try_from(index / width).unwrap(),
    )
}

/// Players warm every map of five channels (20 instances on the synthetic content), leave, and the virtual clock
/// passes the idle time: the world is back to the bytes of the same cycle before (plan: "maps idle out").
#[test]
fn maps_idle_out_back_to_the_baseline() {
    let content = synthetic_content();
    let channels: Vec<ChannelId> = (1..=5).map(ChannelId::new).collect();
    let config = SimConfig {
        channels: channels.clone(),
        ..SimConfig::default()
    };
    let mut sim = Simulator::with_game(Arc::clone(&content), config).unwrap();
    let maps: Vec<MapId> = content.maps().iter().map(|map| map.id()).collect();
    let mut places = Vec::new();
    for &channel in &channels {
        for &map in &maps {
            places.push((channel, map));
        }
    }
    for (n, &(_, map)) in places.iter().enumerate() {
        let n = n as u64 + 1;
        sim.store_mut()
            .insert(bench_character(n, map, walkable_cell(&content, map)));
    }
    let idle = u64::from(content.world().map_idle_seconds()) * 1000;
    let cycle = |sim: &mut Simulator| -> usize {
        let mut sessions = Vec::new();
        for (n, &(channel, _)) in places.iter().enumerate() {
            let n = n as u64 + 1;
            sessions.push(
                sim.enter(Login {
                    account: AccountId::new(n),
                    role: Role::Player,
                    character: CharacterId::new(n),
                    channel,
                    region: Region::English,
                })
                .unwrap(),
            );
        }
        let warm = sim.shard(0).unwrap().world().instance_count();
        assert_eq!(warm, places.len(), "every map of every channel warm");
        for session in sessions {
            sim.disconnect(session).unwrap();
        }
        sim.advance(idle + 1_000).unwrap();
        assert_eq!(
            sim.shard(0).unwrap().world().instance_count(),
            0,
            "every instance wound down"
        );
        sim.shard(0).unwrap().world().heap_bytes()
    };
    let first = cycle(&mut sim);
    let second = cycle(&mut sim);
    report("idle_out_instances", places.len() as f64);
    check("idle_out_residue_bytes", second.saturating_sub(first) as f64).unwrap();
}

/// The time of one walk-shaped packet through the shard (parse, dispatch, `mv` to nine others, flush), in a release
/// build: the stand-in for plan §11's "client packet, parse and dispatch ≤ 2 µs" until instruction counts run (they need
/// valgrind on the runner). Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_packet_dispatch() {
    let mut bench = StepBench::new(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    let a = format!("{BENCH_MV} 13 6 1 11");
    let b = format!("{BENCH_MV} 12 6 1 11");
    for n in 0..10_000u64 {
        bench.send(1 + n % 10, &[if n % 2 == 0 { &a } else { &b }]);
    }
    let rounds = 200_000u64;
    let started = std::time::Instant::now();
    for n in 0..rounds {
        bench.send(1 + n % 10, &[if n % 2 == 0 { &a } else { &b }]);
    }
    let per_packet = started.elapsed().as_nanos() as f64 / rounds as f64;
    check("packet_dispatch_ns", per_packet.round()).unwrap();
}

/// The time of one `walk` through the shard with the movement system (its checks, `cond` to the walker, `mv` to the
/// nine others, the flush), optimised: plan §11's "client packet, parse and dispatch ≤ 2 µs" on the real walk path.
/// Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_walk_dispatch() {
    let mut bench = StepBench::new(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    let line = |n: u64| {
        if (n / 10).is_multiple_of(2) {
            WALK_EAST
        } else {
            WALK_BACK
        }
    };
    for n in 0..10_000u64 {
        bench.send(1 + n % 10, &[line(n)]);
    }
    let rounds = 200_000u64;
    let started = std::time::Instant::now();
    for n in 0..rounds {
        bench.send(1 + n % 10, &[line(n)]);
    }
    let per_walk = started.elapsed().as_nanos() as f64 / rounds as f64;
    assert_eq!(bench.shard().stats().refused_packets, 0);
    check("walk_dispatch_ns", per_walk.round()).unwrap();
}

/// The players' sheet, rebuilt (plan D62, D71): once its buffers have grown to the gear, a rebuild of a full set
/// allocates nothing (`stat_recompute_allocations`); the sheet on a player, inline and on the heap with that gear
/// (`stat_sheet_bytes`: measured apart from `player_entity_bytes`, `docs/spec/stats/api.md` §1).
#[test]
fn a_stat_recompute_allocates_nothing_once_warm() {
    let content = synthetic_content();
    let inventory = super::sheet::synthetic_gear();
    let holder = Holder {
        class: Class::Swordsman,
        level: 50,
    };
    let mut stats = CharacterStats::default();
    stats.sheet.rebuild(holder, &inventory, &*content);
    let per_rebuild = per_round(10, 1000, |_| stats.sheet.rebuild(holder, &inventory, &*content));
    check("stat_recompute_allocations", per_rebuild).unwrap();
    let bytes = size_of::<CharacterStats>() + stats.heap_bytes();
    check("stat_sheet_bytes", bytes as f64).unwrap();
}

/// One `wear` with a swap (D71): the equip rules, the move, the item events, the `Equipped` event, the sheet's rebuild
/// and the packets (`ivn`, `equip`, `eq` to the map, `sc`). Ten geared players swap their main weapon with the spare
/// in their pocket, the worn one carrying a shell line and a rune: each wear changes the window. No allocation once
/// warm (`equip_allocations`).
#[test]
fn an_equip_swap_allocates_nothing_after_warm_up() {
    let mut bench = StepBench::geared(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    let per_wear = per_round(100, 1000, |n| bench.send(1 + u64::from(n % 10), &[WEAR_SWAP]));
    let stats = bench.shard().stats();
    assert_eq!((stats.packets, stats.refused_packets), (1100, 0), "{stats:?}");
    check("equip_allocations", per_wear).unwrap();
}

/// The time of one rebuild of a full set, warm, optimised (`stat_recompute_ns`, D71). Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_stat_recompute() {
    let content = synthetic_content();
    let inventory = super::sheet::synthetic_gear();
    let holder = Holder {
        class: Class::Swordsman,
        level: 50,
    };
    let mut sheet = StatSheet::new();
    for _ in 0..10_000 {
        sheet.rebuild(holder, &inventory, &*content);
    }
    let rounds = 200_000u32;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        sheet.rebuild(std::hint::black_box(holder), &inventory, &*content);
    }
    let per_rebuild = started.elapsed().as_nanos() as f64 / f64::from(rounds);
    check("stat_recompute_ns", per_rebuild.round()).unwrap();
}

/// The time of one `wear` with a swap through the shard, optimised (`equip_dispatch_ns`, D71). Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_equip_dispatch() {
    let mut bench = StepBench::geared(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    for n in 0..10_000u64 {
        bench.send(1 + n % 10, &[WEAR_SWAP]);
    }
    let rounds = 100_000u64;
    let started = std::time::Instant::now();
    for n in 0..rounds {
        bench.send(1 + n % 10, &[WEAR_SWAP]);
    }
    let per_wear = started.elapsed().as_nanos() as f64 / rounds as f64;
    assert_eq!(bench.shard().stats().refused_packets, 0);
    check("equip_dispatch_ns", per_wear.round()).unwrap();
}

/// One hit of the damage pipeline, player → monster, full gear, trace off (phase 5 D102): no allocation
/// (`hit_pipeline_allocations`). The rolls vary from hit to hit (crits, procs, the range), so every path of the
/// pipeline the gear reaches is counted.
#[test]
fn a_hit_allocates_nothing() {
    let mut bench = testkit::budgets::HitBench::new(synthetic_content());
    let (mut least, mut most) = (i32::MAX, 0);
    let per_hit = per_round(10, 2000, |_| {
        let damage = bench.hit();
        least = least.min(damage);
        most = most.max(damage);
    });
    assert!(least < most, "the hits vary (misses deal 0): {least}..{most}");
    check("hit_pipeline_allocations", per_hit).unwrap();
}
