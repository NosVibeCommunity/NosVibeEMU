# The fight swarm

A proof of concept for watching a running server under a fight (owner, 2026-12-06): waves of bots, each one levelled,
geared and buffed, attack one boss spawned at a player the owner controls, while the server's load is printed every
second. The owner watches in the real client. Code: `crates/testkit/src/bin/swarm.rs` (the binary),
`crates/testkit/src/fight.rs` (its pure parts, tested in `crates/testkit/tests/cases/fight.rs`). It uses only what a
running server offers: the login, the game packets and the MCP commands. Nothing server-side was changed for it. It
runs against a server in production mode: every command it uses is available there
([`commands.md`](commands.md) §4).

## 1. Running it

```text
cargo build --release -p testkit --bin swarm
target/release/swarm --login 127.0.0.1:4000 --token-file <server config> \
    --wave 50 --every 60s --csv swarm.csv
```

It runs until Ctrl-C (or `SIGINT`), `--max <bots>` or `--duration <time>`, then prints a summary. Its runtime has
`--workers` threads (default 4). The configuration file gives the
MCP token (`[control] token`, or `NOSVIBE_CONTROL_TOKEN`), the MCP address (`[control] mcp_bind`, or `--mcp`) and the
database (`[database] url`, `NOSVIBE_DATABASE_URL`, or `--database-url`). Neither secret is ever printed.

| Step | What happens |
|---|---|
| Accounts | `bot0001`, `bot0002`, … (`--first` sets the first number), created in the database when missing, with the role `player` and the password `--password` (default `swarmbot`), as `server account create` creates them. A rerun reuses them. Without a database URL the accounts must already exist |
| Waves | `--wave` bots (default 50), then as many again every `--every` (default 60 s); `--ramp` (default 50 ms) between two logins |
| Login | the real login and channel over TCP (the ciphers, `NoS0575`, the handshake), each bot **from its own loopback address** (`127.1.0.1`, `127.1.0.2`, …; `--same-address` turns this off). The server limits connections and login attempts per address (`[limits]`: by default 16 connections and 10 attempts per 6 s), so 50 bots from one address would be refused. Linux routes all of `127.0.0.0/8` to the loopback interface, so a server bound to `0.0.0.0` or `127.0.0.1` accepts them |
| Character | when the account has none, `Char_NEW Bot<number>` (an adventurer: the character screen makes no other class), then `select 0` and `game_start` |
| Setup (MCP, `player=<name>`) | `player.level` (`--level`, `--job`), `skill.learn all`, then for the main weapon, the secondary weapon and the armour (`--weapon`, `--secondary`, `--armor`): `item.create` with `--rarity` and `--upgrade`. The main weapon also gets `item.shell random` and `item.runes random`. The bot then puts each item on itself with the game's own `wear <slot> 0`. Gear it already wears with the same rarity and upgrade (from an earlier run) is not made again. Then `buff.apply` for each `--buff` card. With `--sp <vnum>` (and `--sp-upgrade <n>`, default 0) the bot gets that specialist card made (`item.create`), wears it (`wear <slot> 0`) and transforms with the game's own packets: `sl 0`, the bar (2.1 s: the 2 s `[transform] bar_ms` of the content and a margin), `sl 1`. With `--partner <vnum>` and `--pet <vnum>` it gets a partner and a pet of those monsters in its team (`mate.add <vnum> kind=… where=team`); a bot of an earlier run whose team already has one of that kind gets none (`mate.list`). A step that fails is printed (`# <name>: …`) and counted, and the bot goes on |
| Target | `monster.spawn <--monster> moves=no` at `--anchor` (default `Admin`), retried every 2 s until that player is online. When a bot sees it die (`die 3 <id>`), the kill is printed and another is spawned at the anchor |
| Fight | each bot is teleported (`player.teleport`) to a walkable cell next to the target (other cells around it when that one is not walkable). It then sends `u_s <cast> 3 <target>`: the skills of the rotation (`--skill`) as soon as each is ready, the first one (the basic attack) in between. A skill is ready again after its cast time, its cooldown and 150 ms, or as soon as the server sends `sr`. No use is sent while a cast is landing. A bot more than 2 cells from the target (it moved: `mv`) walks back next to it; more than 6, or on another map, it is teleported. A bot that dies waits for its revival (`revive`), then is teleported back. Its own companions (read from their `in 2 … 3 <its character> …`, forgotten at each `at` of its own) are ordered next to the target once it is placed (`ptctl <map> <n> <mate> <x> <y> …`, cells around the target), then each is ordered to attack it with `suctl 0 1 <mate> 3 <target>` every second (the server picks its basic attack or a pet's skill and refuses what is not ready; `docs/spec/companions/combat.md`). Every bot reads everything the server sends |

## 2. The columns

One line per second, on standard output and in `--csv`. Rates are per second over the last interval. Lines starting
with `#` (stdout only) are events: waves, targets, kills, setup failures, the summary.

| Column | Meaning |
|---|---|
| `t_s` | seconds since the start |
| `bots_online` | bots in the world now |
| `bots_fighting` | of those, bots next to a living target and attacking it (not dead, not being moved) |
| `bots_entered`, `bots_failed`, `bots_lost` | bots that entered the world, that could not enter, and whose connection ended while in the world (so far) |
| `hits_sent_ps` | `u_s` packets sent by all bots |
| `hits_landed_ps`, `damage_ps` | `su` hits of a bot on a monster read back by the bot that hit, and their damage |
| `refused_ps` | `cancel` answers (a refused use: out of reach, cooling, no target after a kill) |
| `packets_received_ps` | lines the bots read (every packet the server sent them) |
| `server_packets_ps` | packets the server's shards handled (the `packets` counters of `metrics`, summed over the shards) |
| `bot_deaths`, `kills` | bot deaths and target kills so far |
| `target_hp_pct` | the target's HP in percent at the last hit seen; with several bosses the lowest of those standing (101 before the first) |
| `server_rss_mb` | the server's resident size, `VmRSS` of `/proc/<pid>/status` (else `memory`'s `resident_bytes`) |
| `server_cpu_pct` | the server's CPU time over the interval (`/proc/<pid>/stat`, user + system), in percent of one core |
| `heap_live_mb` | the server allocator's live bytes (`memory`) |
| `step_p50_us`, `step_p99_us`, `step_max_us` | the shard step times of `metrics`, the worst shard's. By default `metrics.reset` follows each reading, so they cover the last second; `--keep-metrics` reads them since the start instead |
| `mcp_ms` | how long the second's `metrics` (and reset) and `memory` calls took: the server's answer time to an operator. They are not queued behind the bots' setup calls (those go at most 4 at once) |
| `walks_ps`, `walks_refused` | `walk` packets sent by the bots; walks the server refused so far: a `tp` of the bot back to the cell it walked from within 3 s of its walk (`../world/movement.md` §2.6; a revival, a teleport or a push lands elsewhere) |
| `bot_lag_max_ms` | the longest any bot woke after its next use was due, over the interval: the swarm's own lag (a busy swarm makes slow clients) |
| `swarm_cpu_pct` | the swarm's own CPU over the interval (`/proc/self/stat`), in percent of one core |
| `machine_cpu_pct` | the whole machine's busy time over the interval (`/proc/stat`: all but idle and iowait), in percent of all its cores |
| `b<n>_bots`, `b<n>_hp_pct`, `b<n>_kills` | the boss benchmark only (§5), per boss: its bots in the world, its HP in percent at the last hit seen (0 while none stands), its kills |

The server process is the one listening on the login port, found through `/proc/net/tcp` and `/proc/*/fd`. It must
belong to the user running the swarm; `--server-pid` names it otherwise.

## 3. Caveats

- **The bots take CPU from the server.** On one machine the swarm's own threads (two runtime workers, the MCP calls)
  compete with the server's shard and network threads. The server's CPU and step times are its own, but a busy
  machine slows the shards too. Read `server_cpu_pct` against the machine's cores, and compare runs on the same
  machine only.
- Without `--targets` the bots are adventurers (the character screen creates nothing else). Their gear and skills
  are the adventurer's (the default rotation is Swing 200, Strong Hit 202 and Beat-Up 205, as in the content). The
  boss benchmark (§5) makes them swordsmen, archers and mages with `player.class`.
- The boss fights back: a hostile boss attacks the bots and the anchor player, who stands next to it. Dead bots
  revive at the map's save point and come back.
- Each kill moves every bot (one `player.teleport` each) to the new target, which spawns at the anchor again.
- The companions' hits are not in `hits_sent_ps` or `hits_landed_ps` (those are the bots' own `u_s`); the summary
  counts the `suctl` orders sent. A refused order sends nothing back, so it is not in `refused_ps`.
- `refused_ps` includes uses refused for being out of reach after a kill, until the bot has been moved.

## 4. Smoke run (2026-12-06)

A release `server` in production mode on the synthetic content (its own database on port 5433, the default
`[limits]`), and the swarm with `--wave 5 --every 10s --max 15`, monster 31 (400 HP), level 10, job 5, the synthetic
adventurer's items at rarity 5 and +5, cards 2 and 4, skills `200:0:5:0` and `201:1:20:0`. Results with 15 bots:
0 failed and 0 lost; about 35 hits sent and 30 landed per second; 1 700 to 2 300 packets read per second; 100 kills in
30 s, each followed by a respawn. Server: 54 MB resident; CPU 2 to 4 % while fighting and 20 to 25 % in the second of
a wave's logins (the password hashing); step p99 90 to 420 µs; MCP calls about 1.5 ms. Every bot wore its rarity-5,
+5 gear with runes on the weapon. `item.shell random` was refused, because the synthetic content has no shell draw
table for its items (the play content has them for rarities 1 to 8).

## 5. The boss benchmark (`--targets`)

A load benchmark of the play server (owner, 2026-12-08): bosses standing at given cells, each fought by waves of
strong bots of a real class that use their card's skills and walk around the boss between their attacks. Same binary,
same columns plus three per boss; the single-target mode above is unchanged without `--targets`.

| Step | What happens |
|---|---|
| Bosses | `--targets "map:x,y;…"` (or `@<file>`, one or more places per line, `#` comments) on each channel of `--channels` (default `--channel`), channel by channel: boss 1 is the first place on the first channel, boss `places + 1` the first place on the second. `--monster` (default 282, Mother Cuby, owner 2026-12-08), `moves=no`. A boss is spawned when its first bot is given to it, and again after each death |
| Spawners | `monster.spawn` puts monsters around a player, so each boss has its own spawner: account `<--spawner>b<boss>` (default `swarmspawnb1`, …), created with the role `gm`, character `SpawnerB<boss>`, in god mode and invisible (`player.godmode`, `player.invisible`). It is teleported onto its boss's map as soon as it enters, before the crowd: each later spawn moves it on that map (no map join, which on a map of about 1 000 players overflows its output queue: §5.4). The boss stands on a walkable cell drawn within 3 of the place ([`../monsters/entities.md`](../monsters/entities.md) §8; the `# boss` event says where). A place that is not walkable (the owner's (95, 122) of map 1 is not) is replaced by the nearest walkable cell within 10 (by the content's grid). It sends `pulse` every 20 s against the idle timeout (an unknown packet to the shard, only counted) and logs in again when its connection ends |
| Waves | bot `i` of the run (from 0) fights boss `(i / --per-boss) % bosses` (`--per-boss` defaults to `--wave`): with the default, waves 1 to `bosses` fill one boss each, the next ones go round again; `--per-boss 1` deals each wave round-robin over every boss. A bot enters the channel of its boss. `--mcp-parallel` (default 4) sets the MCP calls the swarm runs at once (the server takes `[control] max_connections`, default 8) |
| Class kit | bot `n` takes kit `n % 3`. Weapons (owner): swordsman 4449 + 4465, archer 4452 + 4468, mage 4455 + 4471, each with a random shell (`item.shell random`), the main one with random runes; armour (ours: the content's class armour of the highest level, 97): 8829 Stygian Armour, 8831 Joseon Naval Armour, 8833 Robe of Avalon (no shell); card (ours: the level-60 card of each class, its skills in the content): 4500 Gladiator, 4501 Fire Cannoneer, 4502 Volcano. Gear at `--rarity` and `--upgrade` (default 7 and +10), worn with `wear` |
| Setup | `player.inspect` (a character saved dead waits for its revival first: [`../combat/death.md`](../combat/death.md) §1, question 6 there), `player.class`, `player.level` (`--level`, `--job`: 99 and 80 in the run below), `player.hero_level` (`--hero`, 60), `skill.learn all`; the gear; the card made at `--sp-upgrade` (default 15 here) and worn, `sp.level` (`--sp-level`, 99), `sp.set points 100 100 100 100` (unchecked against the free points), `sp.perfection 100` with 50 in each of the eight values (the content's limits), `sp.points 10000 1000000` (the pools' maxima: it stays transformed), then `sl 0`, the bar, `sl 1` (again every 400 ms, at most 4 times, until its `c_mode` shows the form); `player.heal`; 1 to all of the `--buff` pool (default the owner's 72 138 139 155 153 67 91 89 134 157), drawn per bot (`buff.apply` each, after the transformation, which ends the buffs a card does not keep); one tattoo skill of the content drawn per bot at level 9 (`player.tattoo`). A failed step is printed (`# <bot>: …`) and counted; each bot then prints `# <bot> ready: <class>, card …, buffs […], tattoo …; rotation …` |
| Rotation | from the bot's last `ski` and the content (`--content`, the server's own folder): its player skills by cast ID, the one of cast 0 (the basic attack) first; a skill aimed at its caster (`target = self`: a buff, an area around it) is sent `u_s <cast> 1 <its character>`, the others at the boss; skills aimed at a cell (`u_as`) and passive skills are left out. A new `ski` (turned back, a card level) rebuilds it. As in §1: each as soon as it is ready, the basic attack between |
| Placement | a bot is teleported to a cell within `--spread` (default 2) of its boss on each axis, the nearest walkable one by the content; when a teleport on what the bot takes for its own map is refused as not walkable although the content calls the cell walkable, the bot is elsewhere (where an earlier run saved it) and the next try moves it by map. A bot more than `--spread` + 4 from its boss is placed again |
| Walks | between its uses (never while a cast lands), a walk to a random walkable cell within `--spread` of the boss on each axis (never its cell), at most 3 cells (octile) from the bot, at its speed (read from its `cond`). The next walk waits for the end of this one (its length at the bot's speed, the server's own measure: `rules::position::walk_duration_ms`) and a pause drawn from `--stroll` to twice it (default 2 s; `--stroll 0` walks only back in reach). A walk that starts after the last one ended owes the movement budget nothing from before ([`../world/movement.md`](../world/movement.md) §2.7), so the server never refuses one for its pace (the test `walks_are_paced_past_their_end_so_the_budget_never_refuses`) |
| Deaths | a bot answers the revival dialog with `revival 1` (the save point, at once: [`../combat/death.md`](../combat/death.md) §3) and is teleported back |
| Draws | `--seed` (default 1): every bot has its own generator (SplitMix64 seeded with the seed and its number), so its buffs, tattoo and walks are the same for a seed whatever the order the bots run in |

Every command it uses exists in production mode ([`commands.md`](commands.md) §4). The swarm must run on the
server's machine (the bots' own loopback addresses).

### 5.1 The run (owner, 2026-12-08)

On the VPS, the play server restricted to cores 0–11 (its user unit started with `-p CPUAffinity=0-11`: `AllowedCPUs`
needs the `cpuset` controller, which the user manager is not delegated there) and the swarm pinned to cores 12–15
with 4 runtime threads, so the server's CPU and step times are its own:

```text
cd ~/swarm-bench && ulimit -n 65536 && nohup taskset -c 12-15 target/release/swarm \
    --login 127.0.0.1:4000 --token-file $HOME/nosvibe-play/play.toml --content $HOME/nosvibe-play/content \
    --targets "1:35,62;1:46,56;1:48,99;1:79,114;1:60,149;1:95,141;1:71,66;1:95,122;1:122,129" \
    --channels 1,2 --monster 282 --wave 50 --every 30s --first 10001 \
    --level 99 --job 80 --hero 60 --sp-level 99 --sp-upgrade 15 --rarity 7 --upgrade 10 \
    --stroll 2s --seed 1 --workers 4 --csv $HOME/swarm-bench/bench.csv > $HOME/swarm-bench/bench.log 2>&1 &
```

Stopped with `pkill -INT -f target/release/swarm` (the summary follows). 18 bosses: waves 1–9 fill the nine places
on channel 1, waves 10–18 those on channel 2, then round again. Mother Cuby's HP was set to 50 000 000 in the play
server's own content copy for this run (owner; the content release has 1 000 000).

### 5.2 Limits on the way to thousands of bots

- **Nothing caps the count below several thousand**: one loopback address per bot (`127.1.x.y`: 62 500 per second
  octet), one socket each (`ulimit -n` raised; the server's unit has 524 288), the channels' `capacity` 5000, the
  per-address `[limits]` met with an address per bot, the server's address table (`net::rate::MAX_TRACKED`, 65 536).
- **A crowded map is quadratic**: every bot reads every packet of its map. With 100 bots on one map the bots read
  about 50 000 lines a second (13–17 % of one core of the swarm) and the server sent them; with 450 on one map about
  20 times that. The swarm's 4 cores should hold about 600 bots on one map; beyond, `bot_lag_max_ms` grows, and a bot
  that falls 256 KiB behind is closed by the server (`output_limit`, [`../connection/sessions.md`](../connection/sessions.md)):
  `bots_lost`. Give the swarm more cores then (the server runs two shard threads and two network workers).
- A channel's maps are one shard thread: its `step_*` columns show when it saturates.

### 5.3 Smoke runs (2026-12-08)

The play server (release, production mode, full content, `log = "info"`), the swarm built in release on the VPS:

- 4 bosses (2 places × channels 1 and 2), Mother Cuby at 1 000 000 HP, `--wave 5 --every 5s --max 20`, 65 s: 20 bots
  entered, 0 failed, 0 lost, every one transformed at the first `sl 1` with its card's rotation; 287 walks, 0
  refused; 4 kills (one per boss), each followed by its respawn at the place.
- The same at 50 000 000 HP after a restart, bots of the run before (`--first 7001`): 0 failed, 0 lost, 0 setup
  failures, 1 862 hits sent, 1 809 landed, 308 walks, 0 refused, 0 deaths; server CPU 1–3 % (37 % in a second of
  logins), step p99 0.1–0.6 ms (1.2 ms at most), 145 MB resident; swarm CPU about 2 %.
- 100 bots on two bosses of channel 1 (one map), `--wave 50 --every 30s`: 0 failed, 0 lost, 0 walk refusals;
  about 170 hits sent a second, 50 000 lines read a second; server CPU 10–14 % (100 % in the second of a wave's
  logins: the password hashing), step p99 0.5–0.6 ms (10.9 ms at most, during the logins); swarm CPU 12–17 %.
- All nine places on both channels: each boss spawned; (95, 122) of map 1 is not walkable and needed the nearest
  cell (since then automatic).

### 5.4 Runs on the play server (2026-12-08)

The VPS (16 cores), the play server in release on the full content, the swarm on its own cores (`taskset`), the CI
runner stopped for the runs. Dashboards were shown to the owner; the CSVs are in `~/swarm-bench` there.

| Run | Layout | Bots | Lost | Server CPU | Step p99 | RSS | What limited it |
|---|---|---|---|---|---|---|---|
| 1 | 9 bosses on map 1, channels 1 and 2, +50 every 30 s | 950 | 0 | 1.1 cores (2.3 during logins) | 1.3 ms | 177 MB | nothing (stopped) |
| 2 | 10 bosses, maps 1–5 × channels 1 and 2, +250 every 30 s | 3 982 | 458 | 2.4 cores | ≤ 3.4 ms | 346 MB | every bot of map 5 closed at once (entry bursts below) |
| 3 | 5 maps × 1 000, channel 1, all at once | 5 000 | 544 | 2.7 cores | 6.3 ms | 482 MB | setup through MCP (≈ 90 calls/s on the busy shard) past the 60 s idle timeout; entry bursts |
| 4 | 2 000 on map 1, channel 1 | 2 000 | 258 | 2.6 cores | 7–21 ms | 469 MB | entry bursts; the swarm reading ≈ 9 M lines/s |
| 5 | 4 maps × 700, channel 1 (one shard thread) | 2 800 | 0 | 2.4 cores | 1.7 ms | 376 MB | none on the server's side |

Findings:

- **A map join of about 1 000 players overflows the joiner's output queue** (256 KiB): the burst of every player
  already there does not fit, so the server closes the connection though the client reads. Since `3d8d2af4` the
  server logs each overflow (`WARN output queue overflow`). Open question 4.
- One channel is one shard thread; it held 2 800 fighting players with steps far inside the 50 ms tick (run 5).
- A crowded map is quadratic (§5.2); at 2 000 on one map the swarm, not the server, falls behind first.
- The swarm's walks were refused 0.2–0.9 % of the time though paced past their end: open question 5.
- In run 5, the bosses of maps 2 and 3 stopped taking hits after about 70 s (their HP froze); not explained yet.

## 6. Open questions

1. The boss's own skills and its attacks on the anchor player are left as the game plays them; whether the owner
   wants the anchor protected (invisible, or a monster that does not fight back) is to be settled.
2. The benchmark's buffs are applied once: their durations run out as the game has them (and a death ends most). A
   re-application every few minutes would keep every bot buffed; to settle with the owner.
3. `sl 1` sent 2.1 s after `sl 0` was refused silently for bots that had arrived dead (row 2 of
   [`../specialists/transformation.md`](../specialists/transformation.md) §2: the dead do not transform); since the
   bots wait for their revival, every `sl 1` lands at once. Whether a living player's `sl 1` at 2.1 s can be early
   for the shard's clock was not seen and is not known.
4. A player joining a map of about 1 000 players is disconnected: the join's burst exceeds the 256 KiB output
   limit. A larger limit for the join, or the join's entities sent over several steps, is a server change to decide.
5. Whether the 0.2–0.9 % of the bots' paced walks the movement budget refused are false positives of
   [`../world/movement.md`](../world/movement.md) §2.7 (real players would be pulled back) or come from the swarm's
   own teleports and placement.
