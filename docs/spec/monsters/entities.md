# Monsters and NPCs on a map instance

What stands on a map instance besides its players: its monsters, its NPCs and (task 5.8) its ground items. Covers how
the client knows each one, the tables and the spatial index that hold them, a monster kind's numbers, how monsters
come to life, leave and come back, the packets that show them, reloads and `monster.spawn`.

Code:

- `crates/world` (`entity`, `monsters`, `npcs`, `ground`, `population`, `spatial`, `sheets`, the entity API of
  `World`).
- `crates/rules/src/stats/monster.rs`.
- `crates/game-api` (`Entity`, the `Ctx` entity methods, `Event::{InstanceOpened, DespawnMonster, MonsterAttacks}`,
  `MapJoinSlot::{Monsters, GroundItems, Npcs}`).
- `crates/packets/src/monsters/`.
- `crates/systems/monsters`.

The placements as content are in [`../content/format.md`](../content/format.md) (`spawns/`). Where a placement brings
its monster at run time is in [`placement.md`](placement.md). The AI is in [`ai.md`](ai.md).

Each rule names its source:

- **reference server**: the working server the owner provides; handler named in prose.
- **plan**: `docs/plan/phase-5.md` and its decisions D80–D101.
- **ours**: a choice made in this task, with its reason.

## 1. Client IDs

| Rule | Source |
|---|---|
| Monsters, NPCs and ground items get their client ID from one counter per map instance. The counter starts at 1, goes up by one for each entity of any of the three kinds, and never gives a number twice while the instance lives. A monster that respawns is a new monster with a new ID | plan (D81: "IDs start at 1") |
| The counter is a `u32`. Once it gave its last number (`u32::MAX`; a recording keeps the exhausted counter as `next_id=0`), the instance refuses every further monster, NPC and ground item (`EntityError::NoClientId`) rather than give a number twice; the shard reports the instance once (`Outbound::Fault`, system `engine`, during `spawn`), and the host logs it. A refused respawn waits on the list (§5) | ours: the rule above, at a limit no real instance reaches (council P5A) |
| The reference server also uses one counter per map instance, but starts it at 25001; it also uses that counter for its map effects. The plan wins. Open question 1 asks whether the client needs a range | reference server: map instance entity ID generator |
| Players keep their character IDs. The client tells the kinds apart by the visual type of each packet (`1` player, `2` NPC, `3` monster, `9` ground item), so a monster and a player may share a number | plan (D81); reference server: every entity packet carries the type |
| A dropped instance takes its counter with it. A new instance of the same map starts again at 1 | ours: the IDs mean nothing outside their instance |
| `World::entity_by_client_id(instance, kind, id)` finds the entity of that kind with that ID. A known ID asked as another kind finds nothing. A sorted index per instance does the lookup by binary search | ours: what `ncif`, `u_s` and pickups name (tasks 5.6, 5.8) |

## 2. Tables and rows

| Rule | Source |
|---|---|
| Each map instance owns three slabs with generational keys: monsters (`MonsterKey`), NPCs (`NpcKey`) and ground items (`GroundKey`). Each key holds its instance and its slot. A key whose entity is gone misses, even after its slot is reused | plan (D81) |
| The tables go with the instance. Winding a warm instance down drops its monsters, NPCs, ground items and respawns | plan (D82) |
| A monster row holds its definition's vnum (never the definition), the placement it stands for (`None` for a game master's), its client ID, its cell, its spawn cell, its direction, whether it moves, HP, MP, its AI state (with its target and when its attention runs out), its next think time, when its next attack may start, its route (the first steps of its path: [`ai.md`](ai.md) §5) and the content version whose maxima its HP and MP are a share of (§7). Its attackers live in the instance's pool ([`ai.md`](ai.md) §3). That is 112 bytes, within the 128-byte budget `monster_entity_bytes` ([`../toolkit/budgets.md`](../toolkit/budgets.md)) | plan (D81, D88: shared sheets, no definition copies) |
| An NPC row is the same without the AI state and the attack: its next think and its route only. A ground item row holds the item's vnum, the amount, the cell, its owner and when it was dropped; task 5.8 fills it | plan (D81) |
| A position changes only through `World` (`move_monster`, `move_npc`, `move_player`), so the spatial index (§3) stays right. The other fields belong to the systems, through `Ctx::monster_mut` and the like | plan (D81: "position only through `World`") |
| `Ctx::spawn_monster` and `Ctx::spawn_npc` refuse a cell that is not walkable on the instance's map, with `EntityError::Blocked` | ours: nothing stands in a wall |
| A walk of a table (`World::next_monster(instance, after)` and the like) takes one row at a time by key, so the caller can change the world between steps. A row removed ahead of the walk is not met | ours: the map join slots and the reconcilers send packets between rows |

## 3. Spatial index

| Rule | Source |
|---|---|
| Each instance keeps one index of everything on it (players, monsters, NPCs, ground items), in buckets of 8 × 8 cells | plan (D84) |
| The index is one list of (bucket, entity) pairs kept sorted. A bucket is its row in the high 16 bits and its column in the low 16. A query reads one run of the list per bucket row it covers, found by binary search. An empty instance holds nothing. An instance with `n` entities holds `n` 16-byte pairs, whatever the size of its map | ours: smaller than a table of buckets for the game's maps (the full content: [`../toolkit/budgets.md`](../toolkit/budgets.md)) |
| `World::within(instance, cell, radius, kinds, out)` appends every entity of `kinds` whose cell is within `radius` on both axes (a square, Chebyshev distance). The square is cut at the grid's edge, never wrapped. Results come bucket row by bucket row, each row in bucket and key order. Once `out` has room, a query allocates nothing | plan (D84); ours for the order |
| Attaching, detaching or moving a player and adding, moving or removing an entity keep the index. A move inside one bucket changes nothing; a move across buckets removes one pair and inserts one | ours |
| Visibility does not use the index: every entity of an instance is sent to all its players ([`../world/visibility.md`](../world/visibility.md) §1). AI notice, area skills, kills and pickups do (tasks 5.3–5.8) | plan (D19, D83, D84) |

## 4. A monster kind's numbers: `MonsterSheet`

Each kind has one sheet, built from its definition the first time a monster of that kind needs it and shared by every
monster of the kind (D88). `World` caches the sheets by content version and clears the cache at the first use after a
version change. Systems read a sheet through `Ctx::monster_sheet::<R>(vnum)`, where `R` declares `Monsters`.

The formulas are the reference server's for wild monsters (its "battle entity algorithm"); its per-class modifier is
always 0 for a wild monster. They are evaluated in `f64`, in the reference server's order of operations, so a value
that lands on a whole number lands on the same one. They are checked against a table of 126 values (9 races × 14
levels, including the band edges) computed by the reference server's own code
(`crates/rules/tests/stats/monster.rs`).

| Number | Rule | Source |
|---|---|---|
| Maximum HP | `x²/2 + (15.5 + b)·x + c`, where `x = level + ⌊(level − 1)·a/10⌋` and `(a, b, c)` depends on the race; the fixed race (8) has 7. The result is multiplied by 1.2 from level 37, 1.5 from 52, 1.8 from 62, 2.5 from 72 and 3.5 from 82. Level 81 takes 2.5: the reference server's "81 and above" band comes after "72 to 81" in a first-match switch. Then the definition's `hp` is added and the sum floored, at least 1 | reference server: basic HP |
| Maximum MP | `⌊(5.25 + g)·x + d⌋ + (k + 1)·2·(m + 1 + 2k)`, where `k = ⌊(x − 6)/4⌋`, `m` is the reference server's remainder of `x − 2` by 4, and `(d, a, g, z)` depends on the race. The fixed race has `4 + mp` | reference server: basic MP |
| Damage (least, most) | depends on the attack kind and the race: `level + (a − 7.2) + 3.2w + ⌊(level − 1)·b/10⌋ + added + c` for the least and `level + a + 4.8w + … − c` for the most, where `c` comes from the AI's `weapon_info` | reference server: attack |
| Hit rate | melee, ranged and magic formulas by race | reference server: hit rate |
| Defence (melee, ranged, magic), dodge | race tables, from the armour level | reference server: defence, dodge |
| Critical chance, critical damage | the definition's value plus 4 and plus 70 | reference server: monster critical chance and damage |
| Level, race, element and its rate, resistances, upgrades, speed, the basic attack's kind and range | copied from the definition | reference server |
| Effects (`basic_effects`, `card_effects`, `mode_effects`) | not in the sheet. The damage pipeline and buffs read them from the definition when they use them (tasks 5.4, 5.7) | plan (D88) |

HP and MP in percent (`in`, `st`) are `value · 100 / max`, rounded down. The result is 0 at none or when there is no
maximum, at least 1 while any is left, and at most 100 (`MonsterSheet::percent`). *Source:* reference server, battle
entity HP and MP percentages, as for players.

## 5. Lifecycle

| Rule | Source |
|---|---|
| When a map instance opens, the engine raises `Event::InstanceOpened` before the first player's map join. This happens for the first visitor of a cold map and for a staging instance after a fault. The monsters system brings every placement of the map to life: monsters, then NPCs, each in placement-number order. Nothing is sent, because nobody stands there yet: the joiner's map join lists them (§6) | plan (D82: created when the instance opens); reference server: map instance creation spawns every placement |
| An instance a recording restores raises no `InstanceOpened`: it already holds its entities | ours |
| A placement comes to life on its spawn cell ([`placement.md`](placement.md)), facing its direction, with the maximum HP and MP of its kind's sheet | reference server: monster map join (full HP and MP) |
| A warm instance (no player on it) keeps its monsters and does not tick. A respawn that falls due while it is warm comes back at its first tick once a player is there again, after the map join that listed the living ones | plan (D82) |
| `Event::DespawnMonster { monster, respawn }` takes the monster off its instance and sends `out 3 <id>` to the instance. Combat raises it after a death (task 5.6); other systems raise it to take a monster away | plan ("Lifecycle") |
| When `respawn` holds and the monster stands for a placement still on the instance's map, that placement's respawn is listed: due after the placement's own `respawn` time, or else after its monster's `ai.respawn_time`, in tenths of a second (× 100 ms). Both times are read at the death, so a reload of either one applies from the next death | reference server: monster respawn (due when the time since death reaches `respawn_time × 100` ms) |
| The respawn list is per instance, sorted by (due time, placement). Each tick of an active instance takes every respawn that is due and brings it back with the appearing effect (§6). There is no timer per monster | plan (D82) |
| A due respawn whose placement has left the map, or whose monster or NPC is already alive (a reload brought it back), is dropped | ours: a placement has one living monster |
| A placement that cannot come to life when it should (an instance opening, a respawn due, a reload's addition or replacement: no walkable cell left on the map, no sheet for its kind, no client ID left) keeps a respawn due one idle think (`[ai] idle_think_ms`, the next tick without `[ai]`) later, counted (`World::respawn_retries`), so each placement of an open instance always has its living one or a respawn due; a tick takes each due respawn once | ours (council P5A): the reference server drops a spawn that fails |
| A game master's monster (no placement) never comes back | plan (D101) |
| With `respawn = false`, the placement stays empty. The placements' checker (§7) reports it, because nothing brings it back until the instance is dropped | ours (open question 6) |
| The tick handler (`spawning::tick`) brings back the respawns due, then runs the AI ([`ai.md`](ai.md)). A tick allocates nothing: the due check reads the head of the list | plan |
| `Event::MonsterAttacks { monster, target, skill }` is raised by the AI ([`ai.md`](ai.md) §4), and combat answers it (task 5.6) | plan ("Attack choice") |

## 6. Packets

| Packet | Direction | Fields and rules | Source |
|---|---|---|---|
| `in 3` | S→C | `in 3 <vnum> <id> <x> <y> <dir> <hp%> <mp%> 0 0 0 -1 <no effect> 0 <morph> - 0 -1 0 0 0 0 0 0 0 <invisible>`: 26 fields. `no effect` is `1` in a map join's list and `0` when the monster comes to life in front of players (respawn, game master's spawn), so the client plays the appearing effect. A monster of the fixed race appears without the effect. `morph` is `0`; `invisible` is `0` | reference server: the monster `in` packet and its generator; monster respawn (the effect unless the race is fixed) |
| `in 2` | S→C | `in 2 <vnum> <id> <x> <y> <dir> <hp%> <mp%> <dialog> <faction> <owner kind> <owner> <no effect> <sitting> <morph> <name> 0 -1 0 0 0 0 0 0 0 0 <ts> <ts owner> 0`: 29 fields. A placed NPC sends its placement's `dialog` (`0` without one), faction `0`, owner kind `0`, owner `-1`, sitting `0`, morph `-1`, name `@` (its definition's own), `ts` `0` and `ts owner` `0`. Mates and partners share the layout: owner kind `3`, the owner's character, kind + 1 in field 17 ([`../companions/entities.md`](../companions/entities.md) §4) | reference server: the NPC `in` packet and its generator |
| map join | S→C | The joiner gets `in 3` for every monster of its instance and then `in 2` for every NPC, each in table order and without the effect, after the players present. The slots are `MapJoinSlot::Monsters`, `GroundItems` (task 5.8) and `Npcs`, in that order, after `Players`. In the reference server's order, portals come first, then monsters, drops and NPCs; the portals stay before the players here, as in Phase 2 ([`../world/entry.md`](../world/entry.md)) | reference server: map join entity packets |
| redraw | S→C | After `mapclear` (`Request::RefreshEntities`, a portal of the map changed), each player gets its portals again; then the monsters', ground items' and NPCs' slots (`MapJoinSlot::is_shared`) run once for the whole instance and their packets go to it at once (`Ctx::send_listing`), each written once: a map of 438 monsters and 100 players writes 438 `in 3`, not 43,800. Every player gets the same lines in the same order as a join's | reference server: its map clear sends every entity again; ours for writing each once (council P5A) |
| `shop 2 <id> 1 <menu> <sign> <name>` | S→C | After an NPC's `in 2` (map join, redraw, coming to life), the sign of its placement's shop (`shops/<map>.toml`, task 7.3); a reload that changes a shop redraws its NPCs ([`../npcs/dialogs.md`](../npcs/dialogs.md) §4) | reference server: the map listing's NPC shop packet |
| `out 3 <id>` | S→C | A monster leaves (despawn, a placement removed or replaced). It goes to the whole instance. `out 2 <id>` is the same for an NPC | reference server: despawn |
| `tp <type> <id> <x> <y> 0` | S→C | A monster or NPC moved by a grid reload (§7). It goes to the whole instance | as for players ([`../world/packets.md`](../world/packets.md)) |
| `mv <type> <id> <x> <y> <speed>` | S→C | The codec takes an NPC or a monster reference (`EntityRef::npc`, `EntityRef::monster`). The AI sends it ([`ai.md`](ai.md) §6) | reference server: `mv` |
| `cond <type> <id> <no attack> <no move> <speed>` | S→C | The existing codec; the AI and buffs send it for monsters (tasks 5.3, 5.7) | reference server: `cond` |
| `ncif <type> <id>` | C→S | The player selected an entity. The codec reads the reference (`SelectEntity`); an ID beyond `u32` names no entity. The handler is task 5.6's (open question 2) | reference server: the `ncif` packet and its handler |
| `st <type> <id> <level> <hero level> <hp%> <mp%> <hp> <mp> <max hp> <max mp> <icon> [<card>.<level> …]` | S→C | The answer to `ncif`. `hero level` is `0` except for a player; `icon` is `0`. The running buffs (card and caster level, at most 16 here) follow, and are left out when there are none. The client reads buffs from field 11 | reference server: the `st` packet and its generator |

Every packet that names an entity goes to `Audience::Instance` (D19, D83). The codecs and their golden lines are in
`crates/packets/tests/cases/monsters.rs`.

## 7. Reload

The monsters system reads `Spawns`, `Monsters` and `MapGrid`, all three as `Reconcile`. Each has a reconciler, run on
every open instance after a commit that changed it, and a checker
([`../content/reload.md`](../content/reload.md) §2).

| Kind | What a commit does to living entities | Source |
|---|---|---|
| `Spawns` | A placement gone from the map takes its living monster or NPC away (`out`) and its respawn off the list. A placement added comes to life (`in`, with the effect). A placement whose monster, cell or direction changed, or an NPC's whose dialog changed (the clients hold it from its `in 2`), has its living one replaced: `out`, then `in` without the effect, with a new client ID and full HP. A changed `moves` is applied to the living one. A placement that cannot come to life keeps a respawn due (§5). A changed respawn time is read at the next death | plan ("Reload": `Spawns`) |
| `Monsters` | A monster or NPC whose definition is gone is taken away (`out`); only a game master's monsters can meet this, since content validation stops a placement from naming a removed definition. One whose definition changed keeps its ID and cell, and its share of HP and MP is applied to the new maxima, rounded up so a living monster stays alive. Only one whose HP is a share of an earlier version's maxima is rescaled (`maxima_version`, the version it came to life or was last rescaled under): one the same commit brought to life (a placement moved, added or replaced; a respawn or a game master's spawn since) has the new maxima already (council P5A). Nothing is sent: the client draws the monster from its own files by vnum, and the share it shows does not move. The next `st` shows the new numbers. The sheet cache is rebuilt for the new version (§4) | plan ("Reload": `Monsters`) |
| `MapGrid` | A monster or NPC whose cell is no longer walkable is put on the nearest walkable cell (`world::landing_cell`), and the instance gets its `tp`. The others stay. A monster or NPC whose spawn cell is no longer walkable (a game master's monster, or one placed on a cell blocked when it came to life: validation keeps placement cells walkable) gets a new spawn cell the same way, without a packet. Either way its route is dropped: its steps were laid from the old cell. One left with no walkable cell on the map is taken away (`out`); a placed one keeps a respawn due (§5), a game master's never comes back | ours, as the engine does for players; council P5A for the route, the NPCs' spawn cell and the removal ([`../content/reload.md`](../content/reload.md), D41) |

The checkers:

- **Placements:** each living monster or NPC that stands for a placement stands for one of its instance's map, with
  that placement's definition, and only once. Each placement of the map has its living monster or NPC, or a respawn
  due. No respawn waits for a placement that has left the map.
- **Definitions:** every monster and NPC has its definition in the version, with HP and MP within its sheet's maxima.
- **Grids:** every monster and NPC stands on a walkable cell, and the spatial index finds it there.

Tests: `crates/systems/monsters/tests/reload.rs`. The content probe (`testkit::probe`, `scenarios/content/probe`)
mutates every part, `Spawns`, `Monsters` and `MapGrid` among them, on a world whose maps carry monsters and NPCs, and
requires the monsters system to read each part it reconciles after every commit.

## 8. `monster.spawn`

`monster.spawn <vnum> [<amount>] [<moves>] [<player>]` (alias `mob`, role game master; full table in
[`../toolkit/commands.md`](../toolkit/commands.md)) puts `amount` monsters of `vnum` on the player's instance. `amount`
defaults to 1 and is at most 50; `moves` defaults to `yes`. In game, the player is the caller. For each monster, up to
16 cells are drawn within 3 of the player on each axis; it goes on the first walkable one, or on the player's own
cell if none is. The monsters stand for no placement, face direction 2, appear with the effect, never come back after
a despawn, and the placements' checker does not count them. The answer lists each monster's ID and cell, the vnum and
the map. An unknown vnum or an amount outside 1–50 is refused. *Source:* plan (D101, "GM commands"); the radius, the
draws and the cap are ours.

## Open questions

1. **ID range.** The reference server numbers map entities from 25001; the plan starts at 1. Does any client packet
   need monster and NPC IDs apart from character IDs, for example one that names an entity without its visual type?
   No source settles it. If one does, the counter's start is a single constant in `world::population`.
2. **`ncif` and `st`.** Only the codecs exist. The handler (selection, `st` for a living entity of the map other than
   the player, the buffs) is task 5.6's, together with targets.
3. **NPC HP.** NPCs get their HP and MP from the monster formulas (§4), as the reference server computes them for
   every battle entity. Does the client show NPC HP anywhere this matters?
4. **A blocked spawn cell.** The reference server puts a monster whose spawn cell is blocked on a random position of
   the map. Ours lands it on the nearest walkable cell ([`placement.md`](placement.md)). Content validation keeps
   spawn cells walkable (grid changes included), so no valid version meets this today: the landing is a guard.
5. **Linked instances.** `in` for monsters is not sent across linked maps (`world/visibility.md`): the reference server
   shows players only there. Confirm with a capture when linked maps carry monsters.
6. **Despawn without respawn.** `DespawnMonster { respawn: false }` on a placed monster leaves its placement empty
   until the instance is dropped, and the placements' checker reports it. Task 5.6 decides whether any death of a
   placed monster does that (the reference server's one-shot event monsters belong to later phases).
7. **Sheets and effects.** The sheet does not fold in the definition's passive effects (`basic_effects`). Tasks 5.4
   and 5.7 decide whether they become a base overlay or are read at use.
