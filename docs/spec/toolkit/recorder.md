# The recorder and replay

A shard's packets recorded on a running server and replayed in the simulator, so an in-game bug becomes a failing
test. Task 2.12; content commits (format 5) task 3.4; items (format 6) task 4.4; the realm (format 14) task 8.2. Code: `crates/shard/src/record/` (recorder, snapshot, file format, replay), `crates/runtime/src/record.rs`
and `commands/record.rs` (the commands, the files), `crates/testkit/src/replay.rs` (replay of a file with the server's
systems), `Simulator::start_recording`.

Sources are named per rule: **plan** (`docs/plan/phase-2.md`, "Agent toolkit", D25; `docs/plan/phase-3.md`, "The
recorder across a reload", D46), **here** (a choice made in this task, with its reason). The recorder has no client
behaviour of its own; the reference server has no recorder.

## 1. Where it records

- At the shard inbox, per shard: a recording is the shard's total order. *Plan D25: live, the order across sessions is
  the arrival order, which only the shard sees; per shard it is total, so it replays exactly.*
- What is recorded, in the order it happens:
  - every inbox message (`Inbound`) with the `GameTime` the host gave it (a grant of item numbers, `Inbound::ItemIds`,
    included: plan D72); for `Packets`, the lines the shard took from
    the session's queue (after the host diverted `$` lines, so exactly what the shard dispatched);
  - each run of the timers (`@<ms> timers`) and the ticks (`@<ms> ticks`) in which something was due. *Here: a run
    with nothing due changes nothing a later message can see (times only grow), so it is left out;*
  - each content commit (`Inbound::Commit`) where the shard took it, as `@<ms> content version=<n> digest=<hex>
    files=<k>` and its **change set**: the files that turn the version the shard ran on into the new one
    (`ChangeSet::between` their sources), one line each. *Plan D46: the commit is recorded with its whole change
    set, so one folder replays any number of reloads and rollbacks. Here: the shard derives the change set from the
    two versions it holds (only while recording), so the commit message carries nothing for the recorder;*
  - each run of a commit's reconcile work (`@<ms> reconciles`) in which items waited: the host runs it after the
    inbox, within its budget (`docs/spec/content/reload.md` §4), and where it ran decides what a later message
    sees. *Here, as for the timers;*
  - every flush (`flush`), followed by every packet sent, per session, as the client reads it (text);
  - every take of the shard's messages by the host (`take`), followed by every message it took (`Outbound`: saves,
    leaves, replies, faults, disconnects), as its debug text.
  - Flushes and takes are recorded **also when empty**: they are the boundaries a replay is checked at, and a later
    build that sends a packet or asks the host for something where the recorded one did nothing must differ there,
    not at a later boundary (or never, after the last one). They cost one event each (a few dozen bytes, nothing on
    the heap) per step and per message, within the limit below. *Here (council K3).*
- Not recorded: what the host sends itself (answers to `$` lines, `packets.inject out`): not the shard's output.
- A recording starts from a **snapshot** (§2), so it can start at any time, not only at the shard's start. *Plan: "the
  snapshot of every player present at the start".*
- Off, it costs one branch per call. On, it allocates (every event is kept, `Inbound` cloned, output decoded, a
  commit's change set computed). Its memory is bounded: the events (their slots in the list, counted at the capacity
  the list would grow to, and every byte they own: lines, names, arguments, a change set's paths and bytes plus 64
  bytes per file) take at most 64 MiB (`RECORDING_LIMIT`); the list doubles, and a doubling that would pass the
  limit grows to the slots the rest of it holds instead, so the limit is used whatever an event's size (*here, task
  4.4: an event of exactly 128 bytes left half the limit unused*); beyond, it stops growing and says
  `truncated=1`: its events are a prefix, and the prefix replays. Besides the events it holds the snapshot (a few
  hundred bytes per player) and two scratch buffers as large as the largest packet read back (at most 256 KiB each,
  the session output limit): nothing per session, since each flush hands it whole packets. So a recording costs at
  most 64.5 MiB plus its snapshot, and the file is about half the events' memory. *Here: bounded memory (`AGENTS.md`);
  a test floods a shard under a 1 MiB limit and counts what the recording thread kept.* A change set's bytes are
  shared with the content versions, but the recording keeps them alive after those are released, so they count
  (plan: a re-import of every grid is 23 MB of hex in the file); one that does not fit cuts the recording before it
  (`a_change_set_counts_against_the_recording_limit`).

## 2. The snapshot

What decides the shard's next outputs, captured between two steps:

- the shard's time, its generator's state (xoshiro256\*\*, 4 words), the next tick;
- the shard's **item numbers** (task 4.4, plan D72): the runs of numbers it holds, in the order it takes them, and
  whether it asked for a block not granted yet (which decides whether it asks again, and so the next `take`);
- the layout of the players and instances tables: each value's slot and generation, and the free slots in free-list
  order. They decide the keys of later arrivals (a player entering takes the last freed slot; an instance opened takes
  one at its next generation), the order of every walk over a table (`players.list`, the shutdown's saves, a broadcast
  to the shard, fault eviction, the ticks) and the `instance <slot>#<generation>` that `maps.list` answers;
- every map instance in table order: map, channel, base or not, warm since when, and its players **in arrival
  order** (the order of every broadcast); and (format 8, task 5.2) what stands on it besides: its **monsters, NPCs
  and ground items** with every field (definition, placement, client ID, cell, spawn cell, direction, movement, HP,
  MP; a monster's AI state, next think and attackers; an item's amount, owner and drop time) in table order with
  their slots,
  each table's free slots in free-list order, the **client ID counter** (the next ID: never given twice) and the
  **respawns due** in due order, and (format 9, task 5.6) each monster attacker's damage dealt while listed and each
  monster's skill cooldown (`skills_ready`), and (format 10, task 5.7) each monster's **running buffs** (`effects`,
  as a player's below; its overlay is derived and rebuilt), and (format 11, council P5B) each monster's skill being
  cast (`cast=<skill>@<lands>@self|target`, `-` for none) and when its MP may next regenerate (`mp_regen`). *Plan
  D102.* The shared monster sheets are derived (D88) and rebuilt on replay, as
  the players' stat sheets;
- every player in table order with every field of the world's `Player`: session, account, role, channel, codepage,
  character, name, appearance, levels, points, speed, direction, flags, last accepted walk (and when the client is
  expected on its target), when it last sat down or stood up, when it last changed map, save state, cell; and (task
  4.4) its **inventory**: every item at its place with every value (number, definition, amount, rarity, upgrade,
  rarity bonus, binding, expiry, shell, runes, cellons, fairy rate), its two tattoos, the item events waiting to be
  stored with their keys, and whether it changed since the last save; and (format 9, task 5.6) the HP and MP its
  last save held, its learned skills, quick bar and saved buffs (each with when it ends) and whether they changed
  since the last save, and its **state in combat**: when it died (`dead`) and whether it was offered the revival
  dialog (`asked`), when it last took damage (`hurt`) and used a skill (`skilled`), its next regeneration (`regen`),
  the skill it is casting (`cast=<skill>@<lands>@<aim>`: an entity, with `/<x>,<y>` for a dash's cell, or
  `cell/<x>,<y>`) and its cooldowns (`cooldowns=<skill>.<cast id>.<ready>,…`). Combat keeps these as deadlines its
  map tick reads, not as timers, so a fight in progress is recorded (`docs/spec/combat/skills.md` §5); a game
  master's hit trace is not (it starts off on replay); and (format 10, task 5.8) its experience towards each level
  and its gold (`earned=<level xp>,<job xp>,<hero xp>,<gold>`; format 13, task 7.4: then its reputation and dignity,
  `…,<gold>,<reputation>,<dignity>`), and for a ground item the monster that dropped it
  (`by`, `-` for none). A ground item's lifetime and owner-only time are deadlines the rewards system's map tick and
  the pickup read from `dropped_at`, so they replay too (`docs/spec/rewards/drops.md`). And (format 10, task 5.7) its
  **running buffs** (`effects=<card>/<caster level>/<caster>/<started>/<ends>/<side effects' start>/<version>/<next
  ticks>,…`, each time `-` when there is none, the ticks joined by `+`, `~` for a card without effects): what a
  restore cannot take from the card; their group, level, marks and slots are the card's in the recording's content,
  copied again at the restore (`docs/spec/combat/buffs.md` §1). The buffs system keeps their ends, side effects and
  ticks as deadlines too, so buffs in progress are recorded. And (format 12, task 6.2) its specialist point pool
  (`points=<normal>,<additional>,<refilled day>`), each quick bar slot's form (`quick` entries begin with the morph),
  the bar's start and the cooldown's end (`sp_bar`, `sp_ready`) and its transformation (`transform=<card>.<vnum>.
  <morph>.<since>.<bar>.<drain at>.<drain ticks>.<skills>`, `-` untransformed): the specialists system keeps these
  as times its map tick reads, so a transformation, its drain and its cooldown replay; and (format 12, task 6.4) its
  companions (`companion` lines after its items and events, counted by `companions=`: kind and slot, monster, level,
  experience, loyalty, HP, MP, name, team mark, skin), its limits (`mate_limits=<pets>,<partners>`) and its team
  order waiting for its bar (`team_delay=<kind>:<slot>:<summon>:<ends>`, `-` without); each instance's **mates**
  (`mate key=… owner=<player slot> at=<kind>:<slot> id=… cell=… dir=… sitting=… effects=… fight=…`, the table's free
  slots `free_mates`), restored after the players (each links its owner's record back); an entering character's
  companions and limits ride its `enter` line the same way; and (format 12, task 6.6) a mate's fight times
  (`fight=<hurt>,<attacked>,<basic ready>,<skill ready>,<regenerates at>`, milliseconds, `-` for never), a
  companion's pending revival (`revival=<at>:<percent>`, `-` without) and the player's auto-revive options
  (`auto_revive=<pets>,<partners>`, 1 or 0): the companions system reads them at its map tick, so a revival, the
  cooldowns of `suctl` and the regeneration replay (`docs/spec/companions/combat.md` §10)
  (`docs/spec/specialists/transformation.md` §1); each item's card progress (`sp=<level>,<xp>,<attack>,<defence>,
  <element>,<hp>,<wings>` and `partner=<agility>,<skill>:<rank>|-,…`, `-` for none); an entering character's pool
  too; the snapshot's `day` and the `day_changed day=<n>` message (`docs/spec/specialists/points.md` §3); a running
  buff that lasts while its holder stays transformed ends with `/t` (the wings' buffs: no end, council P6A), one that
  lasts while a companion grants it with `/c` (a team pet's owner buffs, a transformed partner's card buff: council
  P6B). And (format 13, task 7.2, `docs/spec/economy/durability.md`) its gold events waiting to be stored
  (`gold_event key=<version>:<seq>|- at=… delta=… balance=… source=… detail=…` lines after its companions, counted by
  `gold_events=`), its held answer (`held=<version|->:<delayed 0|1>:<hex bytes>`, `-` without: the packed packets,
  the save they wait for, `-` while it is not sent) and its forced outcomes (`forced=<outcome>x<count>,…`, `-`
  without), and (task 7.3) its open window (`window=<shop.<tab>.<tax>|npc.<code>|item.<code>.<pocket>.<slot>>:<npc>:<content
  version>:<shown>`, the NPC as `<instance index>.<slot>` or `-`, the crafting recipe shown last as `<item>.<content
  version>` or `-` (PR #18 F9); `-` without: `docs/spec/npcs/windows.md`; task 8.8 adds `bazaar.<medal 0|1>.<search ms>.<own listings ms>.<list ms>.<buy ms>.<price change ms>` (one throttle stamp per request kind, review R1-6; the first writers' `bazaar.<medal>.<request ms>.<own listings ms>` reads as the one stamp for each of the four), the
  bazaar's window with its throttle stamps, `docs/spec/bazaar/bazaar.md` §2) and its last
  recovery potion's time (`potion=<ms>|-`, `docs/spec/items/use.md`); an entering character's gold events ride its `enter` line the same way; the engine's timer of a held
  answer's next save (`timer durable_retry player=<i> at=<ms>`); and `save_done` names the session and its result as
  `stored:<version>`, `superseded` or `failed` (D141). Format 12
  was released before tasks 6.4 to 6.6 (batch A of phase 6): their fields are additive, so a recording of that first
  writer still reads — without `free_mates`, `companions`, `mate_limits`, `auto_revive` or `team_delay` an instance
  has no free mate slots, a player or an entering character no companions, a new character's limits and options, no
  team order (council P6B). *Plan D72: sheets are derived and recomputed on replay, so they are not in the snapshot;*
- the engine's timers in firing order (deadline, then scheduling order, so ties fire as they would have): each
  player's periodic save, each held answer's next save after a failure (format 13), each warm instance's wind-down. Timers that would fire as no-ops (a player gone, an instance
  woken since) are left out;
- the **pins** (D51), each with its key, its system and when it was made, all of the version the shard runs on (the
  header's), and the key the next pin gets: a system keeps pin keys in live state, so a restored shard must give the
  same ones. *Here (task 3.4).*

Refused (the command answers why): a stopped shard; a shard with **system timers** pending (a system timer holds a
handler function, which no file can name; none exist yet); output not flushed or messages not taken by the host
(`record.start` flushes the step first, so this happens only to a host that does not); **reconcile work** of a commit
still queued (it holds the version before the commit and the diff, which the file does not; the host runs it at the
next steps, so `record.start` succeeds a moment later: "try again"); **pins of an older version** than the one the
shard runs on (the file holds one version; open question 4); likewise **running buffs copied from an older version**
(task 5.7: a buff that landed before a reload of the content, until it ends; open question 4). *Plan D40 (the reconcile queue), here (the pins).*

Not part of a snapshot: a game master's combat **trace** (`$trace`, `combat.trace`): it starts off on replay, so a
recording started while a game master traces may differ where the trace's chat lines went (council P5B, not normal
operation).

`Shard::restore` rebuilds a shard from a snapshot without sending anything: both tables laid out as recorded
(`World::prepare_layout`), instances opened (no `InstanceOpened`: nothing is spawned) with their entity tables laid
out as recorded (`World::prepare_population`) and their monsters, NPCs and ground items put back in their slots with
their respawns, players inserted into their recorded slots, players attached in arrival order, save states set after the attach, timers scheduled in order, pins put back under their keys (each names a system of the registry; another is refused)
and the next pin key set. The keys are the live ones: `maps.list` names
instances by them, so a restore that renumbered them would diverge. *Here.*

## 3. Replay

`shard::record::replay(recording, content, registry)`, and `testkit::replay::replay_file(path, content)` with the
server's systems (`game::builder` plus the world's commands, as the server registers them):

1. The content must have the recording's stamp (the version it started on, maps, portals, grid bytes and the
   content's digest); else refused. The digest (`Content::digest`, 64-bit FNV-1a, per table then over the tables:
   `docs/spec/content/reload.md` §1, D50) covers every map, each client map's grid (hashed once however many maps
   share it), every portal and the world settings, computed once per content version when it is made, never on a
   shard thread (council K15): an edit that keeps every size is refused too. *Here: the digest reads the
   definitions' debug text, so like the `<` lines it ties a recording to a build (open question 1).*
2. The shard is restored and records itself; its snapshot must equal the recorded one (a check of the restore).
3. Each recorded event drives it as the host did: messages at their times (with their recorded lines), timers,
   ticks and reconcile work where they ran, a flush where the host flushed, the host's take of messages where it took
   them. A `content` event is prepared again: its change set through `content::prepare_recorded` against the version
   the replayed shard runs on; the result must have the recorded number and digest (else `ReplayError::ChangeDiffers`;
   a change set it refuses is `ChangeRefused`, both naming the event), and is committed to the replayed
   shard at the recorded time, as the host's commit (the diff `prepare` gives, so its reconcilers run alike). The
   replayed shard records that commit itself, with the change set it derives, so the change sets are compared too.
   *Plan D46.* The numbers follow each other: the host commits each version on the one before it (`Versions`), so a
   replay that starts at the header's version numbers every later one as the live server did. Commits not made one
   on the other (a test committing an old version back as it is) do not replay; a rollback is a new version and
   does. `prepare_recorded` is `prepare` with the rollback's gap rule (`format.md` §3, "Gaps"), the recorded version
   as the target: the candidate may keep its own slot gaps. Format 5 does not say which commit was a rollback, and a
   rollback may return to a version older than the recording, which the replay never held; the recorded digest, which
   only the target has, stands in for the gap check the live store made (review of PR #11).
4. The two recordings are compared event by event; the first difference is reported with both events as file text
   (`ReplayError::Diverged`). A truncated recording is compared on its prefix. Output still unflushed when the
   recording stopped is not compared (the live host had not flushed it either); since every flush and take is
   recorded, that is only what came after the last one.

`scenario replay <recording> [--content <folder>]` calls `testkit::replay::replay_file(path, folder)` with the content
folder it is given (default `synthetic-content/`; `--content` without a folder is refused), which loads the folder as
the version the recording started on (`content::load_version`): the folder holds that version's files, the recording
every change after it. It exits 0 when the replay did what the recording says, 1 with the divergence printed when it
differs, 2 when it could not run (no file, a malformed file, a folder that does not load, other content, a change
set that does not prepare to the recorded version). *Plan D46: one folder replays any number of reloads.*

## 4. File format (version 14)

UTF-8 text, one item per line, so a recording can be read, cut down by hand into a test, and diffed:

```text
nosvibe-recording 14
content version=1 maps=4 portals=4 grid_bytes=1512 digest=<16 hex digits>
shard index=0 seed=1 tick_ms=100 channels=1 wall=0
snapshot now=1200 rng=<hex>,<hex>,<hex>,<hex> next_tick=- next_pin=1 item_ids=1025+1023 asked=0 item_block=0:-
  day=20430                                                                     (one line in the file)
instance key=0#0 map=1 channel=1 base=1 warm_since=- players=0,1 next_id=6 free_monsters=2#1 free_npcs=-
  free_ground=-                                                                 (one line in the file)
monster key=0#0 vnum=1 spawn=monster:1 id=1 cell=15,8 spawn_cell=15,8 dir=2 moves=1 hp=290 mp=60
  ai=chasing:9800:player:0#1 next_think=1300 next_attack=0 route=3:c8:12,7
  attackers=player:0#1@1250:412 maxima=1 skills_ready=0 cast=- mp_regen=0 effects=4/7/player:0#1/1100/6100/-/1/~
                                                                                (one line in the file)
npc key=0#0 vnum=2 spawn=npc:2 id=4 cell=16,1 spawn_cell=16,1 dir=0 moves=1 hp=7 mp=4 next_think=900 route=-
  maxima=1                                                                      (one line in the file)
ground key=0#0 vnum=1012 amount=3 id=5 cell=14,9 owner=1 by=1 dropped_at=1100
respawn due=6200 spawn=monster:3
player key=0#0 session=1 account=1 role=player channel=1 codepage=1252 character=1 name=Hero1 class=0 gender=0
  hair_style=0 hair_color=0 level=1 job=1 hero=0 hp=221 mp=60 speed=11 direction=2 sitting=0 invisible=0
  last_walk=- rested_at=- map_changed_at=0 save=1,1,1,1,0 saved_at=1,11,6 vitals=221,60 earned=40,12,0,96,0,0
  points=1000,0,20430 skills=200,201,220 quick=0.0.0.1.1.0,2.0.2.1.1.0 buffs=- progress_changed=0 dead=- asked=0
  hurt=1250 skilled=1200 regen=3250 cast=- cooldowns=220.0.1700 sp_bar=- sp_ready=-
  transform=11.990.2.1000.0.-.0.990:993:994:995 effects=3/1/player:0#1/1000/11000/-/1/3000,21/1/player:0#1/1000/-/-/1/-/t
  tattoos=-,700:9 items=3 events=1 changed=1 cell=11,6                          (one line in the file)
item place=worn:main_weapon id=40 vnum=1 amount=1 rarity=7 upgrade=13 bonus=0,30,0,0,0,0,0 bound=1 expires=-
  lines=1 shell=85,s:1:180 runes=2,4:1 cellons=- fairy=- sp=- partner=-        (one line in the file)
item place=worn:specialist id=11 vnum=990 amount=1 rarity=0 upgrade=0 bonus=0,0,0,0,0,0,0 bound=- expires=-
  lines=1 shell=- runes=- cellons=- fairy=- sp=1,0,0,0,0,0,1 partner=-          (one line in the file)
item place=etc:0 id=1024 vnum=2024 amount=10 rarity=0 upgrade=0 bonus=0,0,0,0,0,0,0 bound=- expires=- lines=0
event key=- at=1100 kind=created item=1024 vnum=2024 amount=10 source=command\sitem.create\sby\s1 detail=-
free players=1#1 instances=1#1
timer save player=0 at=301200
pin key=3 system=buffs since=900                                                (none in Phase 3)
events
@1250 packets session=1 lines=1
| walk 13 6 1 11
take
@1250 command id=3 caller=operator name=player.teleport args=player=Hero1\smap=1\sx=3\sy=1
take
< Reply { id: CommandId(3), result: Ok("…") }
@1250 save_done character=1 session=1 version=2 result=stored:2
take
@1260 item_ids runs=5000+1024
take
@1270 day_changed day=20431
take
@1300 timers
flush
> 2 mv 1 13 6 11
take
< Save { character: CharacterId(1), snapshot: SaveSnapshot { … }, version: 2 }
@1400 content version=2 digest=<16 hex digits> files=2
file path=portals/portals.toml bytes=<hex>
removed path=grids/2.bin
@1400 reconciles
flush
> 1 gp 3 3 1 -1 20 0
take
end truncated=0
```

- Fields are `key=value`. In a value `\` is `\\`, a space `\s`, a line break `\n`, a carriage return `\r`, any other
  control character `\u{hex}`. The rest of a `|` (packet line), `>` (output: session, then the packet) or `<` line
  keeps its spaces and escapes the rest alike.
- The `shard` line's `wall` (task 8.3) is the wall-clock time of game time zero, in microseconds since the Unix epoch
  (`ShardConfig::wall_start_us`: the host clock's start, the simulator's `0`), so a replay compares a mute's end with
  the same wall-clock time; absent in a recording made before it, and read as `0`.
- `-` is "none" (`next_tick`, `warm_since`, `last_walk`, `rested_at`, `cell`, an empty free list). A table slot is
  `<slot>#<generation>`; the free lists are in free-list order (the next arrival takes the last). `last_walk` is
  `from_x,from_y,to_x,to_y,at,until,owed_ms` (`owed_ms`: how long after `at` the player owes walking time, the
  movement budget of `../world/movement.md` §2.7; a recording made before it has six numbers, read as owing until
  `until`); `save` is `version,sent,answered,confirmed,dirty`, `saved_at` the place the newest snapshot holds
  (`map,x,y`, `-` before entry). Roles: `player`, `moderator`,
  `trial-gm`, `gm`, `admin`. Codepages by number; regions by their wire number.
- Items (version 6): `item_ids` on the `snapshot` line is the runs the shard holds, `<first>+<count>` each, comma
  separated, `-` for none, and `asked` whether it asked for a block; `item_block` (version 7) the latest reload
  generation the shard saw and the items no new instance may be made of now (`<generation>:<vnum>,…`, `-` for no item:
  `reload.md` §2, "Removed items"). A `player` line and an `enter` line carry
  `tattoos` (`<skill>:<level>` or `-`, two), `items=<n>` and `events=<k>` (a player also `changed`), followed by `n`
  `item` lines and `k` `event` lines. An `item` line: `place` (`<pocket>:<slot>` or `worn:<slot>`, by the content
  files' names), `id`, `vnum`, `amount`, `rarity`, `upgrade`, `bonus` (the seven rarity numbers: minimum and maximum
  damage, hit rate, melee, ranged and magic defence, dodge), `bound` (a character or `-`), `expires` (microseconds
  since the Unix epoch or `-`), `lines` (0 or 1), and with lines `shell` (`<level>[,<grade>:<option>:<value>]…` or
  `-`), `runes` (`<level>[,<rune>:<tier>]…` or `-`), `cellons` (`<option>:<value>,…` or `-`), `fairy` (or `-`), and
  (format 13, task 7.5: `items.lines` version 3, D145) a shell line's weight as a fourth part (`:<weight>`, absent
  when 0), `fixed` (0 or 1), `charges` (or `-`), `res` (a sum's four resistances), `shell_marks`
  (`<last line or ->,<solvent 0|1>`, `-` without a shell), `rune_marks` (`<ruined>,<solvent>`, `-` without runes),
  `sp_v3` (`<destroyed>,<perfections>,<gem element or ->,<eight perfection values>,<wings look>`, `-` without card
  progress), `orig` (a converted partner item's original item, or `-`: council P7B U10); each absent in a recording
  of the format's first writer and read as none. An
  `event` line: `key` (`<version>:<seq>`, `-` before a snapshot carried it), `at` (game ms), `kind` (`created`,
  `destroyed`, `changed`, `tattoo`), `item` (`-` for a tattoo change, which names no item), `vnum`, `amount`,
  `source` and `detail` (escaped; `-` for no detail). Items that would not restore (a place or number twice) refuse
  the file. *Plan D72; here for the form.*
- Messages: `enter` (the session, account, role, save floor, channel, region and the stored character, with its
  items), `item_ids` (`runs=…`, a grant of item numbers), `item_block` (`generation=<n> vnums=…`: the items blocked
  before a removing commit's last count; version 7), `item_lift` (`generation=<n>`: that reload's block lifted, it was
  refused or abandoned; version 7), `packets`
  (with `lines=<n>` lines after it), `exit`, `command` (`caller=operator`, `session:<n>`, or `on_behalf:<role>`: a player of another shard by its role, council R1-2, additive in format 14), `save_done`
  (`session=<n>`, `result=stored:<version>`, `superseded` or `failed`: format 13), `realm` (the realm's answer: `deliver
  to=<all|except:<character>|channel:<n>|characters:<a>,<b>…> text=<escaped>`, `reserved character=<n> op_id=<n>
  <operation>`, `refused character=<n> kind=<kind> why=<busy|taken|failed|absent>`: format 14), `shutdown`. A commit is `content` (`version`, `digest`, `files=<k>` lines
  after it, in path order: `file path=<p> bytes=<lowercase hex, two digits a byte; - for an empty file>` or `removed
  path=<p>`); a run of reconcile work is `reconciles`.
- Entities (version 8): the `instance` line carries `next_id` (the client ID the next entity gets) and the free slots
  of its three tables (`free_monsters`, `free_npcs`, `free_ground`); after it, its `monster`, `npc` and `ground` lines
  in table order and its `respawn` lines in due order. `spawn` is `monster:<n>`, `npc:<n>` or `-` (a game master's
  monster); `cell` and `spawn_cell` are `x,y`; `ai` is `idle`, `chasing:<until>:<entity>`,
  `attacking:<until>:<entity>` or `returning:<blocked batches>` (`until`: when its attention runs out, in ms), an
  entity being `player:<slot>` or `monster:<instance slot>:<slot>` (`npc:`, `ground:` alike); `next_think` and
  `next_attack` are times in ms; `route` is `<steps>:<packed steps in hex>:<x>,<y>` (the steps' directions, 3 bits
  each, the first lowest, and the path's end) or `-` (task 5.3, [`../monsters/ai.md`](../monsters/ai.md) §5);
  `maxima` the content version whose maxima its HP and MP are a share of (a monster's and an NPC's, council P5A);
  `attackers` the monster's attacker list in its order, `<entity>@<last hit in ms>` joined by `,`, or `-` (council
  P5A, [`../monsters/ai.md`](../monsters/ai.md) §3; a list naming an entity twice or more than eight is refused); an
  NPC's line has its `next_think` and `route` too; `owner` is a character or `-`. *Plan D102; here for the form.*
- Format 14 (task 8.2, D153): the `realm` message above; on the `player` (and `enter`) lines, `social=<options>.<muted
  until or ->.<medal tier:until or ->.<family left at or ->` (the social part of the ledger, D157) and `trade=` (the
  trade side in the interaction box: `<partner or ->/<gold>/<registered>/<confirmed>/<pocket:slot:amount>+…` (`~` for no
  items), or `-` without one), and the player's social cache `social_cache=<blacklist>/<last speaker>/<family>` (the
  blacklisted characters joined by `,` or `-`; the last speaker's game time in ms or `-`, the speaker cooldown's;
  the family `<id>:<level>:<rank>:<escaped name>` or `-`; the whole field `-` before the realm gave one); the
  `snapshot` line's `next_joint=<n>` (the last joint save's number: the next one follows it). Both are absent from a
  recording of the format's first writers, and read as none and 0 (review R1-15). The `player` line's
  `gm=<speed>,<size>,<zoom>,<god 0|1>` (each of the first three a number or `-`), or `gm=-`: the game master overrides
  set on the player before the recording started (D175), set again on the restored player before anything rebuilds its
  sheet; absent from an earlier writer's file, read as none (commands council R1-4: a replay's rebuild would otherwise
  show the sheet's speed, and a hit would land in god mode). A version-13 file is refused (its
  players lack the social state). The joint saves and saves with realm rows the shard asked for are `<` lines, as
  every `Outbound`, and so are the reservations the shard tells the realm it abandons (`Abandoned`). *Plan D153.*
- **The realm's own recording** (`realm.record.start`, `realm.record.stop`: `realm-<unix ms>.nvrealm` in the same
  folder) is a separate file, `nosvibe-realm-recording 14`: the realm's state when it started (the directory's
  entries with their profiles, the relations, the reservations and the next operation's number; the families, their
  invitations and leaves, and `family_disbanding <id> <folded name>` for each disbanding not stored yet), then each inbound message
  with its time (`@<ms> request shard=<n> …`, `@<ms> write_done op=<n> result=…`, `@<ms> reindex_bazaar
  keys=<listing>:<category>:<sub>:<sub>:<level>:<rarity>:<upgrade>,…` or `keys=-` after a content change, review
  R1-10) and the answers it gave (`<` lines),
  then `end`. `realm::RealmRecording::replay` runs it on a realm restored from the state and names the first answer
  that differs. ([`../realm/coordinator.md`](../realm/coordinator.md) §8.)
- A reader refuses another format version, an unknown line, a missing field, a bad escape, a file without its `end`
  line, and any line after it (the file ends there), naming the line (`FormatError`). *Here: an edited file must
  fail loudly, not replay something else.* Version 3 added the empty flushes and the `take` lines; a version-2 file
  is refused (it lacks the boundaries). Version 4 added movement's state (task 2.7): the walk's expected end
  (`until`) and the last rest (`rested_at`), which decide whether a walk is accepted; a version-3 file is refused.
  Version 5 (task 3.4) added the content commits (`content`, `reconciles`), the pins (`pin`, `next_pin`) and the
  digest of live reload (per table, D50: the values changed); a version-4 file is refused (its digest is not this
  build's, and a version-4 recording stopped, cut, at a commit). Version 6 (task 4.4) added the items: the snapshot's
  item numbers, each player's and each entry's inventory, the `item_ids` message; a version-5 file is refused (its
  players have no items, and its shard no numbers). Version 7 (council P4B) added `saved_at` (Y5: a save off a
  base map keeps the last saved place), each shell line's own grade (Y4), the tattoo events (`kind=tattoo item=-`,
  PR #12 P2) and the item block (`item_block` on the snapshot line, the `item_block` and `item_lift` messages, PR #12 P3 and Q1): version 7 is not
  merged into `dev` yet, so it took them without a new number; a version-6 file is refused. Version 8 (task 5.2)
  added each instance's monsters, NPCs, ground items, client ID counter and respawns (and, council P5A, each
  monster's attackers: version 8 is not merged into `dev` yet, so it took them without a new number); a version-7
  file is refused
  (its instances would restore without their monsters, and the next spawn would take an ID the client already
  draws). A change set's line names its count (`files`): a
  line missing, another kind, two lines for one path or a bad hex digit is refused with its line.
- The `<` lines are the `Outbound`'s debug text: exact within one build, and changed by a rename in the code. *Open
  question 1.*

## 5. Commands and files

| Command | Parameters | Role | What it does |
|---|---|---|---|
| `record.start` | [`channel`] | admin | flushes each shard's step and starts its recorder (every shard, or the channel's); answers per shard `recording`, its time and players, or why it refused |
| `record.stop` | [`channel`] | admin | stops them and writes each recording to `world.recordings` (default `recordings`, relative to the configuration file; created when missing) as `recording-<unix ms>-shard<n>.nvrec`; answers per shard its file, events and whether truncated, or the error |

- Available in production too (D32): a recording made where the bug happened is the point. Changes state (writes a
  file). *Here.*
- A file is written whole or not at all: into a hidden temporary file (`.<name>.part`) of the folder, synced to the
  disk, then linked under its name, which is never one already taken: a name taken (two stops in the same
  millisecond) gets a number, `recording-<unix ms>-shard<n>-<k>.nvrec`. On an error the temporary file is removed.
  *Here: a partial file under a recording's name would replay as a damaged or shorter recording.*
- Each shard is stopped and written in turn, and each answers its own outcome: one shard's failure (a full disk, a
  folder that cannot be made) does not stop the others. `record.start` likewise answers every shard, one that is busy
  or gone included (`"error"`), and goes on to the next. *Here (council K5).*
- A stopped recording waits in its shard's **slot**, held by the runtime outside the shard's inbox. The slot is
  reserved from the moment a stop takes the recording until its write ends: meanwhile `record.start` refuses there
  ("a stopped recording is being written; try again") and another `record.stop` takes nothing ("an earlier
  record.stop's recording is still being written") and leaves the shard's running recording alone. The write runs on
  a thread of its own, which ends the reservation itself: the slot is free once the file is written; when it is not
  (an error, a panic of the writer, no thread to write it), the recording is **kept** in the slot, `record.start`
  refuses there while it waits ("a stopped recording waits to be written"), and the next `record.stop` retries it. A
  shard holds at most one stopped recording. *Here: a stop must not lose what was recorded (council K4: the command
  may be cancelled while the file is written, and the shard's inbox may be full; neither is on that path).*
- A recording still running, or kept unwritten, when the server stops is written when its shard thread ends, and
  logged; a write still running then is waited for (up to 30 s) first.
- The stop waits for it (`runtime::Runtime::shutdown`): the slot, shared by the shard thread and the runtime, also
  knows whether a recording runs and when the thread's end is done with its recordings, so after the world's deadline
  the runtime finds the shards with recording work left (one running, one being written by a stop's writer or the
  thread's end, one kept for the thread's end) whether or not their thread reached its end yet, and waits for them up
  to `RECORDING_BUDGET` (60 s, twice the thread's own wait for a write), logging that it waits and for how many. What
  is still not written then, or whose last write failed, is counted in `Stopped::recordings_unfinished` and the
  server logs it as an error (recordings lost). The server's stop then still gives the database its fifth of the
  shutdown time (`connection/sessions.md` §7). *Here: the process ends after the stop, detached threads included,
  so a write the stop does not wait for is lost.*

## 6. Open questions

*(4 is new with task 3.4.)*

1. Should `Outbound` be written field by field instead of its debug text, so recordings survive renames across builds?
   Today a recording replays on the build that made it (or one where those types did not change).
2. Phase 4 brings system timers (monster AI, buffs). The snapshot refuses them; a recording then has to start at the
   shard's start, or timers need a registry of named handlers the file can refer to.
3. The plan's fault report "with the recorder's last seconds" needs an always-on ring of events; not built (a running
   recording holds the fault anyway).
4. A pin of an older version than the shard's, or a running buff copied from one (task 5.7: a buff that landed
   before a reload), keeps `record.start` refused until it is let go or ends. The file could carry that version as a change set from the header's
   version, prepared at the restore; it waits for the first system that pins, which shows how long pins live.
5. A realm recording replays only in tests (`RealmRecording::replay`); `scenario replay` takes a shard's file. A
   replay of a whole server (the shards' recordings and the realm's, interleaved as the simulator steps them) is not
   built: the live order between shards and the realm is not recorded.
