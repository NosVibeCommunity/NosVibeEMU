# Portals: `gp`, `preq` and `player.teleport`

How a player sees the portals of its map, takes one, and how a game master or an operator puts a player on a map.
Code: `crates/systems/portals` (`listing`, `take`, `teleport`, `commands`), the reach arithmetic in `crates/rules`
(`position`, shared with movement). The packets (`gp`, `preq`, `tp`) and their fields are in
[`packets.md`](packets.md) §1–2; the map change itself (out on the old map, the map join on the new one, a save) is the
engine's ([`runtime.md`](runtime.md) §5); portals as content are [`maps.md`](maps.md) §4; moving a player to another
channel is [`channels.md`](channels.md).

Sources are named per rule: **reference server** (the working server the owner provides; handler named in prose),
**game** (the client), **plan** (`docs/plan/phase-2.md`), **ours** (a choice made in this task, with its reason).

## 1. Portals on the map join

| Rule | Source |
|---|---|
| Every map join (entering the world, every map change) sends the joiner one `gp` per portal of the map it joins, in the content's order (by `PortalId`) | reference server: map join event handler (the entities packets of the map instance start with one `gp` per portal of its list, in the order it loaded them) |
| The slot is `MapJoinSlot::Portals`: after the stat sheet (`sc`) and before the entities and the players (`in`). The reference server sends the portals first among the entities (then monsters, drops, NPCs), so the order holds when those come | reference server: map instance entities packets; ours for the slot |
| `gp <x> <y> <destination> <type> <portal> <disabled>`: the portal's cell, the destination's `MapId`, its `PortalType` code, its `PortalId` and the content's disabled mark (`0`/`1`). A random destination sends the map alone (the client draws the portal; where it leads is the server's) | reference server: portal `gp` generator (destination map, type, its own number, disabled); `packets.md`, `gp` |
| Only the joiner receives them; a map whose portals change in a reload is not sent again to the players on it (§5) | reference server: map join (to the joiner only); ours for the reload |

## 2. Taking a portal: `preq`

`preq [<confirmed>]` (C→S): take the portal the player stands on or next to. `confirmed` (`0`/`1`, missing = `0`) is
read and not used: no portal of this phase asks the player to confirm (open question 3). A line that does not read
(`preq 2`, `preq x`) is dropped without an answer and counted (`packets.md` open question 10).

### 2.1 The checks, in order

*Reference server: portal request handler, then the portal trigger event.* Every refusal is silent (no answer) and
counted as a refused packet ([`runtime.md`](runtime.md) §4).

1. **On a map.** A player between two maps takes nothing (ours: the engine has no such player for a handler today; the
   check keeps the handler total).
2. **Cooldown.** Less than `world.portal_cooldown_ms` (**2000 ms**, content) since the player's last map change is
   refused: at 1999 ms refused, at 2000 ms taken. The last map change is the last time the player joined a map
   (entering the world, a portal or a teleport to another map); a move on its own map (`tp`) does not count. The
   reference server answers this refusal with a chat line ("too early"); ours sends nothing until chat exists
   (open question 2). *Reference server: portal request handler (2 s; 5 s on its Act 4 channels); game data: none.*
3. **Alive.** A player with 0 hit points takes nothing. *Reference server: portal request handler (alive = hit points
   above 0).* Its check for a sealed player (a state of its Act 4 raids) has no counterpart yet (open question 1).
4. **Within reach.** The **first** portal of the map, in the content's order, whose cell is within
   `world.portal_reach` (**1**, content) on each axis of the player's cell: the 3 × 3 square around it. No portal
   there: refused. *Reference server: portal request handler (the first of the map's list within ±1 on both axes).*
5. **Takeable.** That first portal, and only it, decides: a portal of a type a player does not take from a base map
   is refused even when another portal is within reach behind it. Taken: `-1` (plain), `0`, `2`, `3`, `6`, `9`, `12`,
   `20` (shop teleport); every other type (raids, the closed and Act 4 types) is refused; the systems that open those
   take them their own way. *Reference server: portal trigger event (the types it lets through outside an
   instance).*
6. **Enabled.** A portal the content marks disabled is refused (ours; the reference server never sees the mark:
   open question 5).

### 2.2 Where a portal leads

| Destination | What happens | Source |
|---|---|---|
| A fixed cell of **another** map | The engine changes the player's map (`Request::ChangeMap` with the cell): the leaver gets `c_map 0 …` and `mapout`, the old map `out`, the new map's join (`at` on the cell, its `gp`s, `in` both ways), then a save. The cooldown starts again | reference server: portal trigger → map change; engine: [`runtime.md`](runtime.md) §5 |
| A fixed cell of the player's **own** map | The player stands there at once: its last walk ends, it is marked for saving (saved later, as a walk is), and the map, the player included, gets `tp 1 <id> <x> <y> 0`. No map change: the cooldown does not start again. An invisible game master's `tp` goes to itself only, as its other moves (`movement.md` §1) | reference server: portal trigger → teleport on the map (`tp` broadcast to the map, last map change unchanged) |
| **Random** (the content's `to_x`/`to_y` absent; the reference server's `-1, -1`) | A map change to a random open cell of the destination map (a walkable cell whose 3 × 3 neighbourhood is walkable, from the shard's seeded generator), also when the destination is the player's own map: it joins the map again | reference server: portal trigger (a random position through the map change); engine: `random_open_cell` |

A fixed destination cell is walkable by content validation ([`maps.md`](maps.md) §4). Should it not be (a map with
no open cell for a random one, a destination map gone), the player stays where it is: on its own map the take is
refused, onto another map the engine drops the change and counts it (`stale_requests`); the `preq` itself was
accepted (ours).

## 3. `player.teleport`

`player.teleport player=<name> map=<id> [x=<x> y=<y>]`, keyed words in any order, answered with one JSON object:
`{"player":"<name>","character":<id>,"map":<id>,"x":<x>,"y":<y>}`. *Reference server: its teleport commands (to a
map's random position, to a cell of the current map, to a cell of a map), for game masters and above.*

| Rule | Source |
|---|---|
| Game master and above; it changes state. A game master in game may leave `player` out to move itself; an operator must name it | reference server: teleport commands (game master authority); plan 2.8 |
| `player` is a character's name on the channel's shard, matched without case | ours: names are unique without case ([`../characters/selection.md`](../characters/selection.md) §2) |
| With `x` and `y`: that cell, which must be walkable (`Refused("the cell is not walkable")`, also outside the grid). Without both: a random open cell of the map (`Refused("the map has no walkable cell")` when it has none). One of the two alone is a usage error | reference server: teleport commands; ours for the refusals |
| The move is §2.2's: `tp` on the player's own map, a map change (with its save) onto another | reference server: teleport commands (on the map, or through the map change) |
| Errors: `NotFound("player")`, `NotFound("map")`, `Usage("player=<name> map=<id> [x=<x> y=<y>]")` for a missing or unreadable number, `Forbidden` below game master | ours |

The arguments are read by the system itself (a private keyed reader); task 2.10's front ends hand the same text to
every command and bring a shared reader (open question 6).

## 4. Content and reload

| Part | Read | Policy |
|---|---|---|
| `Portals` | at every `preq` and map join | read at use: a reload changes what the next `preq` or map join sees; players already on a map keep the `gp`s they got until they join a map again |
| `MapGrid` | destinations, random cells, `player.teleport` | read at use |
| `WorldSettings` | `portal_cooldown_ms`, `portal_reach` | read at use |

Live state holds no portal: a player holds only its map and cell, and the time of its last map change.

## 5. Cost

`preq` allocates nothing once warm: the line decodes into a `Copy` value, the portals of a map are a slice of the
content version, the answers go through `Ctx::send`, `Ctx::broadcast` and `Ctx::request`, which keep their buffers
between steps. The map join sends one `gp` per portal (a handful per map).

## 6. Tests

- `crates/systems/portals/tests`, in the simulator on the synthetic content (and content built for a test): the `gp`s
  of the town and the field in the map join, after `sc` and before `in`; a portal to another map (the leaver's
  packets in order, the old map's `out`, the new map's `in`, the save and the stored place); the reach square at its
  edges; the cooldown at 1999 and 2000 ms after entering and again after the arrival; a dead player; a random
  destination (an open cell, the same for the same seed: `run_twice`); a portal to its own map (`tp` to the map, no
  save, the cooldown unchanged); an invisible game master's `tp` to itself only; a raid portal hiding one behind it,
  a disabled portal, a shop teleport; the disabled mark in `gp`; malformed and confirmed `preq`;
  `player.teleport` to another map, on the same map, to a random cell, every refusal, a game master moving itself
  and another, a player forbidden.
- `crates/systems/presence/tests`: the town's map join now ends with its two `gp`s.
- `crates/testkit/tests/cases/channel_move.rs`: `player.teleport` over TCP on the real runtime (`tp`).

## 7. Open questions

1. **Portals of later systems.** The reference server also refuses a sealed player (its Act 4 raids), offers the
   player's own extra portals (miniland, time-spaces) to `preq`, uses 5 s on Act 4 channels, and lets more types
   through inside instances (raids, time-spaces, Act 4). These are custom to its systems and come, if at all, with
   ours (D31: not copied).
2. **The "too early" message.** The reference server answers a `preq` within the cooldown with a chat line. Whether
   the official server does, and with which text, is unknown; ours stays silent until chat (task 2.9) and the owner
   decide.
3. **`confirmed`.** Read and ignored. The reference server passes it to portal types that ask first (raids); none of
   ours does.
4. **`#preq^1`, the dialog form.** `packets.md` §0 says the dispatcher strips a leading `#` from dialog answers; the
   shard's dispatcher does not do it yet, so `#preq^1` is an unknown header (counted, dropped). `preq 1` works. The
   strip belongs to the dispatcher (`shard`), not to this system.
5. **Disabled portals** (settles [`maps.md`](maps.md) open question 2 for now). The reference server never passes its
   files' disabled mark to the portals it creates, so it shows and takes every portal. Ours keeps the mark: `gp` sends
   it (the client draws the portal as disabled) and `preq` refuses it. The real portal data has none marked; whether
   the mark should be dropped is the owner's.
6. **Keyed arguments.** `player.teleport` and `channel.move` read `name=value` words themselves; task 2.10 brings
   `CommandSpec` parameters and a shared reader. Merging the two means moving these commands onto it (same names,
   same answers).
7. **The `gp` destination** (settles [`packets.md`](packets.md) open question 7). The reference server sends the
   destination's server map number (or an override its portal files carry for some maps, custom: not copied). Ours
   sends the destination `MapId`; a copy of a map (an instance) keeps its `MapId`, so no client number is needed.
8. **Portal cells on real grids** ([`maps.md`](maps.md) open question 1) stays open: the real portals are not loaded
   in this repository.
