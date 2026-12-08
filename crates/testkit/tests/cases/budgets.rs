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
    BENCH_FORCE, BENCH_MATE_REARM, BENCH_MV, BENCH_REARM, BENCH_SP_REARM, SKILL_ON_TARGET, StepBench, WALK_BACK,
    WALK_EAST, WALK_TOO_FAR, WEAR_SWAP, bench_character, check, report,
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
        // One walk per player every 200 ms: within its speed, so the walk budget never refuses one.
        bench.wait(10);
        bench.send(session, &[line]);
    });
    let stats = bench.shard().stats();
    assert_eq!((stats.packets, stats.refused_packets), (1100, 0), "{stats:?}");
    let world = bench.shard().world();
    let walked = world.players().filter(|(_, player)| player.last_walk.is_some()).count();
    assert_eq!(walked, 10, "every player's walks were accepted");
    // Within their speed, the players owe at most the last walk (148 ms charged): the budget never came near
    // refusing one.
    assert!(world.players().all(|(_, player)| player.walk_owed_ms <= 148));
    check("walk_allocations", per_walk).unwrap();
}

/// Talking to an NPC and opening its window (task 7.3, D132–D133): ten players next to the town's NPC (client ID 1,
/// dialog 100) alternate `npc_req 2 1` (the reach, the dialog, `npc_req 2 1 100`, `NpcTalked`) and `n_run 2 0 2 1`
/// (the dialog's button checked, the kind's handler run as its system, the window recorded, `wopen 1 0`). Warm, the
/// interaction box is already there: nothing is allocated.
#[test]
fn an_npc_request_allocates_nothing_once_warm() {
    let mut bench = StepBench::new(synthetic_content(), 10, TOWN, CellPos::new(18, 3)).unwrap();
    let per_request = per_round(100, 1000, |n| {
        let session = 1 + u64::from(n % 10);
        bench.send(
            session,
            &[if (n / 10) % 2 == 0 {
                "npc_req 2 1"
            } else {
                "n_run 2 0 2 1"
            }],
        );
    });
    let stats = bench.shard().stats();
    assert_eq!((stats.packets, stats.refused_packets), (1100, 0), "{stats:?}");
    let world = bench.shard().world();
    let open = world.players().filter(|(_, player)| player.window().is_some()).count();
    assert_eq!(open, 10, "every player's window is open");
    check("npc_request_allocations", per_request).unwrap();
}

/// An upgrade attempt (task 7.5, D141, D144): ten upgraders next to the town's NPC with its upgrade window open; each
/// round one forces its next attempt to fail (`bench_force`) and sends `up_gr 20 0 0`: the gate (the window, the
/// NPC in reach), the busy check, the row of +0, the cost checked and spent (gold through the gold path with its gold
/// event, two materials and the protection scroll with their item events), the roll, the item kept with its `changed`
/// event, the answer held (`gold`, three `ivn`, `shop_end`, `eff` also to the map, the chat and middle lines, the end
/// of the animation also to the map), the save sent at once and answered as stored, the answer released. What it
/// allocates by design: the events' text (source and detail), the held answer's bytes and the save's snapshot.
#[test]
fn an_upgrade_attempt_allocates_only_its_events_answer_and_snapshot() {
    let mut bench = StepBench::upgraders(synthetic_content(), 10, TOWN, CellPos::new(18, 3)).unwrap();
    for session in 1..=10 {
        bench.send(session, &["n_run 2 0 2 1"]);
    }
    let per_attempt = per_round(100, 1000, |n| {
        let session = 1 + u64::from(n % 10);
        bench.send(session, &[BENCH_FORCE, "up_gr 20 0 0"]);
    });
    let stats = bench.shard().stats();
    assert_eq!(stats.refused_packets, 0, "{stats:?}");
    let world = bench.shard().world();
    let kept = world.players().all(|(_, player)| {
        player
            .items()
            .get(game_api::items::ItemPlace::Pocket(ids::Pocket::Equipment, 0))
            .is_some()
            && !player.is_holding()
    });
    assert!(kept, "every sword kept, every answer released");
    check("upgrade_attempt_allocations", per_attempt).unwrap();
}

/// Buying at an NPC's shop (task 7.4, D135): ten players next to the town's NPC (client ID 1) with its tab 1 listed
/// once, then each buys one of the material (slot 1, onto its stack) and sells one back, in turn. Warm, the handlers
/// allocate nothing of their own: what is counted is what the save carries, the texts of the gold event and the item
/// event each logs (source and detail) and the shop log's line (`s_memo`), a fixed few per buy or sale.
#[test]
fn a_buy_allocates_only_its_logs_once_warm() {
    let mut bench = StepBench::shoppers(synthetic_content(), 10, TOWN, CellPos::new(18, 3)).unwrap();
    for session in 1..=10 {
        bench.send(session, &["shopping 1 0 2 1"]);
    }
    let per_buy = per_round(100, 1000, |n| {
        let session = 1 + u64::from(n % 10);
        bench.send(
            session,
            &[if (n / 10) % 2 == 0 {
                "buy 2 1 1 1"
            } else {
                "sell 2 1 2 0 1"
            }],
        );
    });
    let stats = bench.shard().stats();
    assert_eq!((stats.packets, stats.refused_packets), (1110, 0), "{stats:?}");
    let world = bench.shard().world();
    let gold: u64 = world.players().map(|(_, player)| player.progress().gold()).sum();
    // 55 buys and 55 sales each: 10 each, 1 each.
    assert_eq!(
        gold,
        10 * (testkit::budgets::SHOPPER_GOLD - 55 * 9),
        "every buy and sale went through"
    );
    check("buy_allocations", per_buy).unwrap();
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

/// The game master overrides' side table (D175, `gm_override_bytes`): empty in play, nothing on the player row; a
/// player with all four overrides set is reported (not gated: only a game master's test subject has an entry).
#[test]
fn game_master_overrides_cost_nothing_in_play() {
    let bench = StepBench::new(synthetic_content(), 100, TOWN, SQUARE).unwrap();
    let world = bench.shard().world();
    assert!(world.players().all(|(key, _)| world.gm_override_bytes(key) == Some(0)));
    let mut world = world::World::new();
    let key = world
        .insert_player(plain_player(1, world::Progress::default()))
        .unwrap();
    for value in [
        world::GmOverride::Speed(59),
        world::GmOverride::Size(50),
        world::GmOverride::Zoom(3),
        world::GmOverride::GodMode,
    ] {
        world.set_gm_override(key, value).unwrap();
    }
    report("gm_override_bytes", world.gm_override_bytes(key).unwrap() as f64);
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
    // One walk per player every 200 ms: within its speed, so the walk budget never refuses one.
    for n in 0..10_000u64 {
        bench.wait(10);
        bench.send(1 + n % 10, &[line(n)]);
    }
    let rounds = 200_000u64;
    let started = std::time::Instant::now();
    for n in 0..rounds {
        bench.wait(10);
        bench.send(1 + n % 10, &[line(n)]);
    }
    let per_walk = started.elapsed().as_nanos() as f64 / rounds as f64;
    assert_eq!(bench.shard().stats().refused_packets, 0);
    check("walk_dispatch_ns", per_walk.round()).unwrap();
}

/// The full synthetic gear, transformed with its card (card 50 at level 10, +0, every kind's points spent): the sheet's
/// heaviest rebuild (task 6.3).
struct TransformedGear<'a>(&'a world::items::Inventory);

impl rules::stats::Gear for TransformedGear<'_> {
    fn worn(&self, slot: ids::EquipSlot) -> Option<rules::stats::WornItem> {
        rules::stats::Gear::worn(self.0, slot)
    }
    fn shell_line(&self, slot: ids::EquipSlot, index: usize) -> Option<(ids::ShellOptionId, i32, u8)> {
        self.0.shell_line(slot, index)
    }
    fn rune_line(&self, slot: ids::EquipSlot, index: usize) -> Option<(ids::RuneId, u8)> {
        self.0.rune_line(slot, index)
    }
    fn cellon_line(&self, slot: ids::EquipSlot, index: usize) -> Option<(ids::CellonOptionId, i32)> {
        self.0.cellon_line(slot, index)
    }
    fn visit_worn(&self, visit: &mut dyn FnMut(ids::EquipSlot, rules::stats::WornItem, &dyn rules::stats::WornLines)) {
        self.0.visit_worn(visit);
    }
    fn tattoo(&self, index: usize) -> Option<(ids::SkillVnum, u8)> {
        self.0.tattoo(index)
    }
    fn transformed(&self) -> Option<rules::stats::Transformed> {
        let card = rules::stats::Gear::worn(self.0, ids::EquipSlot::Specialist)?;
        Some(rules::stats::Transformed {
            instance: card.instance,
            vnum: card.vnum,
            upgrade: card.upgrade,
            level: 10,
            points: [5, 5, 5, 5],
            perfection: [3; 8],
        })
    }
}

/// The players' sheet, rebuilt (plan D62, D71): once its buffers have grown to the gear, a rebuild of a full set
/// allocates nothing (`stat_recompute_allocations`); the sheet on a player, inline and on the heap with that gear
/// (`stat_sheet_bytes`: measured apart from `player_entity_bytes`, `docs/spec/stats/api.md` §1), and transformed with
/// its card (`stat_sheet_transformed_bytes`).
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
    // Transformed (task 6.3): the card's contributions grow the buffers once, then nothing allocates; the transformed
    // sheet has its own gate (`stat_sheet_transformed_bytes`, council P6A: `docs/spec/toolkit/budgets.md` question 6).
    let transformed = TransformedGear(&inventory);
    stats.sheet.rebuild(holder, &transformed, &*content);
    assert!(stats.sheet.specialist().is_some(), "transformed");
    let per_rebuild = per_round(10, 1000, |_| stats.sheet.rebuild(holder, &transformed, &*content));
    check("stat_recompute_allocations", per_rebuild).unwrap();
    let bytes = size_of::<CharacterStats>() + stats.heap_bytes();
    check("stat_sheet_transformed_bytes", bytes as f64).unwrap();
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

/// The time of one rebuild of a full set, warm, optimised, transformed with its card (`stat_recompute_ns`, D71; the
/// card's points and levels since task 6.3). Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_stat_recompute() {
    let content = synthetic_content();
    let inventory = super::sheet::synthetic_gear();
    let holder = Holder {
        class: Class::Swordsman,
        level: 50,
    };
    let inventory = TransformedGear(&inventory);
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
    println!("stat_recompute_ns transformed: {per_rebuild:.0}");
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

/// A monster is one row of its instance's table, owning nothing on the heap; a map instance with 50 monsters (warm,
/// no player) holds them, their client IDs and their spatial index entries, plus the one sheet its kind shares (plan
/// §11: an active map with 50 monsters within 250 KB; D88, D102).
#[test]
fn a_monster_and_a_map_of_fifty_fit_their_budgets() {
    use game_api::{GameTime, NewMonster, World};
    use ids::{MonsterVnum, SpawnId};
    let content = synthetic_content();
    let vnum = MonsterVnum::new(1);
    let sheet = rules::stats::MonsterSheet::of(content.monster(vnum).unwrap());
    let mut world = World::new();
    let (field, _) = world.open_base_instance(ChannelId::new(1), MapId::new(2), GameTime::ZERO);
    let quiet = world.heap_bytes();
    for n in 0..50u16 {
        let new = NewMonster {
            vnum,
            spawn: Some(SpawnId::monster(u32::from(n) + 1)),
            cell: CellPos::new(1 + n % 25, 1 + n / 25),
            direction: 2,
            moves: true,
            hp: sheet.max_hp,
            mp: sheet.max_mp,
        };
        world.spawn_monster(field, new, GameTime::ZERO).unwrap();
    }
    world.monster_sheets_mut().insert(vnum, content.version(), sheet);
    let fifty = world.instance_bytes(field).unwrap() + world.monster_sheets().heap_bytes();
    assert!(world.heap_bytes() > quiet);
    check("monster_entity_bytes", World::monster_bytes() as f64).unwrap();
    check("active_map_50_monsters_bytes", fifty as f64).unwrap();
}

/// Every map of the full content open at once with its monsters and NPCs (`NOSVIBE_FULL_CONTENT`; the nightly's
/// `xtask mem`): what the world holds for them, per monster and per map, reported (`docs/spec/toolkit/budgets.md`).
/// The worst case of the maps a server keeps warm: a real server opens only the maps visited within the idle time.
#[test]
fn every_map_of_the_full_content_with_its_monsters() {
    use game_api::{GameTime, NewMonster, NewNpc, World};
    use ids::SpawnKind;
    let Some(dir) = std::env::var_os("NOSVIBE_FULL_CONTENT").filter(|dir| !dir.is_empty()) else {
        println!("NOSVIBE_FULL_CONTENT is not set: the full content's maps were not opened");
        return;
    };
    let content = content::load(&std::path::PathBuf::from(dir)).unwrap();
    let mut world = World::new();
    let baseline = world.heap_bytes();
    let (mut maps, mut monsters, mut npcs, mut largest) = (0usize, 0usize, 0usize, 0usize);
    for placements in content.spawns().iter() {
        let (instance, _) = world.open_base_instance(ChannelId::new(1), placements.map(), GameTime::ZERO);
        for spawn in placements.all() {
            let Some(def) = content.monster(spawn.vnum) else {
                continue;
            };
            let sheet = *world.monster_sheets_mut().get_or_build(def, content.version());
            match spawn.id.kind() {
                SpawnKind::Monster => {
                    let new = NewMonster {
                        vnum: spawn.vnum,
                        spawn: Some(spawn.id),
                        cell: spawn.cell,
                        direction: spawn.dir,
                        moves: spawn.moves,
                        hp: sheet.max_hp,
                        mp: sheet.max_mp,
                    };
                    world.spawn_monster(instance, new, GameTime::ZERO).unwrap();
                    monsters += 1;
                }
                SpawnKind::Npc => {
                    let new = NewNpc {
                        vnum: spawn.vnum,
                        spawn: Some(spawn.id),
                        cell: spawn.cell,
                        direction: spawn.dir,
                        moves: spawn.moves,
                        hp: sheet.max_hp,
                        mp: sheet.max_mp,
                    };
                    world.spawn_npc(instance, new).unwrap();
                    npcs += 1;
                }
            }
        }
        largest = largest.max(world.instance_bytes(instance).unwrap());
        maps += 1;
    }
    let total = world.heap_bytes() - baseline;
    let entities = (monsters + npcs).max(1);
    println!(
        "full content: {maps} maps, {monsters} monsters, {npcs} NPCs, {} monster kinds: {total} bytes in the world, \
         {} per entity, {} per map on average, {largest} for the largest map",
        world.monster_sheets().len(),
        total / entities,
        total / maps.max(1)
    );
    report("full_maps_heap_bytes", total as f64);
    report("full_maps_bytes_per_entity", (total / entities) as f64);
    report("full_maps_largest_map_bytes", largest as f64);
}

/// The map tick of a busy map (plan "Budgets", D102): `players` players stand on `cells` of `map` (each its own, in
/// turn) and walk three cells east and back every second, so the monsters keep chasing; the ticks after a warm-up are timed alone
/// ([`StepBench::tick`]). With `horde`, that many monsters of kind 1 are put on the map first, and each player has a
/// pet of the synthetic monster 1 in its team, standing where it entered (`StepBench::with_pets`: the monsters take
/// the companions of the players they notice as targets too, task 6.6). The 99th percentile of the tick, in
/// nanoseconds, how many monsters the map held and how many were engaged at the end.
fn busy_map_tick_p99_ns(
    content: Arc<Content>,
    map: MapId,
    cells: &[CellPos],
    players: usize,
    horde: Option<u32>,
) -> (f64, usize, usize) {
    use testkit::budgets::BENCH_HORDE;
    assert!(cells.len() > 8, "room on the map");
    let mut bench = if horde.is_some() {
        StepBench::with_pets(Arc::clone(&content), players, map, cells[0]).unwrap()
    } else {
        StepBench::new(Arc::clone(&content), players, map, cells[0]).unwrap()
    };
    // Each player walks between its cell and one three cells east (when walkable), as a player fighting walks back
    // and forth: its chasers follow it without crossing the map.
    let grid = content::View::<testkit::budgets::BenchReads>::new(&content)
        .grid(map)
        .expect("the map's grid");
    let place = |n: usize, round: usize| {
        let home = cells[(n * 37) % cells.len()];
        let east = CellPos::new(home.x + 3, home.y);
        if round % 2 == 1 && grid.is_walkable(east) {
            east
        } else {
            home
        }
    };
    let step = |bench: &mut StepBench, round: usize| {
        for n in 0..players {
            let cell = place(n, round);
            bench.send(n as u64 + 1, &[&format!("{BENCH_MV} {} {} 0 11", cell.x, cell.y)]);
        }
    };
    step(&mut bench, 0);
    if let Some(count) = horde {
        bench.send(1, &[&format!("{BENCH_HORDE} 1 {count}")]);
    }
    let mut ticks = Vec::new();
    for tick in 0..700usize {
        if tick.is_multiple_of(10) {
            step(&mut bench, tick / 10);
        }
        let took = bench.tick();
        if tick >= 100 {
            ticks.push(took.as_nanos() as f64);
        }
    }
    let world = bench.shard().world();
    let instance = world.active_instances()[0];
    let engaged = world
        .monsters(instance)
        .filter(|(_, m)| m.ai.target().is_some())
        .count();
    let monsters = world.monsters(instance).count();
    let on_mates = world
        .monsters(instance)
        .filter(|(_, m)| matches!(m.ai.target(), Some(world::Entity::Mate(_))))
        .count();
    assert!(world.path_stats().searches > 0);
    if horde.is_some() {
        assert!(on_mates > 0, "the monsters take the companions as targets too");
    }
    println!(
        "map {map}: {monsters} monsters, {engaged} engaged at the end ({on_mates} on companions), {} path searches, \
         {} deferred",
        world.path_stats().searches,
        world.path_stats().deferred
    );
    ticks.sort_by(f64::total_cmp);
    let p99 = ticks[ticks.len() * 99 / 100];
    (p99, monsters, engaged)
}

/// The AI's tick on one instance with 200 monsters and 100 players, chasing (plan "Budgets": `ai_tick_ns`, plan §11's
/// 2 ms): the synthetic field with 200 hostile monsters of kind 1 and a pet for each player (task 6.6), gated; with `NOSVIBE_FULL_CONTENT`, also the full
/// content's busiest map with its own placements and 100 players among them, reported. Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_ai_tick() {
    let field = MapId::new(2);
    let content = synthetic_content();
    let grid = content::View::<testkit::budgets::BenchReads>::new(&content)
        .grid(field)
        .unwrap();
    let open: Vec<CellPos> = (0..grid.height())
        .flat_map(|y| (0..grid.width()).map(move |x| CellPos::new(x, y)))
        .filter(|&cell| grid.is_open(cell))
        .collect();
    let (p99, monsters, engaged) = busy_map_tick_p99_ns(Arc::clone(&content), field, &open, 100, Some(200));
    println!("synthetic field: {monsters} monsters, {engaged} engaged, AI tick p99 {p99} ns");
    assert!(monsters >= 200, "{monsters}");
    assert!(engaged > 100, "the monsters chase: {engaged} of {monsters}");
    if let Some(dir) = std::env::var_os("NOSVIBE_FULL_CONTENT").filter(|dir| !dir.is_empty()) {
        let content = Arc::new(content::load(&std::path::PathBuf::from(dir)).unwrap());
        // The map with the most placements of hostile monsters.
        let hostile = |spawn: &content::SpawnDef| {
            spawn.id.kind() == ids::SpawnKind::Monster
                && content
                    .monster(spawn.vnum)
                    .is_some_and(|def| def.ai.iter().any(|(row, value)| &**row == "hostility" && *value == 1))
        };
        let busiest = content
            .spawns()
            .iter()
            .max_by_key(|placements| placements.all().iter().filter(|spawn| hostile(spawn)).count())
            .map(|placements| placements.map())
            .expect("the full content places monsters");
        // The players stand where its hostile monsters were placed.
        let cells: Vec<CellPos> = content
            .spawns()
            .iter()
            .find(|placements| placements.map() == busiest)
            .map(|placements| {
                placements
                    .all()
                    .iter()
                    .filter(|spawn| hostile(spawn))
                    .map(|spawn| spawn.cell)
                    .collect()
            })
            .unwrap_or_default();
        let (full, held, engaged) = busy_map_tick_p99_ns(Arc::clone(&content), busiest, &cells, 100, None);
        println!("full content: map {busiest}, {held} monsters, {engaged} engaged, AI tick p99 {full} ns");
        report("ai_tick_full_content_map", f64::from(busiest.get()));
        report("ai_tick_full_content_monsters", held as f64);
        report("ai_tick_full_content_ns", full);
    }
    check("ai_tick_ns", p99).unwrap();
}

/// One path search at its worst: on a grid the size of the full content's largest (350 × 401), open but for a goal
/// walled in, so the search expands its 4,096 cells and gives up (plan "Budgets": `path_search_ns`). Warm scratch.
/// Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_path_search() {
    use world::path::{MAX_NODES, PathFinder, Search};
    let (width, height) = (350u16, 401u16);
    let mut cells = vec![0u8; usize::from(width) * usize::from(height)];
    let (gx, gy) = (175usize, 200usize);
    for dy in 0..3 {
        for dx in 0..3 {
            if (dx, dy) != (1, 1) {
                cells[(gy - 1 + dy) * usize::from(width) + gx - 1 + dx] = CellFlags::NOT_WALKABLE;
            }
        }
    }
    let grid = content::Grid::from_cells(width, height, cells.into()).unwrap();
    let (from, to) = (CellPos::new(150, 180), CellPos::new(175, 200));
    let mut finder = PathFinder::new();
    for _ in 0..20 {
        assert_eq!(finder.find(&grid, from, to, MAX_NODES), Search::NotFound);
    }
    let rounds = 500u32;
    let before = finder.stats().expanded;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        std::hint::black_box(finder.find(&grid, from, to, MAX_NODES));
    }
    let per_search = started.elapsed().as_nanos() as f64 / f64::from(rounds);
    assert_eq!(
        finder.stats().expanded - before,
        u64::from(rounds * MAX_NODES),
        "each at the cap"
    );
    check("path_search_ns", per_search.round()).unwrap();
}

/// The AI's map tick allocates nothing once warm (plan "AI and pathfinding": scratch owned by the shard, D84's query
/// through a callback): 100 players, each with a pet (task 6.6), walking back and forth among 200 chasing monsters on
/// the synthetic field; after a warm-up of a minute, the next ten seconds of ticks.
#[test]
fn an_ai_tick_allocates_nothing_once_warm() {
    use testkit::budgets::BENCH_HORDE;
    let field = MapId::new(2);
    let content = synthetic_content();
    let grid = content::View::<testkit::budgets::BenchReads>::new(&content)
        .grid(field)
        .unwrap();
    let open: Vec<CellPos> = (0..grid.height())
        .flat_map(|y| (0..grid.width()).map(move |x| CellPos::new(x, y)))
        .filter(|&cell| grid.is_open(cell))
        .collect();
    let mut bench = StepBench::with_pets(Arc::clone(&content), 100, field, open[0]).unwrap();
    let lines: Vec<[String; 2]> = (0..100usize)
        .map(|n| {
            let home = open[(n * 37) % open.len()];
            let east = CellPos::new(home.x + 3, home.y);
            let east = if grid.is_walkable(east) { east } else { home };
            [home, east].map(|cell| format!("{BENCH_MV} {} {} 0 11", cell.x, cell.y))
        })
        .collect();
    bench.send(1, &[&format!("{BENCH_HORDE} 1 200")]);
    let round = |bench: &mut StepBench, tick: usize| {
        if tick.is_multiple_of(10) {
            for (n, line) in lines.iter().enumerate() {
                bench.send(n as u64 + 1, &[&line[(tick / 10) % 2]]);
            }
        }
        bench.tick();
    };
    for tick in 0..600 {
        round(&mut bench, tick);
    }
    let per_tick = per_round(0, 100, |n| round(&mut bench, 600 + n as usize));
    check("ai_tick_allocations", per_tick).unwrap();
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

/// A skill bench: one player who knows the synthetic skills, a monster of kind 1 east of it that never dies.
fn skill_bench() -> StepBench {
    let mut bench = StepBench::fighters(synthetic_content(), 1, TOWN, SQUARE).unwrap();
    bench.send(1, &["bench_target 1"]);
    bench
}

/// Whether the last use landed: skill 200 is cooling down.
fn landed(bench: &StepBench) -> bool {
    let world = bench.shard().world();
    world
        .players()
        .any(|(_, p)| p.fight.cooldowns.iter().any(|c| c.skill.get() == 200))
}

/// One `u_s` on a monster (phase 5 D102): the checks in the reference server's order, `ct`, the hit context and the
/// pipeline, the damage path, `su` to the instance, the cooldown; after `bench_rearm` (the cooldown dropped, the HP
/// full), so every use lands. No allocation once warm (`skill_dispatch_allocations`).
#[test]
fn a_skill_use_allocates_nothing_once_warm() {
    let mut bench = skill_bench();
    let per_use = per_round(100, 1000, |_| bench.send(1, &[BENCH_REARM, SKILL_ON_TARGET]));
    assert!(landed(&bench), "the skill landed");
    assert_eq!(bench.shard().stats().refused_packets, 0);
    check("skill_dispatch_allocations", per_use).unwrap();
}

/// One `sl 1` (phase 6 D128): the refusals, the transformation, `sp`, `c_mode` to the map, the sheet rebuilt with the
/// card, the card's skill set taken, `ski` and the quick bars, `lev`, the end of the dancing and the effect; then `sl 0`
/// turns back (its cooldown dropped by `bench_sp_rearm` before the next round). The transformation's box is the one
/// allocation a round may make (`transform_allocations`: what a round allocates beyond it). The synthetic card 50 (item
/// morph 1) has three skills.
#[test]
fn a_transform_allocates_nothing_beyond_its_box() {
    let content = synthetic_content();
    let card = ids::ItemVnum::new(50);
    let mut bench = StepBench::transformers(content, 1, TOWN, SQUARE, card).unwrap();
    let transformed = |bench: &StepBench| bench.shard().world().players().any(|(_, p)| p.specialist.is_some());
    let per_round = per_round(50, 500, |_| {
        bench.send(1, &[BENCH_SP_REARM, "sl 1"]);
        bench.send(1, &["sl 0"]);
    });
    bench.send(1, &[BENCH_SP_REARM, "sl 1"]);
    assert!(transformed(&bench), "sl 1 transforms");
    check("transform_allocations", per_round - 1.0).unwrap();
}

/// The time of one `u_s` on a monster through the shard, its rearm line included, optimised (`skill_dispatch_ns`,
/// D102). Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_skill_dispatch() {
    let mut bench = skill_bench();
    for _ in 0..10_000 {
        bench.send(1, &[BENCH_REARM, SKILL_ON_TARGET]);
    }
    let rounds = 100_000u32;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        bench.send(1, &[BENCH_REARM, SKILL_ON_TARGET]);
    }
    let per_use = started.elapsed().as_nanos() as f64 / f64::from(rounds);
    assert!(landed(&bench));
    check("skill_dispatch_ns", per_use.round()).unwrap();
}

/// A companion bench: one player with a pet in its team, a monster of kind 1 east of it that never dies, and the
/// pet's `suctl` on it.
fn mate_bench() -> (StepBench, String) {
    let mut bench = StepBench::with_pets(synthetic_content(), 1, TOWN, SQUARE).unwrap();
    bench.send(1, &["bench_target 1"]);
    let line = bench.mate_attack_line(1).expect("a pet on the map and a monster");
    (bench, line)
}

/// Whether the last order landed: the pet's basic attack or skill is cooling down (`bench_mate_rearm` dropped both).
fn mate_attacked(bench: &StepBench) -> bool {
    let world = bench.shard().world();
    world.players().any(|(_, p)| {
        p.companions()
            .into_iter()
            .flat_map(|c| c.team_members())
            .filter_map(game_api::Companion::mate)
            .filter_map(|key| world.mate(key))
            .any(|m| m.fight.basic_ready > world::GameTime::ZERO || m.fight.skill_ready > world::GameTime::ZERO)
    })
}

/// One `suctl` on a monster (task 6.6, D120): the companions' checks (its owner, the pet, the target, its reach,
/// the basic attack or the pet's skill by its rate), `eff` and `pst` to the owner, `Event::MateAttacks`, then
/// combat's pipeline, the damage path and `su` to the instance; after `bench_mate_rearm` (its cooldowns dropped, its
/// HP and MP full), so every order lands. No allocation once warm (`mate_attack_allocations`).
#[test]
fn a_mate_attack_allocates_nothing_once_warm() {
    let (mut bench, line) = mate_bench();
    let per_order = per_round(100, 1000, |_| bench.send(1, &[BENCH_MATE_REARM, &line]));
    assert!(mate_attacked(&bench), "the pet's attack landed");
    assert_eq!(bench.shard().stats().refused_packets, 0);
    check("mate_attack_allocations", per_order).unwrap();
}

/// The time of one `suctl` on a monster through the shard, its rearm line included, optimised (`mate_attack_ns`,
/// task 6.6). Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_mate_attack() {
    let (mut bench, line) = mate_bench();
    for _ in 0..10_000 {
        bench.send(1, &[BENCH_MATE_REARM, &line]);
    }
    let rounds = 100_000u32;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        bench.send(1, &[BENCH_MATE_REARM, &line]);
    }
    let per_order = started.elapsed().as_nanos() as f64 / f64::from(rounds);
    assert!(mate_attacked(&bench));
    check("mate_attack_ns", per_order.round()).unwrap();
}

/// A buffs bench: one player of the town with card 4 running.
fn buff_bench() -> StepBench {
    let mut bench = StepBench::fighters(synthetic_content(), 1, TOWN, SQUARE).unwrap();
    bench.send(1, &[testkit::budgets::BUFF_AGAIN]);
    bench
}

/// Whether card 4 runs on the bench's player.
fn buffed(bench: &StepBench) -> bool {
    let world = bench.shard().world();
    world.players().any(|(_, p)| {
        p.effects
            .as_deref()
            .is_some_and(|effects| effects.buffs().iter().any(|buff| buff.card.get() == 4))
    })
}

/// A card landing over itself (task 5.7, `docs/spec/combat/buffs.md` §8): `CardApplied`, the running card ended and
/// started again (its slots copied, its group checked), `bf`, `BuffsChanged`, the sheet rebuilt and what changed of
/// the window sent. No allocation once warm (`buff_cycle_allocations`).
#[test]
fn a_buff_cycle_allocates_nothing_once_warm() {
    let mut bench = buff_bench();
    let per_cycle = per_round(100, 1000, |_| bench.send(1, &[testkit::budgets::BUFF_AGAIN]));
    assert!(buffed(&bench), "card 4 runs");
    assert_eq!(bench.shard().stats().refused_packets, 0);
    check("buff_cycle_allocations", per_cycle).unwrap();
}

/// The time of one buff cycle through the shard, optimised (`buff_cycle_ns`). Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_buff_cycle() {
    let mut bench = buff_bench();
    for _ in 0..10_000 {
        bench.send(1, &[testkit::budgets::BUFF_AGAIN]);
    }
    let rounds = 100_000u32;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        bench.send(1, &[testkit::budgets::BUFF_AGAIN]);
    }
    let per_cycle = started.elapsed().as_nanos() as f64 / f64::from(rounds);
    assert!(buffed(&bench));
    check("buff_cycle_ns", per_cycle.round()).unwrap();
}

/// A mate on its owner's map (plan D128): its row, which holds its record's key and points to it (no copy of the
/// saved values), its buffs and its sheet boxed (the sheet measured apart, `mate_sheet_bytes`, task 6.5).
#[test]
fn a_mate_fits_its_budget() {
    let mate = size_of::<world::Mate>();
    check("mate_entity_bytes", mate as f64).unwrap();
}

/// A partner's sheet (task 6.5, D119), inline and on the heap after a rebuild: a level 50 partner wearing a weapon
/// with shell and rune lines, armour, gloves, boots and its card, transformed (`mate_sheet_bytes`). A rebuild of it,
/// once warm, allocates nothing (`stat_recompute_allocations`).
#[test]
fn a_partner_sheet_fits_its_budget() {
    use game_api::items::{ItemInstance, ItemPlace, MateGear};
    use ids::{ItemInstanceId, ItemVnum, MonsterVnum, PartnerPart};
    use rules::stats::CompanionHolder;

    let content = synthetic_content();
    let gear = super::sheet::synthetic_gear();
    let mut items = world::items::Inventory::new();
    let worn = |slot| gear.get(ItemPlace::Worn(slot)).cloned().unwrap();
    let parts = [
        (PartnerPart::Weapon, worn(ids::EquipSlot::MainWeapon)),
        (PartnerPart::Armor, worn(ids::EquipSlot::Armor)),
        (
            PartnerPart::Gloves,
            ItemInstance::new(ItemInstanceId::new(90), ItemVnum::new(62), 1),
        ),
        (
            PartnerPart::Boots,
            ItemInstance::new(ItemInstanceId::new(91), ItemVnum::new(63), 1),
        ),
        (
            PartnerPart::Specialist,
            ItemInstance::new(ItemInstanceId::new(92), ItemVnum::new(1055), 1),
        ),
    ];
    for (part, item) in parts {
        items.insert(ItemPlace::Partner { mate: 0, part }, item).unwrap();
    }
    let vnum = MonsterVnum::new(1);
    let holder = CompanionHolder {
        vnum,
        def: content.monster(vnum).unwrap(),
        rules: content.companions(),
        partner: true,
        level: 50,
        transformed: true,
        family: 0,
    };
    let gear = MateGear {
        partner: Some((&items, 0)),
        buffs: None,
    };
    let mut sheet = StatSheet::new();
    sheet.rebuild_companion(&holder, &gear, &*content);
    assert!(sheet.fairy().is_some(), "the card's element");
    let per_rebuild = per_round(10, 1000, |_| sheet.rebuild_companion(&holder, &gear, &*content));
    check("stat_recompute_allocations", per_rebuild).unwrap();
    let bytes = size_of::<StatSheet>() + sheet.heap_bytes();
    check("mate_sheet_bytes", bytes as f64).unwrap();
}

/// A player's social state (D157, `social_bytes_per_player`): its part of the ledger (options, mute, medal, the family
/// cooldown), and in the shard's side tables a blacklist of ten, a family summary, a place in a group of three and two
/// invitations pending; nothing of it on the player row (`player_entity_bytes`).
#[test]
fn a_players_social_state_fits_its_budget() {
    use world::social::{FamilySummary, InviteKind};
    let mut world = world::World::new();
    let keys: Vec<world::PlayerKey> = (1..=3u64)
        .map(|n| {
            let mut progress = world::Progress::default();
            progress.set_social(world::Social {
                muted_until: Some(world::items::WallTime(1)),
                medal: Some(world::Medal {
                    tier: 1,
                    until: world::items::WallTime(2),
                }),
                ..world::Social::default()
            });
            let player = plain_player(n, progress);
            world.insert_player(player).unwrap()
        })
        .collect();
    let cache = world.social_mut().cache_mut(keys[0]);
    cache.blacklist.extend((100..110).map(CharacterId::new));
    // A family with three upgrades bought (task 8.5).
    cache.family = Some(FamilySummary {
        faction: 1,
        warehouse: 2,
        upgrades: Box::new([1280, 1282, 1284]),
        attack_defence: 1,
        potion: 0,
        capacity: 7,
        stash: 3,
        ..FamilySummary::new(ids::FamilyId::new(1), "Twelve chars", 5, 2)
    });
    let group = world.social_mut().groups.form(&keys).unwrap();
    assert_eq!(world.social().groups.of(keys[0]), Some(group));
    let invitations = &mut world.social_mut().invitations;
    invitations.invite(
        CharacterId::new(1),
        CharacterId::new(2),
        InviteKind::Friend,
        world::GameTime::ZERO,
    );
    invitations.invite(
        CharacterId::new(3),
        CharacterId::new(1),
        InviteKind::Trade,
        world::GameTime::ZERO,
    );
    let bytes = world.social_bytes(keys[0]).unwrap();
    check("social_bytes_per_player", bytes as f64).unwrap();
}

/// One NosBazaar listing in the realm (D167, `bazaar_bytes_per_listing`): its entry, its item's text (a +7 weapon
/// without lines, as the listing shard writes it), a seller's name of twelve characters, and its three index entries.
#[test]
fn a_bazaar_listing_fits_its_budget() {
    let mut item = world::items::ItemInstance::new(ids::ItemInstanceId::new(1_000_000_001), ids::ItemVnum::new(1), 1);
    item.upgrade = 7;
    let mut text = String::new();
    world::items::text::write_item(&mut text, &item).unwrap();
    let listing = realm::Listing {
        id: 1_000_000_002,
        seller: CharacterId::new(1),
        seller_name: "Twelve chars".into(),
        item_id: item.id,
        vnum: 1,
        item: text.into(),
        amount: 1,
        sold: 0,
        price: 1_000_000,
        package: false,
        medal: true,
        days: 30,
        listed_at: 0,
        expires_at: 30 * 86_400_000_000,
        gold_held: 0,
        sale_fee_percent: 0,
        version: 1,
        keys: realm::SearchKeys {
            category: 1,
            subs: [1, 0],
            level: 1,
            rarity: 1,
            upgrade: 8,
        },
    };
    let bazaar = realm::Bazaar::of([listing]);
    let bytes = bazaar.listing_bytes(1_000_000_002).unwrap();
    check("bazaar_bytes_per_listing", bytes as f64).unwrap();
}

/// Player `n`, an adventurer of level 1 on no map, with `progress`.
fn plain_player(n: u64, progress: world::Progress) -> world::Player {
    world::Player::new(world::NewPlayer {
        character: CharacterId::new(n),
        account: AccountId::new(n),
        session: world::SessionId::new(n),
        role: world::Role::Player,
        channel: ChannelId::new(1),
        codepage: proto::Codepage::Windows1252,
        name: format!("P{n}").into(),
        appearance: world::Appearance {
            class: Class::Adventurer,
            gender: ids::Gender::Male,
            hair_style: ids::HairStyle::new(0),
            hair_color: ids::HairColor::new(0),
        },
        levels: world::Levels {
            level: 1,
            job: 1,
            hero: 0,
        },
        hp: 200,
        mp: 60,
        speed: 11,
        items: world::items::Inventory::new(),
        progress,
        companions: world::Companions::default(),
        save_version: 0,
    })
}
