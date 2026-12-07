# Items: instances, the inventory and their storage

The items a character owns, as the world holds them and the database stores them: the instance and its values, the
inventory (pockets, worn slots, tattoos) and its moves, item numbers, the `items` and `item_events` tables, how a save
writes them, the starting items and fixtures. Task 4.4 of `docs/plan/phase-4.md` ("Instances", "Inventory and
equipment", "Persistence"; D65 to D67, D72, D77). The rules of the game that use the moves (equip rules, packets) are
the inventory system's, task 4.5 ([`inventory.md`](inventory.md), [`equipment.md`](equipment.md),
[`packets.md`](packets.md)).

Code: `crates/world/src/items/` (instances, inventory, events, item numbers), `crates/persistence` (migration
`0004_items.sql`, `item.rs`, `postgres/items.rs`, the memory store), `crates/runtime` (`convert.rs`, `item_ids.rs`,
`fixture.rs`), `crates/lobby` (`clist`, starting items), `crates/shard` (saves, entry, the recorder).

**Sources.** *ref* = the reference server (`AGENTS.md` §1.1), named by the part of it in prose; *game* = the official
game; *plan* = `docs/plan/phase-4.md` with its decision; *ours* = a choice made here, with its reason.

## 1. The instance

`world::items::ItemInstance`: one item a character owns. Live state holds its definition's number, never the
definition.

| Field | Rule | Source |
|---|---|---|
| `id: ItemInstanceId` | unique among all items ever made, never reused (§5) | plan §9, D66 |
| `vnum: ItemVnum` | its definition | ref |
| `amount: u16` | 1 to 65,535; 1 for what is worn, up to the definition's stack size otherwise | ref: item instance amount |
| `rarity: Rarity` | −2 to 8 (the `ids::Rarity` type refuses the rest) | ref: item instance rarity; plan D65 |
| `upgrade: u8` | 0 to the definition's maximum, at most **+13 for equipment** (`MAX_EQUIPMENT_UPGRADE`) | game: +11 adds 220 % (the official item window, owner 2026-12-06; the Act 10 patch notes said 225 %), +12 and +13 245 % and 300 % (Act 10 patch notes); the reference server stops at +10, the official game wins (plan, Sources) |
| `bonus: RarityBonus` | what its rarity added when it was made: minimum and maximum damage, hit rate, melee, ranged and magic defence, dodge (seven signed numbers; `NONE` is all 0) | ref: rarity points of weapons and armour |
| `bound: Option<CharacterId>` | the character it is bound to | ref: bound character of an item |
| `lines: Option<Box<Lines>>` | the values few items have, boxed so an item without them costs one pointer: shell (level, lines of grade, option and value), carved runes (level, lines of rune and tier), cellon lines (option, value), a fairy's element rate beyond its definition's, a specialist card's progress (level, experience, points spent on attack, defence, element and HP/MP, wings design) and a partner card's (agility, three skills with their rank) (task 6.2, [`../specialists/cards.md`](../specialists/cards.md)) | ref: shell, rune and cellon options of an item, fairy element rate, specialist card values; plan D106 |
| `expires_at: Option<WallTime>` | when it expires, microseconds since the Unix epoch; stored and kept, never acted on (expiry is Phase 6, D78) | ref: item deletion date; ours for the type (below) |

- **What checks the values.** The instance does not check its values against its definition: that needs the content,
  and a definition may change under a worn item. The rules that make and change items check them (the fixtures, §7;
  the inventory system's commands, task 4.5). The database checks the ranges it can (§4). *Ours.*
- **`expires_at` is a wall time, not a `GameTime`** as the plan's table writes it: a game time counts from a
  runtime's start, so a stored expiry needs the calendar. *Ours.* The world never reads the wall clock: the value is
  carried as a number.
- **Two items stack** (`stacks_with`) when they have the same definition, rarity, upgrade, bonus, binding and expiry
  and neither has lines; number and amount do not count. *Ref: its stacking compares the definition; ours: equal
  values too, since a stack is one instance and keeps one set of values.*

## 2. Codes

The codes live in `ids` (contract, task 4.1): `Pocket` (equipment 0, main 1, etc 2, miniland 3, specialist 6, costume
7), `EquipSlot` (18 slots: main weapon 0 … mini pet 17), `Rarity`; `ItemInstanceId` is new in this task (contract
commit, §11). Names (`etc`, `main_weapon`, …) are the content files' (`Pocket::name`, `EquipSlot::name`) and are used
by the fixtures and the recorder. *Plan, "Instances".*

## 3. The inventory and its moves

`world::items::Inventory`, boxed on `world::Player` (`Player::items`):

- **Places** (`ItemPlace`): a slot of a pocket, 0 to 47 (`POCKET_SLOTS`: 48, the base size; the client's `exts` says
  48, extensions are Phase 6's backpacks), or one of the 18 worn slots. Places are ordered: pockets by code then
  slot, then worn slots by code. That order is every walk over an inventory, its saved rows and a recording. *Ref:
  inventory slots per pocket; plan, "Inventory and equipment"; ours for the order.*
- **Tattoos**: two, each a tattoo skill at level 0 to 9 (`Tattoo::MAX_LEVEL`). *Plan, "GM commands" (D68).*
- **One sorted list of items** (`Vec<(ItemPlace, ItemInstance)>`), not the plan's fixed slot arrays: arrays for 5
  pockets of 48 and 18 worn slots cost about 27 KB per player whether it carries anything or not, against the plan's
  1 KB entity budget (plan §11); the list costs per item held. A move is a change of place inside the list: an item
  taken out and put back at its sorted spot, or two swapped in place, so moving, swapping, merging, wearing and taking
  off allocate nothing; only an item that did not exist (a creation, a split) may grow the list. *Ours: the plan's
  goal (no allocation to move) is kept, its means changed; `moves_allocate_nothing` counts it.*
- **Every change is marked** for the engine's next save (`is_changed`); systems never clear it. A change through
  `get_mut` marks it too.

The moves, pure functions on the inventory, each refusing without changing anything (`world/tests/items.rs`):

| Move | Does | Refused | Source |
|---|---|---|---|
| `insert(place, item)` | puts an item at a free place | the place does not exist or is taken; the item's number is in the inventory; amount 0 | ours |
| `remove(place)` | takes the item out (destroyed or handed on) | nothing there | ours |
| `add(item, pocket, stack)` | a new item into the pocket: the first slot, in slot order, that is free or holds an equal stack with room for the whole amount; onto a stack, the added instance's number is not used | amount 0 or above `stack`; no slot takes it | ref: its check for room (the first slot free or holding the same item with room for all of it); ours: an equal stack has equal values |
| `move_item(from, to)` | moves to a free place, else the two items swap. Wearing is a move into a worn slot (a worn item there goes to the freed pocket slot); which moves the game allows is the inventory system's rules | a place does not exist; `from` is empty; the same place | ref: equip handler (the worn item goes to the freed slot); `mvi` |
| `take_off(slot, pocket)` | the worn item to the first free slot of its pocket | nothing worn; the pocket full | ref: take-off handler (a full pocket refuses) |
| `split(from, to, amount, id)` | `amount` off a stack into a free place, as a new item with the same values | `to` taken; amount 0 or not less than the stack; the item has lines; the number in the inventory | ref: item move (part of a stack to an empty slot) |
| `merge(from, to, amount, stack)` | `amount` onto an equal stack, as much as fits under `stack`; what does not fit stays; a stack moved entirely is gone | a place empty or missing; the same place; amount 0 or above what `from` holds; the items do not stack; `to` full | ref: item move (the same item onto a stack fills it to the stack size) |
| `set_tattoo(index, tattoo)` | sets or clears a tattoo | (an index above 1 changes nothing) | ours |

`Inventory::restore` takes a stored inventory (a character entering, a recording) and refuses what `insert` would (a
missing place, a place or a number given twice, amount 0): the entry is then refused with a fault, never entered with
fewer items (`shard/tests/items.rs`). *Ours.*

## 4. Storage (migration 0004)

Contract: migrations (D67). PostgreSQL is the store; the memory backend keeps the same rules (the shared suite,
`persistence/tests/items.rs`, runs on both).

**Sequence `item_ids`** (`bigint`, from 1): every item number (§5).

**Table `items`**, one row per item a character owns:

| Column | Type | Rule | Source |
|---|---|---|---|
| `id` | `bigint` primary key, default `nextval('item_ids')` | > 0 | plan D66 |
| `character_id` | `bigint` → `characters` | the owner | plan D67 |
| `place` | `smallint` | the pocket's code (0, 1, 2, 3, 6, 7), or 100 + the worn slot's code (100 to 117), or (migration 0005) a partner's place 200 + its slot × 8 + the part (weapon 0, armour 1, gloves 2, boots 3, specialist card 4; slots 0 to 31): `ItemPlace::Partner` | plan D67; D118 |
| `slot` | `smallint` | 0 to 47 in a pocket; 0 when worn | plan D67; ours for the 0 |
| `vnum` | `bigint` | 0 to 2³² − 1 | ref |
| `amount` | `integer` | 1 to 65,535 | ref |
| `rarity` | `smallint` | −2 to 8 | plan D65 |
| `upgrade` | `smallint` | 0 to 255 (the per-definition maximum is the rules', §1) | ours |
| `bound_to` | `bigint` → `characters`, null | | ref |
| `expires_at` | `timestamptz`, null | | ref |
| `lines`, `lines_version` | `jsonb`, `smallint`; both null or both set | the values never queried, versioned (below) | plan D67 |
| `created_at` | `timestamptz`, default `now()` | | plan D67 |

- **Keys and indexes.** Primary key `id`. `items_place_unique UNIQUE (character_id, place, slot) DEFERRABLE
  INITIALLY DEFERRED`: one item per place, checked at the end of the save's transaction, since a swap rewrites two
  rows that exchange places (*ours*); its index also reads "the items of a character". `items_vnum (vnum)`: the
  content dry run's count of saved instances per removed definition (*plan D67*).
- **`lines`** (version 1, `persistence::ItemLines`): `bonus` (the seven rarity numbers), `shell` (`level`, `lines` of
  `grade` (`c` `b` `a` `s` `pvp`), `option` and `value`: each line its own grade, council P4B Y4), `runes` (`level`, `lines` of `rune` and `tier`),
  `cellons`, `fairy_rate`, and (version 2, task 6.2) `specialist` (`level`, `xp`, `points` ×4, `wings`) and `partner`
  (`agility`, `skills`: three entries, each null or `skill` and `rank`), and (version 3, task 7.5, D145) `fixed` (an
  upgrade rolled "fixed"), `charges` (an amulet's uses left; absent: a new one's, the content's `uses`), `resistances`
  (fire, water, light, shadow a glove and boot sum fused in, D146), a shell line's `weight` (0 to 2) with the shell's
  `last` (the line last raised) and `solvent_used`, the runes' `ruined` and `solvent_used`, and a card's `destroyed`,
  `perfections` and `perfection` (eight values: attack, defence, element, HP and MP, fire, water, light, shadow),
  `gem_element` (0 neutral to 4 shadow) and `wings_look`, and `original` (a partner's weapon or armour converted from a
  player's: that item's definition, which gives its numbers and tooltip; council P7B U10). Versions 1 and 2 still read (every newer field optional,
  absent as none: no migration, *plan D145*); a version above 3 is refused. Null when there is nothing in them: an item without bonus and lines stores none. A row with
  a newer `lines_version` than the server knows is refused (`Corrupt`), never read without its new fields, as
  `characters.extra` is. *Ours.* Lines with nothing in them read back as no lines (open question 5).

**Table `item_events`**, append-only (*plan §9, D67*):

| Column | Rule |
|---|---|
| `id` | identity primary key |
| `at` | `timestamptz`: when it happened (the event's game time, converted with the runtime's start, `Clock::wall_time`) |
| `item_id` | the item; **no foreign key**, a destroyed item's row is gone and its events stay; null exactly for `tattoo` (a CHECK) |
| `character_id` | → `characters`: who owned it |
| `kind` | `created`, `destroyed`, `changed`, or `tattoo`: a tattoo slot set, replaced or cleared (`commands.md` §6), an event of no item (PR #12, P2) |
| `source` | what did it: `start` (a new character's starting items), `fixture`, `command <name> by <character>`, `client b_i`, … |
| `vnum`, `amount` | the item's at the event; amount 0 to 65,535 (0: none left). For `tattoo`: the design's item (after the change, else before; 0 when the content no longer has the design: item numbers start at 1) and 1 when a tattoo is held after it, 0 when it was cleared |
| `detail` | `jsonb` object or null: what changed |
| `save_version`, `seq` | the event's key (§6); `item_events_key UNIQUE (character_id, save_version, seq)` |

The item events of one action share its `source` and save version with its gold events (`gold_events`, migration
0006), so an audit joins them; `audit.check` checks a character's items against its item events
([`../economy/audit.md`](../economy/audit.md) §2: created, not destroyed, the values `changed` details name). *Plan phase
7, D140, D142.*

Index `item_events_item (item_id)`: an item's history (`ItemRepository::item_events`). A character's tattoo changes
(`ItemRepository::tattoo_events`) read through `item_events_key`, which starts with the character.

*Ours (PR #12, P2):* a tattoo has no instance, but its changes are a game master's changes of what a character wears
like any other (plan: every change is an event), so they go in the same log, under the same save version guard and
event key, with an explicit kind and no item, rather than in a table of their own.

**`characters.extra` version 2** adds the two tattoos (`tattoos`: two entries, each null or `skill` and `level`).
Version 1 still reads (no tattoos); a version above 2 is refused (`Corrupt`). *Plan D67.*

**Repository** (both backends; contract: persistence API):

| Call | Does |
|---|---|
| `ItemRepository::reserve_item_ids(n)` | `n` fresh numbers from the sequence, as runs (`IdRun { first, count }`): concurrent reservations may interleave, so a block is not always one run |
| `ItemRepository::count_by_vnum(vnums)` | the saved instances of each listed definition, live characters only, ascending, only those with at least one |
| `ItemRepository::item_events(item)` | an item's events in the order stored (tests and audits) |
| `ItemRepository::tattoo_events(character)` | a character's tattoo changes in the order stored (tests and audits) |
| `CharacterRepository::create_character` | the character, its starting items (§7) and their `created` events (`source` `start`, key version 0), in one transaction |
| `character_in_slot` | the character with every item, sorted by place |
| `list_characters` | each character with its **worn** items only (`clist`) |
| `save_character(snapshot, version)` | §6 |
| `replace_characters` | the fixture's characters with their items and `created` events (`source` `fixture`), in the replacement's one transaction |

A new character's items may not be bound (`Unstorable` `items.bound_to`): it has no number yet to be bound to. *Ours.*

## 5. Item numbers (D66)

| Rule | Source |
|---|---|
| A shard numbers a new item at once from numbers the database handed it in **blocks of 1,024** (`ITEM_ID_BLOCK`), so an item has its number for its event and a command's answer before any save | plan D66 |
| The host reserves the first block of each shard at the start; a shard starts as having asked (`ItemIds::new`), so it asks for nothing before that block comes | plan D66; ours for the start |
| When fewer than **512** numbers remain and no block is asked for, the shard asks for one (`Outbound::ItemIds { count: 1024 }`, at its next take of messages); one request at a time | plan D66 ("refilled at half") |
| The host reserves it on the network runtime and sends it to the shard's inbox (`Inbound::ItemIds { runs }`); a database failure is tried again after 0.1 s, doubling up to 5 s, until it succeeds or the shard stops | ours |
| A shard without numbers refuses the rules that make items (`Ctx::new_item_id` answers `NoItemId::Exhausted`); nothing else waits for numbers | ours |
| Every new item takes its number through `Ctx::new_item_id(vnum)`, which also refuses an item a removing commit blocks (`NoItemId::Removing`, `Inbound::ItemBlock`): no rule makes one around the block | ours (PR #12 P3; `reload.md` §2, "Removed items") |
| Numbers are taken in order from the runs as granted; a number taken is never given again, even when its item is never saved | ours |
| The simulator counts from 1 (`Simulator::next_item_id`); fixtures applied in the simulator take their numbers from the same counter | plan D66 |
| A recording holds the shard's runs and whether it asked; each grant is an inbox message (§9 of the recorder) | plan D72 |

## 6. Saves

The Phase 2 rules hold unchanged (`docs/spec/world/saves.md` §4: version guard, write-behind, one save in flight, a
stale save writes nothing). What items add:

- **Every snapshot carries every item** (`CharacterSnapshot::items: Some(rows)`) and the tattoos (in `extra`), not
  only when the inventory changed, as the plan says. A snapshot may be superseded by a newer one or handed to a new
  session on a takeover (`saves.md` §5): each must be the whole state, or the one written would lose the items of the
  one dropped. *Ours.* The cost is on the database side only for rows that changed: the upsert skips unchanged rows.
  A save is still sent only when something changed (position, items, tattoos, events).
- **The save transaction** (PostgreSQL, `postgres/characters.rs`): one transaction holding
  1. the version statement: lock the character's row, write the core columns and `extra` only if the row is live and
     its `save_version` is below the save's; read back whether it wrote and whether the row is live;
  2. not written: **return `Stale` (or `UnknownCharacter`) before anything else runs**; the transaction is dropped,
     so it rolls back and writes nothing: no item row, no event;
  3. the item rows (when the snapshot has them): delete the character's rows not in the snapshot; upsert the rest
     (`ON CONFLICT (id) DO UPDATE … WHERE` the same character and some value differs); then refuse the save when a
     number of the snapshot belongs to another character (`Unstorable` `items.id`). The check runs **after** the
     upsert: the upsert waits for a concurrent save that wrote the same number and skips that row, and the check,
     a later statement, sees it. Checked before, two saves carrying the same new number would both pass and the
     loser would commit its version and events without the item (council Y1);
  4. the events: insert each, `ON CONFLICT ON CONSTRAINT item_events_key DO NOTHING`;
  5. commit, where the deferred place check runs (a violation is `Unstorable` `items.place`).

  The memory backend checks the same refusals first and then writes all of it under its lock. *Plan D67 ("in one
  transaction under the same version check: a stale save writes none of them").*
- **Events wait until stored.** An event logged in the world waits in the inventory. The first snapshot that carries
  it gives it its key: the snapshot's save version and its order among the events newly keyed there. Every later
  snapshot carries it again, with the same key, until the shard hears that a snapshot is stored and no later one was
  sent (`SaveDone` Ok for the newest version sent): only then are the carried events dropped (`World::items_stored`).
  The store keeps one event per key, so an event carried by several snapshots that are all written is stored once.
  *Ours: a snapshot may be superseded, refused as stale and written above, or fail; an event in only one snapshot
  would be lost with it.* A save answered as failed leaves them waiting; the next save carries them again
  (`shard/tests/items.rs`).
- **Takeover.** A new session that enters with an older session's unstored snapshot (`saves.md` §4, "Entering with
  what was written") enters with that snapshot's items and its events, keys kept (`convert::pending_events`, their
  times converted back with `Clock::game_time`). With such events the inventory is marked changed, so the new
  session's first save writes them. *Ours.*
- A snapshot without items (`items: None`, the repository's callers outside the world) leaves the rows as they are.

## 7. Starting items, fixtures, the character list

**Starting items** (D77): a new character's items are the content's (`world.toml` `[[start.items]]`, per class:
`content::World::start_items(class)`), stored as rows at creation, each with its `created` event (`source` `start`).
The lobby asks the world for them (`lobby::WorldGate::starting_items`; the runtime builds them with the fixtures'
function, `runtime::fixture::starting_items`, so a starting item is checked as a fixture's is); `persistence::
StartingValues` holds no items. A content without `start.items` gives none; one the fixture rules refuse gives none
and logs the reason. *Ref: the base inventory of a new character and the martial artist's creation handler, for the
values the content repository holds; plan D77 for where they live.* The synthetic content lists invented ones
(`synthetic-content/world.toml`; tested in `crates/testkit/tests/cases/characters.rs`).

**Fixtures** (`fixture.apply`, `quick_login`, the scenario runner; `docs/spec/toolkit/commands.md` §10): a
character may list `items` and `tattoos`, checked against the content by one shared function
(`runtime::fixture`), so the server and the simulator apply a fixture alike. A fixture's character carries exactly
the items it lists (none when it lists none, not the starting items). Each item: `vnum`, `amount` (1), `rarity` (0),
`upgrade` (0), `worn` (a slot name: worn there) or `slot` (a pocket slot: in its definition's pocket; without either,
the first free slot after the items listed before it, not one another item asks for by number in the same pocket), `shell` (`grade`, every
line's, `level`, `lines` of option and value), `runes` (`level`, `lines` of rune and tier), `cellons`, `fairy`. Refused: an
item the content lacks; an amount of 0 or above its stack (1 for wearables); a rarity outside −2..8; an upgrade
above +13; a worn slot that is not the item's or with a `slot`; a pocket slot beyond 47 or taken twice; a full
pocket; an unknown shell grade; more than two tattoos, a skill that is no tattoo of the content, a level above 9, two
of one design. Stored with `created` events (`source` `fixture`). *Plan, "Persistence" (fixtures); ours for the
rules.* `scenarios/fixtures/geared.toml` is a geared character.

**The character list** (`clist`): `list_characters` reads the worn items; the line shows hat, armour, weapon (the
weapon skin when one is worn, else the main weapon), secondary weapon, mask, fairy, costume suit and costume hat by
their definitions, `-1` for an empty slot, and `0` for the hat and costume hat when the character hides its hat.
*Ref: character list handler.* Its hat design is `0` (open question 1).

## 8. Removed definitions (D67)

A content change that removes an item definition leaves its instances where they are: saved with their number,
inert. The content service's dry run counts the saved instances of each removed definition (`count_by_vnum`, through
the index on `vnum`) and reports them (`removed_items[].saved`); production refuses such a removal while instances
are saved (`docs/spec/content/reload.md`, "Removed items"). A count that cannot be read within the saved references'
wait (3 s) is reported as `null` with a warning, and production refuses it. *Plan D67.*

## 9. Recordings

Recorder format 6 (D72, `docs/spec/toolkit/recorder.md` §4): each player's and each entering character's items,
tattoos and waiting events; the shard's item number runs; each grant as a message. Replay restores them exactly.

## 10. Tests

- `world/tests/items.rs`: place order; each move and its refusals; swaps on wear; take off into a full pocket;
  stacking; split and merge; change marks and event keys through a save; a restore's refusals; moves allocate
  nothing; item number blocks.
- `persistence/tests/items.rs` (both backends): starting items numbered and logged; the list's worn items; a save
  replacing rows with every value; a swap in one save; an event carried twice stored once; a stale save writes no item
  and no event; a refused save writes nothing; a save without items leaves the rows; tattoos in `extra`; numbers
  never handed out twice (concurrently); counts per definition without deleted characters; a fixture's items; a
  refused creation stores no item. `postgres.rs`: an `extra` of version 1 reads; a newer `lines_version` is refused.
- `shard/tests/items.rs`: asking for blocks; every save carries every item and the events until the newest is stored;
  entry with stored items and handed-over events; an entry whose items do not restore is refused; a recording with
  items reads back and replays.
- `runtime/src/convert.rs`: an item with every value round-trips; empty lines read back as none.
- `scenario/tests/cases/fixtures.rs`: a fixture's character wears and carries exactly its items.
- `testkit/tests/cases/characters.rs`: a new adventurer's `clist` shows its worn items; a hidden hat.

## 11. Contract changes

`ids` (`ItemInstanceId`), migration 0004, the persistence API (§4), `game-api` (`Ctx::new_item_id`), the shard's
messages (`Inbound::ItemIds`, `Outbound::ItemIds`, `SaveSnapshot::items`, `CharacterRecord::items`) and recorder
format 6: each in its own commit. PR #12: the tattoo events (P2: migration 0004 edited in place, `ItemEventKind::Tattoo`
and an optional event item in `game-api` and persistence, `ItemRepository::tattoo_events`), and the item block (P3:
`Ctx::new_item_id(vnum)` and `NoItemId`, `Inbound::ItemBlock` and `Inbound::ItemLift` with the reload's generation
(Q1), the lobby's `WorldGate::starting_items` answering
`StartingItems` with a hold), each in its own commit. Task 7.5: `items.lines` version 3 and recorder format 13's
item words (D145, `ead5146`, `c93ac79`).

## 12. Open questions

1. **The hat's design** (`clist`'s `hat_design`, the design of a dyeable hat): the reference server stores it on the
   item instance; no field here holds it yet. The list sends `0`.
2. ~~**Upgrade maximum of non-equipment**~~ *Settled by Phase 7* (D146–D149): each upgrade system's table in the
   content says how far an attempt goes (no row: refused). Equipment: the NPC upgrade stops where its table stops
   (+10 in the reference data); +11 to +13 stay `$item`-only until the official table is content rows (owner question
   1 of `docs/plan/phase-7.md`, no code change).
3. **Expiry** (`expires_at`): stored and kept; what expires when, and what the client is shown, is Phase 6 (D78).
4. ~~**Rune lines' second number**~~ *Settled by task 4.5* ([`packets.md`](packets.md) §3.1): `tier` is the line's
   level, 1 to the highest level of its rune in the content's rune table (`upgrades/runes.toml`); it picks the BCard
   values the line gives and is the fifth field of the line in `e_info`, as the reference server's carved rune lines
   write it.
5. **Lines with nothing in them** are stored as none and read back as none. No item needs "an empty shell" distinct
   from "no shell" that is known; if the game shows one (a shell slot opened but empty), `Lines` needs a mark.
6. *Settled (task 4.7):* the starting items are the content's (`world.toml` `start.items`, D77; §7); no item is in
   code.
