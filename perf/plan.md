# Performance Pass Plan

Baseline commit: `1dd4cb14fe03e063df0938b55061862de22fd17c` (`perf/baseline.json`).

## 1. Profile Summary & Root Causes

### A. Step spikes (`docs/later.md` item 4)
Instrumenting `ShardHost::run` (`crates/runtime/src/host.rs`) for every step >= 1,000 us on the full-content release server (200 bots on map 1 + 100 bots on maps 2/20) revealed:
- **Not timers, not saves, not reconcile, not inbox**: `tim=0..2 us`, `rec=0..1 us`, `inbox=0..58 us` on nearly every spike.
- **Map-1 single-boss spikes (1.0 - 4.4 ms)** come from two halves:
  1. **`flu` (`flush_step()`, 300 - 2,046 us)** — even for a single packet (`pkts=1, tik=0 us, flu=1,312 us`!):
     - After a boss AoE burst grows all 200 players' `World::Output` buffers past `OUTPUT_KEEP` (4 KiB), the very next quiet step (`len < 1,024`) calls `Vec::shrink_to(4096)` on all 200 players simultaneously inside `World::flush`.
     - For every flushed session, `ShardHost::flush_step` does two SipHash `HashMap` lookups (`sessions` and `captures` — even when `captures` is empty!), locks `Outbox`'s `std::sync::Mutex`, copies bytes, and unconditionally calls `tokio::sync::Notify::notify_one()`, pushing 200-300 wakeups into Tokio's global run queue and contending with Tokio writers that also call `shrink(&mut state.pending)` *while holding the `Outbox` mutex*.
  2. **`tik` (`tick_active_maps()`, 600 - 2,346 us)**:
     - Boss AoE hits up to 50 players in one tick: 50 `rules::combat::hit` calls (45% spent in `Sums::add_up`), 50+ broadcasts (`su`, `die`, `bf`, `revive`) to 200-300 players (each copying all 200-300 `PlayerKey`s into `World::recipients` and calling `linked_instance` with a binary search + `BTreeMap` lookup), plus 50 `StatSheet::rebuild`s when buffs clear on death.
- **Multi-map activation spikes (8.2 - 11.9 ms on baseline)**:
  - Occur when a new map with hundreds of placements opens (map 2, map 20) and multiple monsters run A* pathfinding at 386 us per search (`TICK_CELLS = 16,384` allows 4 full searches = ~1.54 ms per tick) alongside initial spawning, `PathFinder::nodes` 842 KB page faults, and 50-bot enter/revive bursts.

### B. Callgrind Hot-Path Profiles (`testkit` release benchmarks)
- `bench_skill_dispatch` (1,996 ns):
  - `rules::combat::modifiers::Sums::add_up`: **45.15%** (1.38B Ir) — `FiredModifiers::iter` scans all 32 slots of `[Option<FiredModifier>; 32]` on every `add_up` call (~40/hit) even when `len == 0`, plus repeated virtual calls on `&dyn Layer` for empty conditional/shell/skill lists.
  - `proto::writer::Writer::push_u64`: **9.40%** (287M Ir).
- `bench_stat_recompute` (1,041 ns):
  - `world::items::inventory::Inventory::index` (binary search): **27.05%** (774M Ir), plus `Gear::worn`/`shell_line`/`cellon_line`/`rune_line` (**10.8%**) = **37.8%** doing ~40+ binary searches per rebuild.
- `bench_walk_dispatch` (489 ns, 6,718 Ir):
  - `World::broadcast` + `World::flush` + `memcpy`: **28.9%**.
  - `proto::writer::Writer::push_u64`: **12.27%** (`String::extend` pushing one `char` at a time!).
  - `system_buffs::tick::tick`: **3.90%** (zeroing and scanning a 256-slot `[Option<Entity>; 256]` stack array even when 0 entities are due!).
  - `proto::channel::pack::pack_server`: **3.87%**.
  - `World::linked_instance`: **1.85%** (content binary search + `BTreeMap` lookup per broadcast).
- `bench_path_search` (386 us):
  - `PathFinder::find` (**66.15%**) + `BinaryHeap<Reverse<(u32, u32, u32)>>::pop` (**33.66%**): 12-byte 3-tuple heap nodes and 2 integer divisions (`% width`, `/ width`) per expanded node.
- `bench_ai_tick` (88 us synthetic, 121 us full content):
  - `World::broadcast` + `flush` + `memcpy` (**37.6%**), `Sums::add_up` (**13.62%**), `PathFinder::find` (**5.05%**), `Kind::of` (5 linear string scans per think, **1.20%**).

### C. Content Load, Live Reload, and Memory
- `content_load_full_ms` = **397 ms** (`full_content_start_ms` = **513 ms**):
  - `SourceFile::read`: **75.97%** (40.66% TOML parse + 25.67% `Debug` digest, single-threaded across ~250 files).
  - `Diff::of` + `quicksort::<TextKey>`: **~17%** — computed on initial load (`base == None`) and immediately discarded by `load_version`!
  - `Texts::compute_report`: **~11%** — 434,000 `binary_search` + `from_utf8` calls + 7x redundant `placeholders(english)` scans.
- `content_reload_one_ms` = **13.6 ms**, `item_reload_one_ms` = **28.2 ms**:
  - Even on a 1-portal reload where no game data changed, `prepare_from` re-runs `Data::coverage()` and `references::check` over all 15,000+ definitions and 248,500 texts.
- `idle_session_bytes` = **31,832 B** (97% of 32 KiB ceiling):
  - `proto::RecvBuffer::spare()` eagerly allocates 8,192 B on the first read.
  - `net::Outbox` retains 2 x 4,096 B = 8,192 B per idle session.
  - `world::Output` retains 4,096 B per idle session.
  - `StatSheet` is 6,592 B (including `[bool; StatId::COUNT]` and unoptimized struct layouts).
- `full_content_idle_server_rss_bytes` = **98.9 MB** (`Pss_Anon` = 82.5 MB) vs live heap **48.8 MB**:
  - 33.7 MB of glibc `malloc` fragmentation / retained pages after TOML parsing (and another +25-35 MB retained after Argon2 login waves).

---

## 2. Candidate Improvements

| # | Candidate | Scope / Contract | Evidence | Expected Gain | Risk | Do? |
|---|---|---|---|---|---|---|
| 0 | Sync `benches/Cargo.lock` | `benches/Cargo.lock` (contract lockfile) | `xtask bench` fails with `--locked` after `8128d7c` added `control` to `testkit` | Restores `xtask bench` | None | **Yes** |
| 1 | Fast `Writer::push_u64`, vectorized `pack_server`, demand-grown `RecvBuffer` | `proto` (**contract**) | `push_u64` 6-12% of all dispatch benches; `pack_server` 3.9%; `RecvBuffer` 8 KiB/session | -10-15% packet encode/dispatch, **-7.5 KB/idle session** | Low (`proto` unit tests + fuzz invariants) | **Yes** |
| 2 | Fast `Sums::add_up` & `FiredModifiers` slice iteration | `rules` | `Sums::add_up` is 45.15% of `skill_dispatch` and 13.62% of `ai_tick` | **-35-45%** on `skill_dispatch_ns` and `hit_pipeline_instructions`; faster boss AoE | Low (damage-lab + all rules tests) | **Yes** |
| 3 | Single-pass `Gear` iteration in `StatSheet::rebuild` & compact `StatSheet` | `rules`, `world`, `systems/stats`, `testkit` | `Inventory::index` + `Gear` lookups = 37.8% of `stat_recompute`; `StatSheet` = 6,592 B | **-35-40%** on `stat_recompute_ns` & `equip_dispatch_ns`; smaller `stat_sheet_bytes` | Low (all stats tests & scenarios) | **Yes** |
| 4 | Broadcast zero-copy recipients, cached `linked_instance`, smoothed output shrink, `Outbox` wake coalescing & lock-free shrink, skip empty `captures` | `world`, `net`, `runtime` | `flu` spikes 1.3-2.0 ms; `World::broadcast`+`flush` 29-38% of walk/AI; 12 KiB/idle session | Eliminates `flu` spikes (`later.md` #4); **-9 KB/idle session**; lower swarm CPU & p99 | Low-Medium (preserve exact flush/overflow/idle-out semantics) | **Yes** |
| 5 | Packed-`u64` 4-ary heap A* without per-node div/mod + O(1) `ChunkedTable::get` | `world`, `content-kinds` | `path_search_ns` = 386 us (66% find, 34% tuple BinaryHeap); `ChunkedTable::get` 1-5% | **~2x faster `path_search_ns`**; faster multi-map AI & skill/item lookups | Low (exact tie-breaking preserved -> identical routes) | **Yes** |
| 6 | Skip empty-slice scans in `system_buffs::tick` & cache `MonsterSheet` AI fields | `systems/buffs`, `systems/monsters`, `rules`, `world` | `buffs::tick` 3.90% of `walk_dispatch`; `Kind::of` 5 string scans/think | Faster ticks on every map, fewer instructions on `walk_dispatch` & `ai_tick` | Low (read-only derived cache in `MonsterSheet`) | **Yes** |
| 7 | Fast content load & live reload: skip unused `Diff::of` on load, `thread::scope` parallel `SourceFile::read`, O(N) `Texts::compute_report`, skip unchanged `Data`/refs on reload | `content`, `content-kinds` | `content_load_full_ms` 397 ms (76% single-threaded parse, 17% discarded diff, 11% text report); `content_reload_one_ms` 13.6 ms | **~3x faster `content_load_full_ms`** (~120 ms), **~2x faster startup**, **~4x faster 1-portal reload** (~3 ms), faster item reload | Low (deterministic sort order preserved, digests unchanged) | **Yes** |
| 8 | Glibc heap trim (`telemetry::trim_heap`) once at startup, after the content load (not after a reload) | `telemetry`, `server` | Idle full-content RSS 98.9 MB vs 48.8 MB live heap (+34 MB glibc retention); 0 new deps | **-25-35 MB idle RSS** | Low (single `malloc_trim(0)` on Linux/glibc in `telemetry`) | **Yes** |
| 9 | Tighten `xtask/budgets.json` (1.5x new readings where gained significantly) and update `docs/spec/toolkit/budgets.md` | `xtask/budgets.json`, `docs/spec/toolkit/budgets.md` | Brief §3 | Locks in regressions | None | **Yes** |

## 3. Rejected Candidates

- **Replace `Debug`-based FNV-1a digests in `content-kinds` (`Chunk::new`):**
  - *Why rejected:* 71 golden scenario transcripts (`scenarios/**/*.transcript`) assert exact hex `digest` values produced by the current `Debug` formatting. Changing the digest algorithm would alter transcripts (forbidden by brief §3 without behaviour change). Parallelizing `SourceFile::read` across 6 cores already cuts the wall-clock cost of `Chunk::new` digests by ~4-5x without changing a single digest bit.
- **Add `mimalloc` or `jemalloc` as a new external allocator dependency:**
  - *Why rejected:* Brief §3 advises against new external dependencies without a strong reason. Calling glibc `malloc_trim(0)` via `telemetry::trim_heap()` once after the startup content load recovers the ~34 MB startup fragmentation with zero new dependencies, zero build-time cost, and zero licensing surface. (If future phases see steady-state multithreaded allocator contention, `mimalloc` remains an easy drop-in inside `telemetry`.)
- **Remove `StatSheet::contributions` from live players:**
  - *Why rejected:* Read directly by `systems/combat/src/procs.rs` (`source` of fired procs) as well as `systems/stats/src/api.rs` and combat tracing. Instead, we compact `StatSheet` fields without changing its API or semantics.
- **Drop raw `.toml`/`.bin` bytes from `content::Source`:**
  - *Why rejected:* `Source` bytes are required by live-reload equality checks (`same_bytes`), overlays, and recording replays (`ContentStamp` / file diffs). Live heap for full content is already only 48.8 MB (well below the 120 MiB RSS target once glibc fragmentation is trimmed).
