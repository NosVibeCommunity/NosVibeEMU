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

It runs until Ctrl-C, `--max <bots>` or `--duration <time>`, then prints a summary. The configuration file gives the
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
| `target_hp_pct` | the target's HP in percent at the last hit seen (101 before the first target) |
| `server_rss_mb` | the server's resident size, `VmRSS` of `/proc/<pid>/status` (else `memory`'s `resident_bytes`) |
| `server_cpu_pct` | the server's CPU time over the interval (`/proc/<pid>/stat`, user + system), in percent of one core |
| `heap_live_mb` | the server allocator's live bytes (`memory`) |
| `step_p50_us`, `step_p99_us`, `step_max_us` | the shard step times of `metrics`, the worst shard's. By default `metrics.reset` follows each reading, so they cover the last second; `--keep-metrics` reads them since the start instead |
| `mcp_ms` | how long the second's `metrics` (and reset) and `memory` calls took: the server's answer time to an operator |

The server process is the one listening on the login port, found through `/proc/net/tcp` and `/proc/*/fd`. It must
belong to the user running the swarm; `--server-pid` names it otherwise.

## 3. Caveats

- **The bots take CPU from the server.** On one machine the swarm's own threads (two runtime workers, the MCP calls)
  compete with the server's shard and network threads. The server's CPU and step times are its own, but a busy
  machine slows the shards too. Read `server_cpu_pct` against the machine's cores, and compare runs on the same
  machine only.
- The bots are adventurers: the character screen creates nothing else, and no command changes a class. Their gear
  and skills are the adventurer's (the default rotation is Swing 200, Strong Hit 202 and Beat-Up 205, as in the
  content).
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

## 5. Open questions

1. The boss's own skills and its attacks on the anchor player are left as the game plays them; whether the owner
   wants the anchor protected (invisible, or a monster that does not fight back) is to be settled.
