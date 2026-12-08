# Maps and grids

What a map is to the client and to the server, and where its data comes from. Code: `crates/content` (`grid`,
`kinds/map`, `kinds/portal`), `tools/importer` (`archive`, `maps`). The file format of the content is
[`../content/format.md`](../content/format.md).

Sources are named per rule: **reference server** (the working server the owner provides; file and method in prose),
**client notes** (the client reverse engineering notes kept in the reference server's repository), **game**.

## 1. The grid

A map's walking grid is the bytes of its entry in the client's `NStcData.NOS`:

| Offset | Type | Meaning |
|---|---|---|
| 0 | i16 LE | width (columns) |
| 2 | i16 LE | height (rows) |
| 4 | `width × height` bytes | one flag byte per cell, row after row: cell `(x, y)` is byte `4 + y × width + x` |

*Reference server: map grid (its content definitions read the grid file as above) and map data DTO (width, height,
grid bytes).* The server keeps these bytes as they are; one grid is shared by every map that uses it and every running
copy of those maps (plan §6).

A grid is refused when it is shorter than its 4 header bytes, when a side is not above zero, or when the cells are not
exactly `width × height` bytes (*reference server: map grid read*). Sides are at most `i16::MAX` (the header is
signed).

### Cell flags

| Bit | Mask | Meaning | Used in Phase 2 |
|---|---|---|---|
| 0 | `0x01` | not walkable | yes: walks, portals, start and safe cells |
| 1 | `0x02` | attacks do not pass | no (combat) |
| 2 | `0x04` | unknown | no |
| 3 | `0x08` | no monster aggro | no (monsters) |
| 4 | `0x10` | no PvP | no (PvP) |
| 5 | `0x20` | mate doll zone | no (mates) |
| 6, 7 | | not named anywhere; kept as they are | no |

*Reference server: map cell flags of its path finding helper.*

### Walkability

A cell is walkable when it is inside the grid and bit 0 is clear; outside the grid is never walkable, at either edge
(*reference server: path finding helper, walkability check; map extensions, blocked zone*). Coordinates are `x` (column,
from the left) and `y` (row, from the top), both from 0.

## 2. Where grids come from: `NStcData.NOS`

The client stores the grids in one archive, `NostaleData/NStcData.NOS`, an `NT Data` archive keyed by map number
(*client notes: map archives; reference server: the archive reader of its map tools*):

| Offset | Type | Meaning |
|---|---|---|
| `0x00` | 16 bytes | `NT Data` and a version text |
| `0x10` | i32 LE | entry count |
| `0x14` | u8 | set when the client may index the table directly by ID |
| `0x15` | count × (i32 LE ID, i32 LE offset) | the table |
| offset | i32, i32 LE unpacked size, i32 LE stored size, u8 packed, stored bytes | one record: zlib when `packed` is not 0 |

- Two rows with one ID: the first is the entry (the client's lookup finds it first: *client notes, find function*).
- The importer refuses a count above 2²⁰ and a record size above 64 MiB (larger than anything the client holds), a
  record outside the file (a negative offset included: offsets are signed, all arithmetic on them is checked), a zlib
  stream that is broken or that does not unpack to its recorded size.

`importer unpack <NStcData.NOS> <dir>` refuses an archive larger than 256 MiB before reading it into memory
(`cli::MAX_ARCHIVE`; the client's own is a few MiB), then writes each entry to `<dir>/<id>`, unpacked and unchanged,
named by its number (with the optional prefix; a name that is no file name is refused before anything is written). Each
entry is written as soon as it is unpacked, so at most one entry's bytes are held at a time; unpacking the entries may
read and write at most 1 GiB in all (`unpack::MAX_TOTAL_UNPACKING`), past which it stops with an error (ours: bounds
memory, time and disk on a hostile file). Each entry is charged every time it is unpacked (many rows may point at one
record), *before* it is unpacked and whatever comes of it: the stored bytes it reads (a large stream may unpack to
almost nothing) plus the most it writes, its stored size when stored as is, else the unpacked size its header gives (an
unpacking stops one byte past that size, so a stream that unpacks too far costs its share as well).

The grids of the client this repository serves are unpacked so into `data/client/maps/` and committed there, byte for
byte. `importer build` writes each file there whose name is a map number (`0..=65535`, no leading zero) and that is a
valid grid to `data/grids/<id>.bin`, unchanged, and lists the others (not a map number, not a grid); every map of
`data/maps/maps.toml` is one of those grids ([`../content/import.md`](../content/import.md) §0).

## 3. Maps and client maps

A **map** (`MapId`) is the server's: a document in the content with an ID, the **client map** it is drawn as (its own
ID unless set), the text ID of its name, its music, and its flags (*reference server: configured map object, with
`map_id`, `map_vnum`, `map_name_id`, `map_music_id`, `flags`*). Several maps may share a client map, and then one
grid.

What the client is told (the packets are in [`packets.md`](packets.md) when task 2.3 writes it):

| Packet | Field | From the map | Source |
|---|---|---|---|
| `at` | map | the client map | reference server: `at` packet generation (map vnum) |
| `at` | music | the music | same |
| `c_map` | name | the name's text ID | reference server: `c_map` packet generation |

Flags of Phase 2: `base`, a permanent map of the world (as opposed to an instance). The position of a character is
saved only on a base map (*reference server: walk handler, which keeps the saved position only on a base map*). The
importer marks every map `base` but the instances of the capture's exclude list (minilands, raids, dungeons:
[`../content/import.md`](../content/import.md) §0). The
reference server has many more flags (acts, factions, PvP, raid, ...); each comes with the phase that reads it.

### On a reload

A map's two parts change differently ([`../content/reload.md`](../content/reload.md) §2, §5; plan D36, D41):

- **The grid part** (the client map it is drawn as, and that grid's cells; the maps that exist) is the engine's to
  reconcile, because players stand on cells. A map removed: its players go to the safe place (a map change; no
  `c_map` of the map left, the version has no name for it). Drawn as another client map: its players change map to
  the same map, on their cell when still walkable (else the nearest walkable one), so the client loads the new map
  from `at`. Cells blocked under players: those players are put on the nearest walkable cell, with `tp`. Every map
  drawn on a changed grid is touched (the town and its twin share one).
- **The attributes** (name, music, flags) are read at use: a new name or music is seen at the player's next map join
  (owner, 2026-12-04); a flag at the next save. Nothing is sent for them at the commit.
- **The link** (`linked`) is reconciled by the engine, because clients draw players across it: until its reconcile
  runs, broadcasts and joins still use the old links; then each side of a removed link gets the other side's `out`,
  and a new link raises `Linked`, on which presence sends `in` and `cl` both ways (invisible game masters stay
  hidden) ([`visibility.md`](visibility.md), [`../content/reload.md`](../content/reload.md) §5).

## 4. Portals are server data

The client has no portal data: a portal is a cell of a map leading to a cell of a map (or a random walkable cell of
it), with a type the client draws it by and a disabled mark, all sent in `gp` (*reference server: portal object,
map instance portal loading, `gp` generation*). The content's portals are generated from the capture by
`importer build` ([`../content/capture.md`](../content/capture.md) §3).

Rules the content checks now, for the portal system of task 2.8:

- A portal stands on a walkable cell of a known map; its destination is a known map and, when fixed, a walkable cell
  of it (*plan, phase 2, "Map data and content"*).
- A destination is a fixed cell or random (the reference server writes `-1, -1` for random: *portal trigger*); one
  coordinate alone is refused.
- A player takes a portal within `reach` cells on each axis (1, *reference server: portal request handler*) and not
  before `cooldown_ms` after the last map change (2000 ms; 5000 on its Act 4 channels, not in this phase).

## 5. The start point

New characters appear around the start point of the world settings (`[start]`: map, cell, radius;
[`../content/format.md`](../content/format.md) §2). Presence places them ([`entry.md`](entry.md) §1):

- The offset is drawn on each axis in **`[-radius, radius]`**, every value equally likely, from the shard's seeded
  generator. *Settled here.* The reference server draws it in `[-radius, radius - 1]` (*character creation: its random
  number call takes `radius, -radius`, sorts them, and the generator's upper bound is exclusive*), one cell short on the
  right and the bottom. The call asks for a symmetric range, the exclusive bound is an artefact of the generator's API,
  the client never sees the offset, and the content field means "cells around the centre on each axis"; ours is
  symmetric. With radius 0 the character starts on the centre, as in the reference server.
- When the drawn cell is not walkable, or falls outside the grid, the character starts on the centre (*reference
  server: character creation*), which the content guarantees walkable (*plan, "Map data and content"*).

## 6. Open questions

1. **Portal source cells on real data.** The plan requires the portal's own cell to be walkable. Whether every portal
   of the game stands on a walkable cell of its grid is unknown until real grids and portals are loaded together; if
   not, the rule becomes "the portal's cell or one within reach is walkable".
2. *Settled:* **the `gp` portal number.** The client never reads it ([`packets.md`](packets.md), `gp`), so it may stay
   0 as in the reference server.
3. **Grids changed at run time.** The reference server sets bit 0 on cells of a miniland instance's own grid when
   objects are placed (miniland object placement). Shared immutable grids cannot do that; a per-instance overlay is
   for the miniland phase.
4. **Direct indexing flag.** The byte at `0x14` lets the client index the table by ID; the importer does not need it
   and ignores it. No known archive breaks the "first row wins" rule, but the client's direct index would find row
   `id` rather than the first row with `id` if both existed.
5. *Settled:* **the start offset** ([`../content/format.md`](../content/format.md) open question 5): symmetric,
   `[-radius, radius]` (§5).
