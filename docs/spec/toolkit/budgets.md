# Budgets: memory, allocations, latency

The performance and memory budgets of plan §11 for Phase 2, how each is measured, and where it runs. Task 2.12. Code:
`crates/telemetry` (allocator, histograms, resident size), `crates/runtime/src/metrics.rs` and `commands/metrics.rs`
(step times, `metrics`, `memory`), `crates/testkit/src/budgets.rs` (the step harness), `crates/testkit/src/swarm.rs`
(the bots), `crates/testkit/tests/cases/budgets.rs` and `crates/server/tests/cases/budgets.rs` (the measurements),
`benches/` (the instruction count under callgrind, its own workspace), `xtask/src/measure.rs` (`xtask mem`, `xtask
bench`), `xtask/budgets.json` (the numbers).

Sources: **plan** (plan phase 2, "Budgets switched on", D26; plan §11), **0002** (decision 0002's rule:
first measurement × 1.5, never above the plan's ceiling), **D33** (owner: the budgets are regression alarms that
keep the code performant, not targets; they are not tightened and nobody chases microseconds below them), **here** (a
choice made in this task).

## 1. The numbers

`xtask/budgets.json` has two sections: `build` (decision 0002's build times, read by `xtask buildtime`) and `runtime`
(these). Names carry their unit. A budget is of one of two kinds: a **ceiling** (the Budget column says "ceiling": a
fixed limit from the plan or a decision, such as the binary cache's trigger, D48, or plan §11's memory targets) never
moves with a reading; any other is a regression alarm set by decision 0002's rule (a reading × 1.5, never above the
plan's ceiling). The Phase 5 performance pass left every gate as it was (D33: gates are not tightened); its readings are
noted beside the first ones. First measurement 2026-12-04 on the agent machine (Ryzen 5 5600X, WSL2), release
build for the live and timed ones, the synthetic content; the walking budgets the same day, once batch B brought
movement (task 2.13).

| Budget (`runtime` key) | Ceiling (plan) | First measurement | Budget | Measured by | Runs |
|---|---|---|---|---|---|
| `inbound_packet_allocations` (per packet) | 0 | 0 | 0 | counting allocator around shard steps (§3) | every pull request |
| `mv_broadcast_allocations` (per broadcast to 9) | 0 | 0 | 0 | the same, `mv` from the bench system (§3) | every pull request |
| `walk_allocations` (per `walk`) | 0 | 0 | 0 | the same, movement's `walk`: accepted (`cond`, `mv` to 9) and refused (`cond`, `tp` to 10) (§3) | every pull request |
| `equip_allocations` (per `wear` with a swap) | 0 | 0 | 0 | the same, a geared player's `wear 0 0` (§3) | every pull request |
| `stat_recompute_allocations` (per rebuild of full gear, warm; and transformed since task 6.3) | 0 | 0 (0 transformed) | 0 | counting allocator around `StatSheet::rebuild` (§3) | every pull request |
| `hit_pipeline_allocations` (per hit, player → monster, full gear, trace off) | 0 (phase 5 D102) | 0 | 0 | counting allocator around `rules::combat::hit` (§3) | every pull request |
| `skill_dispatch_allocations` (per `u_s` on a monster) | 0 (phase 5 D102) | 0 | 0 | counting allocator around shard steps: `bench_rearm`, then `u_s` (§3) | every pull request |
| `mate_attack_allocations` (per `suctl` on a monster) | 0 (task 6.6, no allocation on hot paths) | 0 | 0 | counting allocator around shard steps: `bench_mate_rearm`, then `suctl` (§3) | every pull request |
| `buff_cycle_allocations` (per card landing over itself: its end and its start) | 0 (no allocation on hot paths) | 0 | 0 | counting allocator around shard steps: `bench_buff 4` (§3) | every pull request |
| `transform_allocations` (per transformation and turning back, beyond the transformation's box) | 0 (no allocation on hot paths) | 0 | 0 | counting allocator around shard steps: `bench_sp_rearm` and `sl 1`, then `sl 0` (§3) | every pull request |
| `npc_request_allocations` (per `npc_req` or `n_run` at an NPC, warm) | 0 (plan: a warm NPC request allocates nothing) | 0 | 0 | counting allocator around shard steps: `npc_req 2 1` and `n_run 2 0 2 1` (§3) | every pull request |
| `buy_allocations` (per `buy` or `sell` of a stack at an NPC's shop, warm) | 0 beyond the logs (plan: 0 beyond the listing's output) | 8.56 | 13 | counting allocator around shard steps: `buy 2 1 1 1` and `sell 2 1 2 0 1` (§3) | every pull request |
| `upgrade_attempt_allocations` (per `up_gr` attempt at an NPC's window, warm, its answer released) | the held answer and the snapshot only (plan) | 28 | 42 | counting allocator around shard steps: `bench_force` and `up_gr 20 0 0`, each save answered as stored (§3) | every pull request |
| `player_entity_bytes` (no items) | 1024 | 176; 272 with the inventory box (task 4.4); 280 with the stats box (task 4.7); 528 with the progress and fight boxes (task 5.6: learned skills, quick bar, saved buffs; the combat state); 536 with the running buffs' option (task 5.7: `None` until a buff lands); 624 at task 6.2 (the transformation's pointer, `None` untransformed; the bar's start and the cooldown's end in the fight box; the point pool in the progress box); 624 at task 6.4 (the companions' pointer, `None` without companions, paid for by the last rest's time shrunk from 16 to 8 bytes); 640 at task 7.2 (the interaction box's pointer, `None` while the player holds no answer, no forced outcome, no window and no recent potion (task 7.3); the gold log waiting to be stored, a boxed list in the progress box, `None` while empty: the plan's 632 did not count it); 640 at task 8.2 (D157: the social options, mute, medal and family cooldown in the ledger box, the trade side in the interaction box, the invitations, groups and social cache in the world's side tables: nothing new on the row) | 640 | `World::player_bytes` (the sheet left out: `stat_sheet_bytes`) | every pull request |
| `social_bytes_per_player` (a player's social state: its part of the ledger, and in the side tables a blacklist of ten, a family summary, a place in a group of three, two pending invitations) | — (plan: first measure × 1.5) | 304 (task 8.2) | 456 | `World::social_bytes`: `size_of::<Social>()` and `SocialTables::player_bytes` (§9 Q7) | every pull request |
| `gm_override_bytes` (a player's game master overrides: speed, size, zoom and god mode all set; D175) | — (reported, not gated: the table is empty in play) | 32 (task C.0) | — | `World::gm_override_bytes`: the side table's entry (`world::gm`, a `BTreeMap` entry counted as twice its key and value); the test also checks that no player of a 100-player bench has one | every pull request (reported) |
| `bazaar_bytes_per_listing` (one NosBazaar listing in the realm: its entry, a +7 weapon's item text without lines, a seller's name of twelve characters, its three index entries) | 512 (plan: first measure × 1.5) | 266 (task 8.8); 282 with the category index (review R1-13) | 399 | `realm::Bazaar::listing_bytes`: `size_of::<(u64, Listing)>()`, the item text's and name's bytes, and the three index entries (B-tree nodes estimated per entry, as `social_bytes_per_player`) | every pull request |
| `stat_sheet_bytes` (the sheet on a player, full gear, untransformed) | — | 5040 | 7560 | `size_of::<CharacterStats>()` and its heap bytes after a rebuild of full gear | every pull request |
| `stat_sheet_transformed_bytes` (the same sheet transformed with its card, points spent) | — | 10640 (council P6A, first reading) | 15960 | as `stat_sheet_bytes`, after a rebuild transformed (its contribution lists hold the card's definition, effects, levels and bonuses) | every pull request |
| `map_instance_bytes` (100 players, no monsters) | 16384 | 1128; 3648 at task 5.2 (the spatial index holds each player: 16 B, and the entity tables' rows) | 5472 (re-based at 5.2) | `World::instance_bytes` | every pull request |
| `monster_entity_bytes` | 128 (phase 5, D81) | 72; 104 with the AI's attention, attack rhythm and route (task 5.3); 112 with the version of its maxima (council P5A; its attackers live in the instance's pool); 128 with the skill it casts and its MP regeneration's deadline (council P5B: both in tenths of a second, 8 and 4 bytes) | 128 (the plan's, D102: room for the fields tasks 5.6 and 5.7 add) | `size_of::<Monster>()` (`World::monster_bytes`: it owns nothing on the heap) | every pull request |
| `mate_entity_bytes` | 128 (D128) | 40 at task 6.4 (owner, record key, client ID, cell, direction, sitting; its buffs and its sheet boxed, `None` until they exist) | 128 (the plan's) | `size_of::<Mate>()` (the sheet measured apart: `mate_sheet_bytes`, task 6.5) | every pull request |
| `mate_sheet_bytes` (a partner's sheet: level 50, a weapon with shell and rune lines, armour, gloves, boots and its card, transformed) | as `stat_sheet_bytes` (plan phase 6) | 6448 at task 6.5 | 9672 (1.5× the first reading) | `size_of::<StatSheet>()` and its heap bytes after a rebuild (`a_partner_sheet_fits_its_budget`) | every pull request |
| `active_map_50_monsters_bytes` (warm, no player, the kind's sheet included) | 256000 (plan §11) | 7656 | 11484 | `World::instance_bytes` of 50 monsters plus the shared sheet's bytes | every pull request |
| `cold_map_bytes` | 0 beyond the grid | 0 | 0 | `World::heap_bytes` of a shard nobody visited | every pull request |
| `idle_out_residue_bytes` | back to baseline | 0 | 0 | §5 | every pull request |
| `idle_session_bytes` | 32768 | 28224; 20869 after the Phase 5 performance pass (demand-grown receive buffer, 1 KiB idle outbox keep) | 32768 (ceiling) | allocator delta over 100 bots, live (§6) | nightly (`xtask mem`) |
| `idle_server_rss_bytes` (1 channel) | 125829120 | 9609216; 14757888 at task 5.1 (binary growth, Phases 4–5) | 22136832 (re-based at 5.1, brain) | `VmRSS`, live | nightly (`xtask mem`) |
| `extra_channel_rss_bytes` | 5242880 | 63488; then 0 | 5242880 (ceiling) | `VmRSS` with 3 channels minus 1, halved, medians of 5 readings (§6) | nightly (`xtask mem`) |
| `start_ms` | 2000 | 51 | 77 | spawn to the login port accepting | nightly (`xtask mem`) |
| `full_content_idle_server_rss_bytes` (1 channel, the full content) | 125829120 | 21729280 (maps only); 98361344 with the game data (task 4.3); 79757312 after the Phase 5 performance pass (`trim_heap`) | 125829120 (ceiling) | as `idle_server_rss_bytes`, on the full content (§2) | nightly (`xtask mem`) |
| `full_content_start_ms` (every map) | 2000 | 103; 513 with game data; 257 after the Phase 5 performance pass | 2000 (ceiling, D33) | as `start_ms`, on the full content (§2) | nightly (`xtask mem`) |
| `packet_dispatch_ns` | 2000 | 325 | 488 | wall time of one walk-shaped packet through the shard (§4) | nightly (`xtask bench`) |
| `packet_dispatch_instructions` | ~27000 (§4) | 4429; 5201 after the Phase 5 performance pass | 6644 | callgrind's instruction count of the same packet (§4) | nightly (`xtask bench`) |
| `walk_dispatch_ns` | 2000 | 446 | 669 | wall time of one movement `walk` through the shard (§4) | nightly (`xtask bench`) |
| `walk_dispatch_instructions` | ~27000 (§4) | 6045; 6349 after the Phase 5 performance pass | 9068 | callgrind's instruction count of the same `walk` (§4) | nightly (`xtask bench`) |
| `equip_dispatch_ns` | — (§4) | 2814 (2344 again); 1966 after the Phase 5 performance pass | 4221 | wall time of one `wear` with a swap through the shard (§4) | nightly (`xtask bench`) |
| `equip_dispatch_instructions` | — (§4) | 31246; 24676 after the Phase 5 performance pass | 46869 | callgrind's instruction count of the same `wear` (§4) | nightly (`xtask bench`) |
| `skill_dispatch_ns` (one `u_s` on a monster) | — (phase 5 D102) | 2329 (2311 again); 1817 after the Phase 5 performance pass | 3494 | wall time of one `bench_rearm` and `u_s` through the shard (§4) | nightly (`xtask bench`) |
| `mate_attack_ns` (one `suctl` on a monster) | — (task 6.6) | 2044 (2061 and 1861 again) | 3066 | wall time of one `bench_mate_rearm` and `suctl` through the shard (§4) | nightly (`xtask bench`) |
| `buff_cycle_ns` (one card landing over itself) | — | 699 (697 again); 628 after the Phase 5 performance pass | 1049 | wall time of one `bench_buff 4` through the shard (§4) | nightly (`xtask bench`) |
| `hit_pipeline_instructions` (player → monster, full gear, trace off) | — (phase 5 D102) | 3700; 3029 after the Phase 5 performance pass | 5550 | callgrind's instruction count of one `rules::combat::hit` (§4) | nightly (`xtask bench`) |
| `stat_recompute_ns` (full gear, warm; transformed since task 6.3) | — | 1189 (1117 again); 856 after the Phase 5 performance pass; transformed with its card's points (task 6.3): 1122, 1154, 1509 | 1784 | wall time of one `StatSheet::rebuild` (§4) | nightly (`xtask bench`) |
| `ai_tick_allocations` (per map tick, 200 monsters chasing 100 players, each with a pet since task 6.6) | 0 | 0 (0 with the pets) | 0 | counting allocator around `StepBench::tick` after a minute's warm-up (task 5.3) | every pull request |
| `ai_tick_ns` (one instance's map tick, 200 monsters chasing 100 players who walk back and forth, p99) | 2000000 (plan §11) | 57329 (17000–57000 over eight runs); 90918 and 78779 at batch B's council fixes (monsters cast and fight; one at a time); with a pet for each player (task 6.6) 96509 to 117089 over six runs against 63550 to 114654 without, interleaved on a loaded machine (load 7 to 8 of 12 cores; single runs up to 173197) | 136377 (re-based, brain; not changed at 6.6) | `bench_ai_tick`, the tick alone (`StepBench::tick`), synthetic field (task 5.3, [`../monsters/ai.md`](../monsters/ai.md) §7) | nightly (`xtask bench`) |
| `path_search_ns` (one A* search at its 4,096-cell cap, 350 × 401 grid) | — | 391635; 147776 after the Phase 5 performance pass (packed-`u64` 4-ary heap) | 587453 | `bench_path_search` (task 5.3) | nightly (`xtask bench`) |
| `busy_map_tick_p99_ns` (the shard step p99, 100 bots patrolling among 200 monsters) | 2000000 (plan §11) | 196607 (212991, 196607 again); 294911 and 327679 at batch B's council fixes (the monsters now hit the bots); with a pet for each bot (task 6.6) 425983 and 393215 | 442367 (re-based, brain; not changed at 6.6) | `metrics` after the swarm's third phase (§7, task 5.3) | nightly (`xtask bench`) |
| `durable_answer_ms` (a durable action to its released answer, p99 of 200, PostgreSQL) | 50 (plan phase 7) | 19.8 in a debug build (p50 2.1) at task 7.2; the optimised first measurement re-bases it | 50 (the plan's ceiling until the nightly's first optimised number) | `cases::budgets::durable`: one bot, `economy.attempt` over MCP until the bot reads the held `gold` ([`../economy/durability.md`](../economy/durability.md) §5) | nightly (`xtask bench`) |
| `step_p99_ns` (100 bots, each walking twice a second) | 2000000 | 122879 (57343 before batch B, walks no system handled) | 184319 | `metrics` after the swarm (§7) | nightly (`xtask bench`) |
| `content_version_unshared_bytes` (a version kept after one portal changed) | — | 2255 (of 8043); 2983 (of 70740) with the game data; 3559 (of 192500) with format 6's synthetic content (task 8.1: six more files at 40 bytes each in the version's map of files, a seventh map in the portal index) | 4036 (re-based, brain: the headroom over the measure kept at format 4's × 1.134) | `Content::unshared_bytes`, simulator (§8) | every pull request |
| `content_version_unshared_bytes_item` (a version kept after one item changed) | — | 16327 (of 70740); 24329 (of 192500) at task 8.1 (the synthetic `items/01.toml` grew with every phase) | 24490 | `Content::unshared_bytes`, simulator (§8) | every pull request |
| `content_load_full_ms` (the full content from files) | 500 (D48: the binary cache's trigger) | 34.1 (maps only); 374 with the game data (task 4.3); 185.2 after the Phase 5 performance pass (parallel parse, skipped initial diff, linear text report) | 500 (ceiling, D48) | `content::load` in the live test's process, median of 3 (§8) | nightly (`xtask mem`) |
| `content_text_bytes` (every language) | — | 18244163 | 27366245 | `Texts::heap_bytes` of the full content (§8) | nightly (`xtask mem`) |
| `content_reload_one_ms` (one portal, full content, every shard settled) | 50 (plan §11) | 10.9; 10.4 with the game data | 17 | `content.apply` over MCP, median of 10 (§8) | nightly (`xtask mem`) |
| `item_reload_one_ms` (one item's stats, full content, 100 bots wearing it, every shard settled) | 50 (plan §11) | 25.5 (nobody wearing it); 33.3 with 100 wearers (task 4.7) | 38 | `content.apply` over MCP after the file is written, median of 10 (§8) | nightly (`xtask mem`) |
| `content_commit_step_ns` (a shard's commit step, 100 bots) | — | 4000 (2000 and 4000 again) | 10000 | the reports' `shard_steps`, the longest (§8) | nightly (`xtask bench`) |
| `reload_step_p99_ns` (100 bots walking, a reload every 2 s) | 2000000 | 196607 (147455, 131071 again) | 294910 | `metrics` after the swarm's second phase (§8) | nightly (`xtask bench`) |

**Monsters on the full content** (task 5.2; `every_map_of_the_full_content_with_its_monsters`, on `data/` (or the folder
`NOSVIBE_FULL_CONTENT` names), in every `xtask check` and `xtask mem`, reported, not gated): every map with placements opened at once with all of them, the
worst case of the maps a server keeps warm (a server opens a map at its first visitor and drops it after the idle
time, D82). 2026-12-08, the placements from the capture: 216 maps, 11,478 monsters and 1,206 NPCs of 913 kinds hold
3,264,808 bytes in the world (`full_maps_heap_bytes`): 257 bytes per monster or NPC with its client ID and spatial
index entries and its share of the 913 sheets (`full_maps_bytes_per_entity`), 15,114 bytes per map on average, 86,840
for the largest (`full_maps_largest_map_bytes`). (2026-12-06, on the earlier placements: 214 maps, 14,578 monsters and
1,175 NPCs of 936 kinds, 2,668,272 bytes, 169 per entity, 58,976 for the largest map.) The plan's own `full_maps_rss_bytes` (the live server's resident size after every
map was opened and idled out) is not measured yet: the live swarm with monsters (task 5.3, §7) runs on the synthetic
content.

**The AI on the full content** (task 5.3; `bench_ai_tick` on `data/`, reported, not gated): the busiest
map by hostile placements (260: 438 monsters on 350 × 401 cells) with 100 players on its hostile placements' cells,
walking back and forth: 382 monsters engaged, the tick's p99 63–75 µs (`ai_tick_full_content_ns`). The path scratch
for that grid is 842 KB per shard once a monster there searched.

*Here:* the idle session sits at 86 % of its ceiling: the ceiling is its budget (0002 never goes above it). Its bulk
is the connection's buffers (lobby, `net` queues, the decoder), not the world's entity (176 B); worth a look before
Phase 4 adds per-session state. The extra channel's RSS is a few pages, below what a reading resolves (a second run
measured 0, against a budget of 1.5 × 63 KB): the × 1.5 rule would gate on noise, so its budget is the plan's ceiling,
5 MiB, until a measurement is stable, and the allocator's bytes per extra channel are reported beside it
(`extra_channel_heap_bytes`, reported only). *Here: a gate that fails on a page more is not a gate.*
The player's entity grew by its inventory box (task 4.4, D62: boxed on `Player`): a bench player carries no item,
so the 96 bytes added (176 to 272, measured) are the box and the empty inventory (its item list, tattoos and
events); each item held adds its place and instance to the list, and its lines when it has any. Budget 408 (× 1.5 of
272, D33).
The full content's start time is gated at the plan's ceiling, 2000 ms, not at × 1.5 of its one reading (155 ms): it
reads 779 grids from the disk, and a night when the machine is loaded must not fail it. *Owner, D33: the budgets are
regression alarms, not targets; the start time is reported beside the ceiling.*

*Task 3.7 (D53), first measured 2026-12-04 on the agent machine, optimised.* The commit step is read from the
reports, in microseconds: three runs read 4, 2 and 4 µs, so × 1.5 of the first is one tick of the reading above it.
Its budget is 10 µs, the smallest that a tick of noise does not fail (*here*, as `extra_channel_rss_bytes`). The
one-portal reload sits far below the plan's 50 ms; the full content's load far below the 500 ms that would bring the
binary cache (D48).

*Task 4.3 (D71), measured 2026-12-05 on the same machine, optimised, on the owner's full content (779 maps, 7,820
items, 2,787 cards, 1,965 skills, 2,724 monsters, 248,500 texts in 8 languages).* The first reading of the load was
1,242 ms and of the reloads 69 ms (portal) and 124 ms (item): each entry's line was counted from the start of its file,
and every prepare rebuilt the texts' report; both fixed (`content: load and reload the full content in time`), the
load is 374 ms, under the 500 ms that would bring the binary cache, so D48 stays deferred. Its budget is the ceiling:
× 1.5 would pass it. The full content's idle resident size, 98.4 MB (heap 48.3 MB: texts 18.2 MB, grids 11.5 MB, the
game data's tables most of the rest), is gated at the plan's 120 MiB for the same reason; it sits at 78 % of it, so
the memory of later kinds (drops, spawns, shops) needs a look before they land. *Phase 7 batch A (council P7A N16, measured
2026-12-07, same machine):* the format-5 parts cost 0.3 MB of heap on the full content (dialogs and shop signs 202 KB,
shops 27 KB, the upgrade tables 80 KB, recipes 1 KB); the idle heap is 49.38 MB at the batch's head and after its
fixes alike. The idle resident size is not: three readings of the same build gave 91.6, 103.1 and 107.3 MB (the
batch's head 103.0 MB), the allocator's retained pages varying by run; the reading of 106.8 MB against Phase 6's
84.6 MB is that spread, not a kind's memory. Nothing was trimmed: packing the dialogs would save under 0.2 MB. The full content's start is 462–564 ms
(budget the ceiling, unchanged). The one-item reload has no wearers yet: the 100 bots wearing the item of D71 come with
the inventory and the sheet (tasks 4.5 and 4.6), which gain the measurement then; the budget stays until that number
replaces it.

*Task 4.7 (D71), measured 2026-12-05 on the same machine.* The stats system's numbers: a rebuild of full gear (both
weapons with shells and runes, armour, jewellery with cellons, a fairy, two tattoos; `cases::sheet::synthetic_gear`)
allocates nothing once warm and takes about 1.2 µs optimised; one `wear` with a swap by a geared player (the equip
rules, the move, its item events, `Equipped`, the rebuild, `ivn`, `equip`, `eq` to the ten players of the map and
`sc`) allocates nothing and takes about 2.3–2.8 µs (31,246 instructions: a rebuild is most of it). The plan's 2 µs is
a typical packet's; an equip is rare and its budget is its own (× 1.5, D33). The player's entity grew by the stats
box's pointer (272 to 280 bytes); the sheet itself, measured apart (`stat_sheet_bytes`: 1.6 kB inline and its lists,
5,040 bytes with full gear), would be above the entity's whole ceiling, so the entity's budget leaves it out
(`docs/spec/stats/api.md` §1). The one-item reload now has its 100 wearers (bots on the full content's start, each wearing the
first item of the first items file, `player.items` checked): 33.3 ms, inside its budget of 38 (25.5 without wearers):
the stats system rebuilds the 100 sheets and sends their windows before the shard settles. The budget stays.

## 2. What runs where

- **Every pull request**: the tests in `crates/testkit/tests/cases/budgets.rs` (not ignored). They are part of
  `xtask check`'s `nextest`, and each checks its number against `xtask/budgets.json` (`testkit::budgets::check`).
  `xtask mem --sim` runs them alone and prints the numbers beside their budgets. *Plan.*
- **Nightly** (`.github/workflows/budgets.yml`, the self-hosted runner, after the nightly check): `xtask mem` (the
  simulator's again, then `crates/server/tests/cases/budgets.rs::memory`, release) and `xtask bench`
  (`bench_packet_dispatch` and `server … budgets::step`, release, then `benches/`'s `dispatch` under callgrind). The
  live ones need PostgreSQL (`persistence::scratch`) and start the `server` binary on free loopback ports, isolated
  from the caller's `NOSVIBE_*` variables (`testkit::server`: a shared database's URL never reaches it); the
  instruction count needs valgrind and `iai-callgrind-runner` 0.16.2 (the workflow installs the runner when missing).
  *Plan.*
- **Not measured, said**: each of `xtask mem` and `xtask bench` ends with the gates of the plan's table it did not
  measure on this machine and why (`budgets: NOT MEASURED: …`), also written to
  `target/budgets/not-measured-<command>.txt`, which the nightly workflow shows as warnings. Today: in a checkout
  without `data/` (and no `NOSVIBE_FULL_CONTENT`), the full-content gates (the walking budgets are measured since batch B). A missing
  gate is never a silent pass, and neither is a missing budget: `xtask mem` and `xtask bench` refuse to run when a
  measurement they require has none in `xtask/budgets.json` (council K12). *Here.*
- Each measuring test writes its numbers, one file each, to the folder `NOSVIBE_MEASUREMENTS` names; `xtask` sets it
  to `target/budgets/<run>/`, prints every number (with "reported only" for those without a budget: step count,
  swarm actions, enter p99…), and fails when a budgeted number is over or missing. *Here.*
- **The full content** (D26): the repository's `data/` (`NOSVIBE_FULL_CONTENT` names another folder when set and not
  empty; its `client/` and `importer/` are not copied). `xtask mem`'s live test starts the server once more on it, after the synthetic measurements, and gates its start
  time and idle resident size under keys of their own (`full_content_*`); every other measurement stays on the
  synthetic content, so its numbers compare across nights and machines. The full content's grid bytes and allocator
  bytes are reported beside them. First measurement 2026-12-04: 779 grids (11.5 MB of cells), 103 ms to start,
  21.7 MB resident. *Here.*

## 3. Allocations on the hot paths

- `telemetry::CountingAllocator` wraps the system allocator: per thread, in `const` thread-locals (no atomics, no
  contention), allocations and bytes, a reallocation counted as one allocation and one free; per role (`shard`,
  `network`, `other`), in relaxed atomics on their own cache lines. A test binary installs it with
  `#[global_allocator]`; `testkit`'s does, and the `server` binary does (two thread-local updates and two atomic
  additions per allocation, on paths that allocate rarely by design). The shard threads name themselves `shard`, the
  network runtime's workers `network`. *Plan §11: "per-subsystem byte counters".*
- `testkit::budgets::StepBench` drives one shard with the game's systems as the host does: `handle(Packets)`, due
  timers, ticks, flush, take of the messages; no transcript, no codec, so only the shard's work is counted. It warms up
  past one save interval (every player's first periodic save fires once: the timers' free list grows once) and 100
  steps, then counts 1000 steps on the calling thread. *Here: found that the first timer to fire grows the timers'
  free list (16 bytes, once): a warm-up, not a per-packet cost.*
- `inbound_packet_allocations`: lines whose header no system handles (`bench_unknown`): the inbound queue swap, the
  header lookup, the counters. (Before batch B these were `walk` lines; movement handles those now.)
- `mv_broadcast_allocations`: the bench system (`testkit::budgets::bench_system`) answers `bench_mv <x> <y> <check>
  <speed>` like movement answers `walk`: the player moves and `mv` (the real `packets::movement::Moved`) goes to the
  nine others of the map, written once and appended per session. It measures the engine's parse, dispatch and
  broadcast path alone.
- `equip_allocations` (task 4.7): `StepBench::geared`: ten adventurers of level 99 wearing a full set (the probe's,
  `testkit::probe::gear`) and carrying a spare of their main weapon in the equipment pocket's slot 0; each sends
  `wear 0 0` (`testkit::budgets::WEAR_SWAP`), which swaps the two (the worn one has a shell line and a rune, so each
  wear changes the window and sends `sc`). The test checks no line was refused. Measured 0 at once.
- `stat_recompute_allocations` (task 4.7): `StatSheet::rebuild` of full synthetic gear (`cases::sheet::synthetic_gear`),
  1000 rebuilds after 10 to warm the sheet's buffers.
- `hit_pipeline_allocations` (phase 5, task 5.4): `testkit::budgets::HitBench`: a level-99 adventurer in the probe's
  full set (its sheet built once) hits a level-60 monster (hidden defence on, defence, resistances, a buff layer) with
  the first synthetic skill that has effects, rolls drawn from a seeded `world::Rng` (crits, procs and the range vary);
  2000 hits after 10, tracing off. The test checks the hits deal varying damage. Measured 0 at once: the pipeline
  keeps its procs and actions in fixed arrays on the stack (`docs/spec/combat/damage.md` §6).
- `skill_dispatch_allocations` (phase 5, task 5.6): `StepBench::fighters`: one player who knows the synthetic skills
  on the town, a monster of kind 1 east of it (`bench_target 1`: it never dies); each step `bench_rearm` (the
  player's cooldowns dropped, every HP set high) then `u_s 0 3 2` (skill 200 on the monster): the checks, `ct`, the
  hit context and the pipeline, the damage path and `Damaged`, `su` to the instance, the cooldown. 1000 steps after
  100; the test checks the last use landed and no line was refused. Measured 0 at once: the skill's effects go into
  a stack array, the area's targets into one, the packets through the engine's buffers (`docs/spec/combat/hits.md`
  §1).
- `mate_attack_allocations` (phase 6, task 6.6): `StepBench::with_pets`: one player on the town who knows the
  synthetic skills, with a pet of the synthetic monster 1 in its team (HP and MP set high), a monster of kind 1 east
  of it (`bench_target 1`); each step `bench_mate_rearm` (what `bench_rearm` does, and the pet's basic attack and
  skill ready again, its HP and MP high) then `suctl 0 1 <pet> 3 <monster>` (`StepBench::mate_attack_line`): the
  companions' checks (owner, pet, target, reach, the pet's skill by its rate or the basic attack), `eff` and `pst` to
  the owner, `Event::MateAttacks`, then combat's pipeline (the companion side), the damage path and `su` to the
  instance. 1000 steps after 100; the test checks the pet's attack landed (its cooldown runs) and no line was
  refused. Measured 0 at once (`docs/spec/companions/combat.md`).
- `buff_cycle_allocations` (phase 5, task 5.7): `StepBench::fighters`: one player on the town with card 4 of the
  synthetic content running (attack +10 for 5 s); each step `bench_buff 4` (`CardApplied` from the bench system, as a
  skill's or a proc's card): the card's group checked, the running card ended and started again (its slots copied into
  the player's running buffs), `bf`, `BuffsChanged`, the sheet rebuilt with its `buff` source and what changed of the
  window sent. 1000 steps after 100; the test checks the card runs and no line was refused. Measured 0 at once: the
  running buffs' lists keep their capacity, the sheet refills its own buffers (`docs/spec/combat/buffs.md` §8).
- `npc_request_allocations` (phase 7, task 7.3): ten players on (18, 3) of the town, two cells from its NPC (client ID
  1, dialog 100); each round one sends `npc_req 2 1` (the reach, the placement's dialog, `npc_req 2 1 100`,
  `NpcTalked`) or `n_run 2 0 2 1` (the button checked against dialog 100, the kind's handler run as its system, the
  window recorded in the interaction box, `wopen 1 0`). The test checks no line was refused and every player's window
  is open. Measured 0 at once: the box is allocated by the first window and kept.
- `buy_allocations` (phase 7, task 7.4): `StepBench::shoppers`: ten players on (18, 3) of the town with 100,000,000
  gold and one of the material 1200 in their etc pocket, tab 1 of the NPC's shop listed once; each round one sends
  `buy 2 1 1 1` (the window, the reach, the version, the row, the tax, room on the stack, the gold path, the item
  stacked and logged, `s_memo`, `gold`, the slot's `ivn`) or `sell 2 1 2 0 1` (the same back). The test checks no
  line was refused and every buy and sale changed the gold. Measured 8.56: the handlers allocate nothing of their own
  but the texts the save carries and the client reads, which no warm buffer can hold: the gold event's and the item
  event's source and detail (`npc shop 1 buy`, the JSON detail; each formatted, then boxed by the log) and the shop
  log's line (`You bought 1x …`). A stacked item takes no item number. The plan's "0 beyond the listing's output"
  did not count the logs (D140, D142): every economic change carries them.
- `upgrade_attempt_allocations` (phase 7, task 7.5): `StepBench::upgraders`: ten game masters on (18, 3) of the town
  with 10,000,000 gold, two swords in the equipment pocket and stacks of the protection scroll and the +0 row's
  materials, the NPC's upgrade window open; each round one sends `bench_force` (its next attempt fails, without the
  command's path) and `up_gr 20 0 0`: the gate (the window, the NPC in reach), the busy check, the row, the cost
  checked and spent (the gold path and its gold event, three kinds of items and their events), the roll, the sword
  kept with its `changed` event, the answer held (`gold`, three `ivn`, `shop_end`, `eff`, the chat and middle lines,
  the end of the animation, the last three also to the map), the save sent at once; the bench answers every save as
  stored in the same step, so the answer is released. The test checks no line was refused, every sword kept and no
  answer still held. A forced failure with the scroll, not a forced success: the synthetic table has three rows, a
  success would run out of them in three attempts, a protected failure repeats with the same path. Measured 39, then
  28 once an event's detail is written on the stack and boxed once (`attempt::Detail`): what is left is the five
  events' source and detail (by design: each is stored text), the held answer's bytes (grown as packets are held)
  and the save's snapshot; the plan's "the held answer and the snapshot only" did not count the events (D142).
- `walk_allocations`: movement's own `walk` (`testkit::budgets::WALK_EAST`, `WALK_BACK`, `WALK_TOO_FAR`): ten
  players walk one cell and back, each accepted walk checked (speed, cell, distance), answered with `cond` and shown
  to the nine others as `mv`; one walk in fifty goes 11 cells, refused with `cond` and `tp` to the map. The test
  checks every player's walks were accepted and no line was refused. Measured 0 at once: the walk path allocated
  nothing to fix (`movement.md` §6).
- `transform_allocations` (phase 6, task 6.2): `StepBench::transformers`: ten players on the town wearing a card
  of morph 2; each round `bench_sp_rearm` (the bench system clears the cooldown and starts the bar as ended) and
  `sl 1` (the checks, `sp`, `c_mode`, `guri 6`, `eff` and `stat` to the map), then `sl 0` (turning back: `c_mode`,
  the chat line with the seconds, `sd`). The transformation's `Box` is its one allocation by design (plan D107: a
  player who is not transformed pays one pointer), so the test checks the rounds' allocations less one per round.
  Measured 1 per round at first (the seconds' chat line was `format!`ed): written on the stack since
  (`crates/systems/specialists/src/messages.rs`), 0 now.

## 4. Time of one packet

`bench_packet_dispatch` (ignored; `xtask bench`, release): 10 000 warm steps, then 200 000 steps of one `bench_mv`
each, mean wall time per step: queue, parse, dispatch, move, `mv` to nine, flush. `bench_walk_dispatch`: the same
with movement's own `walk` (`walk_dispatch_ns`): its checks and the walker's `cond` besides. `bench_equip_dispatch`
(task 4.7): 100 000 `wear` swaps of [`equip_allocations`](#3-allocations-on-the-hot-paths)'s geared players
(`equip_dispatch_ns`); `bench_stat_recompute`: 200 000 rebuilds of full gear, transformed with card 50 at level 10 and 5 points in each kind (`stat_recompute_ns`);
`bench_skill_dispatch` (task 5.6): 100 000 steps of [`skill_dispatch_allocations`](#3-allocations-on-the-hot-paths)'s
`bench_rearm` and `u_s` after 10 000 (`skill_dispatch_ns`; budget × 1.5); `bench_mate_attack` (task 6.6): 100 000
steps of [`mate_attack_allocations`](#3-allocations-on-the-hot-paths)'s `bench_mate_rearm` and `suctl` after 10 000
(`mate_attack_ns`: 2044 ns, 2061 and 1861 again, against 1742 for `skill_dispatch_ns` in the same runs; budget
3066, × 1.5); `bench_buff_cycle` (task 5.7): 100 000
steps of [`buff_cycle_allocations`](#3-allocations-on-the-hot-paths)'s `bench_buff 4` after 10 000 (`buff_cycle_ns`;
budget × 1.5).

`hit_pipeline_instructions` (phase 5, task 5.4; `xtask bench`): `hit_pipeline` in the same file, one hit of
[`hit_pipeline_allocations`](#3-allocations-on-the-hot-paths)'s bench after 200 warm ones: 3700 instructions, budget
5550 (× 1.5). With tracing off the trace costs one call to `Trace::enabled` per hit and a branch per stage.

`packet_dispatch_instructions`, `walk_dispatch_instructions` and `equip_dispatch_instructions` (`xtask bench`): the
same steps counted by callgrind (`benches/benches/dispatch.rs`, `iai-callgrind` 0.16.2, one benchmark function each,
`packet_dispatch`, `walk_dispatch` and `equip_dispatch`; `xtask` writes each function's count as `<function>_instructions`): ten players on the synthetic
town, warmed as above (200 packets), then one packet whose step is counted, the shard handed back so its drop is
not. An instruction count does not move with the machine's
load, so it catches a slower path on a noisy night. `benches/` is its own workspace (like `fuzz/`): the pull request
gate never compiles `iai-callgrind`; its licences are checked by the nightly workflow (`cargo deny --manifest-path
benches/Cargo.toml`). *Plan §11 ("instruction counts of the `walk` path"), D26.*

The plan's ceiling is a time, 2 µs; an instruction count has none of its own. At the agent machine's measured rate
for this step (4429 instructions in 325 ns, about 13.6 per ns), 2 µs is about 27 000 instructions: the budget,
first measurement × 1.5 (0002), 6644, sits far below it. Two runs gave 4429 both (callgrind counts exactly). The
count is a regression alarm, not a target (D33, open question 2 settled). *Here: the ceiling in instructions follows
from the two measurements of the same step.* Movement's `walk` measured 6045 instructions and 446 ns (13.6 per ns
again): budgets 9068 and 669, far below the ceiling. The bench system's packet counts 4761 since batch B (the
engine grew by then), inside its budget of 6644.

## 5. Maps idle out

The simulator with 5 channels on one shard: 20 characters, one per map of the synthetic content per channel, enter
(20 instances warm), leave, and the virtual clock passes the idle time plus a second: every instance is dropped. The
cycle runs twice; the world's `heap_bytes()` after the second equals the first (tables keep their capacity for the
next visitors: a one-time cost, not per map). *Plan: "bots warm 20 maps, leave, virtual time advances".*

## 6. Memory, live

- `idle_server_rss_bytes`: `memory`'s `resident_bytes`, 1 channel, no player: the median of five readings 200 ms
  apart, from one second after the start.
- `extra_channel_rss_bytes`: the same with 3 channels (2 shard threads), minus the first, halved; floored at 0. Its
  budget is the ceiling (§1). `extra_channel_heap_bytes` (reported only): the allocator's live bytes the same way.
- `idle_session_bytes`: one warm-up bot enters first (the map instance, tables), then the allocator's `live_bytes`
  (every role) before and two seconds after 100 more bots are in the world idle; the difference over 100. It counts
  everything a session holds: the lobby's session, the connection's queues and decoder, the world's entity.
- `start_ms`: from spawning `server run` to its login port accepting a connection (content loaded, database
  migrated, shards started).

- **Debug builds** (*here*, task 4.3): the live test's times and resident sizes (`start_ms`, `idle_server_rss_bytes`,
  `extra_channel_rss_bytes`, the `full_content_*` and reload times) are gated in the optimised build `xtask mem` runs,
  and only reported in a debug one (`cargo nextest run -p server --run-ignored only`): a debug `server` binary is
  slower and its code alone adds megabytes of resident pages (the synthetic idle server reads about 17.6 MB in debug,
  12.6–12.7 MB optimised, against a budget of 14.4 MB set on the optimised binary). The heap measurements
  (`idle_session_bytes`, `content_text_bytes`) are gated in both.

## 7. Step time and the swarm

- **Step**: everything a shard thread does between two waits on its inbox: the messages (at most the budget), due
  timers and ticks, the flush, what the step asked of the host. The wait is not part of it. Each step's wall time goes
  into a `telemetry::Histogram` (log-linear buckets, 8 per power of two: a percentile is at most 12.5 % above the
  true value; recording allocates nothing).
- `metrics` answers per shard thread since its start or `metrics.reset`; `memory` the allocator, resident size,
  grids and world estimators (`commands.md` §7). `metrics` runs inside a step (a message of the inbox), so it
  answers the step times and the shard's counters (packets, unknown packets, ...) as of one boundary, the end of the
  last completed step: a step still running (its packets counted, its time not yet) never shows in one without the
  other. *Here (council K11): the step gate reads both from one answer.*
- **Swarm** (`testkit::swarm`): bots sign in with existing accounts, enter a channel, create a character when the
  account has none, enter the world and read everything; between `Swarm::enter` and `Swarm::leave`, `Swarm::act`
  makes each do what its `Behaviour` says once per period, spread over the period by bot number. `Idle`, `Walker`
  (two cells, back and forth) and `Patrol` (a closed ring of cells, one cell of it per step, bot `n` starting `n`
  cells along it, so the bots of a map walk different cells at once; `Patrol::town`: six cells around the middle of
  the synthetic town, each at most two cells from the next and four from the start point) exist.
- **The fight swarm** (`swarm` binary of `testkit`, [`swarm.md`](swarm.md)): waves of levelled, geared bots fighting
  one boss on a running server, printing the server's CPU, memory and step times every second. A proof of concept to
  watch in the client, not a budget.
- `step_p99_ns`: 100 bots (fixtures on the town), `metrics.reset` after they entered, then `Patrol::town` every
  500 ms for 10 s: every walk checked by movement, answered with `cond` and shown to the 99 others as `mv`. It counts
  only under the planned load: the swarm must have sent at least 90 % of the planned 2000 actions, no bot lost,
  every bot still in the world when `metrics` is read, `metrics` is read once the shard handled every action sent
  (its packet counters, from a baseline taken before the walk; up to 5 s), and the walks were accepted: every bot
  stands on the ring afterwards, the bots read at least 90 % of the walks' `mv`s, counted by header (`SwarmReport::
  moves`, not all packets: refused walks answer `cond` and `tp`, which would pass a count of everything), and no `tp`
  at all (`SwarmReport::teleports`: a refused walk, a lighter load). A swarm that fell behind would measure p99 under
  a lighter load and pass. `swarm_actions`, `swarm_actions_planned`, `swarm_received` and `swarm_moves` are reported
  (council B R9). The budget gates the optimised build
  `xtask bench` runs; the same test in a debug build (`cargo nextest run -p server --run-ignored only`) checks the
  load conditions and only reports p99 (several times the optimised one). *Here.* First measured with walking bots
  2026-12-04: 1999 of 2000 walks sent, 199 900 packets read (a `cond` and 99 `mv`s each), p99 122 879 ns (p50
  57 343 ns), against 57 343 ns before batch B, when the walks were packets no system handled. Its budget is re-set
  by 0002's rule: 184 319 ns, a tenth of the plan's 2 ms. *Plan; D33.*
- **Among monsters** (task 5.3, plan "Budgets": the swarm with monsters): after the reloads, `monster.spawn` puts 200
  monsters of the synthetic kind 1 (hostile, notice range 5) around four bots in the town, 50 at a time, and the bots
  patrol as in the first phase for 10 s while the monsters notice, chase and attack them, each step batch an `mv` to
  the 100 bots. Since task 6.6 each bot first gets a pet in its team (`mate.add`, the synthetic monster 1, standing
  where the bot was): the monsters take the companions of the bots they notice as targets too
  (`docs/spec/monsters/ai.md`), and a pet they kill goes to the kennel. No bot is lost, the swarm sends at least 90 % of its walks, no fault. `busy_map_tick_p99_ns` is the
  shard step's p99 under that load (`monsters_swarm_actions` and `monsters_swarm_received` reported). First measured
  2026-12-06: 196 607 ns (212 991 and 196 607 again), about 455 000 packets read by the bots in the 10 s; budget
  294 910 ns. *Plan; 0002.*

## 8. Content reload (task 3.7, D53)

- **`content_version_unshared_bytes`** (`crates/testkit/tests/cases/budgets.rs`, every pull request): the synthetic
  content, its first portal disabled (`portals/portals.toml` edited), prepared; the first version's
  `Content::unshared_bytes` beside the new one: what keeping a retained version costs (the portals' file, its document,
  the portals' table, the index by map, the map of files). The grids, maps and world settings are shared (the test
  checks the unshared bytes leave the grid bytes out). `content_version_heap_bytes` is reported beside it.
- **`content_version_unshared_bytes_item`** (the same file, every pull request; D71): the synthetic content, the
  sword's price changed in `items/00.toml`, prepared; the first version's `Content::unshared_bytes` beside the new
  one: one chunk (D58): the items file, its chunk (each definition's nested lists, the line numbers, the chunk's
  coverage counts) and the item table's chunk list; the other items file and every other table are shared. Each
  definition kind counts its own nested heap (`HeapBytes` in `content::chunk`), the upgrade tables theirs, so the
  numbers are what the version holds, not a guess per row. First measured 2026-12-05: 16327 bytes of 70740; budget
  × 1.5 (D33). *Plan (D71); here for the place.*
- **`content_load_full_ms`** (`crates/server/tests/cases/budgets.rs::memory`, on `data/`):
  `content::load` of the full content (read, parse, validate, digest: `prepare` from the empty version) in the test's
  process, the median of three. Not read from the server's start, which migrates and binds as well
  (`full_content_start_ms` is that). *Plan (D53); here for the place.*
- **`content_reload_one_ms`** (the same test, on the full-content server): the overlay disables the first portal of
  the folder's portals file, then `content.apply`, timed over MCP until every shard settled (rescan, prepare, dry run,
  commit, reconcile, report), then the overlay is cleared and applied again; five pairs, the median of the ten. A first
  apply before them reads every file once (the first rescan's cost is not a reload's). *Plan (D53).*
- **`content_text_bytes`** (the same test, beside `content_load_full_ms`): `Texts::heap_bytes` of the full content
  loaded: every language's text files (the bytes are the version's files, kept for the reads), their key indexes and
  the BCard templates. *Plan (D71).*
- **`item_reload_one_ms`** (the same test, on the full-content server): the server runs on a copy of the content
  folder (hidden entries left out); the first item of the first `items/` file gets another `job_level` (an
  `item_stats` change, the part worn items are reconciled for), written into the copy, then `content.apply`, timed
  over MCP until every shard settled; then the file is written back and applied again; five pairs, the median of the
  ten. Not an overlay: an items file of the full content (up to 430 KB, `items/00.toml` 360 KB) passes the control
  endpoint's 256 KiB body limit (§9, question 5). *Plan (D71).*
- **The swarm under reloads** (`step`, after its first phase, same bots): `metrics.reset`, then the bots patrol for
  10 s as in §7 while a thread applies, every 2 s, an overlay that alternates between the town with its first portal
  disabled, its music changed and a cell off the ring blocked, and the folder's town (overlay cleared), ending on the
  folder's. Every apply must be `applied` with every shard `settled` and no fault; the swarm must send at least 90 % of
  its actions, lose no bot, have every walk accepted (no `tp`), and be sent the portal's `gp` again
  (`SwarmReport::portals`); the shard must handle every action, count no new fault and hold every bot;
  `content.check` finds no violation. `reload_step_p99_ns` is the step p99 then; `content_commit_step_ns` the longest
  of every reload's shard commit steps (`timings_us.shard_steps`). Both timed ones are gated in the optimised build
  only, as `step_p99_ns` (§7). *Plan (D53: "no bot may be disconnected or faulted").*
- No allocation per `walk`, `mv` or packet with views: the existing gates (§3), unchanged.

## 9. Open questions

1. *Settled (owner, 2026-12-04):* the full-content numbers run nightly on the runner's read-only checkout (§2, §1).
2. *Settled (owner, 2026-12-04, D33):* the budgets are regression alarms, not targets ("we should not fight for any
   2us"): the time stays the gate against the plan's ceiling and the instruction count an alarm beside it, both at
   first measurement × 1.5; neither is tightened, and no effort goes into winning microseconds below them.
3. *Settled (task 2.13):* the walking budgets (allocations per `walk`, the `walk` path's time and instruction
   count, step p99 with 100 walking bots) are measured since batch B (§1, §3, §4, §7).
4. Timed numbers depend on the machine's load (another build in the other slot): the nightly runs alone at night; a
   noisy night may need a re-run before a budget is called broken.
5. **Overlays of large files.** `content.overlay` carries a file in one MCP request, and the control endpoint takes
   bodies up to 256 KiB: an items file of the full content (one per thousand items, up to 430 KB) cannot be overlaid,
   only written to the folder. Phase 4 plans files of about 120 KB (D57); the client's dense thousands make them larger.
   Either the limit grows for `content.overlay` or the files split; not decided here.
6. **The transformed sheet's size.** *Settled (council P6A, brain):* transformed with its card the full set's sheet
   grows to 10640 bytes (its contribution lists hold the card's definition, effects, levels and bonuses); it has its
   own gate, `stat_sheet_transformed_bytes`, at 1.5 × that first reading (15960, D33: never tightened later), and
   `stat_sheet_bytes` stays the untransformed set's.
7. **`social_bytes_per_player`'s ceiling.** The plan's budget table writes 256 for it as "first measure × 1.5"; the
   first measure (task 8.2) is 304 for a player with a full social state (ledger part 64 bytes, a blacklist of ten,
   a family summary with a 12-character name, a group, two invitations), so the budget is 456 by the plan's own rule.
   A player with none of the side-table entries measures 64. Whether the plan meant a lighter player (fewer blacklist
   entries) or the 256 should hold (the cache's blacklist kept as a sorted boxed slice, the mute and the cooldown as
   4-byte times) is the owner's call.
