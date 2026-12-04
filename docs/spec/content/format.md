# Content: file format and the kinds of Phase 2

How game content is written, loaded and checked, and the kinds of Phase 2 (`map`, `portal`, `world`). Code:
`crates/content`, `tools/importer`. The format is TOML documents and grid bytes (decision D20 in
`docs/plan/phase-2.md`, settled in phase 3), numbered (§1). What maps and grids mean to the game is
[`../world/maps.md`](../world/maps.md); how a running server changes its content is [`reload.md`](reload.md).

Sources: **reference server** (file and method in prose), **plan** (`docs/plan.md`, `docs/plan/phase-2.md`), **ours**
(a choice of this repository, with its reason).

## 1. Layout

```text
<root>/content.toml      the format: `format = 1` (required)
<root>/world.toml        the world settings (required)
<root>/maps/*.toml       map documents: any number of [[map]] per file
<root>/portals/*.toml    portal documents: any number of [[portal]] per file
<root>/grids/<n>.bin     the grid of client map n, as the client stores it
```

- Documents are TOML with unknown fields refused (plan D20). Grid files are the client's bytes (`maps.md` §1).
- A grid file is named by its client map number in decimal, without leading zeros. Only the grids that a map uses
  are read: the importer writes every grid of the client, the map documents decide which exist (ours: a cold map costs
  nothing beyond its shared grid, plan §11). The loader lists `grids/` and reads the files of the client maps the
  maps draw on; the others' bytes are never read (a badly named file is still read, to be refused).
- Any other file in `maps/`, `portals/` or `grids/` (another extension, a badly named grid, a subfolder) is refused, so
  a typo does not silently drop content. Names starting with `.` are skipped. Other entries of the root (a README,
  `drawings/`) are not read. Files are read in name order. *Ours.*
- The real content lives in `NosVibeEMU-content` (its rules 1–5); tests use `synthetic-content/` in this repository.
- A folder that cannot be read whole (an entry that cannot be read, a subfolder of `maps/`, `portals/` or `grids/`, a
  name that is not UTF-8) is refused before anything is checked, with every such entry (`reload.md` §1). *Ours.*

### The format number

`content.toml` names the format the folder is written in: `format = 1`, nothing else. A server reads one format
(`content::FORMAT`); a folder without `content.toml`, or of another format, is refused with that one problem
(`Format`), not with the list of field problems another format would cause. A `content.toml` of format 1 with another
key is a syntax problem. *Plan (phase 3, "The content repository"; D52).*

A change of the format in the emulator bumps the number, and comes with a pull request in the content repository
(`content/<topic>`) in the same batch, which converts its files and the number.

## 2. Documents

### `world.toml`

Every key is required: nothing tunable hides in code (ours). The value column is the reference server's, which the
synthetic content uses.

| Key | Type | Value | Meaning | Source |
|---|---|---|---|---|
| `start.map`, `start.x`, `start.y` | u16 | content | where new characters appear (the centre) | reference server: character creation, NosVille respawn point |
| `start.radius` | u8 | content | cells around the centre on each axis | same (respawn radius) |
| `safe.map`, `safe.x`, `safe.y` | u16 | content | where players go when their map is lost | plan (phase 2, faults and reload) |
| `base_speed.adventurer` | u8 | 14 | speed before items and buffs | reference server: battle entity algorithms, speed by class |
| `base_speed.swordsman` | u8 | 14 | | same |
| `base_speed.archer` | u8 | 15 | | same |
| `base_speed.mage` | u8 | 13 | | same |
| `base_speed.martial_artist` | u8 | 14 | | same |
| `walk.base_distance` | u16 | 5 | cells a walk may always be off the expected position (3 + a margin of 2) | reference server: walk handler |
| `walk.distance_per_10_speed` | u16 | 4 | plus this many cells per 10 points of speed (speed × 0.4) | same |
| `walk.vehicle_margin` | u16 | 3 | plus this on a vehicle | same |
| `walk.cell_ms_at_speed_1` | u32 | 2500 | a walk of `d` cells at speed `s` lasts `d × 2500 / s` ms (`d / s × 2.5` s) | same |
| `portals.cooldown_ms` | u32 | 2000 | after a map change, before a portal may be taken | reference server: portal request handler |
| `portals.reach` | u8 | 1 | cells on each axis between a player and a portal they take | same |
| `maps.idle_seconds` | u32 | 300 | how long an empty map instance stays | plan (phase 2, lifecycle) |
| `saves.interval_seconds` | u32 | 300 | periodic save of a player in the world | plan (phase 2, persistence) |

The walk keys describe the reference server's check (its numbers in integer form); task 2.7 owns the check itself.

### `[[map]]` (`maps/*.toml`)

| Key | Type | Required | Meaning |
|---|---|---|---|
| `id` | u16 | yes | the map's number (`MapId`) |
| `client_map` | u16 | no (the map's `id`) | the client map it is drawn as: its grid file, and the map `at` sends |
| `name_id` | u32 | yes | the text ID of its name (`c_map`) |
| `music` | u32 | yes | its music (`at`) |
| `flags` | list | no (none) | `"base"`: a permanent map; positions are saved only on one |
| `linked` | u16 | no (none) | the map linked to this one: the players of each see and hear those of the other on the same channel (the town and its sea twin, [`../world/visibility.md`](../world/visibility.md) §1); both maps name each other |

Source: reference server, configured map object (`map_id`, `map_vnum`, `map_name_id`, `map_music_id`, `flags`). Its
ambient sound ID is left out until a packet needs it. `linked` is ours: the reference server hard-codes its one pair
(maps 1 and 228) in its walk, map join and chat handlers; the owner (2026-12-04) wants the game's behaviour as map data.

### `[[portal]]` (`portals/*.toml`)

| Key | Type | Required | Meaning |
|---|---|---|---|
| `id` | u32 | yes | the portal's number (`PortalId`); the content's own, unique |
| `map`, `x`, `y` | u16 | yes | where it stands |
| `to_map` | u16 | yes | the map it leads to |
| `to_x`, `to_y` | u16 | both or neither | the cell it leads to; neither: a random walkable cell |
| `type` | i8 | yes | the client's portal type code (`ids::PortalType`: `-1` an ordinary portal) |
| `disabled` | bool | no (false) | shown as disabled in `gp` |

Source: reference server, portal object and portal type enum. The ID is ours: the client knows none, and Phase 3 needs
a stable identity to diff a reloaded kind.

## 3. Validation

Everything is checked when a version is built, from a directory, from `ContentBuilder` or from a change set applied to
a version, through the same code (`content::prepare`, [`reload.md`](reload.md) §1); every problem is listed (not only
the first) with its file (relative to the root; `ContentBuilder` writes `maps/builder.toml` and
`portals/builder.toml`), the line of the entry when known, the field, and a reason (`content::Reason`):

| Rule | Reason | Source |
|---|---|---|
| `content.toml` exists and says `format = 1`; when it does not, this is the only problem | `Format` | plan (phase 3, D52) |
| a document is UTF-8 | `Read` (`InvalidData`) | ours |
| a document parses as its kind, without unknown fields | `Syntax` (the TOML parser's message, at its line) | plan D20 |
| a path of a change set is a relative path inside the folder (not empty, absolute, `.`, `..`, a backslash or an empty part) | `BadPath` | ours |
| one definition per ID within a kind, across files (the first in file order wins, the later ones are reported, also when the first was refused for another problem: a second definition never takes its place) | `Duplicate` | ours |
| a map's client map has a grid file, and the grid is valid | `MissingGrid`, `Grid` (once per grid file) | plan |
| a portal's maps exist | `UnknownMap` | plan |
| a portal stands on a walkable cell; a fixed destination is a walkable cell | `NotWalkable`, `OutsideGrid` | plan |
| a destination has `to_x` and `to_y`, or neither | `HalfDestination` | reference server: portal trigger (`-1, -1` is random) |
| the start centre and the safe cell are walkable cells of known maps | `UnknownMap`, `NotWalkable`, `OutsideGrid` | plan |
| the start and the safe maps are base maps (flag `base`): positions are saved only there (`docs/spec/world/saves.md`) | `NotBase` | plan |
| a map's `linked` map exists, is not the map itself, names it back, and both are base maps (links join base instances) | `UnknownMap`, `LinkedToItself`, `LinkNotMutual`, `LinkedNotBase` | ours: a one-way link would show players who cannot see back |
| base speeds, `walk.cell_ms_at_speed_1` and `saves.interval_seconds` are above zero | `Zero` | ours: they divide or repeat |
| `world.toml` exists (a file that exists but cannot be read or parsed is reported once, for that, not also as missing) | `MissingWorld` | ours |

Nothing of a refused directory is used: a version exists only when there is no problem (plan §7.2, step 2).

## 4. Versions and tables

- A `Content` is one version: its number (`ContentVersion`, 1 at start, one more per committed change), its digest,
  the files it was built from (`Source`), a table per kind and the derived indexes, each in an `Arc` that a later
  version shares when it is equal (plan §7.1). How versions are made from change sets, compared and kept is
  [`reload.md`](reload.md) §1.
- Tables are sorted by ID, looked up by binary search, iterated in ID order (deterministic). The portals standing on a
  map are a derived index: `portals_on(map)`, in ID order.
- Definitions (`MapDef`, `PortalDef`, `WorldSettings`) are immutable and not `Clone`: live state keeps IDs (plan
  §7.1). They are `PartialEq`: a version keeps the previous one's table when every definition is equal.
- A grid holds its file's bytes and is shared by every map of its client map (`Arc`); `Content::grid_bytes` counts
  each once.

## 5. Reload policies

A reader declares every part it reads with its own policy: the policy is the reader's, not the part's (phase 3 D37,
which replaces the phase 2 table of one policy per part). The parts, what a change of each is, the policy of each
reader and who reconciles are [`reload.md`](reload.md) §2–3; what the clients are sent is its §5.

What the readers that read at use see after a change:

- **`MapAttributes`**: name and music are seen at a player's next map join; flags at the next save. `linked` is read
  from the content version at each map broadcast (`World::linked_instance`, one look-up in the maps table), nothing of
  it is kept, so a new link crosses from the next broadcast on and a removed one stops crossing. Players already shown
  across a removed link stay in each other's view until one of them joins a map again: no `out` is sent for a link
  (the twin's players never left their map), as no `in` is sent for a new one (they are shown at their next map join).
- **`WorldSettings`**: the start and the safe place at their next use; reach and cooldown at the next `preq`; walk
  tolerances at the next `walk`; idle time and save interval: timers already scheduled keep their deadline, the next
  ones use the new value.

## 6. Importer

`tools/importer`, run by the owner on their own files; its tests build small synthetic inputs.

| Command | Does |
|---|---|
| `importer maps <NStcData.NOS> <content-dir>` | writes every grid of the client's archive to `grids/<n>.bin`; skipped entries are listed ([`maps.md`](../world/maps.md) §2) |
| `importer portals <map_portals-dir> <content-dir>` | converts the reference server's portal folder to `portals/imported.toml` |
| `importer grid-from-text <drawing.txt> <grid.bin>` | writes the grid of a drawing (synthetic content) |
| `importer check <content-dir>` | loads and validates a directory, lists every problem; exit code 1 when refused |
| `importer diff <old-dir> <new-dir>` | prints what changed from the first directory to the second: the files written and removed, then the diff per part ([`reload.md`](reload.md) §2), for a content pull request's description; the second directory is prepared against the first, as a reload would; exit code 1 when either is refused |

Exit codes: 0 done, 1 failed (the message says why), 2 a usage error.

How the owner fills `NosVibeEMU-content` from their own client (paths are examples):

```sh
cargo run -p importer --release -- maps "<game folder>/NostaleData/NStcData.NOS" ../NosVibeEMU-content
# write maps/*.toml and world.toml by hand (or from later importers), then:
cargo run -p importer --release -- check ../NosVibeEMU-content
```

### `importer portals` (decision D21)

Run once (owner, 2026-12-04): the reference server's portal files are converted into `NosVibeEMU-content`'s portal
document, which is ours from then on and is edited by hand; the reference files are not converted again.

- Reads every `.yaml` and `.yml` file under the folder, subfolders included (*reference server: settings files of
  folder shape*). Keys are `snake_case` (*its settings YAML reader*).
- Fields (*reference server: portal object*): `source_map_id`, `source_map_x`, `source_map_y`, `destination_map_id`,
  `destination_map_x`, `destination_map_y` (map numbers required here, `0` there when missing, which no map is;
  a missing cell coordinate is `0`, as there: its files leave out values that are `0`, and the stairs of a dungeon's
  floors stand on row 0), `type`
  (default 0), `is_disabled` (default false), `raid_type` and `map_name_id` (nullable; no field in our documents:
  dropped and listed when set). Any other key is refused, as the reference server's reader refuses it.
- `destination_map_x = destination_map_y = -1` is a random destination; one `-1` alone is refused. Map numbers must
  fit `0..=65535`, cells `0..=32767`, `type` `-128..=127`.
- Portals are numbered from 1, files in path order, items in file order; each written portal carries a comment with
  its source file and line. Portals the content check refuses (a map the client does not have, an unwalkable cell)
  are removed from the converted file by hand, keeping the IDs of the others.
- The YAML is read by a small reader in the importer (`portals/yaml.rs`), not a library (D20: the serde YAML crates
  are unmaintained or young forks): one top-level key `portals`, a list of flat mappings of scalars in block or flow
  style, comments, `---`, quoted scalars without escapes, `null`/`~`/empty. Only an empty value opens the list:
  `portals: null` (or `~`) is a file without portals, like `portals: []`, and an item after it is refused. Anything else
  (anchors, nested values, multi-line scalars, several documents, tabs in indentation, an empty entry in a flow item
  other than `{}` or one comma after its last field, such as `{type: 1,, source_map_id: 2}`, a plain value with a
  colon followed by a space or ending in one, such as `raid_type: 1: 2`) is refused at its line, as YAML refuses it. A
  colon inside a word (`a:b`) or inside quotes is text. A key may have spaces before its colon (`type : -1`), and a
  space or a tab separates the colon from the value.
- Every problem of every file is listed and nothing is written when there is one.

### Grid drawings

`synthetic-content/drawings/<n>.txt`: one line per row, `.` a walkable cell (`0x00`), `#` a blocked one (`0x01`); all
rows the same length; `\n` or `\r\n` line ends. Other flags cannot be drawn: the synthetic maps need none.

## 7. Open questions

1. *Settled* ([`../world/saves.md`](../world/saves.md) §1: content wins, the configuration has no key). **Map idle time and save interval in two places.** The plan lists them in the `world` kind (2.1) and in the
   server's `[world]` configuration (2.5). Here they are content; task 2.5 decides whether the configuration
   overrides them or loses them.
2. *Settled* (same). **The safe place.** Also listed in both places (see 1). The reference server has no single safe map; ours sends
   players there when their map instance fails or their map is removed.
3. **Portal fields the reference server has.** `raid_type` (raid portals) and `map_name_id` (the destination name `gp`
   shows instead of the destination map) are dropped by the importer. They come back as fields when the raid phase and
   task 2.8 need them.
4. **Integer forms in the reference server's YAML.** Its YAML library may take forms the importer refuses (hex,
   underscores, `yes`/`no` for booleans); none is expected in portal files. A refused file says where.
5. *Settled:* **Start offset.** The reference server draws the start offset in `[-radius, radius - 1]` on each axis
   (its random number generator's upper bound is exclusive) and falls back to the centre on a blocked cell. Ours is
   symmetric, `[-radius, radius]`, with the same fallback ([`../world/maps.md`](../world/maps.md) §5).
