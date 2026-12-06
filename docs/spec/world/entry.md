# Entering the world and maps

Where a character entering the world stands, and what the client is sent so that it draws the map and the
character: the world entry (once per login) and the map join (on every map). Code: `crates/systems/presence`
(`placement`, `character`, `look`), `crates/systems/inventory` (`listing`: the pockets and `equip`); the slots and their order are `game-api`'s ([`runtime.md`](runtime.md) §5); the packets
are in [`packets.md`](packets.md). Who sees whom is [`visibility.md`](visibility.md).

Sources are named per rule: **reference server** (the working server the owner provides; handler named in prose),
**client notes** (the client reverse engineering notes kept in the reference server's repository), **plan**
(`docs/plan/phase-2.md`, decision number), **here** (a choice made in this task, with its reason).

## 1. Placement

The engine asks the placement system on every entry ([`runtime.md`](runtime.md) §6, "Placement"); presence is it.

| Case | Place | Source |
|---|---|---|
| A character the world never saved (stored save version 0: a new character) | the start point (`world.toml`, `[start]`) moved by an offset drawn in `[-radius, radius]` on each axis, x first; the start point itself when that cell is blocked or outside the grid | reference server: character creation (offset, then the start point on a blocked cell); the range: [`maps.md`](maps.md) §5 |
| A saved character on a walkable cell | that cell | reference server: character load |
| A saved character on a blocked cell, or a cell outside the grid | a random position of the same map: a cell whose 3×3 neighbourhood is walkable; any walkable cell when no cell has that room ([`runtime.md`](runtime.md) §2, random position) | reference server: character load (a blocked saved cell becomes a random position of the map, drawn among the cells it can "walk around"); the fallback is ours (its draw has no answer on such a map) |
| A saved map that no longer exists, or that has no walkable cell | the safe place (`world.toml`, `[safe]`) | here: the reference server has no rule (its lookup fails); the safe place is where a lost map sends players (plan, "Faults") |

- The start point of a new character replaces the position the lobby stored at creation (`persistence::StartingValues`):
  the lobby has no map data, the world does. This settles [`../characters/selection.md`](../characters/selection.md)
  open question 3.
- A player that stands where it was saved is not marked for saving; any other place is saved by the next save, so a
  new character's start cell is stored by its first periodic save (engine: [`runtime.md`](runtime.md) §6).
- Every draw comes from the shard's seeded generator: the same seed and the same messages give the same cells.

## 2. Map join

Sent to the joiner after it stands on the map, in the slot order of `game-api` (the reference server's map join
order). Presence fills these slots, the inventory `equipment`, the monsters system its own two (task 5.2); a slot
without a system sends nothing. The reference server sends the players present before the map's entity packets
(portals, monsters, drops, NPCs); the portals stay before the players here (Phase 2's order: both are drawn the
same), the monsters and NPCs come after them.

| Slot | Packet | Values | Source |
|---|---|---|---|
| character info | `c_info` | name, `-`, group `-1`, family `-1`, `-`, character, authority `3` for a game master else `0`, gender, hair style, hair colour, class, reputation icon `0`, compliment `0`, form (morph, card upgrade ×2 while transformed, else `0`: [`../specialists/transformation.md`](../specialists/transformation.md) §4), invisible (an invisible game master), `0`, `0`, `0`, `0` | reference server: `c_info` generation |
| character mode | `c_mode` | the player, form (morph, card upgrade, wings design while transformed, else `0`, `0`, `0`), arena `0`, size `100`, wings costume `0` | reference server: `c_mode` generation |
| equipment (inventory) | `equip` | the main weapon's and armour's marks, then each worn item ([`../items/packets.md`](../items/packets.md) §2); `equip 0 0` with nothing worn | reference server: "refresh equipment" |
| level | `lev` | level, its experience, job level, its job experience, the experience the level and the job level need (`progression.toml`), reputation `0`, skill points `0`, hero experience, hero level, what the hero level needs, `0` | the rewards system ([`../rewards/experience.md`](../rewards/experience.md) §4); reference server: "refresh level" |
| stats | `stat` | stored HP and MP as current (cut to the maxima at later rebuilds: [`../stats/api.md`](../stats/api.md) §1), the stat sheet's maxima, `0`, options `0` (sent by the stats system: [`../stats/api.md`](../stats/api.md) §2) | reference server: "refresh stat"; plan D62 |
| `at` | `at` | character, the map's client map, x, y, direction `2`, `2` for a game master else `0`, the map's music, `-1` | reference server: `at` generation |
| condition | `cond` | the player, may attack, may move, its speed (the sheet's; the stats system) | reference server: `cond` generation |
| equipment look | `eq` | character, `0` (player), `2` (game master) or `6` (invisible game master), gender, hair style, hair colour, class, the eleven drawn items (`-1` when empty), the main weapon's and armour's marks ([`../items/packets.md`](../items/packets.md) §2) | reference server: `eq` generation |
| map name | `c_map` | `0`, the map's name ID, `1` | reference server: `c_map` generation |
| stat sheet | `sc` | the window of the character's stat sheet (`rules::stats::window`: class, level, items, tattoos; sent by the stats system, task 4.7). Until task 4.7, the level-1 statistics of the class whatever the level (table below) | reference server: "refresh stat char"; plan D62 (D29 before) |
| fairy | `pairy` | `pairy 1 <character> 0 0 0 0` without a fairy; with one `4`, element, rate, look ([`../items/packets.md`](../items/packets.md) §2); sent on every join, with or without a fairy | reference server: map join (its fairy refresh) |
| portals | `gp` each | the portal's cell, destination map, type, number and disabled mark, in the content's order ([`portals.md`](portals.md) §1) | reference server: map join (the map's entities packets start with its portals) |
| players | `in` each | [`visibility.md`](visibility.md); each player's worn items, marks and fairy ([`../items/packets.md`](../items/packets.md) §2) | reference server: map join |
| mates (companions) | `in 2` each, then the joiner's `ctl`, `cond`, its windows again when one was placed, `pinit`, `pst` | the joiner's living team placed next to it, then every mate of the instance in table order ([`../companions/entities.md`](../companions/entities.md) §3) | reference server: map join's party information |
| monsters (monsters) | `in 3` each | every monster of the instance in table order, without the appearing effect ([`../monsters/entities.md`](../monsters/entities.md) §6) | reference server: map join (the map's entity packets: portals, monsters, drops, NPCs, after the players present) |
| ground items (rewards) | `in 9` each | every item on the instance's ground in table order ([`../rewards/drops.md`](../rewards/drops.md) §3) | the same |
| NPCs (monsters) | `in 2` each | every NPC of the instance in table order, with its placement's dialog | the same |

**`sc` before stat sheets** (plan D29; replaced by the sheet in task 4.7, whose formula gives this table at level 1 on
the full content: `crates/testkit/tests/cases/sheet.rs`). The reference server computes each statistic at level `l` as
`l + 9 + floor((l - 1) × rate / 10)` (hit rate at range twice that, defences half of it, rounded down) plus a class
bonus (*battle entity algorithm, base statistic and its class bonus table*); at level 1 the rate term is 0. The main
weapon's damage and hit rate are the class's own kind (melee; archer ranged; mage magic, with hit rate 0), the
secondary's the other (*player entity: damage minimum and maximum, hit rate, by class*). With no item, specialist card,
passive skill or buff, critical chance, critical damage, upgrades and resistances are 0 (*algorithm extensions:
damage, hit rate, defence, dodge, resistance*). Golden lines (the full content's class constants):

| Class | `sc` |
|---|---|
| adventurer | `sc 0 0 10 10 10 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0` |
| swordsman | `sc 0 0 10 10 25 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0` |
| archer | `sc 1 0 60 60 35 0 0 0 0 10 10 25 0 0 0 5 20 5 20 5 0 0 0 0` |
| mage | `sc 2 0 10 10 0 0 0 1 0 10 10 20 0 0 0 5 20 25 10 5 0 0 0 0` |
| martial artist | `sc 0 0 10 10 10 0 0 0 0 30 30 20 0 0 0 5 30 15 20 5 0 0 0 0` |

The golden sequence of a level-1 swordsman is pinned in `crates/systems/presence/tests/entry.rs` (its `sc` the
synthetic content's, whose class constants are invented).

**Order on the client.** `c_info` must come before `at`: the client's `at` handler looks up the player named in its
first argument and disconnects when it is not the active player, which the end of `c_info` sets (*client notes:
`at` handler and the unit manager's own-character flag*). The slot order keeps it.

## 3. World entry

The reference server sends, before the first map join (*character load, its initial map join*): the skill list,
time-space records (`rsfi`), reputation (`fd`), passive effects, titles (twice), the view range, inventory
extensions (`exts`), static bonuses, the miniland, two packets of the warehouse and the wiki (`zzim`, `twk`), the
faction, the message under the chat, mate and partner lists (`scp`, `scn`, twice), the inventory, the gold, three
rankings, four `skyinit`, `tbf`, specialist points, `rage`, `rank_cool`, `evtb`, empty mate skills, the battle pass
when enabled, the family packets for a member, and the quick list; after the map join, `scr` and the fish packet.

**Filled in task 6.4:** the mate slot counts and windows (`sc_p_stc`, each pet's `sc_p`, each partner's `sc_n`), by
the companions system, once (the reference sends both lists twice; the second adds nothing) and before the
inventory ([`../companions/entities.md`](../companions/entities.md) §5).

**Filled in Phase 4:** inventory extensions (`exts 0 48 48 48 0`) and inventory (one `inv` per pocket, in the
reference server's order, empty pockets too), by the inventory system ([`../items/inventory.md`](../items/inventory.md)
§1; *reference server: the startup inventory, inventory extensions packet*).

**Filled in Phase 5** (task 5.6, the combat system): the skill list (`ski`: the class's base skills, the tattoos,
the learned skills by cast ID with the passive ones last; sent again after every change of skills or tattoos) and
the quick list (`qslot 0` and `qslot 1`, thirty slots each) ([`../combat/skills.md`](../combat/skills.md) §1, §2).

And (task 5.8, the rewards system) the gold (`gold <gold> 0`: no bank yet) ([`../rewards/drops.md`](../rewards/drops.md) §5;
*reference server: the gold packet at character load*).

And (task 6.2, the specialists system) the specialist points (`sp <additional> <max> <normal> <max>`, after the daily
refill when due) ([`../specialists/points.md`](../specialists/points.md) §1, §3; *reference server: the specialist
point packet at character load*).

**Settled in Phase 2:** every other world entry slot is left out, not sent empty. Reasons: each of these packets has
its own handler in the client (*client notes: handler table*), and none was found reading state another of them sets;
the only dependency found between entry packets is `c_info` before `at` (§2). Each comes with the system that owns
its data, which then knows what "empty" is. The live rung checks that the client draws and walks without them (open
question 1); a packet it turns out to need is added in its empty form by the system that owns it.

The same holds for the map join slots of later systems (family `gidx`, title `tit`, time-space progress,
mini-pet, constant effects, zoom, party, Act 6, map objects): left out ([`runtime.md`](runtime.md) open question 7).

## 4. Leaving a map

The leaver receives `c_map 0 <the map's name ID> 0` and `mapout` before anything of the next map (*reference server:
map leave event*). Others on the map receive `out` ([`visibility.md`](visibility.md)). On leaving the world the same
packets are written, then dropped with the session.

## 5. Open questions

1. **Empty world entry.** Whether the client draws the character, opens its windows and walks with no world entry
   packet at all (§3), and which packets it needs in an empty form, is for the live rung.
2. **The leave pair before the first join.** The reference server sends `c_map 0 <saved map> 0` and `mapout` before
   the first `at` (it sets the current map from the save, then joins it, which leaves it first; *client notes: server
   map packet order*). Ours sends no leave pair on the first entry: there is no map to leave. The reference server
   also has a join path without it (*client notes: join with no current map*); confirm on the live rung.
3. **`cond` once.** The reference server sends `cond` twice in a row in the map join and a third time after the party
   information; ours once, with the same values.
4. **Values before their systems** (plan D29): experience and its maxima (level 1's, whatever the level), reputation
   and skill points `0`, `stat` options `0` (the stored options are not in the world's character record), the
   reputation icon
   `0` (the reference server's reputation table is game data of a later phase). Each changes when its system exists.
   *`sc`, the `stat` maxima and the speed: settled by task 4.7 (the stat sheet, `../stats/api.md`).*
5. **`stat` in the first seconds.** The reference server writes `stat` one way during the first 5 seconds after the
   game start and another after (*"refresh stat"*); both carry the same fields for a character without
   transformation. Not modelled.
6. **Game master roles.** `authority`, `gm_flag` and `gm_mode` use `Role::is_game_master` (trial game master and
   above), the counterpart of the reference server's "controlled game master and above"
   ([`../characters/data.md`](../characters/data.md) has the role mapping).
