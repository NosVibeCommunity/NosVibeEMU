# The recorder and replay

A shard's packets recorded on a running server and replayed in the simulator, so an in-game bug becomes a failing
test. Task 2.12. Code: `crates/shard/src/record/` (recorder, snapshot, file format, replay), `crates/runtime/src/record.rs`
and `commands/record.rs` (the commands, the files), `crates/testkit/src/replay.rs` (replay of a file with the server's
systems), `Simulator::start_recording`.

Sources are named per rule: **plan** (`docs/plan/phase-2.md`, "Agent toolkit", D25), **here** (a choice made in this
task, with its reason). The recorder has no client behaviour of its own; the reference server has no recorder.

## 1. Where it records

- At the shard inbox, per shard: a recording is the shard's total order. *Plan D25: live, the order across sessions is
  the arrival order, which only the shard sees; per shard it is total, so it replays exactly.*
- What is recorded, in the order it happens:
  - every inbox message (`Inbound`) with the `GameTime` the host gave it; for `Packets`, the lines the shard took from
    the session's queue (after the host diverted `$` lines, so exactly what the shard dispatched);
  - each run of the timers (`@<ms> timers`) and the ticks (`@<ms> ticks`) in which something was due. *Here: a run
    with nothing due changes nothing a later message can see (times only grow), so it is left out;*
  - each flush that had output (`flush`), followed by every packet sent, per session, as the client reads it (text);
  - every message the shard gave the host (`Outbound`: saves, leaves, replies, faults, disconnects), as its debug text,
    where the host took it.
- Not recorded: what the host sends itself (answers to `$` lines, `packets.inject out`): not the shard's output.
- A recording starts from a **snapshot** (§2), so it can start at any time, not only at the shard's start. *Plan: "the
  snapshot of every player present at the start".*
- Off, it costs one branch per call. On, it allocates (every event is kept, `Inbound` cloned, output decoded) up to
  64 MiB of events (`RECORDING_LIMIT`); beyond, it stops growing and says `truncated=1`: its events are a prefix, and
  the prefix replays. *Here: bounded memory (`AGENTS.md`).*

## 2. The snapshot

What decides the shard's next outputs, captured between two steps:

- the shard's time, its generator's state (xoshiro256\*\*, 4 words), the next tick;
- every map instance in table order: map, channel, base or not, warm since when, and its players **in arrival
  order** (the order of every broadcast);
- every player in table order with every field of the world's `Player`: session, account, role, channel, codepage,
  character, name, appearance, levels, points, speed, direction, flags, last accepted walk, when it last changed map,
  save state, cell;
- the engine's timers in firing order (deadline, then scheduling order, so ties fire as they would have): each
  player's periodic save, each warm instance's wind-down. Timers that would fire as no-ops (a player gone, an instance
  woken since) are left out.

Refused (the command answers why): a stopped shard; a shard with **system timers** pending (a system timer holds a
handler function, which no file can name; Phase 2 has none); output not flushed or messages not taken by the host
(`record.start` flushes the step first, so this happens only to a host that does not).

`Shard::restore` rebuilds a shard from a snapshot without sending anything: instances opened, players inserted and
attached in arrival order, save states set after the attach, timers scheduled in order. Map instance and player keys
differ from the live ones; nothing on the wire carries them.

## 3. Replay

`shard::record::replay(recording, content, registry)`, and `testkit::replay::replay_file(path, content)` with the
server's systems (`game::builder` plus the world's commands, as the server registers them):

1. The content must have the recording's stamp (version, maps, portals, grid bytes); else refused. *Here: the version
   alone is always 1 before live reload (Phase 3).*
2. The shard is restored and records itself; its snapshot must equal the recorded one (a check of the restore).
3. Each recorded event drives it as the host did: messages at their times (with their recorded lines), timers and
   ticks where they ran, a flush where the host flushed, the host's take of messages where it took them.
4. The two recordings are compared event by event; the first difference is reported with both events as file text
   (`ReplayError::Diverged`). A truncated recording is compared on its prefix. Output still unflushed when the
   recording stopped is not compared (the live host had not flushed it either).

`scenario replay <recording> [--content <folder>]` calls `testkit::replay::replay_file(path, content)` on the content
folder it is given (default `synthetic-content/`) and exits 0 when the replay did what the recording says, 1 with the
divergence printed when it differs, 2 when it could not run (no file, a malformed file, other content).

## 4. File format (version 1)

UTF-8 text, one item per line, so a recording can be read, cut down by hand into a test, and diffed:

```text
nosvibe-recording 1
content version=1 maps=4 portals=4 grid_bytes=1512
shard index=0 seed=1 tick_ms=100 channels=1
snapshot now=1200 rng=<hex>,<hex>,<hex>,<hex> next_tick=-
instance map=1 channel=1 base=1 warm_since=- players=0,1
player session=1 account=1 role=player channel=1 codepage=1252 character=1 name=Hero1 class=0 gender=0 hair_style=0
  hair_color=0 level=1 job=1 hero=0 hp=221 mp=60 speed=11 direction=2 sitting=0 invisible=0 last_walk=-
  map_changed_at=0 save=1,1,1,1,0 cell=11,6                                   (one line in the file)
timer save player=0 at=301200
events
@1250 packets session=1 lines=1
| walk 13 6 1 11
@1250 command id=3 caller=operator name=player.teleport args=player=Hero1\smap=1\sx=3\sy=1
@1250 save_done character=1 version=2 result=ok:2
@1300 timers
flush
> 2 mv 1 13 6 11
< Save { character: CharacterId(1), snapshot: SaveSnapshot { … }, version: 2 }
end truncated=0
```

- Fields are `key=value`. In a value `\` is `\\`, a space `\s`, a line break `\n`, a carriage return `\r`, any other
  control character `\u{hex}`. The rest of a `|` (packet line), `>` (output: session, then the packet) or `<` line
  keeps its spaces and escapes the rest alike.
- `-` is "none" (`next_tick`, `warm_since`, `last_walk`, `cell`). `last_walk` is `from_x,from_y,to_x,to_y,at`; `save`
  is `version,sent,answered,confirmed,dirty`. Roles: `player`, `moderator`, `trial-gm`, `gm`, `admin`. Codepages by
  number; regions by their wire number.
- Messages: `enter` (the session, account, role, save floor, channel, region and the stored character), `packets`
  (with `lines=<n>` lines after it), `exit`, `command` (`caller=operator` or `session:<n>`), `save_done`
  (`result=ok:<version>` or `failed`), `shutdown`.
- A reader refuses another format version, an unknown line, a missing field, a bad escape, and a file without its
  `end` line, naming the line (`FormatError`). *Here: an edited file must fail loudly, not replay something else.*
- The `<` lines are the `Outbound`'s debug text: exact within one build, and changed by a rename in the code. *Open
  question 1.*

## 5. Commands and files

| Command | Parameters | Role | What it does |
|---|---|---|---|
| `record.start` | [`channel`] | admin | flushes each shard's step and starts its recorder (every shard, or the channel's); answers per shard `recording`, its time and players, or why it refused |
| `record.stop` | [`channel`] | admin | stops them and writes each recording to `world.recordings` (default `recordings`, relative to the configuration file; created when missing) as `recording-<unix ms>-shard<n>.nvrec`, never over an existing file; answers each file, its events, whether truncated |

- Available in production too (D32): a recording made where the bug happened is the point. Changes state (writes a
  file). *Here.*
- A recording still running when the server stops is written when its shard thread ends, and logged.

## 6. Open questions

1. Should `Outbound` be written field by field instead of its debug text, so recordings survive renames across builds?
   Today a recording replays on the build that made it (or one where those types did not change).
2. Phase 4 brings system timers (monster AI, buffs). The snapshot refuses them; a recording then has to start at the
   shard's start, or timers need a registry of named handlers the file can refer to.
3. The plan's fault report "with the recorder's last seconds" needs an always-on ring of events; not built (a running
   recording holds the fault anyway).
