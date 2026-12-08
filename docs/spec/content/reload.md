# Content: live reload

How a running server changes its content: versions, change sets, the diff, views and policies, the commit, the
reconcilers, the commands, the proof. Code: `crates/content` (§1–3), `crates/game-api` and `crates/shard` (§4–5),
`crates/runtime` (§4, §6, §8), `crates/testkit` (§7). The design is phase 3 (decisions
D34–D55); the file format is [`format.md`](format.md).

Sources: **plan** (the plan §7, plan phase 3), **reference server** (file and method in prose),
**ours** (a choice of this repository, with its reason), **brain** (a decision taken while the phase was built).

## 1. The model

### Versions

- A **version** (`content::Content`) is its number (`ContentVersion`), its digest, its source, one `Arc` table per
  kind (maps, portals, the world settings) and its derived indexes. Immutable; definitions are not `Clone` (plan §7.1).
- **Numbers** grow by one per committed change, in one process: 1 is the content the server starts with. A rollback is
  a change: it gets a new number (D43). `prepare` numbers the version it makes `current + 1`; a prepared version that
  is never committed leaves no trace, so the next one takes the same number.
- **The digest** (D50) is FNV-1a over the digests of the tables: the maps table's (each map's fields and the digest of
  its grid), the portals table's (each portal's debug text, in ID order) and the world settings' (their debug text).
  A grid's digest is FNV-1a of its file's bytes, computed once when the file is read; a table's digest is computed
  once when the table is made, and a version that shares a table shares its digest. The digest names the definitions,
  not the files: the same maps written in other files, or a change and its undoing, give the same digest. It is
  deterministic within a build (debug text). *Ours: a reload hashes only what changed.*

### The source and change sets

- **The source** (`content::Source`) is every content file the version was built from: path → bytes (`Arc<[u8]>`),
  with what the bytes were read as (the parsed documents, or the grid). Paths are relative to the content root, `/`
  between folders, in byte order. Files that are not content (a README, `drawings/`, names starting with `.`) are not
  in it. A version made from another shares every file whose bytes did not change: the same allocation, the same
  parsed documents, the same grid. *Ours (D35): a change set between any two versions is a comparison of two maps of
  `Arc`s.*
- **A grid holds its file's bytes** and reads its cells from offset 4, so a client map's cells are in memory once,
  shared by the source, every map drawn on it and every version that did not change it. A folder's grid file is read
  only when a map of the candidate draws on it (a grid no map uses is listed, never read, `format.md` §1); a change
  set that draws a map on a grid the version does not hold carries the grid's file. A version holds the grid files its
  maps draw on and no other: prepare leaves out a grid file no map uses any more (its removal is in the change set
  of the files that changed), as a folder's load never reads one, so a version's files are the same whether it was
  loaded or reached by changes, and the change set between two versions (a rollback's, a recording's) carries every
  grid the second uses that the first does not hold (*ours, council P3A*: a recording started after a client map
  changed replays its rollback from the folder it started on).
- **Chunks** (D58, format 2): for a file of a large kind (`items/`, `cards/`, `skills/`, `monsters/`) the source keeps
  the file's definitions, checked alone and with their effects decoded, with the line of each and the file's coverage
  counts (a `Chunk`), not the serde document; for a text file, its bytes and a sorted `(number, offset, length)` index
  (a `TextChunk`); the one-document kinds (`upgrades/*.toml`, `classes.toml`, `bcards.toml`) keep their checked
  definitions. A file whose bytes did not change keeps its chunk, so a one-item change parses and decodes one file.
  *Plan (D58): serde documents of the 7,820 items would double the memory.*
- **A change set** (`content::ChangeSet`) is whole files: path → new bytes, or removed. It is atomic across kinds. It
  comes from a folder (`read_folder` gives every file but the grids no map of the folder uses; `read_folder_under`
  takes the overlay's maps into account too; `ChangeSet::relative_to` keeps what differs from a version and removes
  what the folder no longer has), from files sent to the server (the development overlay, §8), or from a
  rollback (`ChangeSet::between` two sources; the target's bytes are shared, not copied). `ChangeSet::layer` lays one
  over another (the overlay over the folder).

### Prepare

`content::prepare(current, changes) -> Result<Prepared, Refused>`:

1. Each changed path, written or removed, is classified (`format.md` §1). A path that is not content is ignored; a
   path that is not a relative path inside the folder (empty, absolute, `.` or `..`, a backslash, an empty part) is
   refused (`BadPath`); a file of the wrong kind in `maps/`, `portals/` or `grids/` is refused (`UnexpectedFile`). A write of the bytes the
   version already has changes nothing; a removal of a file it does not have changes nothing.
2. Only the changed files are read. The format comes first: when `content.toml` is missing or names another format, that
   one problem is the refusal (`format.md` §1).
3. Every table is assembled from the documents of every file (unchanged files' documents are reused), the grids of
   the client maps the maps use are read if they were not yet, and the whole candidate is validated (`format.md` §3).
   Problems come in this order: the files' own (world, maps, portals, grids, each in path order), then the grids', then
   the maps', portals' and world settings' checks.
4. Each table equal to the current one (every definition equal) is dropped and the current one kept, with its digest
   (D35: equality, not declared inputs, decides; 779 maps compare in microseconds). A chunked table is shared chunk by
   chunk (D58): a re-read file whose definitions and lines are equal to the current chunk's is replaced by it, and a
   table whose chunks are all the current version's is the current table. Each derived index whose inputs all kept
   their table is kept (D55).
5. The diff (§2) compares the tables; shared tables are not compared, and in a chunked table only the chunks that are
   not shared.

The whole-candidate checks of the game data (every definition or `uk` text a definition names exists: `format.md` §3)
run over every table at every prepare, reading the chunks in place; a chunk's own checks ran when its file was read.
Each chunk's digest is its file's definitions (or a text file's bytes); a table's digest combines its chunks' (D50
extended).

The result (`Prepared`) is the new version, the diff, the version it was prepared against, the change set of the files
whose bytes changed (what a recording keeps), and the time of each stage (parse, validate, diff: the only part that is
not deterministic; reports show it, transcripts do not). Prepare is pure and deterministic otherwise and has no thread
of its own: the host runs it on a blocking thread, the simulator inline. `current` never changes.

Loading a folder (`load`) is `read_folder` then prepare from nothing with every file. `read_folder` refuses, before
anything is checked, a folder with an entry it cannot read as a file (an I/O error, a subfolder of `maps/`, `portals/`
or `grids/`, a name that is not UTF-8): every such entry is listed. *Ours: a folder that cannot be read whole is not a
candidate.* `ContentBuilder` (tests) writes its documents as files (`maps/builder.toml`, `portals/builder.toml`, one
entry each, in the order given) and prepares them as a folder: its problems name those files and lines, and the
versions it builds have a source that change sets apply to.

### Derived indexes

An index is declared with the parts it is computed from (`content::index::IndexDecl { name, inputs }`) and rebuilt by
prepare only when the table of one of its inputs is new (D55) (`content::index::INDEXES`):

| Index | Inputs | Gives |
|---|---|---|
| portals by map | `Portals` | the portals standing on each map, in ID order, as positions in the portal table (`Content::portals_on(map)`, an iterator that allocates nothing) |
| tattoo designs by skill | `Tattoos` | the design a tattoo skill belongs to (`View::tattoo_of_skill`) |
| shell options by grade and item kind | `Shells` | the options with a range at a grade, on weapons or on armour (`Shells::options_for`) |
| runes by level | `Runes` | the carving step of a level, plain line or rune power (`Runes::level`), and the side limits (`Runes::limits`) |
| coverage report | `ItemStats`, `Cards`, `Skills`, `Monsters`, `Runes`, `Tattoos` | per server id its uses (`Content::coverage`), merged from the chunks' counts, the runes' and the tattoo skills' slots as tattoos |
| tattoo effects | `Skills`, `Tattoos` | each tattoo skill's effect slots decoded as a tattoo (`Content::tattoo_effects`, `View::tattoo_effects`): passive while held, procs by cast type, what the stat sheet reads for a worn tattoo |

The portal table itself is in ID order.

### Versions, retained

`content::Versions` (D43) keeps the current version and the last ones, up to `retain` versions with the current one
(`[content] retain`, default 8). A version beyond that is released: it stays reachable (`Versions::get`, listed as not
retained) while something still holds it (a pin), and is forgotten when nothing does. It also keeps:

- **the overlay** (development): files layered over the folder until cleared (`add_overlay`, `clear_overlay`); a
  removal hides a folder file. `changes_from(folder)` is what an apply changes: the folder's files with the overlay on
  top, against the current version. Clearing the overlay brings the folder's files back at the next apply. The
  overlay **laid** (`overlay()`) and the one the current version was **made with** (`applied_overlay()`) are kept
  apart: each version records the overlay it was made with, and a reload that only follows the folder (the watcher)
  lays the applied one (`changes_with(current, folder, overlay)`), never one laid since and not applied. *Ours
  (council P3B, U4).*
- **the staged dry run**: `stage(prepared, overlay)` keeps an `Arc<Prepared>` (the shards it is shown to hold it while
  they look) with the overlay it was made with and gives a `PlanId`; `staged_plan(plan)` shares it to show it again;
  `commit_staged(plan, origin, at_ms)` takes it only then, and commits it: a plan still shared is `Held` and stays
  staged, one prepared against another version is `Stale` (dropped), an unknown or replaced one `Unknown`;
  `drop_staged()` drops it (a test's reset). *Ours (council P3B, U1): a refusal before the commit leaves the plan
  staged.* A prepared version knows its base by number, digest and identity (the version itself, not one of the same
  number in another store or made again with other content): `staged()`, `staged_plan`, `commit_staged` and `commit`
  check all three. *Ours, council P3A.*
- **rollbacks**: `rollback(k)` copies out the current version, `k` and the overlay `k` was made with (three `Arc`s);
  `Rollback::prepare` makes the change set from the current source to `k`'s, prepares it, then replaces every table
  equal to `k`'s by `k`'s own: the new version has a new number, `k`'s digest and `k`'s tables, and is prepared
  without holding the store; its base is the copied current version, so a commit after another one landed is
  `Stale`. `k` must be retained or pinned (`NotRetained`).
- `commit(prepared, origin, at_ms, overlay)` makes a prepared version, made with `overlay`, current when it was
  prepared against the current one (else `Stale`, and nothing changes), retains the previous one and drops the staged
  plan. The caller gives the time; `Versions` reads no clock and no file, so the host and the simulator share it.

`Content::heap_bytes` estimates what a version holds (file bytes, parsed documents, tables, indexes, the map of its
files; each shared allocation once; allocator overhead not counted), and `Content::unshared_bytes(other)` what of it
`other` does not share: the measure of `content_version_unshared_bytes` (D53).

## 2. The diff

`content::Diff`, made by prepare (or `Diff::between` two versions), per part, with the IDs added, removed and changed
(each list in ID order) and the maps each part touches (`Diff::maps(part)`: `None`, `All`, or the maps in ID order),
which choose the reconcile work:

| Part | Changed when | Maps touched | Source |
|---|---|---|---|
| `MapGrid` | a map is added or removed; its client map changes; its client map's grid cells change | those maps (every map drawn on a changed grid) | plan (D36) |
| `MapAttributes` | a map both versions define changes its name, music, flags or `linked` | those maps | plan |
| `Portals` | a portal is added, removed, or changes any field (cell, destination, type, disabled) | the maps it stands on, before and after | plan |
| `WorldSettings` | any world setting but the base speeds | all | plan |
| `BaseSpeed` | a class's base speed (the diff lists the classes) | all | plan |
| `ItemStats` | an item is added or removed, or changes what the sheet and the equip rules read (kind, sub-kind, slot, classes, sex, levels, weapon and defence values, crit, upgrade, resistances, element, cellons, specialist, shell, effects) | all | plan (phase 4, D58) |
| `ItemAttributes` | an item both versions define changes anything else (texts, icon, price, pocket, stack, heal, use, duration, uses, flags, look, miniland, unknown rows) | all | plan |
| `Cards` | a buff card is added, removed or changed | all | plan |
| `Skills` | a skill is added, removed or changed | all | plan |
| `Monsters` | a monster is added, removed or changed | all | plan |
| `Shells` | a shell option is added, removed or changed (the IDs; its `upgrade_bonus` too), or a category, draw table or a format 5 table (identification, application, upgrade, modes, items) changes (`shell draws: changed`) | all | plan; D147 |
| `Runes` | a rune line is added, removed or changed, or the carving steps, a side's limits or a format 5 table (`[carving]`, `[[step]]`, `[scrolls]`) change (`rune levels: changed`) | all | plan; D149 |
| `Cellons` | a cellon option is added, removed or changed; the costs or chances (`cellon costs: changed`) | all | plan; D148 |
| `Tattoos` | a design (by its item) is added, removed or changed; learning, the steps or the change scrolls (`tattoo costs: changed`) | all | plan; D149 |
| `BaseStats` | a class's constants (the diff lists the classes) | all | plan (D63) |
| `Formula` | any constant or switch of `formula.toml` (`formula: changed`) | all | plan (phase 5 D91) |
| `Texts` | a text of any language is added (in no language before), removed (from every language) or changed (the keys, `item:zts5e`); a BCard template is added, removed or changed (its sub-type) | all | plan (D59) |
| `Spawns` | a placement is added, removed or changes (vnum, cell, direction, movement, respawn, an NPC's kept fields, or its map: one moved to another map's file is changed) | the maps of the placement files that changed, before and after | plan (phase 5, D80, "Reload") |
| `Drops` | a monster's drop list (by vnum) or a map drop (by its number, `map drops`) is added, removed or changed | all | plan (phase 5) |
| `Progression` | any value of `progression.toml` (`progression: changed`) | all | plan (phase 5) |
| `SpecialistRules` | any value of `specialists.toml` (`specialists: changed`) | all | plan (phase 6, D126) |
| `CompanionRules` | any value of `companions.toml` (`companions: changed`) | all | plan (phase 6, D126) |
| `Dialogs` | a dialog (by its number) is added, removed or changed | all | plan (phase 7, D150) |
| `Shops` | a shop (by its NPC placement) is added, removed or changes (name, menu, sign, any row) | the maps of its file, before and after | plan (phase 7) |
| `Recipes` | a recipe (by its number) is added, removed or changed | all | plan (phase 7) |
| `UpgradeRules` | any value of `upgrades/equipment.toml` (`upgrade rules: changed`) | all | plan (phase 7) |
| `SocialRules` | any value of `social.toml` (`social rules: changed`) | all | plan (phase 8, D168) |
| `FamilyRules` | any value of `families.toml` (`family rules: changed`) | all | plan (phase 8, D168) |
| `BazaarRules` | any value of `bazaar.toml` (`bazaar rules: changed`) | all | plan (phase 8, D168) |

- *Ours:* the game-data parts touch every map: their readers (the sheet, the inventory) hold no map-shaped state, so
  "which maps" does not choose their work; their reconcilers (tasks 4.5, 4.6) find the players.
- *Ours:* `Spawns` keys placements by ID across files, so its maps are the files' maps, before and after: the
  reconciler of the living monsters (task 5.2) has work on those instances only. A placements file is compared only
  when it is not the previous version's (one map edited reads and compares one file).
- *Ours:* an added or removed item is an `ItemStats` change only (as a map is a `MapGrid` one): its stats are what a
  reader holds state from.
- *Ours:* an added or removed map is a `MapGrid` change only: it has no attributes before or after to compare, and the
  grid's reconciler is the one with work (players on a removed map).
- A map's parts compare their own fields; a grid compares by its cells (two files with the same bytes are equal).
- Its text (`importer diff`, the dry run's content section) is one line per changed part, at most 20 IDs per list and
  the count of the rest, `no change` when nothing changed:

  ```text
  map grid: added 12; removed none; changed 1, 5
  map attributes: changed 3
  portals: added 475; removed 9; changed none; on maps 1, 2
  world settings: changed
  base speed: Adventurer, Mage
  item stats: added none; removed none; changed 1
  item attributes: changed 12
  shell draws: changed
  base stats: Swordsman
  texts: added none; removed none; changed item:zts5e
  bcard templates: added none; removed none; changed 25.1
  spawns: added none; removed monster 2; changed monster 1; on maps 2
  drops: added none; removed none; changed 1
  map drops: added none; removed none; changed 2
  progression: changed
  specialists: changed
  companions: changed
  cellon costs: changed
  tattoo costs: changed
  dialogs: added none; removed none; changed 7
  shops: added none; removed none; changed npc 1; on maps 1
  recipes: added 3; removed none; changed none
  upgrade rules: changed
  social rules: changed
  family rules: changed
  bazaar rules: changed
  ```

- *Ours* (format 5): a shop is keyed by its NPC placement, so, like `Spawns`, its maps are its file's, before and after
  (one shop edited reads and compares one file). Dialogs, recipes and the upgrade rules are read at use by systems that
  hold no map-shaped state: they touch all maps, as the game data does.
- *Ours* (format 6): the social, family and bazaar rules touch all maps too (their readers hold no map-shaped
  state). Format 6's tables in existing files change those files' parts: `[groups]` is `Progression`,
  `[[chat_links]]` `WorldSettings`, an item's `family_upgrade` `ItemAttributes`. An absent file and a present one
  with the official values differ (`is_present`): removing the file is a change of its part.

### Removed items (D67)

A removed item definition leaves its instances where they are, inert (they add nothing and cannot be worn or used).
The dry run lists the removed items (`removed_items`: `{item, saved, live}`: the count of saved instances, and of live
ones the shards' players hold, each `null` when it cannot be counted) with a warning for each; in production
(`[server] mode = "production"`) an apply that removes an item with instances, saved or live, or whose instances cannot
be counted, is refused unless the change names a data migration, and there is none in Phase 4 (the first is Phase 6).
The saved count is `ItemRepository::count_by_vnum` (live characters' items, and those in escrow: a live family's
warehouse, a parcel neither claimed nor deleted of a live receiver; Phase 8 review R1-20), within the saved references' wait (3 s); a
store that does not answer in time or fails gives `saved: null` with a warning, which production refuses
(`docs/spec/items/instances.md` §8, task 4.4). The live count is each shard's dry-run answer (`Impact::removed_items`,
`Shard::live_items`: instances, a stack counting one); a shard that runs and did not answer gives `live: null`.

**The refusal holds at the commit** (council P4B, Y2). Items are made while the dry run runs (a command, a split) and
saves land meanwhile, so production counts again at the commit boundary, under the service's lock, just before the
commit is admitted: the live instances in every shard (asked again), then those in the saves the worker holds and has
not written (waiting or being written, `SaveWorker::items_pending`, with the items in their realm rows: a listing's,
a parcel's, the family warehouse's slots, in no snapshot until stored: review R1-11), then the saved ones. An instance only moves
forward along that path (a shard's player, its save in the worker, the store; the worker lets go of a snapshot only
after the store committed it), so looked at in that order none is missed between two looks. Any found, a shard that
does not answer within the dry run's wait, or a store that fails refuses the apply: nothing changes. *Ours.*

**Nothing makes a removed item between the last count and the commit** (PR #12, P3). Before that count:

1. The lobby's character creations are blocked on the removed items, and the creations that read their starting items
   before are waited for (up to the saved references' wait, 3 s; one that does not end in time refuses the apply). A
   creation holds the world's hold (`WorldGate::starting_items` answers `StartingItems` with it) from the moment it
   reads its starting items from the current version to the moment the character is stored or refused, so it is
   stored before the store is counted, or it reads its items under the block and is refused when one is blocked
   ("try again"). The store owns the hold, not the connection: it runs in a task of its own to its end (committed or
   rolled back) and lets the hold go then, before the new list is read; a client that leaves (or a deadline) during
   the store drops only the wait for its answer (PR #12, Q2: the connection's hold went with the client while the
   database could still commit, so the removal could count no stored character and the new one got an inert item). The content's validation already refuses removing an item a starting item names (`format.md` §3);
   a change that removes the item with its `start.items` entry passes it, and the block covers that one.
2. Every shard stops making the removed items in the same step as it counts them (`Inbound::ItemBlock { generation,
   vnums }`, run with the count): every new item takes its number through `Ctx::new_item_id(vnum)`, which refuses a blocked
   one (`NoItemId::Removing`: `$item` answers "a content change removes that item now; try again", a split of a stack
   is ignored), so no rule makes one around the block.

The block holds until the commit or its refusal reaches each shard: a shard lifts it as it switches to any new version
(the removed items are not in it), and the lobby's once the host switched. A refused or abandoned apply (a refusal at
the commit's count or admission, the caller gone before the commit is sent) lifts both, the shards' with
`Inbound::ItemLift { generation }` to each (a message the inbox always takes). Each shard's block and count are queued
in its inbox at once, while the reload holds the service's lock and before it awaits anything; only the answers are
awaited, against one deadline. So each block is in its inbox before the lift or the commit that ends it (PR #12, Q1: a
block queued later, by a task of its own, came after the lift of a reload refused or dropped meanwhile, and the shard
refused the item until the next commit). Each reload that blocks takes a higher generation (the lobby's block's), and
a shard ignores a block or a lift older than the latest it saw, so a late message of an earlier reload neither sets a
block nobody lifts nor lifts a later reload's block; the lobby's block is lifted by its own reload only. Development does not block
(its removals leave instances inert). The shard still logs at `error` a live instance of a removed item it finds as it
takes a commit (only development makes one now). *Ours.*
The rule is `content::removal::item_removal`; the dry run of a change that production would refuse says so in its
warnings. Cards, skills and monsters are not removed while referenced: the validation refuses a version that names one
it does not hold (`format.md` §3). *Plan (§7.3, D42, D67).*

## 3. Views and policies

### Parts and policies

The parts are the twenty-six rows of §2 (`content::reload::ContentPart`). **The policy is the reader's** (D37): each reader
(a system, the engine) declares every part it reads with its own policy:

- `ReadAtUse`: it keeps nothing derived; every use reads the current version;
- `Reconcile`: it keeps state derived from the part and registers the reconciler that repairs it (§5);
- `Pin`: a running activity keeps the version it started with (§4).

Policies after the port (plan, policy table; `crates/game/tests/main.rs` checks the registry against it):

| Reader | `MapGrid` | `MapAttributes` | `Portals` | `WorldSettings` | `BaseSpeed` |
|---|---|---|---|---|---|
| engine (`shard`) | Reconcile | Reconcile | — | ReadAtUse | ReadAtUse |
| `stats` | — | — | — | — | Reconcile |
| `presence` | ReadAtUse | ReadAtUse | — | ReadAtUse | — |
| `movement` | ReadAtUse | — | — | ReadAtUse | — |
| `portals` | — (task 3.4) | — | Reconcile | ReadAtUse | — |
| world commands (`player.teleport`) | ReadAtUse | — | — | — | — |
| host and server commands | read the host's current version at each use | | | | |

The game-data parts are read by the inventory (at use) and the stats system, which reconciles `ItemStats`,
`Shells`, `Runes`, `Cellons`, `Skills`, `Tattoos`, `BaseStats` and `BaseSpeed` (D70; task 4.7,
`docs/spec/stats/api.md` §7).

The server data's parts (format 3, task 5.1): `monsters` (task 5.2) reconciles `Spawns`, `Monsters` and `MapGrid`
(the living monsters and NPCs it keeps: [`../monsters/entities.md`](../monsters/entities.md) §7):

| Part | `monsters` does, per open instance of a touched map | Client packets | Checker |
|---|---|---|---|
| `Spawns` | a placement gone from the map takes its living one away and its respawn off the list; one added comes to life; one whose monster, cell or direction changed has its living one replaced (new client ID, full HP); one whose movement changed keeps its living one; a changed `respawn` is read at the next death | `out`; `in` (with the appearing effect when added, without when replaced) | each living one stands for a placement of its map with its definition, once; each placement has its living one or a respawn due; no respawn waits for a placement gone |
| `Monsters` (every open instance) | a living one whose definition is gone leaves (only a game master's can: validation keeps placed definitions); one whose definition changed keeps its client ID, cell and share of HP and MP, rescaled to the new maxima, rounded up; the shared sheets of the version before are dropped at their first use on the new one (D88) | `out` for one gone; nothing else (the client draws a monster by its vnum; `st` shows the new numbers at the next selection) | each living one's definition exists, HP and MP within its sheet's maxima |
| `MapGrid` | a monster or NPC whose cell is no longer walkable is put on the nearest walkable cell (`world::landing_cell`), as the engine does for players; on a removed map they stay until the instance winds down | `tp` | each stands on a walkable cell, and the spatial index finds it there |

`Drops` and `Progression` are ReadAtUse by `rewards`, `combat` and `monsters` (tasks 5.3, 5.6, 5.8), and `Progression` by
`inventory` (the ground's owner-only time and the gold item at a pickup, task 5.8), no reconciler.

The server data of format 4 (Phase 6, D126; the parts and their diff are task 6.1's, the readers and reconcilers
tasks 6.2–6.6'): a card's definition changes `ItemStats` as before; the new fields `specialist.xp_table`,
`specialist.fairy_elements` are `ItemStats`, `specialist_level` is `Skills`, `kept_on_specialist_change` is `Cards`.

| Part | Readers and policies | Reconciler | Client packets |
|---|---|---|---|
| `SpecialistRules` | specialists: ReadAtUse (timings, drain); stats: Reconcile (point tables); buffs: ReadAtUse (the wings' buffs of a design, when a transformed player's design changes); combat: ReadAtUse (the dragon blessing's breath, at the hit) | transformed players' sheets dirty | `stat`, `sc` |
| `ItemStats` (a card's definition) | stats: Reconcile (as before, now while transformed); specialists: Reconcile; companions: Reconcile (a partner's card and items) | a transformed player whose card is no longer a specialist (or inert) turns back; a changed `morph` re-sends the look and both quick bars of the new morph; a transformed partner whose card is no longer a partner card turns back (its owner buff ends, `dpski 0`; checker `check_sheets`, PR #17) | `c_mode`, `ski`, `qslot`, `stat`, `dpski`, `psd` |
| `Skills` | specialists: Reconcile (the card's skill set) | a transformed player's skill list rebuilt, `ski` again | `ski` |
| `CompanionRules` | companions: ReadAtUse (shares, revival), Reconcile (formula tables, owner buffs); combat: ReadAtUse (ranked partner skill buffs) | companions' sheets dirty (HP and MP within the new maxima; window, gauges and `cond 2` when what they show changed, PR #17); each owner's companion-granted buffs follow the new pet and partner card tables (council P6B) | `pst`, `sc_n`, `sc_p`, `cond`, `bf` |
| `Monsters` (a companion's definition) | companions: Reconcile | a mate on a map rebuilds its sheet, `in 2` again for a changed look; a removed definition makes the record inert (D67): sent to the kennel, kept, listed with an `@` name | `out 2`, `in 2` |

The content probe's mutations (`content::probe::mutation`): `SpecialistRules` changes the drain's interval and the
attack cost table's first step; `CompanionRules` a partner's experience share by one ten-thousandth.

The server data of format 5 (Phase 7, D150; the parts and their diff are task 7.1's, the readers tasks 7.2–7.7'):
`Dialogs`, `Shops`, `Recipes`, `UpgradeRules` and the cost tables of `Shells`, `Runes`, `Cellons`, `Tattoos` and
`SpecialistRules` are read at use (an attempt, a purchase or a craft reads one version from its check to its answer,
plan phase 7, the reload table); no reconciler. A placement's `dialog` is `Spawns` as before (the `in 2`
carries it). The probe's mutations: `Dialogs` removes the first dialog's first `n_run` (else its first tab);
`Shops` changes the first item row's price; `Recipes` raises the first material's amount; `UpgradeRules` changes the
first upgrade row's failure rate. Removing a map removes its shops and the recipes of its NPCs; removing an item
removes the shop rows and recipes that name it.

The social and economy rules of format 6 (Phase 8, D168; the parts and their diff are task 8.1's, the readers tasks
8.3–8.8'): `SocialRules` (chat, groups, friends, mail), `FamilyRules` (families: read at use; the stat sheet
reconciles the attack and defence upgrades, task 8.5) and `BazaarRules` (bazaar) are read at use; until their readers
land, no system declares them. The probe's mutations (`content::probe::social_data`): `SocialRules` changes `[chat]
say_max_chars`, `FamilyRules` `[create] fee`, `BazaarRules` `[without_medal] max_listings` (each by one, within its
bounds). Removing a map removes the `[[chat_links]]` from or to it (`probe::remove_map`).

The engine reconciles the grid (it keeps the players' cells) and the links (the clients draw players across them,
*council P3A*); the base speeds are the stat sheet's since task 4.7 (D70: a player's speed is its sheet's); `portals`
reconciles its part because the clients keep the `gp` lists it sent. *Task 3.4:* `portals` declared `MapGrid` for its
destinations, but never read it: the engine checks a destination cell and picks a random one (`move_player`,
`Request::ChangeMap`). The probe found it ("reader not exercised", §7) and the declaration went. Who reconciles what, and what the clients are
sent, is §5.

### Declarations and views

- `content::parts` has one zero-sized marker per part (`parts::MapGrid`, …) and two traits: `ReadsNow<P>` (the reader
  reads `P` at the current version: `ReadAtUse` or `Reconcile`) and `ReadsPinned<P>` (`Pin`).
- `content::declare_reads!` (`macro_rules`, no proc-macro) declares a reader's parts in its crate:

  ```rust
  content::declare_reads!(pub struct Reads {
      Portals: Reconcile,      // keeps the clients' gp lists
      MapGrid: ReadAtUse,      // destinations
      WorldSettings: ReadAtUse // reach and cooldown
  });
  ```

  It defines the marker type, implements `ReadsNow` or `ReadsPinned` per entry, and `content::Declared` with the list
  (`READS: &[ReadDeclaration]`). A part declared twice, an unknown part or an unknown policy does not compile.
- `content::View<'c, R>` is a version seen by reader `R`; its accessors exist only where `R` declares the part:

  | Accessor | Part |
  |---|---|
  | `grid(map)`, `client_map(map)` | `MapGrid` |
  | `map(map)` (`MapAttributesRef`: name, music, flags, `linked`) | `MapAttributes` |
  | `portals_on(map)`, `portal(id)` | `Portals` |
  | `world()` (`WorldSettingsRef`: all but the base speeds) | `WorldSettings` |
  | `base_speed(class)` | `BaseSpeed` |
  | `item(vnum)` (`ItemStats` side of the definition) | `ItemStats` |
  | `item_attributes(vnum)` | `ItemAttributes` |
  | `card(id)` | `Cards` |
  | `skill(vnum)` | `Skills` |
  | `monster(vnum)` | `Monsters` |
  | `shell_option(id)`, `shells()` (categories, draws, options by grade and side) | `Shells` |
  | `rune(id)`, `runes()` (levels) | `Runes` |
  | `cellon_option(id)`, `cellons()` | `Cellons` |
  | `tattoo(item)`, `tattoo_of_skill(skill)` | `Tattoos` |
  | `tattoo_effects(skill)` (the skill's slots decoded as a tattoo) | `Skills` and `Tattoos` |
  | `class_stats(class)` | `BaseStats` |
  | `text(lang, key)` (falls back to `uk`), `template(id, sign, lang)` (`TemplateText`: the text and its value format) | `Texts` |

  Each accessor also checks at compile time that the part is in `R::READS` with a matching policy, so a `ReadsNow`
  implemented by hand (outside the macro) cannot widen the reads either: what the reader registers is what it can
  read. What an accessor gives carries its part alone, in what it compares as well as what it shows: two
  `MapAttributesRef`s are equal when the attributes are, whatever the grid, two `WorldSettingsRef`s when the settings
  but the base speeds are; `MapDef` and `WorldSettings` compare whole only inside `content` (prepare, the diff), so a
  reader comparing two versions' values sees no change of a part it did not declare (*council P3A*).
  `PinnedView<'c, R>` is the same over a pinned version, with the `ReadsPinned` bounds. Both are `Copy`, borrow
  the version for one step and allocate nothing. `crates/content/tests/views.rs` compiles an undeclared read, reads
  at the wrong policy, a part declared twice, an unknown policy and a hand-written declaration, and checks that each
  is refused (D38).
- **Read tracking** (D47): a view made with a `content::ReadLog` (`View::noted(content, log, reader)`) notes the
  reader, the part, whether it was pinned and the version on every accessor; without one it costs one branch. The log
  has a slot per declared (reader, part), made up front, so noting allocates nothing; a read for which it has no slot
  is counted apart (`stray`). It is owned by one thread (its counters are `Cell`s).

### Registration and the way in

- A system declares its reads once, in its crate: `content::declare_reads!(pub struct Reads { ... })` and
  `r.reads::<Reads>()` in its `register`. A second declaration in one system is refused (`TwoDeclarations`). The
  registry keeps each declaration's `TypeId` (`Registry::reader`) and the flat list of (reader, part, policy)
  (`Registry::reads`), the engine's first.
- **`Ctx::view::<R>()`** is the system's only way into the version of the step: it checks that `R` is the running
  system's registered declaration (one `TypeId` comparison) and gives a `View<'s, R>`, which borrows the version, not
  the context (a handler loops over a map's portals and sends through the context). A view of another type panics,
  contained as a fault of the system's code like any other: a second declaration a crate makes but does not register
  cannot widen its reads. `Ctx::content` is gone; the context keeps the version for the engine's calls on a system's
  behalf (`move_player`'s walkable check, through the engine's own view; `broadcast`'s linked map). A system resolves
  a link through its own view: `Ctx::linked_instance::<R>(instance)` needs `R` to declare `MapAttributes` and notes
  the read (*council P3A*).
- **The engine** declares `game_api::EngineReads` (`MapGrid: Reconcile, MapAttributes: Reconcile, WorldSettings:
  ReadAtUse, BaseSpeed: ReadAtUse`: the class's speed when a character enters, until its first map join rebuilds the
  sheet) and reads through it everywhere in `shard` (entry, placement, map changes, saves, timers, faults). `world` functions that take the version (`linked_instance`, `broadcast`) are called only by the
  engine and count as its reads.
- **Hosts and tests** read through a declaration of their own: `runtime::HostReads` (every part, `ReadAtUse`) for the
  host's and the server's commands (`map.inspect`, fixtures, the server's characters), which read the host's current
  version at each use. Outside `content`, `MapDef::grid`, `MapDef::client_map` and `WorldSettings::base_speed` are
  private: `view.grid(map)`, `view.client_map(map)` and `view.base_speed(class)` are the way, and `view.map(id)` shows
  the attributes alone (name, music, flags, `linked`). (`MapDef::shares_grid_with` is gone: two maps share a grid
  when `view.grid` gives the same reference.) *Plan (D38).*
- **Read tracking.** A shard with a `ReadLog` attached (`Shard::attach_read_log`, made from `Registry::reads`) notes
  every read of every view it builds, the engine's under `engine`; without one, a view costs one branch.
- The view of the version before a commit (`Ctx::previous_view::<R>()`) exists only in a reconciler's own context
  while it runs (§5): not in what it asks, nor in the recovery from its fault; its reads are not noted: they repair
  live state, they do not use the old version.

## 4. The commit

*Tasks 3.3 (a shard's part, below) and 3.5 (the host: admission, ordering with clock changes, the report).*

### In a shard

- The host sends each shard `Inbound::Commit(Commit { content, diff })`: the new version and what changed from the one
  the shard runs on. The shard takes it as any message, in its inbox's order (so in one order with clock changes,
  D39): it **switches at once** (`Env::content`: every view built from then on, the engine's included, reads the new
  version) and **queues the reconcile work** (§5). It cannot fail; a stopped shard ignores it.
- **The reconcile queue** (D40): one item per (reconciler, open instance of a map the part's change touches,
  `Diff::maps`), the engine's reconcilers first, then the systems' in registry order; instances in key order. Open instances are active and warm ones alike.
- **Each step**, after the inbox and before the timers, the shard runs at most `RECONCILE_BUDGET` (256) runs of its
  items (`Shard::run_reconciles`): each in its instance's fault scope (`during: "reconcile"`: a panic drops the
  instance and moves its players to the safe place, as any handler's; the queue goes on), each followed by what it
  asked (map changes, entity refreshes, their events), settled on its own. An item is one run, but the engine's grid
  reconciler's: it works through the players that stood on the instance when it first ran, at most 64 a run and up to
  the first one whose map it changes, so each run's map change fits the settle budget and an instance of any size is
  repaired whole, over as many runs and steps as it needs (*ours, council P3A*). An item whose instance is gone when
  its turn comes (a fault dropped it, it wound down) is counted as stale and skipped; one whose instance a fault drops
  during its work is done. While items wait, `next_deadline` is now: the host does not sleep. A shard that stops
  drops the items left (counted as stale) and the version before the commit: `reconciles_pending` is 0.
- **A commit before the last one's work is done** runs that work first, at once and without the budget, then switches:
  each commit is reconciled against the version just before it. *Ours: a reconciler compares two versions; mixing
  three would need each reconciler to know about the third.*
- `Shard::reconciles_pending` (the host answers the commit's `done` once it is 0 and the output is flushed) and
  `Shard::reconcile_report`: the version and the previous one, when it was taken, per (system, part) the items queued
  and run, each item run with its instance (`ran`), stale items, and the faults while the items ran: the reconcilers' and those of what they asked (a map
  join's, an entity refresh's).
- **The dry run's part** (`Shard::impact(candidate, diff)`, read-only): the open instances of touched maps (their
  keys) with their players and the parts touching each (`Portals` among them means a new `gp` list), the players on maps the version
  removes, on maps drawn as another client map, on cells it blocks, the players of a class whose base speed changes
  (`speed_changes`: their sheets are rebuilt; an item may still change the final speed), and the pins of older
  versions. It takes the candidate version as well as the diff (*ours: whether a cell becomes blocked is read on
  the new grid; the plan's `impact(&Diff)` could not say*).
- **The checkers** (`Shard::check_content`, `content.check`): every reconciler's checker on the shard, the engine's
  first; each violation names its system, part and what is wrong.
- **A recording** (format 5, D46) goes on across a commit: the shard records it where it took it, with the files
  that changed, and the reconcile work where the host ran it; a replay prepares each change set again and commits it
  at the same place. `record.start` refuses while reconcile work is queued, and while a pin holds an older version
  ([`../toolkit/recorder.md`](../toolkit/recorder.md) §1–4). *Task 3.4.*

### Across the shards (the host)

*Task 3.5.* Code: `crates/runtime/src/content/service.rs` (`Shared::commit_content`), `crates/runtime/src/host.rs`
(`Envelope::Content`).

| Rule | Source |
|---|---|
| A commit takes **the lock clock changes take** (`Shared::global_change`) while it is admitted and sent: commits and clock changes reach every shard in one order, the same on every shard | plan (D39) |
| **All or none**: a place in the inbox of every shard whose thread still runs (as a clock change is admitted, `saves.md` §2); one shard without room gives every place back and refuses the commit (`a shard is busy`): nothing changed, neither the host nor a shard | plan (D39) |
| Then the host's version switches (`Versions::commit`: `content.status`, `map.inspect` and the next prepare read the new one), and every shard is sent `Envelope::Content { commit, done }` | plan (D39) |
| Once sent, the commit **cannot fail**: a shard whose thread ended is not sent it, and a poisoned shard drops it; both are reported `gone`, as is a shard whose thread ends without the stop while the commit's work is still queued (a runtime dropped without `shutdown`: nothing reconciled it) | plan (D39), as for clock changes; ours (council P3B, W10) |
| A shard takes it as `Inbound::Commit` at its next message (in inbox order: after what was queued before it, at the time of the last clock change before it) and answers `done` once its reconcile queue is empty and that step's output is flushed, with the time the commit step took and its `ReconcileReport`. A stopped shard ignores the commit (its report is an older one's: reported `stopped`) | plan (D40) |
| The service waits **10 s** at most for every `done`; a shard that has not answered by then is reported `unsettled` (its work goes on, the commit stays) | plan ("after 10 s") |
| A commit is refused once the world stops (`Runtime::shutdown` began). The stop and its messages to the shards go under the same lock: a commit either reached every shard before the stop, or sees it and is refused; none reaches a shard after its stop | ours: the shards are letting their players go; council P3B (U2) for the lock |
| A shard that stops with reconcile work queued drops it (counted as stale) and answers its commit at once; a commit taken in a shard thread's last step (with the stop and the halt) is answered as the thread ends, never dropped | council P3A (T12); council P3B (U14) |
| A version prepared against another than the current one, or a plan no longer staged, is refused (`Stale`) before any place is taken; a candidate still shared (a shard holds its dry run) is refused after, its places given back; a staged plan is taken from the store only once the commit is admitted | ours (`Versions::commit`, `commit_staged`; council P3B, U1) |
| A **clock change** that a shard takes while reconcile work of a commit is queued runs that work first, at the time before the change (in batches of the step's budgets, each flushed), then takes the change: a commit followed by `time.advance` reconciles at the commit's time, and a timer due at the new time runs after the reconcile. Past 256 batches the change, and every message after it, waits behind the rest of the work, in order: the shard does not sleep while they wait; each next step first runs one more such drain, then what waits, inside the step (flushed, commands answered at its end), and each waiting message keeps its place in the inbox's bound until it runs | ours (council P3B, U13, W2) |
| A commit that finds the last one's `done` still waiting answers it first with what was done by then; the shard runs that work at once (above) | ours: the service waits for one commit at a time; a late `done` has no reader |

Tests: `crates/runtime/src/content/service_tests.rs` (two shards: a commit between two clock changes while both shards
are held takes effect between them, at the first one's time; a busy shard refuses, nothing changes, and the same
change applies once it caught up; a poisoned shard is `gone` and the other commits; refused while the world stops or
stale; council P3B: a shutdown that starts while a commit is sent waits for it, a commit sent before the stop is taken
by every shard, a shard that stops with work queued answers at once, the reconcile before a clock change runs at the
old time) and `crates/testkit/tests/cases/content_live.rs` (a client over TCP, the game's systems: its cell blocked by
the overlay, `content.apply`, its `tp`, the engine's grid item run on its instance, `content.check` clean).

### Pins

*Plan (D51).* A handler pins the step's version (`ctx.pin()`, a `PinKey` its live state keeps), reads it through
`ctx.view_pinned::<R>(key)` (a `PinnedView`: only the parts `R` declares `Pin`) and lets it go (`ctx.unpin(key)`).
Only the system that made a pin reads it or lets it go. A pin made or let go by a handler that panics is undone, as its
timers are. A commit never waits for pins: the pinned version lives as long as its pin. `Shard::pins` lists each pin
(system, version, since: `content.status` shows them, so a leak shows); the dry run lists the pins of older versions.

## 5. The reconcilers

*Plan, "Every kind and what a reload does to it" (D41); task 3.3.*

- **Registration** (D37): a system that declares a part `Reconcile` registers its reconciler with
  `r.reconcile(part, reconcile, check)`: `reconcile(ctx, diff, instance)` runs once per open instance of a touched map
  and reads the new version (`ctx.view`) and the one before (`ctx.previous_view`); `check(ctx, violations)` verifies
  the state it keeps against the current version, or is `None` when that state is the clients' (the probe checks it
  through its client model). The registry refuses a `Reconcile` declaration without a reconciler
  (`MissingReconciler`) and a reconciler of a part the system does not declare `Reconcile`, or a second one
  (`UnexpectedReconciler`). The engine's reconcilers are the shard's; a compile-time check in `shard` ties them to the
  parts `EngineReads` declares `Reconcile`.

| Part | Reconciler | Per open instance of a touched map | Clients get | Source |
|---|---|---|---|---|
| `MapGrid`, map removed | engine | every player: `RejoinMap`, which, the map being gone, is the map change to the safe place (out on the old map, the join of the safe map's own instance, a save); the instance winds down empty | `mapout` (no `c_map`: the version has no name for the map left), the safe map's join | plan |
| `MapGrid`, client map changed | engine | every player: `RejoinMap`, the map change to the same map on the same instance, on its cell when still walkable, else the nearest walkable cell (32 steps), else a random position of the map; a map with no walkable cell sends it to the safe place | the map change: the client loads the new client map from `at` | plan (D36, D41) |
| `MapGrid`, cells changed | engine | every player whose cell is not walkable any more: the nearest walkable cell (`world::landing_cell`: at most 32 steps, then a random position of the map; a map with no walkable cell left: `RejoinMap` to the safe place), its walk in flight forgotten; the others keep their cell and walk | `tp` to the map (the linked map hears it), to the player alone for an invisible game master | plan; `tp` as a refused walk and a teleport on the map send it |
| `MapAttributes`, a link changed (added, removed, moved; a linked map added or removed) | engine, once for the whole shard | from the commit until this item runs, every broadcast and every join reads the links of the version before (`World::hold_links`: what the clients draw); then the links are let go, and on each channel, for each pair of open base instances a link joined and no longer joins, each side's players get the `out` of the other's; for each pair a link now joins, `Event::Linked`: presence draws each side to the other | `out` both ways; `in` (effect shown, field `0`) and `cl <character> 1 <gm>` both ways; never of an invisible game master | ours, council P3A (D41: the clients draw players across a link, state derived from `linked`); the `in` and `cl` as a join across a link sends them (reference server, `visibility.md` §1) |
| `MapAttributes`, name, music, flags | none (read at use) | name and music: seen at the player's next map join; flags: at the next save | none | owner question 1 (2026-12-04) |
| `Portals` | `portals` | a portal that stood on the map is gone (removed, or moved to another map or cell): `RefreshEntities` (`mapclear` to the instance, then each player's entity slots: the portals' `gp`s); otherwise each portal added there or changed gets its `gp`; nothing for an instance without players | `mapclear` and `gp`s, or `gp`s, to the instance alone | reference server (its portal spawn and lock send `gp`, its portal removal its map clear) |
| `WorldSettings` | none (`ReadAtUse`) | the start and safe places at their next use; reach and cooldown at the next `preq`; walk tolerances at the next `walk`; idle time and save interval: timers already scheduled keep their deadline, the next ones use the new value | none | plan |
| `BaseSpeed`, `BaseStats` | `stats` | every player of a changed class: its sheet rebuilt, its speed the sheet's | what changed of its window: `stat`, `cond`, `sc` (`stats/api.md` §2); the others see the speed in its next `mv` | plan (D70: the sheet takes the engine's speed reconciler over) |
| `ItemStats`, `Shells`, `Runes`, `Cellons`, `Skills`, `Tattoos` | `stats` | every player whose worn items, their lines or tattoos the change reaches: its sheet rebuilt (`stats/api.md` §7) | what changed of its window | plan, reload table |
| `Formula` | none (`ReadAtUse`: combat reads the constants at each hit, phase 5 D91) | the next hit uses the new constants | none | plan (phase 5, reload table) |

- **The rejoin keeps the portal cooldown** (brain, 2026-12-04): a reload is not the player's action, so neither the
  rejoin nor its fallback to the safe place starts the cooldown again; a teleport and a portal do.
- **A rejoin whose instance is gone** after its leave (a `LeftMap` subscriber's fault dropped it) joins the map's base
  instance on the same cell, else the safe place, with the cooldown kept; a map change whose join places nobody
  disconnects the player (`Fault`): a connected player never stands on no map (*ours, council P3A*).
- **The links are held until reconciled** (*ours, council P3A*; `visibility.md` §3): between a commit that changes a
  link and its link item, a player who leaves its map (an exit, a portal, a rejoin, a fault's evacuation) is told
  gone across the link the clients still draw, and a player who joins is drawn across it only: the link item then
  repairs every pair at once, in one run, so no client draws a player across a link it is not told about, nor keeps
  one across a link it no longer has.
- **No reconciler has a hole in transit**: a join reads the new version (cells, `gp`s), and the stats system rebuilds
  the sheet at every map join (`stats/api.md` §1), so a player that takes a portal from an instance whose item had
  not run yet to one whose item had run is current; an item that runs on an instance a player joined since only
  repeats what the join sent. (Until task 4.7 the engine reconciled the base speed once for the whole shard for this
  reason; the join's rebuild replaced it.)
- Players between two maps are skipped by the per-instance reconcilers; their next join reads the new version.
- **Checkers.** Engine grid: every placed player stands on a map the version defines, on a walkable cell. `stats`
  (with `ItemStats`): every placed player's sheet, speed and shown window are those a sheet rebuilt from the version
  gives. Engine links and portals: none (the clients' state; the
  probe's client model checks the players and portals each client draws).
- **Tests.** `crates/testkit/tests/cases/reload.rs`, the game's systems on the synthetic content, one test per row:
  cells blocked under a standing player, a walker's target, an invisible game master and the linked twin's player
  (the nearest cells, `tp` to the map and to the game master alone, the others kept); the corridor removed with two
  players on it (the safe room, the cooldown unchanged, the save, the town's portal into it gone: `mapclear` and its
  `gp`, the instance winding down); the twin drawn as client map 6 (the same cell, or the nearest on the new grid;
  `at` with map 6; the town hears them leave and come back); portals added, disabled, moved and removed on the field;
  the swordsmen's base speed (`cond`, the mage untouched, by the stats system once per open instance); a map's music and the portal cooldown (nothing
  sent; the new music at the next join, the new cooldown at the next `preq`); every probe mutation and its undoing
  run twice with equal transcripts. `crates/shard/tests/commit.rs`: the queue's order, the budget over two steps
  and the shard kept awake, a commit before the last one's work is done, a reconciler that panics, the dry run, the
  checkers before and after the reconcile, a pin across a commit, recordings across commits (format 5), and (council
  P3A) a rejoin whose instance a `LeftMap` fault dropped, a removed map under more players than one settle runs, a
  fault of an entity refresh a reconciler asked, the recovery from a reconciler's fault without the previous version,
  a shard that stops with work queued, (council P3A r2) an exit between a commit that removes the twin or its link and
  the link reconcile (heard across the old link), a link removed and added (`out` both ways, `Linked` once per pair,
  an invisible game master never shown); `crates/testkit/tests/cases/reload.rs` also removes the linked twin under its
  players (the town hears them leave), removes the town's link and adds it back (the `out`s, then the `in`s and
  `cl`s, both ways), and blocks a large map whole under a step's worth of players (one step, timed: a game crate's
  tests read no clock).
  `crates/game-api/tests`:
  the registry's refusals, a view of an unregistered declaration, read tracking, pins and their undoing.

## 6. Commands and the report

*Task 3.5.* Code: `crates/runtime/src/content/` (`service.rs`, `commands.rs`, `report.rs`). The commands are
`runtime`'s, which owns the content service (D54); the table is in
[`../toolkit/commands.md`](../toolkit/commands.md) §7.

### The service

| Rule | Source |
|---|---|
| **One reload at a time**: the service's lock is held from the change set to the report. `content.plan`, `content.apply` and `content.rollback` that find it taken are refused at once ("another content change is running"); the watcher waits for it. `content.status` reads whether one runs (`reloading`) from a flag the lock's holder sets, never from the lock, so it cannot make an apply look busy | plan (pipeline step 1); council P3B (W12) |
| **A commit admitted is the runtime's**: its settling, the report and its change log line run to their end whatever happens to the caller. The reload awaits them in place (no task is started as the shards take the commit: a woken worker thread would compete with the shard threads for that step); a caller dropped meanwhile (an MCP handler cancelled by the stop) hands what is left to a task of the runtime, which holds the service's lock until the line is logged. The caller loses the answer, never the line; the stop waits for the service's lock (at most the settling's wait) before the change log's last flush | D44; council P3B (W1) |
| **The change set**: `content.apply` and `content.plan` rescan the folder (`full=yes`: every file) and lay the overlay over it (§8, `Versions::changes_from`); `content.apply plan=<id>` takes the staged plan; `content.rollback version=<k>` the files from the current source to `k`'s (`Versions::prepare_rollback`) | plan |
| A server without a folder (content built in code: tests) applies the overlay over **the files it started with** | ours: the overlay works on every server |
| **No file to change** is not a change: the answer is `{"result": "unchanged", "version": <current>}`, nothing is committed, no line is logged. An apply or rollback (not a dry run, not the watcher's) records the overlay it was made with as the current version's (`Versions::applied_unchanged`): the files are the same, but a cleared overlay whose bytes the folder now holds no longer masks the folder for the watcher | plan (§8: "a reload that finds no file to change is not a change"); council P3B (W5) |
| **Prepare** runs on a blocking thread of the network runtime (`content::prepare` against the current version); a rollback is prepared there too, from the two versions copied out of the store under its lock (`Versions::rollback`, `Rollback::prepare`), not under it: the commands and the host's readers of the versions never wait for a prepare | plan (step 2); council P3B (U15) |
| **The dry run** (every `content.plan` and the first half of every apply): the diff; per shard, `Shard::impact` asked as a task on its thread (all at once, 10 s at most: a shard that does not answer is `unanswered`, a full one `busy`, an ended or poisoned one `gone`; each answer carries the instant the shard made it, so one made after the deadline is `unanswered` whichever order the answers are read in, as for the settling's `unsettled` and the check's answers); the readers of each changed part with their policies and its reconcilers, the engine's first (from the registry); the characters saved on the maps the version removes (`CharacterRepository::count_on_maps`, **3 s** at most: a database that does not answer gives `saved: null` with a warning, and the reload goes on), each map a **warning** | plan (step 3); the owner's answer 2; council P3B (U9) for the bound |
| `content.plan` **stages** the candidate (`Versions::stage`, with the overlay it was made with): its `plan` ID commits exactly what was shown (`content.apply plan=<id>`) while the current version is the one it was prepared against, once; a newer plan or commit replaces it. A dry run a shard did not answer in time is not staged (`plan: null`, with a warning) | plan |
| An apply whose dry run a shard did not answer in time is **refused**: decided from the shards' answers (any `unanswered`), not from who still holds the candidate, so a shard that answers late (during the saved references' count) does not let it through. A staged plan stays staged: `content.apply plan=<id>` refused for a busy shard, an unanswered dry run or a stopping world can be asked again, and commits what was shown | ours; council P3B (U1, U5) |
| A **refusal** (the content's problems, a full shard, a stale plan, a version not retained, the world stopping) changes nothing; it is logged with what was computed by then (the files, and the diff once there is one), unless it was a dry run | plan (step 6: "a refusal answers every problem"); council P3B (U5) for the files and the diff |
| The waits (the dry run's 10 s, the settling's 10 s, the saved references' 3 s, the 5 s of `content.check` and the pins of `content.status`) are `runtime::ContentWaits` in the runtime's configuration (`ContentConfig::waits`), not in the configuration file: tests shorten them | ours (council P3B, U16) |
| A dry run is **not logged**: the change log holds changes, applied or refused | ours: an operator's look is not a change |
| After a commit the rescan takes the new version's bytes (`FolderScan::share`): the next rescan compares unchanged files by pointer | ours (D35) |

### The report

`content.apply` and `content.rollback` answer one JSON object; `content.plan` the same without the commit's part.

| Key | Value |
|---|---|
| `result` | `applied`, `planned`, `unchanged` or `refused` (`moved`: a reload of the watcher that found the folder changed since its quiet look, §8; not a command's answer) |
| `version`, `previous` | the new (or candidate) version and the one before |
| `digest` | the new version's, 16 hex digits |
| `origin`, `caller` (`rollback_to`) | as in the change log (§8) |
| `files` | the files written (`{path, bytes}`) or removed (`{path, removed}`), in path order |
| `diff` | `parts`: per part that changed, its `added`, `removed`, `changed` IDs (map grid, portals), `changed` (map attributes), `classes` (base speed), and `maps`: the maps it touches, or `"all"`; `text`: the diff as `importer diff` prints it |
| `readers` | per changed part: `readers` (`{system, policy}`) and `reconcilers` (systems, in the order they run) |
| `impact` | per shard: `state` (`answered`, `busy`, `gone`, `unanswered`) and, answered, `instances` (`{map, channel, players, parts}`), the characters `on_removed_maps`, `on_redrawn_maps`, `on_blocked_cells`, the `speed_changes`, and the `pins` of older versions |
| `saved` | `{map, characters}` per removed map with characters saved on it; `null` when the store could not be read (a warning) |
| `removed_items` | (when the change removes item definitions) `{item, saved, live}` per removed item: its saved instances and the live ones the shards hold, each `null` when they could not be counted (§2, "Removed items") |
| `plan` | (`content.plan`) the staged plan's ID, or `null` |
| `shards` | (applied) per shard: `state` — `settled` with `items` (`{system, part, queued, ran}` per reconciler, in the order they ran), `runs` (each item that ran, in the order it finished: `{system, part}` with its instance's `map` and `channel`, none for an item of the whole shard or an instance dropped since; `ReconcileReport::ran`, the key resolved by the shard that ran it, as another server numbers its instances otherwise), `stale`, `faults` and `at_ms` (the shard's time when it took the commit); `stopped`; `gone`; `unsettled` |
| `warnings` | saved references, shards that did not answer the dry run, shards `gone` or `unsettled` |
| `timings_us` | microseconds per stage: `read`, `parse`, `validate`, `diff`, `plan`, `commit` (sent → every shard settled), and `shard_steps` (each shard's commit step); the only part that is not deterministic, so a transcript drops it whole |
| `reason`, `problems` | (refused) why, in one line (also an item removal production refuses, §2), and every `{file, line, field, reason}` of the content |

### `content.status` and `content.check`

- `content.status` (game master): `version`, `digest`, `folder` and its git `commit` (§8), `maps`, `portals`,
  `grid_bytes`; `versions`: every version kept, newest first (`version`, `digest`, `origin`, `rollback_to`, `at_ms`,
  `retained`, and the `pins` every shard holds on it: `{shard, key, system, version, since_ms}`); `pins_unknown`: the
  shards that did not answer within 5 s (asked all at once); the staged `plan` (`{plan, version, files, diff}` or
  `null`); the `overlay`'s files (laid) and `overlay_applied` (those the current version was made with); the
  `watcher`'s state (`looks`, `reloads`, `waiting`, `reloading`; `null` when it does not run); `reloading` (the
  service's lock is taken); `changes`: the change log's last 8 lines (64 are kept, `changes_kept`); `log`: `{dropped,
  failed}`, the lines the change log's file did not get (§8); `data`: the game data's counts (`items`, `cards`,
  `skills`, `monsters`, `shell_options`, `runes`, `cellon_options`, `tattoo_designs`, `classes`, `texts`,
  `bcard_templates`); `coverage`: `totals` per class (`decoded`, `dormant`, `inert`, `unknown`: `{ids, uses}`) and
  `ids`, per server id the slots use, `{id, uses, class, verification}` (plan §8.1); `texts`: `absent` (the languages
  without texts), `fallbacks` (per language, how many `uk` keys it lacks), `placeholders` (`{lang, key}` whose `%s`
  count differs from `uk`'s). *Plan (phase 4, "Validation and cross-references").* Everything of the versions is read under one lock: one
  answer names one version, even while a commit runs. *Plan (D54); council P3B (U8, U11, U20).*
- `content.check` (game master): every checker of every shard (`Shard::check_content`), asked all at once, 5 s at
  most: `{version, violations: [{shard, system, part, message}], unchecked: [{shard, why}]}`. `version` is the host's
  when the check was asked; each shard says the version it checked and whether reconcile work of the last commit is
  still queued: a shard that checked another version (a commit on its way), whose reconcile is under way, that is busy
  or gone, or that did not answer in time is unchecked (with why), not a verdict. *Plan; council P3B (U8).*
- In production every content command runs but `content.overlay` (D32, D54): a release is checked out into the folder,
  then `content.plan` and `content.apply`.

Tests: `crates/runtime/src/content/service_tests.rs` (an apply and its report, its log line, `content.status`,
`content.check`, an unchanged rescan; a refused folder changes nothing and its dry run is not logged; a dry run, its
plan committed as shown and only once; a rollback with the old digest, and one to a version not kept; the lock refusing
a second reload; a removed map with saved characters, warned; the log's file; the watcher applying an edit; council
P3B: a plan refused for a busy shard stays staged and applies on retry, an unanswered dry run refuses the apply and
keeps the plan, a shard answering after the deadline does not let the apply through, a database that does not answer,
a shard that does not settle in time),
`crates/runtime/src/content/report.rs` (the diff and the readers; the game data, the coverage and the texts in
`content.status`); phase 4: removing an item warns, and production refuses it.

## 7. The proof

The probe's mutations (`content::probe`, D47) change one part each, on the files of a version's source (TOML
documents edited by key, grid bytes by offset), so applying them also runs prepare; each is accepted and changes
exactly its part (`crates/content/tests/probe.rs`, on the synthetic content and on the full content in `data/`, or the folder
`NOSVIBE_FULL_CONTENT` names).

- **The focus** (`probe::focus`): the first base map, in ID order, with a portal and a walkable 3×3 square that no
  portal stands on or leads to and no world place uses, on any map drawn on the same grid; and the probe players'
  class.
- `mutation(part, content, focus)`, an exhaustive `match` (a new part does not compile without its mutation):
  - `MapGrid`: the square blocked on the focus map's grid, and another map drawn on another grid of the same size
    (`probe::client_map_swap`: the first map, in ID order, not on the focus grid, and the first such grid on which
    every cell its portals, the destinations into it and the world places use is walkable), when there is one; when
    the version holds no such grid (a grid no map uses is not read), that first map drawn on a copy of its own grid
    under the first client map number with no grid file and no map (the copy shares the bytes);
  - `MapAttributes`: the focus map's music, and its link (`probe::link_partner`): taken out on both sides when the
    focus map has one, else made with the first base map, in ID order, with no link that is not the focus map nor
    the map of the start or the safe place (the change and its rollback remove and add a link, or add and remove
    it);
  - `Portals`: on the focus map, one portal added (the next ID, on the first free walkable cell outside the square,
    to a random cell of the focus map), the first moved to the next free cell, one disabled or enabled and one
    removed (the second and third; with two portals the first is also the flipped one, with one nothing is removed);
  - `WorldSettings`: the portal cooldown;
  - `BaseSpeed`: the focus class's base speed;
  - `ItemStats`: the first weapon's (`probe_item`: the first item with damage, else the first item) most damage, or
    its level;
  - `ItemAttributes`: the same item's price;
  - `Cards`: the first card's duration;
  - `Skills`: the first skill's first slot that names no definition, its `first` moved away from 0 (a reference would
    name a missing card or monster), else its cooldown;
  - `Monsters`: the level of the probe partner's monster (`probe::partner_monster`: the first monster with HP and
    its own MP at least the cost of its card's debuff, so the partner can cast it; a monster without HP is a
    placeholder), a companion's definition changed while it stands on the map;
  - `Shells`, `Cellons`: the first option's first range, its most one higher;
  - `Runes`: the first rune's first tier value;
  - `Tattoos`: the first design's skills turned by one;
  - `BaseStats`: the focus class's melee attack in `classes.toml`;
  - `Formula`: `formula.toml` written whole from the current constants with the `+15` changed (the file need not
    exist before);
  - `Texts`: ` (probe)` added to the `uk` text of the first BCard template.

  A version without a kind's data has no mutation for its part (`ProbeError::NotPossible`, "the content has no
  item"): the probe needs content with every kind, as the synthetic content has.
- `remove_item(content, item)`: the item's definition, for the removal check (§2).- `remove_map(content, map)`: the map's document, the portals on it and into it, and the links to it; refused for the
  map of the start or the safe place.

### The probe (`testkit::probe`, task 3.4)

*Plan (D47, "The proof").* `testkit::probe::run(content, seed)` runs every **case** in a new probe world: one
mutation per part (`probe::cases()`: `ContentPart::ALL` in order, so a new part is a new case), then **a map
removed** with players on it (`remove_map` of the probe's other base map). Each case commits its change, then the
rollback to the version before (the files back: a new version with the first one's digest), and checks both.

- **The probe world** (`ProbeWorld`): the simulator with the server's systems and the world's commands (as
  `server` registers them) and a pin system (`probe-pin`: it pins at `probe_pin`, reads every part of its pinned
  version at `probe_read <key>` and lets go at `probe_unpin <key>`; its client keeps the key), on two channels of one
  shard each. On channel 1: a player standing on the focus square, one walking across it (its target on the square,
  the walk in flight at the commit), an invisible game master on it, one on the cell of the focus map's first portal
  (the one the `Portals` mutation moves), one on the link partner (on the square when it shares the grid), one on
  another base map (the first, in ID order, that is not the focus map, its link, nor the map of the start or the safe
  place: the map-removal case removes it). On channel 2: one on the square and one, a mage, on the other map; the
  others are of the focus class (swordsman). Every probe player is **geared** (task 4.7): the probe item (a weapon
  shell line and a carved rune line), a secondary weapon, an armour with a shell line and a rune, a jewel with up to
  two cellon lines, a fairy and two tattoos, so the readers of item parts (presence's `eq`, `in`, `pairy`; the
  inventory's `e_info`; every part the stat sheet derives from) have something to read (tasks 4.5, 4.7). The standing
  player's partner wears `probe::partner_card`, the partner card whose cheapest ranked debuff that applies a card
  (`probe::ranked_debuff`) costs the least MP, learned in its first slot, with that MP, and casts it (combat's read
  of `CompanionRules`); the first client holds `probe::buff_card`, a card with a proc that applies a card when its
  holder attacks (else one with a fixed flat attack), so the hit it explains rolls a proc whose text names a card
  (combat's read of `Cards`). Chosen this way, the full game data exercises them as the synthetic content does. A player **between maps** at a commit does not exist in this runtime:
  every map change runs whole within one message, so between two messages every player stands on a map; the
  reconcilers skip one without a location all the same (§5). *Ours.*
- **The client model** (`ClientModel`), per probe client, from what it was sent: its cell (`at`, its own `tp`, the
  target of each walk it sends: a refused walk is answered with `tp`), its speed (its own `cond`), the client map it
  draws (`at`), the `gp` lines drawn on its map by portal ID, cleared by `mapclear` and by a map join (`at`), and
  the players drawn (`in 1` until `out 1`, cleared by a map join; `mapclear` keeps them: settled, §9 question 2), its
  character window (its last `sc`, the maxima of its last `stat`) and its worn items (its last `equip`).
- **A stage** (the change, then the rollback): a read log is attached to every shard (a slot per declaration of the
  registry) and the first client pins the version; the change set is prepared (`content::prepare`) and committed to
  every shard (`Simulator::commit_content`, until every shard settled); then:
  1. **the reconcilers**: per shard, the report is the new version's, settled, without faults or stale items, and
     every reconciler of every changed part (the engine's, then the systems' from the registry) ran every item it
     queued, once on each open instance of a touched map the dry run found before the commit (`Shard::impact`, by
     instance key: an item run twice on one instance and never on another counts the same, council P3A) and on no
     other, or once for the whole shard (the engine's links);
  2. **the world**: no fault, no client disconnected (but by a channel move), every server-side checker passes
     (`content.check`), and every client model agrees with the server and the version: its cell is the server's and
     walkable, it draws its map's client map, its speed is its sheet's (on the server too), its `sc` is the window of its sheet field
     for field, its `stat` maxima are its sheet's, the items its `equip` shows are those the server says it wears,
     the portals it
     drew are its map's (each as the `gp` the version gives), the players it draws are those the server shows it:
     every other player of its instance and of the instance linked to it, but invisible game masters (*council
     P3A*);
  3. **the pin**: read after the commit, it reads the version it was taken on, then is let go;
  4. **the standard activity**: every client walks to a walkable cell next to it, turns, sits down and stands up,
     asks the information window of its worn probe item (`eqinfo 0 <slot>`); the item commands set its lines again
     (`item.shell`, `item.cellon`, `player.tattoo`, task 4.7) and `stats.get`, `stats.show` and `monster.inspect` run
     for it; the standing player's team (a partner of the first monster, a pet of the first monster with skills)
     fights a monster of the weakest hostile kind put next to it (its partner, moved to its owner's cell with
     `ptctl`, casts its card's ranked debuff with `u_ps`: combat's read of `CompanionRules`; its mates attack with
     `suctl`; its pet falls with `mate.kill`); a monster of the weakest hostile kind with skills and drops engages the
     first client, which is killed and revives; the first client, given a NosMerchant Medal (`bazaar.medal`), gold and
     the content's first potion, opens NosBazaar where it stands (`c_skill`, a base map), lists the potion at the fee
     the rules compute (`c_reg`) and claims it back once stored (`c_scalc`) (the bazaar's reads, task 8.8); the first
     client talks to the first NPC with a dialog, then to the first with each of a skill shop, an item shop, a recipe
     it makes, the upgrade window and the rarity window, each NPC once (`npc_req`, its dialog's buttons, its
     shop's tabs and a purchase, its crafting list, `npc.inspect`: found by what they offer, so the full content's
     NPCs are probed as the synthetic ones) and, when the NPC opens the upgrade
     window, tries an upgrade on a new weapon without its materials (`up_gr 1`), uses the cellon eraser with nothing
     to point at, and, wearing the content's shell amulet, gambles a new weapon of rarity −1 in the rarity window (`n_run
     12 7`, `up_gr 7`: it always succeeds, so the amulet's shell is drawn) (the upgrades system's reads, task 7.5);
     every client is
     teleported (`player.teleport`) onto an open portal of the focus map and takes it (`preq`) once the cooldown is
     over; moves to the other channel (`channel.move`, entering there); then a character never saved enters (at the
     start), and time advances past the save interval and the idle time;
  5. **the readers**: every declared (reader, part) of a changed part read the new version at least once ("reader not
     exercised" otherwise: the activity grows with the systems), no reader read another version after the commit but
     through a pin, the pinned reader read every part at its pin's version, and no read went to a slot no declaration
     names; then the world (2) again.
- Every problem names its case and stage; `run` lists them all. `run_with` adds systems to the probe world, for the
  probe's own tests.

Where it runs: `crates/testkit/tests/cases/probe.rs` on the synthetic content (every pull request: rung 1), twice
with one seed and equal reports, and against two systems it must catch (a declaration never read; a portal
reconciler that clears the clients' map without drawing it again); on the full content in `data/`
(ignored: over a minute in a debug build; the nightly runs it: `.github/workflows/nightly.yml`). On the content of
2026-12-08 it finds 4 problems, open question below: combat's reads of `Cards` (a traced modifier whose text names a
card: no hit of the full content's activity traces one) and of `CompanionRules` (the partner's ranked debuff never
lands).

**Live** (rung 3, and rung 2 in the simulator with its golden transcript): `scenarios/content/probe.luau` (task 3.7)
makes the same kinds of change on the synthetic content as an operator would, through the overlay and
`content.apply`, then `content.rollback` to the version before: the town's 3×3 square blocked (under a standing
player, a walker's target, an invisible game master, the twin's player and a player of channel 2) and the field drawn
as client map 6; the town's music (seen at the next join); a portal added, one moved, one disabled; the portal
cooldown; the martial artists' base speed; the corridor removed with a player on it. Each change and each rollback is
checked: every shard `settled` and ran every item it queued, without faults or stale items; `content.check` finds no
violation; and every client's model of what it was sent (its cell, speed, client map and the portals it drew, read up
to a `rest` it asked for: [`../toolkit/scenarios.md`](../toolkit/scenarios.md) §2) agrees with `player.inspect` and
the version; again after the activity (time past the cooldown, every player walks a cell). The read log and the pin
are the simulator probe's: a live server has no read log to attach. *Plan (D47); here.*

*Found by the probe (task 3.4):* `portals` declared `MapGrid: ReadAtUse` for its destinations and never read it (the
engine checks a destination cell and picks a random one); the declaration went (§3).

## 8. Sources and the change log

Code: `crates/runtime/src/content/` (`source.rs`, `watch.rs`, `log.rs`), configuration in `crates/server/src/config.rs`
(`[content]`, [`../world/saves.md`](../world/saves.md) §1). Everything here reads or writes files, so it runs off the
game threads, on a blocking thread of the network runtime.

The host keeps `content::Versions` (§1) from its start: the current version is what the shards run and what the host's
commands read (`Shared::content`), and the overlay lives there. The content service (§6) runs the rescan and the
commit, starts the watcher with its apply, and writes the change log's lines.

### The folder rescan

`content.apply` and the watcher read the content folder (`[world] content`) again; the result is every file the folder
holds, which `Versions::changes_from` lays the overlay over and compares with the current version (§1).

| Rule | Source |
|---|---|
| The folder is listed as at start (`content::read_folder_with`: the same entries count, the same are refused, §1) | ours: one set of folder rules |
| Only the grids a map draws on are read: the folder's maps with the applied overlay on top (§1); a grid no map uses is listed, never read, and not in the result; a grid a change newly draws on is read by the rescan that sees the change | ours (council P3A, T8) |
| A file whose length and modification time are those it had when the rescan last read it is not read again: its bytes are the ones read then. Any other file is read; read bytes equal to the ones it had keep the earlier allocation | plan (D45: "length and time, then bytes") |
| `full` reads every file | plan |
| A file modified less than **2 s** before the scan that read it is read again by the next scan, whatever its length and time | ours: a coarse file system clock (2 s on FAT, 1 s on some network file systems) lets a second write in the same tick keep both; a version control index treats such files the same way ("racily clean") |
| The rescan's bytes are the version's: once a version is made from them (or at start, from the files the server loaded: `FolderScan::share`), a file that did not change is one allocation in both, and comparing it is a pointer comparison | ours (D35: bytes once in memory) |
| A folder that cannot be read whole is refused, as at start; the files read are kept for the next rescan | §1 |

A change that keeps a file's length and modification time (a tool that restores the time) is seen only by `full`.

### The overlay (development)

`content.overlay [clear=yes] [drop_plan=yes] [files=<JSON>]` (administrator, development only: D54) lays files over
the folder until they are cleared. It applies nothing: `content.apply` applies the folder with the overlay on top.

| Rule | Source |
|---|---|
| `files` is a JSON object: a path of the content folder → the file's text, or `null` to remove the file (a removal hides the folder's file; one the folder does not have changes nothing) | plan |
| Paths: `content.toml`, `world.toml`, `maps/<name>.toml`, `portals/<name>.toml` (`name` not empty, not starting with `.`, no `/`), and the game data: `items/`, `cards/`, `skills/`, `monsters/<name>.toml`, `upgrades/{shells,runes,cellons,tattoos}.toml`, `classes.toml`, `formula.toml`, `bcards.toml`, `progression.toml`, `spawns/<map>.toml`, `drops/maps.toml`, `drops/monsters/<nn>.toml`, `texts/<lang>/<name>.txt` (a name against its folder's rule, `items/a.toml`, is then refused by the prepare); a grid is sent as a **drawing**, `grids/<n>.txt` (`.` walkable, `#` blocked, one line per row: [`format.md`](format.md), "Grid drawings"), which becomes `grids/<n>.bin`; `n` a client map number without leading zeros. Anything else is refused | plan; ours for the paths: the overlay holds content files only (a `README` would be ignored by prepare, silently) |
| A file laid over replaces the overlay's earlier change of its path | plan (`ChangeSet::layer`) |
| `clear=yes` empties the overlay first (then the folder's files count again) | plan |
| `drop_plan=yes` drops the staged plan too: the scenario runner's reset and the end of a script, so a plan a script staged is not the next one's to apply | ours (council P3B, U6) |
| A refused path refuses the call: the answer lists every refused path with why (`<path>: <reason>`), and nothing changes, the clear asked with it included | ours: a call is all or nothing |
| The answer: the overlay's paths in order, each with its length in bytes or `removed` | plan ("the overlay's paths") |
| The overlay is in memory: a restart forgets it. The scenario runner clears it and applies in `setup`, and at the end of a script that changed the content (task 3.7, [`../toolkit/scenarios.md`](../toolkit/scenarios.md) §2.1) | ours |

In production the command does not exist: content changes by a checked-out release and `content.apply` (D45).

### The watcher (development)

With `[content] watch = true` (refused at configuration unless `server.mode = "development"`: D45), a task on the
network runtime looks at the folder every `[content] watch_ms` (default 1000 ms) and asks for a reload once it is quiet.

| Rule | Source |
|---|---|
| A **look** lists the folder as the rescan does and reads each content file's length and modification time (every grid file's too: a look reads no map, so it cannot tell which grids are used), and a hash of each file's bytes: a file is read only when its length or time changed or its time was within the racy window (two seconds: two same-length edits in one tick of the file system's clock keep the time, as for the rescan) at the last look; otherwise its remembered hash is used, so a file growing old changes no look (a rollback is not undone by a reload of the same folder). The watcher and the service share these looks. A look is a hash of every path, length, time and bytes' hash (or of the refusal, when the folder cannot be listed). Files that are not content (a `README`, `drawings/`, hidden names such as an editor's swap file) are not looked at | plan (D45: polling, no dependency) |
| A look that differs from the one of the last reload starts a wait: the watcher looks again every 300 ms until it sees the same look 300 ms after it first saw it (another look starts the wait again), then asks for a reload (`content.apply`, origin `watch`, caller `watcher`) and waits for it to end | plan ("once it is quiet for 300 ms"); ours for the rule: an editor saving several files or a checkout is one reload |
| The reload reads the folder as the quiet look saw it: once it holds the service's lock (a manual reload may have held it while a checkout started) it looks again, and again after the rescan; a look that differs reads nothing into a version (nothing logged), and the watcher waits for quiet again | ours (council P3B, U3): a checkout is never committed half-way |
| The watcher's reload applies the folder's changes only: it lays the overlay the current version was made with (`Versions::applied_overlay`), never one laid since and not applied (that is `content.apply`'s), so a dry run of the laid overlay stays what it showed | ours (council P3B, U4) |
| A change undone before the quiet time reloads nothing | ours |
| A reload whose **content** was refused (its problems listed) is not asked again until the folder changes again. A reload the world refused for now (a shard busy or not answering the dry run, a stale candidate) is asked again: the watcher waits (the look interval, doubling up to 30 s), then for quiet, and asks again | ours: no loop of refusals of the content; council P3B (W11): an edit is never lost to a busy moment |
| The first look after the start counts as a change: the first reload brings in whatever changed between the start's load and the watcher (usually nothing: a reload that changes no file commits nothing) | ours |
| One reload at a time: the watcher waits for the service's lock (§6), it is never refused as busy | plan |
| An edit is applied within `watch_ms` + 300 ms + the reload itself: about 1.3 s at the default | plan ("within 2 s") |
| The watcher stops with the runtime; a reload it asked for runs to its end in the service | ours |
| `content.status` shows its state: looks, reloads asked, whether a change waits for quiet, whether a reload runs | plan |

Its cost: one directory listing per content folder and one `stat` per content file per look, on a blocking thread, plus reading the files whose length or time changed or that were recent (the first look reads every file once).
Measured on the full content (786 files, release build, 2026-12-04): a look takes 2.1 ms; a rescan of the unchanged
folder 3.6 ms, reading no file; the first rescan, which reads every file, 59 ms.

### The folder's git commit

`content.status` and every line of the change log name the commit the folder is checked out at, read from the
repository's files, no `git` process (a play-test server runs a checkout of a release
tag).

| Rule | Source |
|---|---|
| The repository is the folder's `.git`, or the nearest parent folder's: a folder, or a file `gitdir: <path>` (a worktree, a submodule); a worktree's `commondir` names the folder of the shared references | git's repository layout |
| `HEAD` holds a hash (a detached head: a checked-out tag), or `ref: <name>`: the name is followed through loose references (the worktree's, then the shared ones) and `packed-refs` (`<hash> <name>` lines; comments and peeled `^` lines skipped), up to 5 symbolic steps | git's repository layout |
| A name must be `refs/…` without empty, `.` or `..` parts, and a hash 40 or 64 hex digits (SHA-1, SHA-256): anything else is no commit | ours: `HEAD` cannot make the server read outside the repository |
| Every file read is a regular file (not a link), read up to a bound (4 KiB; `packed-refs` 16 MiB), that resolves inside the repository folder or its common folder; an empty `gitdir:` or `commondir` is refused (it would name the work tree itself) | ours (council P3B, U12) |
| No commit when there is no repository, the branch has no commit yet, or the references are in the reftable format | ours |
| The commit says which commit is checked out, not whether the folder has changes not committed (that needs the index) | ours |

### The change log (D44)

Every applied or refused change is one JSON line appended to `[content] log` (default `content-changes.jsonl` in the
configuration file's folder; its folder is made when needed), and the last **64** are kept in memory for
`content.status`.

| Field | Value |
|---|---|
| `at_ms` | when, in milliseconds since the Unix epoch (the wall clock: the log is for people) |
| `origin` | `start`, `apply`, `watch`, `rollback` (with `rollback_to`: the version brought back) or `scenario` |
| `caller` | who asked: `operator`, a player's name, `watcher`, `scenario` |
| `previous` | the version current before |
| `result` | `applied` (with `version` and `digest`, 16 hex digits) or `refused` (with `reason`, one line, and `problems`: every `{file, line, field, reason}` of the content, empty when the refusal was not the content's) |
| `commit` | `{commit, ref}` of the folder (above), or `null` |
| `files` | every file written (`{path, fnv1a}`: the FNV-1a hash of its new bytes, 16 hex digits) or removed (`{path, removed: true}`), in path order |
| `diff` | per part, `map_grid`, `map_attributes`, `portals`, `item_stats`, `item_attributes`, `cards`, `skills`, `monsters`, `cellons`, `tattoos`: `{added, removed, changed}` counts; `shells` with `draws` (the categories and draw tables changed), `runes` with `levels` (the carving steps or side limits changed), `texts` with `templates` (the BCard templates' counts), `dialogs` with `signs` (the shop signs' counts; `content.plan` lists their IDs); `world_settings`: whether it changed; `base_speed`, `base_stats`: the classes changed; `null` when the change did not get as far as the diff |
| `stages_us` | microseconds per stage: `read`, `parse`, `validate`, `diff`, `plan`, `commit` (sent to every shard settled); `null` for a stage not run |

- A reload that finds no file to change is not a change: no line.
- A line is kept in memory at once; the file is written by a thread of its own, in order, through a queue of 64 lines:
  the reload, its report and `content.status` never wait on the disk. A line the full queue cannot take is dropped
  from the file (counted: `content.status`'s `log.dropped`). The stop gives the queue 2 s to reach the file. *Ours
  (council P3B, U11): a log failure never blocks a reload.*
- A line that cannot be written (the folder cannot be made, the disk is full) is logged at `error`, counted
  (`log.failed`) and still kept in memory. The writer opens the path for every line (a line per reload) and keeps
  no handle, so a rotated, replaced or remounted file gets the next line, and a renamed one gets none. A write that
  fails half-way is cut back to where it started; if that fails too, or the file does not end a line when opened (a
  crash), the next line starts with a line break: every line stays a line of its own. *Ours (council P3B, U11, W7;
  review of PR #10).*

## 9. Open questions

1. *Settled* (owner, 2026-12-04): **a changed name or music on a live map** is seen at the player's next map change.
2. *Settled* (owner's Phase 3 play test with the real client, 2026-12-04): **what the client does with a reload's
   packets.** A `gp` for a portal already drawn updates it in place (a disabled portal is hidden by the client);
   `mapclear` plus `gp` do not clear the players drawn on the map ([`../world/packets.md`](../world/packets.md)
   question 17); a forced rejoin to a map drawn as another client map (`RejoinMap`) redraws cleanly, players and
   portals shown. The client keeps its own grid: a cell newly blocked is walked into client-side, and the server puts
   the player back.
3. **What "changed" means for a text in many languages.** A text key is reported changed when any language's text
   differs; the stats API (task 4.6) renders texts per language, so a German-only fix redraws nothing for English
   players. Whether a reader needs the language in the diff is the stats system's question.
4. **The one-item reload budget** (D71: 50 ms end to end, plan §11) is measured by task 4.6's budgets on the full
   content; the synthetic content shows only that one changed file is parsed (`crates/content/tests/data.rs`).
5. **The probe on the full content** (§7): 4 problems left (2026-12-08), both combat's. `Cards`: combat reads a card's
   name only to write a traced modifier whose BCard text has a card argument (template formats 4 and 7); no hit of the
   activity traces one on the full content (the synthetic content's templates do). `CompanionRules`: combat reads it
   when a ranked partner skill applies its buff; the standing player's partner (the first monster, a placeholder row
   of `monster.dat` with 0 HP and MP) learns the cheapest ranked debuff of a partner card and is sent `u_ps`, but the
   debuff never lands. Each needs the activity to choose by what the content holds (a card-naming effect on a hit, a
   partner that can cast), or the readers to be exercised another way; until then the nightly's full-content probe
   fails on these four.
