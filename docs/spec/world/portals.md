# Portals: `gp` and `preq`

How a player sees the portals of its map and takes one. Code: `crates/systems/portals` (`listing`, `take`, `teleport`),
the reach arithmetic in `crates/rules` (`position`, shared with movement). The packets (`gp`, `preq`, `tp`) and their
fields are in [`packets.md`](packets.md) §1–2; the map change itself (out on the old map, the map join on the new one, a
save) is the engine's ([`runtime.md`](runtime.md) §5); portals as content are [`maps.md`](maps.md) §4; moving a player
to another channel is [`channels.md`](channels.md).

Sources are named per rule: **reference server** (the working server the owner provides; handler named in prose),
**game** (the client), **plan** (`docs/plan/phase-2.md`), **ours** (a choice made in this task, with its reason).

## 1. Portals on the map join

| Rule | Source |
|---|---|
| Every map join (entering the world, every map change) sends the joiner one `gp` per portal of the map it joins, in the content's order (by `PortalId`) | reference server: map join event handler (the entities packets of the map instance start with one `gp` per portal of its list, in the order it loaded them) |
| The slot is `MapJoinSlot::Portals`: after the stat sheet (`sc`) and before the entities and the players (`in`). The reference server sends the portals first among the entities (then monsters, drops, NPCs), so the order holds when those come | reference server: map instance entities packets; ours for the slot |
| `gp <x> <y> <destination> <type> <portal> <disabled>`: the portal's cell, the destination's `MapId`, its `PortalType` code, its `PortalId` and the content's disabled mark (`0`/`1`). A random destination sends the map alone (the client draws the portal; where it leads is the server's) | reference server: portal `gp` generator (destination map, type, its own number, disabled); `packets.md`, `gp` |
| Only the joiner receives them. A reload that changes a map's portals is to send the new list to the players on it (§4) | reference server: map join (to the joiner only); plan for the reload |

## 2. Taking a portal: `preq`

`preq [<confirmed>]` (C→S): take the portal the player stands on or next to. `confirmed` (`0`/`1`, missing = `0`) is
read and not used: no portal of this phase asks the player to confirm (open question 2). The client's answer to a
portal dialog, `#preq^1`, is the same packet: the dispatcher drops the `#` of every dialog answer
([`packets.md`](packets.md) §0; owner, 2026-12-04: as the reference server reads it). A line that does not read
(`preq 2`, `preq x`) is dropped without an answer and counted (`packets.md` open question 10).

### 2.1 The checks, in order

*Reference server: portal request handler, then the portal trigger event.* Every refusal is counted as a refused
packet ([`runtime.md`](runtime.md) §4); all but the cooldown's are silent.

1. **On a map.** A player between two maps takes nothing (ours: the engine has no such player for a handler today; the
   check keeps the handler total).
2. **Cooldown.** Less than `world.portal_cooldown_ms` (**2000 ms**, content) since the player's last map change is
   refused: at 1999 ms refused, at 2000 ms taken. The last map change is the last time the player joined a map
   (entering the world, a portal or a teleport to another map); a move on its own map (`tp`) does not count. This
   refusal, and only this one, is answered: the taker alone gets `say 1 <character> 10 You will be able to move
   shortly.` (an information line, yellow), whether a portal is near or not, since the cooldown is checked first.
   *Reference server: portal request handler (2 s; 5 s on its Act 4 channels; the "portal too early" chat message, its
   English text, as an information chat line); owner, 2026-12-04: as official. Game data: none.* The client's own
   string table holds the same text (without the full stop) as message 10094; the reference server sends the text,
   not the number, and so do we. Other languages come with the server's translations (not built).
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
6. **Enabled.** A portal the content marks disabled is refused, and `gp` sends the mark (the client draws the portal
   as disabled). *Owner, 2026-12-04: keep the mark. The reference server never passes its files' disabled mark to the
   portals it creates, so it shows and takes every portal; the real portal data has none marked today.*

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

The world's command (`runtime`'s world commands, [`../toolkit/commands.md`](../toolkit/commands.md) §7): its three
forms, its arguments and answers are there. Portals do not register a teleport of their own; a same-map portal uses
portals' own move on a map (`teleport::on_map`), whose `tp` rule (to the map, or to an invisible game master only) is
the same as the command's `<x> <y>` form.

## 4. Content and reload

The system declares what it reads with its own policy per part (`system_portals::Reads`, `content::declare_reads!`;
the policy is the reader's: [`../content/reload.md`](../content/reload.md) §3) and reads through `ctx.view::<Reads>()`:

| Part | Read | Declared policy | On a reload |
|---|---|---|---|
| `Portals` | at every `preq` and map join | `Reconcile` | a `preq` and a map join read the version they run in; the clients keep the `gp` list their last map join sent, which the reconciler repairs (below) |
| `WorldSettings` | `portal_cooldown_ms`, `portal_reach` | `ReadAtUse` | read at use |

Not the grid: a destination's cell is checked, and a random one picked, by the engine when it moves the player
(`ctx.move_player`, `Request::ChangeMap`), which reads the grid at use; moving players off cells that became blocked
is the engine's reconciler. *Task 3.4: the probe found the earlier `MapGrid: ReadAtUse` declaration never read.*

**The reconciler** (`reconcile::reconcile_portals`), on each open instance of a map whose portals changed (the maps a
changed portal stood on, before and after):

| What changed on the instance's map | The instance gets | Source |
|---|---|---|
| a portal that stood there is gone: removed, or moved to another map or another cell | `mapclear`, then each player its entity slots again (`Request::RefreshEntities`: the map's `gp`s; later monsters, NPCs, drops) | reference server: its portal removal calls its map clear (`mapclear` to the map, every entity again, no player) |
| otherwise, portals added there or changed (destination, type, disabled mark) | one `gp` each, in ID order | reference server: its portal spawn broadcasts the new `gp`; its portal lock sends `gp` again with the new type or disabled mark |

To the instance alone (`Audience::Instance`): each map shows its own portals, the linked map's players do not get
them. An instance without players gets nothing. A player standing on a portal's cell when the portal moves stays; a
`preq` uses the new cells. A removed portal still drawn (if `mapclear` did not clear it: the live rung) is refused
when taken, as any `preq` reads the current version. It keeps no state of its own: no checker (the probe checks the
clients' `gp` lists through its client model).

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
  with the server's systems, the world's `player.teleport` to another map, to a cell of the same map (`tp`), with
  the same map and a cell (a map change), to a random cell, every refusal, a game master moving itself and another,
  a player forbidden.
- `crates/testkit/tests/cases/reload.rs`: the reconciler on the synthetic field (a portal added and one disabled: two
  `gp`s to the field alone; moved: `mapclear` and the `gp`s to each player; removed: the same) and the town's
  `mapclear` when the corridor it leads to is removed ([`../content/reload.md`](../content/reload.md) §5).
- `crates/testkit/tests/cases/replay.rs`: a recording with walks, a rest, a portal, a teleport and a channel move
  replays ([`../toolkit/recorder.md`](../toolkit/recorder.md)).
- `crates/systems/presence/tests`: the town's map join now ends with its two `gp`s.
- Scenarios, in both modes (`scenarios/world/`), on the synthetic content (portal 7 of the corridor leads to its own
  map): `portal` (another map: the leaver's packets, the field's `gp`s, both maps' `in` and `out`, the save),
  `portal_too_soon` (the chat line, then taken after 2 s), `portal_out_of_reach`, `portal_dialog` (`#preq^1`),
  `portal_random`, `portal_same_map` (`tp` to the map, the cooldown not started again), `teleport_to_map`,
  `teleport_on_map`, `teleport_own_map`, `teleport_random`, `teleport_refused`, `teleport_in_game`. The raid, shop
  and disabled portals and the dead player stay in the Rust tests: the synthetic content has no such portal and a
  fixture no hit points.

## 7. Open questions

1. **Portals of later systems.** The reference server also refuses a sealed player (its Act 4 raids), offers the
   player's own extra portals (miniland, time-spaces) to `preq`, uses 5 s on Act 4 channels, and lets more types
   through inside instances (raids, time-spaces, Act 4). These are custom to its systems and come, if at all, with
   ours (D31: not copied).
2. **`confirmed`.** Read and ignored. The reference server passes it to portal types that ask first (raids); none of
   ours does.
3. **The `gp` destination** (settles [`packets.md`](packets.md) open question 7). The reference server sends the
   destination's server map number (or an override its portal files carry for some maps, custom: not copied). Ours
   sends the destination `MapId`; a copy of a map (an instance) keeps its `MapId`, so no client number is needed.
4. **Portal cells on real grids** ([`maps.md`](maps.md) open question 1) stays open: the real portals are not loaded
   in this repository.
