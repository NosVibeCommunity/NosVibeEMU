# Placements at run time

A placement is a fixed point of a map where a monster or an NPC stands (`spawns/<map>.toml`, format 3:
[`../content/format.md`](../content/format.md)). This file covers what a placement means once the server runs: which
instances it fills, the cell its monster lands on, the time it takes to come back. The entities themselves, their
packets and their lifecycle are in [`entities.md`](entities.md). Code: `crates/systems/monsters` (`spawning`,
`reconcile`).

Sources are named per rule: **reference server** (the working server the owner provides; handler named in prose),
**plan** (`docs/plan/phase-5.md`, D80–D101), **ours** (a choice made in this task, with its reason).

## 1. Which instances

| Rule | Source |
|---|---|
| Every base instance of a map (one per channel) gets every placement of the map when it opens (`Event::InstanceOpened`). So does a staging instance opened after a fault | plan (D82); reference server: map instance creation |
| One placement has at most one living monster or NPC per instance; the placements' checker holds it ([`entities.md`](entities.md) §7) | plan (D80: the placement's number is the key) |
| Later instance kinds (time-spaces, raids, events: later phases) say themselves what they put on their map; nothing here fills them | plan |
| A placement keeps nothing per instance but its living monster (which names it: `Monster::spawn`) and, while it is dead, one respawn on the instance's list | plan (D81, D82) |

## 2. The cell

| Rule | Source |
|---|---|
| A placement's monster comes to life on the placement's cell, facing its `dir`, and that cell is its spawn cell (where the AI brings it back, task 5.3) | reference server: monster map join (its first position) |
| Content validation keeps a placement's cell inside its map's grid and walkable, in a new placement and in a grid change alike ([`../content/format.md`](../content/format.md)) | plan (D80) |
| Should a placement's cell still be blocked, its monster lands on the nearest walkable cell (`world::landing_cell`: at most `LANDING_RADIUS` steps, else a random walkable cell of the map), and that cell becomes its spawn cell: a guard, since no valid version meets it. A living monster whose cell a grid reload blocks (it walked there, or a game master put it there) moves the same way and the instance sees it (`tp`); a game master's monster's spawn cell moves the same way, without a packet | reference server: a blocked spawn cell becomes a random position of the map; ours: the nearest walkable cell, as for players after a reload (open question 4 of [`entities.md`](entities.md)) |
| Without any walkable cell on the map, the placement stays empty | ours |

## 3. The respawn time

| Rule | Source |
|---|---|
| A monster's placement comes back after its own `respawn`, else its monster's `ai.respawn_time`, in tenths of a second (× 100 ms); `0` (the content leaves zeros out) comes back at the next map tick | reference server: monster respawn (`respawn_time × 100` ms since the death) |
| The time is read at the death, from the version current then | ours: a reload applies from the next death |
| NPCs do not die in this phase: their placements have no respawn (format 3 refuses `respawn` on an NPC) | plan (D80) |

Tests: `crates/systems/monsters/tests/lifecycle.rs` (placement 3 of the synthetic field: 50 tenths, back after 5 s;
placement 1: none written, back at the next tick), `reload.rs` (a blocked cell).
