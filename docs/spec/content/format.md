# Content: file format and the kinds

How game content is written, loaded and checked: the kinds of Phase 2 (`map`, `portal`, `world`), the game data of
Phase 4 (items, buff cards, skills, monsters, the upgrade files, the class constants, the texts; format 2) and the server
data of Phase 5 (placements of monsters and NPCs, drop lists, the progression tables; format 3) and of Phase 6 (the
specialist and companion tables, new fields on items, skills and cards; format 4). Code:
`crates/content`, `tools/importer`. The format is TOML documents, grid bytes and text files (decision D20 in
`docs/plan/phase-2.md`, settled in phase 3; D57–D59 in `docs/plan/phase-4.md`), numbered (§1). What maps and grids mean
to the game is [`../world/maps.md`](../world/maps.md); how a running server changes its content is
[`reload.md`](reload.md); what the effect slots decode to is [`../combat/effects.md`](../combat/effects.md); how the
importer maps the client's rows is [`import.md`](import.md).

Sources: **reference server** (file and method in prose), **plan** (`docs/plan.md`, `docs/plan/phase-2.md`,
`docs/plan/phase-4.md`), **catalogue** (the owner's BCard catalogue, outside the repositories), **ours** (a choice of
this repository, with its reason).

## 1. Layout

```text
<root>/content.toml              the format: `format = 6` (required)
<root>/world.toml                the world settings (required)
<root>/maps/*.toml               map documents: any number of [[map]] per file
<root>/portals/*.toml            portal documents: any number of [[portal]] per file
<root>/grids/<n>.bin             the grid of client map n, as the client stores it
<root>/items/<nn>.toml           the items of thousands nn: [[item]] (items/00.toml holds 0-999, items/13.toml 13,000-13,999)
<root>/cards/<nn>.toml           buff cards: [[card]], the same way
<root>/skills/<nn>.toml          skills: [[skill]]
<root>/monsters/<nn>.toml        monsters and NPCs: [[monster]]
<root>/upgrades/shells.toml      shell options, categories and draw tables
<root>/upgrades/runes.toml       carved rune lines and what carving gives per level
<root>/upgrades/cellons.toml     cellon options
<root>/upgrades/tattoos.toml     tattoo designs
<root>/classes.toml              the class constants of the base stats
<root>/formula.toml              the damage pipeline's constants and switches (optional)
<root>/bcards.toml               the BCard templates: the text keys and value format of each sub-type
<root>/texts/<lang>/<table>.txt  the texts of a language: `<number>\t<text>` lines, UTF-8
<root>/spawns/<map>.toml         the placements of map <map>: [[monster]], [[npc]] (format 3)
<root>/drops/monsters/<nn>.toml  the drop lists of the monsters of thousands nn: [[monster]]
<root>/drops/maps.toml           the map drops: [[drop]]
<root>/progression.toml          the progression tables and constants
<root>/specialists.toml          the specialist cards' rules and tables (format 4)
<root>/companions.toml           the partners' and pets' rules and tables (format 4)
<root>/dialogs.toml              the NPC dialogs: what each one's buttons send the server (format 5)
<root>/shops/<map>.toml          the shops of map <map>'s NPC placements: [[shop]] (format 5)
<root>/recipes.toml              the recipes: [[recipe]] (format 5)
<root>/upgrades/equipment.toml   the equipment upgrade, rarity, sum, partner conversion and perfume rules (format 5)
<root>/social.toml               chat, groups, friends and blacklist, notes (format 6)
<root>/families.toml             families: founding, members, texts, FXP levels, upgrade values (format 6)
<root>/bazaar.toml               NosBazaar: medals, limits, fees, pages, throttles, categories (format 6)
```

Every game-data and server-data file is optional (a folder with items but no cards is refused only where an item names
a card; without `progression.toml` the tables are empty: `Progression::is_present`); the synthetic content holds a few
of each. *Plan (phase 4, "Kinds, files and parts"; phase 5, "Placement data").*

- Documents are TOML with unknown fields refused (plan D20). Grid files are the client's bytes (`maps.md` §1).
- A grid file is named by its client map number in decimal, without leading zeros. Only the grids that a map uses
  are read: the importer writes every grid of the client, the map documents decide which exist (ours: a cold map costs
  nothing beyond its shared grid, plan §11). The loader lists `grids/` and reads the files of the client maps the
  maps draw on; the others' bytes are never read (a badly named file is still read, to be refused).
- Any other file in `maps/`, `portals/`, `grids/`, `items/`, `cards/`, `skills/`, `monsters/`, `upgrades/`,
  `texts/`, `spawns/`, `shops/` or `drops/` (a placements or shops file not named by a map number without leading zeros, `drops/` holding
  anything but `maps.toml` and `monsters/<nn>.toml`, another extension, a badly named grid or thousands file, a subfolder, an upgrade file of another name, a
  language or table the client does not have, a folder of `texts/` named for no language even when empty) is refused,
  so a typo does not silently drop content. Names starting with `.`, at any depth, are skipped, by a folder load and
  in a change set alike. Other entries of the root (a README, `drawings/`) are not read. Files are read in name order.
  *Ours.*
- **Files of 1,000 IDs** (D57): a large kind's file is named by the thousands of its IDs in decimal with at least two
  digits (`00.toml`, `13.toml`, `100.toml`); every definition in it has an ID of that thousands. A one-item change
  re-reads one file of about 120 KB. *Plan (D57, measured: the 7,820 items as named TOML parse in 47-78 ms).*
- **Texts** are one folder per language, named by the client's language code (`cz`, `de`, `es`, `fr`, `it`, `pl`,
  `tr`, `uk`; `uk` is English), and one file per text table (`item`, `card`, `skill`, `monster`, `bcard`, `client`:
  `ids::TextTable`). *Plan (D59); the client's language archives.*
- The real content lives in `NosVibeEMU-content` (its rules 1–5); tests use `synthetic-content/` in this repository.
- A folder that cannot be read whole (an entry that cannot be read, a subfolder of `maps/`, `portals/` or `grids/`, a
  name that is not UTF-8) is refused before anything is checked, with every such entry (`reload.md` §1). *Ours.*

### The format number

`content.toml` names the format the folder is written in: `format = 6`, nothing else. A server reads one format
(`content::FORMAT`); a folder without `content.toml`, or of another format, is refused with that one problem
(`Format`), not with the list of field problems another format would cause. A `content.toml` of format 6 with another
key is a syntax problem. *Plan (phase 3, "The content repository"; D52).*

| Format | Since | What it added |
|---|---|---|
| 1 | phase 3 | `content.toml`, `world.toml`, `maps/`, `portals/`, `grids/` |
| 2 | phase 4 (D73) | `items/`, `cards/`, `skills/`, `monsters/`, `upgrades/`, `texts/`, `classes.toml`, `bcards.toml` |
| 3 | phase 5 (D80) | `spawns/`, `drops/`, `progression.toml`; the optional `formula.toml` (a missing file takes the defaults, so it needs no format of its own) |
| 4 | phase 6 (D125) | `specialists.toml`, `companions.toml`; item `specialist.xp_table` and `specialist.fairy_elements`, skill `specialist_level`, card `kept_on_specialist_change` (each optional with a default, but a format-3 folder lacks the two files and the importer's values) |
| 5 | phase 7 (D150) | `dialogs.toml`, `shops/`, `recipes.toml`, `upgrades/equipment.toml`; `world.toml` `[economy]` (required); the cost and rate tables of `shells.toml`, `runes.toml`, `cellons.toml`, `tattoos.toml` and `specialists.toml`, each shell option's `upgrade_bonus` (all optional, but a format-4 folder lacks `[economy]`) |
| 6 | phase 8 (D168) | `social.toml`, `families.toml`, `bazaar.toml` (optional: absent, the official values); `progression.toml` `[groups]` (required when the file exists); `world.toml` `[[chat_links]]` and an item's `family_upgrade` (optional; but a format-5 `progression.toml` lacks `[groups]`) |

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
| `[[start.items]]` | list | none | what new characters get, per class: `{ class, item, amount = 1, worn = false }`; a worn one is put in its slot, the others in their pocket | reference server: its starting inventory (adventurer: items 1, 12, 8 worn, 10 × 2024 and 2081; martial artist: 5826, 5832), D77 |
| `[start.skills]` | per class, a list of skill numbers | none | the skills new characters know (`adventurer = [200, 201, 209]`); each must be a skill of the content | reference server: its starting skills (adventurer 200, 201, 209; martial artist 1525 to 1528 and 54); task 5.6 |
| `[[respawn]]` | list | none | the save points of the dead: `{ maps = [<map>, …], map, x, y, radius = 0, ask = true, percent = 0 }`: the dead of the listed maps revive on (`x`, `y`) of `map` within `radius`; `ask` offers the revival dialog first (else the forced revival comes when the dialog would have), `percent` of the HP and MP maxima (0: 1 of each). A map listed twice, a cell not walkable or a percent above 100 is refused; a map listed nowhere revives its dead at the start point with the dialog and 1 HP and MP | reference server: the respawn of the base maps (its NosVille revives without a dialog, with half); [`../combat/death.md`](../combat/death.md) §3 |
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
| `economy.npc_reach` | u8 | 5 | cells on each axis between a player and an NPC whose dialog, shop or window they use (format 5) | reference server: its NPC distance check |
| `economy.max_gold` | u64 | 1,000,000,000 | the most gold a character holds; a sale or a reward past it is refused; at most `i64::MAX` (the gold log's balance: `OutOfRange`) | reference server: its gold limit; council P7A N12 |
| `economy.sell_divisor` | u32 | 20 | an item sells to an NPC for its price / this (rounded down); above 0 (`Zero`) | reference server: its sell handler |
| `economy.durable_retry_ms` | u32 | 10,000 | after a durable save fails, it is sent again this often (D141); 1 to 3,600,000 (`OutOfRange`) | ours; council P7A N12 |
| `economy.tax` | list | see below | the shop price by dignity: `[{ dignity, percent }]`; the lowest row whose `dignity` is at or above the character's sets the percent (`Economy::tax_percent`), none 100 %; each percent above 0 (`Zero`) | reference server: its dignity tax (−200: 110 %, −400: 120 %, −600 and −800: 150 %) |
| `[[chat_links]]` | list | none | map chat said on a map also heard on another, in a colour (format 6, D160): `{ from, to, color }`, one way (the way back is its own row); `WorldSettings::chat_links(map)`. Both maps exist (`UnknownMap`), not the same (`LinkedToItself`), each pair once (`DuplicateName`). The content repository writes NosVille 1 → 228 in colour 30 and 228 → 1 in 31; the synthetic town and its twin the same | the chat references: their map chat handler hard-codes these two maps and colours (the plan: data, not code) |
| `[[full_potion]]` | list | none | the potions that fill a pool to its maximum: `{ item, hp = false, mp = false }`, besides any `heal` of the item. Each a potion of the content (`Unknown`, `NotForKind`), once (`Duplicate`), filling at least one pool (`Missing`). The content repository lists the reference's: 1242 (HP), 1243 (MP), 1244 and 9129 (both) | reference server: its potion handler (the full potions by number); council P7A N8 (the client's item data has no field for it) |

`[[start.items]]` is the one optional key (a content without it starts characters empty). Each item must exist
(`Unknown`), its amount be 1 to the item's stack, 1 for a wearable (`Zero`, `Stack`), a worn one have a slot that no
other starting item of its class is worn in (`NotWorn`), and the carried ones of a class fit their pockets, one slot
each, 48 a pocket (`TooMany`; council P4B, Y10): every class's starting items can then be placed. Which pocket slot each item takes, and how they become item rows, is task
4.4's (D77). *Source:* reference server, its starting inventory files (the slots it names are its own: ours follow
the inventory's rules).

The walk keys describe the reference server's check (its numbers in integer form); task 2.7 owns the check itself.

### `[[map]]` (`maps/*.toml`)

| Key | Type | Required | Meaning |
|---|---|---|---|
| `id` | u16 | yes | the map's number (`MapId`) |
| `client_map` | u16 | no (the map's `id`) | the client map it is drawn as: its grid file, and the map `at` sends |
| `name_id` | u32 | yes | the text ID of its name (`c_map`) |
| `music` | u32 | yes | its music (`at`) |
| `flags` | list | no (none) | `"base"`: a permanent map; positions are saved only on one. `"faction"`: a map of the two factions (Act 4): a player's `in` shows its faction there (`docs/spec/families/families.md` §8) |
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

### Game data: what every kind shares (format 2)

The kinds of the client's data (items, cards, skills, monsters) are written as the importer of task 4.3 maps the
client's rows (`import.md`), in named fields; a field whose value is the default is left out. *Plan (D57).*

- **Named fields only**; an unknown field is refused (`Syntax`), as for maps (D20). Names of enums are `snake_case`
  (`pocket = "equipment"`, `flags = ["cannot_sell"]`).
- **`unknown.<row> = [..]`**: a client position whose meaning no source settles is kept by its row name, never read
  (§7 lists them). *Plan (D57).*
- **Texts are keys**: `name = 3` is the line `3` of `texts/<lang>/<table>.txt` of the kind's table (`zts3e` in the
  client). *Plan (D59).*
- **Effects** (`effects`, a card's `side_effects`, a monster's `basic_effects`, `card_effects`, `mode_effects`):

  | Key | Type | Default | Meaning |
  |---|---|---|---|
  | `bcard` | string | required | `"<type>.<sub-type>"`, the sub-type 1-based, decimal without leading zeros; in the client's table (types 1–132; sub-types 1–5, 6 for type 85, 1 for type 132: `effects::BCardId`) |
  | `first` | i32 | 0 | the stored value divided by 4, with the client's sign: a negative value selects the sub-type's negative meaning and text (the server id `x2`) |
  | `second` | i32 | 0 | the second stored value divided by 4 |
  | `scale` | string | `flat` | the first value's remainder: `flat`, `level`, `level_div` |
  | `second_scale` | string | `flat` | the second value's remainder, the same way: the client scales the two apart |
  | `cast` | u8 | 0 | the slot's cast type (0 self, 1 on attack, 2 on defence, 3 all around, 4 target and self, 5 one use); not on cards |
  | `interval` | u16 | 0 | cards only: the slot's interval as stored (the effect repeats while the card runs) |
  | `chance` | i32 | 0 | cards only: the slot's chance as stored |
  | `slot` | u8 | required | monsters only: the slot in its row, from 1 (`basic_effects` 1–10, odd on attack, even when attacked; `card_effects` 1–4; `mode_effects` 1–5) |

  *Sources:* the client stores a BCard as a type, a 0-based sub-type and two values times 4 whose remainder is the
  scaling (the owner's BCard catalogue §0; reference server: its item, card, skill and monster readers); 4.1's report
  for the second scale. Each slot is decoded when its file is read, in its container (`Worn` with the side of the
  item's slot for a worn item, `Consumable` for any other item, `Card`, `Skill` or `SkillUpgrade`, `Monster*`, `Rune`:
  [`../combat/effects.md`](../combat/effects.md) §3), never per hit (D58).

### `[[item]]` (`items/<nn>.toml`)

| Key | Type | Default | Meaning |
|---|---|---|---|
| `id` | u32 | required | the item's number (`ItemVnum`), in the file's thousands |
| `name`, `description` | u32 | required, none | keys of the `item` text table |
| `icon` | u32 | 0 | the client's icon |
| `price` | u64 | 0 | in gold (in reputation with the flag `price_in_reputation`) |
| `pocket` | string | required | `equipment`, `main`, `etc`, `miniland`, `specialist`, `costume` (`ids::Pocket`) |
| `kind` | string | required | `ids::ItemKind`: `weapon`, `armor`, `fashion`, `jewelry`, `specialist`, `box`, `shell`, `main`, `upgrade`, `production`, `map`, `special`, `potion`, `event`, `title`, `quest1`, `sell`, `food`, `snack`, `fish`, `magical`, `material`, `pet_partner_item`, `ammo`, `quest2`, `house`, `terrace`, `minigame`, `garden`, `miniland_theme` |
| `sub_kind` | u8 | 0 | the client's sub-type within the kind (`INDEX`): what a box, a specialist or a shell is |
| `slot` | string | none | `ids::EquipSlot`; required for a wearable kind, refused for the others |
| `classes` | list | none | the classes that may wear it |
| `sex` | string | any | `male` or `female` |
| `level`, `job_level`, `reputation_level` | u8 | 0 | what wearing it needs; `heroic = true` makes `level` a hero level |
| `stack` | u16 | 1 in the equipment, specialist and costume pockets, else 9999 | how many one slot holds |
| `flags` | list | none | `cannot_sell`, `cannot_drop`, `cannot_trade`, `miniland_actionable`, `warehouse`, `warn_on_use`, `time_space_reward_box`, `show_description_on_hover`, `follow_mouse_on_use`, `bound_when_equipped`, `colorable`, `price_in_reputation`, `limited`, `play_sound_on_pickup` |
| `attack`, `damage`, `hit_rate`, `crit` | | none | weapons only: `melee`/`ranged`/`magic`, `[least, most]`, u16, `{ chance, damage }` (percent, i16: a monster's crit values are signed) |
| `upgrade` | u8 | 0 | the upgrade it comes with |
| `defence` | table | none | `{ melee, ranged, magic, dodge }` |
| `resistances` | table | none | `{ fire, water, light, dark }`, percent, signed (i16) |
| `element` | table | none | `{ element, rate, max_rate }` (fairies, partner specialists) |
| `cellons` | table | none | `{ slots, level }` (jewels) |
| `specialist` | table | none | required for a specialist card, refused otherwise: `{ partner, morph, points, speed, element, element_rate, partner_class, xp_table, fairy_elements }`. `element` is a partner card's from the client, a player card's written by the importer (its highest resistance or the reference server's forced element, [`import.md`](import.md) §4). `xp_table` (format 4): `normal` (default), `fun` or `side_job`, the table of `specialists.toml` `[experience]` the card's levels follow. `fairy_elements` (format 4): the fairy elements a player card may be worn with besides none, default empty = its own element only (neutral cards take any): `Specialist::accepts_fairy` (D113) |
| `shell` | table | none | shells only: `{ kind = half/full/special/pvp/perfect, armor, min_level, max_level }` |
| `heal` | table | none | `{ hp, mp }` |
| `usage` | table | none | `{ effect, value }`: the client's use effect code |
| `duration`, `uses` | u32 | none | seconds it lasts once made; uses (amulets) |
| `morph`, `color` | i32, u8 | 0 | the look it gives (-1, the client's none, on most items); its colour |
| `miniland` | table | none | `{ points, width, height }` of a miniland object (sizes 1 when absent) |
| `family_upgrade` | table | none | format 6: a family upgrade Salim sells, `{ min_family_level, requires, kind, level }`: the family level the head buys it from, the upgrade bought before it (none at level 1, else the same kind one level below), `kind` (`attack_defence`, `food`, `teleport`, `potion`, `warehouse`, `members`: `FamilyUpgradeKind`) and its level from 1. `importer game-data` writes it for the client's items 9679–9697 from their `DATA` ([`import.md`](import.md) §19); what each level gives is `families.toml`'s |
| `effects` | list | none | at most 5 slots |

*Source:* the client's `Item.dat` rows as the reference server's item reader names them (item definition, item type,
equipment slot, flags and shell type enums); `ItemKind` and `EquipSlot` codes in `ids` with their sources. The
pocket's stack defaults are ours (the client has no stack row; the reference server's 999 is a server setting, and
9999 is the official client's limit in the inventory window): §7, question 6.

Parts (D58): `ItemStats` is what the sheet and the equip rules read (kind, sub-kind, slot, classes, sex, levels,
weapon and defence values, crit, upgrade, resistances, element, cellons, specialist, shell, effects); `ItemAttributes`
the rest (texts, icon, price, pocket, stack, heal, use, duration, uses, flags, look, miniland, family upgrade, unknown rows), read at
use by the inventory and the commands. A change of only the price, the stack or the duration is an `ItemAttributes`
change: no sheet is recomputed.

### `[[card]]` (`cards/<nn>.toml`)

| Key | Type | Default | Meaning |
|---|---|---|---|
| `id` | u16 | required | `CardId` |
| `name`, `description` | u32 | required, none | keys of the `card` table |
| `level`, `group` | u8, i32 | 0 | the card's level and its group (cards of a group replace each other; the client writes -1 for none) |
| `icon`, `visual_effect` | u32, i32 | 0 | |
| `duration` | i32 | 0 | as the client stores it (§7, question 7; the client writes -1 on some cards) |
| `disposition` | string | `good` | `good`, `bad`, `neutral` for its holder |
| `category` | string | `none` | `none`, `magic`, `disease`, `poison` |
| `element` | string | none | |
| `partner_level` | u8 | 0 | |
| `constant` | bool | false | runs without a duration |
| `on_expiry` | table | none | `{ card, chance }`: the card that may follow it |
| `effects`, `side_effects` | list | none | at most 3 and 2 slots |
| `side_effects_delay` | u32 | 0 | when the side effects start |
| `saved` | bool | false | server data (task 5.7): survives a logout with its time left, and a death (`../combat/buffs.md` §5) |
| `kept_on_death` | bool | false | server data (task 5.7): survives its holder's death; every `saved` card does too |
| `kept_on_specialist_change` | bool | false | server data (format 4, D114): survives transforming and turning back |

*Source:* the client's `Card.dat` as the reference server's card reader names it; `saved`, `kept_on_death` and
`kept_on_specialist_change` are the reference server's buff flags ("keep on logout", "not removed on death", "not
removed on specialist change" and its "big" buffs), which the client does not hold ([`import.md`](import.md) §5).

### `[[skill]]` (`skills/<nn>.toml`)

| Key | Type | Default | Meaning |
|---|---|---|---|
| `id` | u16 | required | `SkillVnum` |
| `name` | u32 | required | key of the `skill` table; `description` is a list of keys |
| `kind` | string | `passive` | `passive`, `player`, `upgrade`, `action_or_emote`, `monster`, `partner` |
| `cast_id`, `class` | u16, u8 | 0 | the client's cast number and class |
| `attack` | string | `melee` | `melee`, `ranged`, `magic`, `other`, `charge`, `dash` (the client's attack type) |
| `element` | string | `neutral` | its element |
| `target` | string | `target` | `target`, `user`, `self_or_target`, `non_target` |
| `hit` | string | `target_only` | `target_only`, `enemies_in_area`, `allies_in_area`, `special_area`, `player_and_mates`, `special_zone` |
| `affects` | string | `enemies` | `enemies`, `debuff_for_enemies`, `buff_for_allies`, `none` |
| `range`, `area` | u8, u16 | 0 | cells (the client's area reaches 9999) |
| `cast_time`, `cooldown` | u16 | 0 | as the client stores them (tenths of a second) |
| `mp_cost`, `cp_cost`, `price`, `level` | | 0 | |
| `class_levels` | table | none | the level each class needs |
| `secondary_weapon` | bool | false | used with the secondary weapon |
| `upgrade_of` | u16 | none | required for `kind = "upgrade"`, refused otherwise: the skill it upgrades |
| `upgrade_type`, `passive_bonus`, `dash_speed` | | 0 | a player specialist skill's `upgrade_type` is its card's item `morph` (task 6.3: card 900, item morph 1, skills 800–810), a partner skill's its partner card's `specialist.morph` |
| `specialist_level` | u8 | 0 | format 4, server data (D111): the card level a player specialist skill opens at, written once by the importer ([`import.md`](import.md) §6) |
| `special_cost` | u32 | 0 | its cost in gold beyond `price` |
| `icon`, `cast_effect`, `cast_animation`, `hit_effect`, `hit_animation` | i32 | 0 | its icon; the effect and animation shown when it is cast and when it hits (-1, the client's none, on some) |
| `combos` | list | none | at most 5: `{ hit, animation, effect }` |
| `cells` | list | none | area cells `{ x, y, flag }` |
| `effects` | list | none | at most 5 slots; decoded as `Skill`, or `SkillUpgrade` for an upgrade |

*Source:* the client's `Skill.dat` as the reference server's skill reader names it. Tattoos are skills (D57).

### `[[monster]]` (`monsters/<nn>.toml`)

| Key | Type | Default | Meaning |
|---|---|---|---|
| `id` | u32 | required | `MonsterVnum` (monsters, NPCs and mates are one kind, as in the client: D75) |
| `name` | u32 | required | key of the `monster` table |
| `level`, `race` | u8, `{ race, sub }` | 0 | |
| `element`, `resistances` | table | none | as items |
| `hp`, `mp` | i32 | 0 | added to what its level and race give |
| `xp`, `job_xp` | i32 | 0 | added to what its level gives; signed, as the client stores them |
| `speed` | u8 | 0 | |
| `attack` | table | zeros | `{ kind, level, upgrade, damage, hit_rate, crit, range, cooldown }` (added values: `damage` is what is added to the least and to the most damage, not a range, so its first may be the larger) |
| `defence` | table | zeros | `{ level, upgrade, added = { melee, ranged, magic, dodge } }` (`added` signed) |
| `skills` | list | none | at most 5: `{ skill, chance }` |
| `basic_effects`, `card_effects`, `mode_effects` | list | none | slots with their `slot` number |
| `ai` | table | none | named integers of the AI rows (notice range, hostility, ...): Phase 5 reads them |

*Source:* the client's `monster.dat` as the reference server's monster reader names it. Its drop slots (`ITEM`) are the
monster's drop list in `drops/monsters/` (below).

### `spawns/<map>.toml` (format 3)

The fixed points where monsters and NPCs stand on one map, the file named by the map's number (D80: one file per map,
so a one-map edit reads one file). `[[monster]]` and `[[npc]]`:

| Key | Type | Default | Meaning |
|---|---|---|---|
| `id` | u32 | required | the placement's number (`ids::SpawnId`): unique per kind (monster, NPC) across every file; the diff keys on it |
| `vnum` | u32 | required | the monster or NPC (`monsters/`) |
| `x`, `y` | u16 | required | its cell: inside the map's grid, walkable |
| `dir` | u8 | monster 2, NPC 0 | the direction it faces, 0–7 |
| `moves` | bool | monster true, NPC false | whether it walks around its spawn |
| `respawn` | u32 | the monster's `ai.respawn_time` | monsters only: its own respawn time, in tenths of a second (as `monster.dat` holds it) |
| `dialog`, `effect`, `effect_delay` | u32 | none | NPCs only: `dialog` is sent in the NPC's `in 2` ([`../monsters/entities.md`](../monsters/entities.md) §6); dialogs and effects themselves are Phase 9's |

Shop data stays out (Phase 6 converts it). *Source:* plan D80; the defaults are the reference data's (its placement
objects: a monster faces 2 and moves, an NPC faces 0 and stands); converted once by `importer reference-data`
([`import.md`](import.md) §15).

### `drops/` (format 3)

Each file writes its chance unit at its top: `chance_in = <n>`; a chance is `chance` in `chance_in` (1 to `chance_in`).

- `drops/monsters/<nn>.toml`: one `[[monster]]` per monster with drops, by its vnum in files of 1,000 (as the large
  kinds): `id` (the vnum), `drops = [{ item, chance, amount }]` (`amount` default 1, at least 1), in the order written.
  The client's own lists (owner, 2026-12-06, plan question 2): `importer game-data` writes `monster.dat`'s `ITEM` row,
  chance in 100,000 ([`import.md`](import.md) §7).
- `drops/maps.toml`: `[[drop]]` with `id` (unique in the file; the diff keys on it), `item`, `chance`, `amount`
  (default 1) and `maps` (at least one, each once): what any monster killed on one of those maps may drop. The reference
  data's map drops, chance in 10,000 (owner, 2026-12-06).

How they are rolled (each on its own, rates, the level penalty, gold) is the rewards system's (task 5.8) with
`progression.toml`'s values. *Source:* plan D80, D100; the units are the reference server's kill handler's (it rolls a
monster's drops out of 100,000 and a map's out of 10,000).

### `progression.toml` (format 3)

One document of tables (D99, D100, D98, D85), every section required when the file exists but `[rates]`:

| Section | Keys | Meaning |
|---|---|---|
| `[experience]` | `max_level`, `max_job_level`, `max_adventurer_job_level`, `max_hero_level` | the highest levels |
| | `level`, `job`, `adventurer_job`, `hero` | the experience a character of level `n` needs for `n + 1`, from level 1 (`Progression::level_xp`, `job_xp`, `hero_xp`; none at the highest level); each table at least its highest level − 1 values, all above 0 |
| | `refill_tenths_up_to_level` | up to this level HP and MP refill each tenth of the bar |
| | `penalty = { free, steps, beyond, job_free_from_monster_level, not_owner_divisor }` | experience in percent by how many levels the player is above the monster: 100 up to `free`, then `steps` (falling), then `beyond`; job experience has none from a monster level on; a killer who is not the owner gets it divided (`Progression::penalty_percent`) |
| | `low_level`, `low_job` = `[{ up_to_level, times }]` (optional, task 5.8) | a low-level character's experience and job experience multiplied by the band holding its level (rising, `times` at least 1; 1 above the last band): `Progression::low_level_times`, `low_job_times`. The reference server: experience ×3 up to level 5, ×2 up to 18; job experience ×3 up to level 12, ×2 up to 20 |
| `[gold]` | `item` (optional, default 1046), `min_per_level`, `max_per_level`, `chance_percent`, `base_maps_only`, `no_gold_races` | a kill's gold, `rand(min × level, max × level)` of the monster's level, lying on the ground as the client's gold item `item` (reference server: item 1046) |
| `[drops]` | `penalty_level_gap`, `penalty_below_monster_level`, `penalty_percent` | a player more than the gap above a monster below the level gets each chance × the percent, and no gold |
| `[rates]` | `xp`, `job_xp`, `hero_xp`, `drop`, `gold` | multipliers, each 1 by default (the official game) |
| `[regeneration]` | `interval_ms`, `sitting_interval_ms`, `after_damage_ms`, `after_skill_ms` | timings |
| | `standing = [{ up_to_level, percent }]` | the share of the sitting regeneration a standing player gets, by level band (rising; the last reaches every level above) |
| | `[[regeneration.class]]` `class`, `hp`, `mp` | each class's regeneration sitting; every class once |
| `[revive]` | `dialog_delay_ms`, `forced_delay_ms`, `free_up_to_level`, `item`, `item_amount`, `paid_percent` | the revive choices (owner question 1) |
| `[ground]` | `lifetime_ms`, `owner_ms`, `per_instance` | items on the ground |
| `[groups]` (format 6) | `denominator`, `outside_owner_divisor`, `share = [{ members, level, job }]` | how a group's members on the killer's map instance share a kill (D161): a member gets `memberLevel × n / ΣLevels` of it, times `level / denominator` (`job / denominator` for job experience) of the row of `n` members; divided by the divisor when the monster's first damager is outside the group (`Progression::group_share`). Denominator and divisor above 0, a row at least, member counts rising from 2, each share 1 to the denominator. The content repository and the synthetic one: 120, 3, two members 69 and 75, three 52 and 60. *Source:* the reference servers' experience generation (the one reference that keeps the official formula; two disable it: research 1 §2.6) |
| `[ai]` | `idle_think_ms`, `chase_think_ms`, `reposition_ms`, `wander_radius`, `attention_ms`, `chase_speed_percent`, `step_batch_percent`, `return_blocked_steps` | the monsters' timings and distances (task 5.3 reads them) |

The meaning of each value is the system's that reads it (rewards 5.8, combat 5.6, monsters 5.3); this kind holds and
bounds them. *Source:* the content repository's file was written once by hand from the reference server's code and
configuration ([`import.md`](import.md) §16); the synthetic one holds invented values.

### `specialists.toml` (format 4)

One document (D109–D114, D125), every section required when the file exists but `[[wings]]`. `Specialists` and its
accessors; without the file every table is empty (`Specialists::is_present`).

| Section | Keys | Meaning |
|---|---|---|
| `[transform]` | `bar_ms`, `cooldown_ms`, `after_skill_ms`, `turn_back_after_skill_ms` | the bar before transforming (`sl 1` earlier is refused); the wait after turning back (owner question 3: 10 s; the official game waits 30 s); transforming refused this soon after a skill; turning back refused this soon after a skill |
| `[points]` | `max_normal`, `max_additional` | the character's two pools; the daily refill sets the normal pool to `max_normal` (D109) |
| | `drain_interval_ms`, `drain_window_ms`, `show_interval_ms` | while transformed and a skill was used within the window, the card's `specialist.points` are taken every interval (normal pool first, then additional: owner question 4); `sp` every `show_interval_ms` |
| | `no_drain_cards` | buff cards whose holder does not drain (`Specialists::stops_drain`) |
| `[free_points]` | `from_level`, `per_level`, `by_upgrade` | a card's points to spend: `max(0, level − from_level) × per_level + by_upgrade[upgrade]` (`Specialists::free_points`); `by_upgrade` from +0, 16 to 21 values, never falling |
| | `level_cap = [{ up_to_upgrade, level }]` | the highest effective level of a kind by upgrade band (rising; the last reaches every upgrade above): `Specialists::level_cap` |
| `[costs]` | `attack`, `defence`, `element`, `hp_mp` = `[{ up_to, from, base, step }]` | the level the points spent on a kind buy: the first row with `points ≤ up_to` gives `base + (points − from) / step` (rounded down); past the last row, the last row at its `up_to` (`Specialists::level_of`). `from` and `base` are written (default 0): the reference tables do not always start a row where the previous ended (question 20) |
| `[effects]` | `attack`, `defence`, `element`, `hp_mp`, the same rows | what an effective level gives as a value, `base + (level − from) × step`: attack the flat damage, defence the flat defence (all three), element the element rate, HP and MP the percent added to maximum HP and MP (`Specialists::effect_of`) |
| `[bonuses]` | `attack`, `defence`, `element`, `hp_mp` = `[{ level, damage, hit_rate, crit_chance, crit_damage, dodge, defence, magic_defence, crit_dodge, resistances, element_rate, hp, mp }]` | what a kind gives from a level on; every row at or below the effective level adds up (levels rising; absent values 0). `damage` least and most, `dodge` melee and ranged, `defence` all three, `resistances` all four |
| `[experience]` | `max_level`, `normal`, `fun`, `side_job` | the card's highest level and the experience a card of level `n` needs for `n + 1` by its item's `xp_table` (`Specialists::level_xp`; at least `max_level − 1` values above 0) |
| | `low_level = [{ up_to_level, times }]` | a low-level card's multiplier of the experience it gains (1 above the bands) |
| | `character_job_from_level`, `character_job_percent` | while transformed, the character keeps this percent of its job experience from this card level on, none below (D112, `Assumed`) |
| `[[wings]]` | `design`, `cards` | the buff cards a wings design gives while transformed (D114; designs above 0, each once): `Specialists::wings` |

**Format 5** adds the card tables of D138, D139 and D150 (`CardUpgrades`, `Specialists::cards`), each optional; rates in
parts of 10,000. The point caps above +15 and the rows above level 100 are rows of `[free_points]`, `[costs]` and
`[effects]`, as before.

| Section | Keys | Meaning | Source |
|---|---|---|---|
| `[[card_group]]` | `name`, `cards` | a named set of cards (items) the souls and stones apply to; names unique | the reference data's `sp_vnums` lists, one group per distinct list (`souls_<n>`, `stones_<n>`) |
| `[[upgrade]]` | `upgrade`, `level`, `success`, `destroy`, `gold`, `materials`, `souls = [{ group?, item, amount }]`, `scrolls` | an attempt on a card at `upgrade` (+0 to +19): the card level it needs, its rates (the rest fails), what it spends (`materials` every card; `souls` the cards of `group`, or every card without one: kept when protected), the scrolls that protect it, tried in order (the limited copy first) | `sp_upgrade_configuration.yaml`; the feathers (2282) and full moons (1030), the limited scrolls (9463, 9464) from its code |
| `[[free_scroll]]` | `kind`, `item`, `cards` | the scroll of `up_gr <kind>` that upgrades only these cards for free | its code: 35 → 5107 (card 907), 38 → 5207 (900), 42 → 5519 (4099) |
| `revival` | items | the items that bring a destroyed card back (the card intact, the daily points full) | reference code (the soul revival stones 1365 and 9039: council P7B U11) |
| `[sigil]` | `item`, `below` | the item that upgrades a card below `below` as a protected free attempt (0: none) | its code (item effect 10,000 below +15); the client has no such item: none written (question 23) |
| `[[perfection]]` | `from`, `to`, `gold`, `stones`, `success`, `points = [least, most]` | an attempt on a card with `from` to `to` perfections | `sp_perfection_configuration.yaml` (its percents × 100) |
| `[perfection_weights]` | `attack`, `defence`, `element`, `hp_mp`, `fire`, `water`, `light`, `dark` | how often each value is drawn (D139) | same (`stat_probability_configuration`) |
| `[perfection_effects]` | `attack`, `defence`, `element`, `hp_mp`, `resistance` | what one point of a perfection value gives on the transformed sheet: damage, defences, element rate, HP and MP, each resistance (D139); required when `[[perfection]]` has rows | hand-written from its code: 10, 10, 1, 100, 1 (`docs/spec/upgrades/specialists.md` §5) |
| `[[stones]]` | `group`, `item` | the stone a group's cards spend on perfection | same (`sp_stones_links`) |
| `[[upgrade_buff]]` | `upgrade`, `card` | the buff of a card at +18 to +20 while transformed | `sp_upgrade_buff_configuration.yaml` (cards 4516–4518: not in the client, none written) |
| `[blessing]` | `upgrade`, `gem = [{ item, element }]`, `card = [{ element, card, breath }]` | the gems that set a +20 card's element (1–4) and the blessing card of each element (0: no gem); `breath` (optional): the buff the blessing's dragon hit gives its holder | its code: gems 9288–9291 (fire, water, light, shadow), cards 942 (none) and 943–946; the breaths 947–950 of its hit handler (fire, ice, moon, light: council P7B U9) |
| `[[wings_item]]`, `[[wings_look]]` | `item`, `designs = [first, last]`, `needs = [first, last]` (optional); `design`, `look` | items that set a card's wings look, drawn among their designs, only on a card showing a design of `needs` when given (the colour changers); the look item of each design (also the wings item `slinfo` names) | its code: 9591 (1–20), 9781 (21–26, needs 21–27), 13247 (30–35, needs 30–36), the looks of designs 1–28 and 30–36 (the reference draws one past its last: not copied; its colour changers' check of the shown design, hand-written as `needs`) |

### `companions.toml` (format 4)

One document (D116–D124, D125), every section required when the file exists but the lists of rows. Fractions
(`Decimal`) are written as numbers with at most four decimal places (`1.045`) and kept as ten-thousandths, so the
tables compare exactly; problems name them in ten-thousandths.

| Section | Keys | Meaning |
|---|---|---|
| `[limits]` | `max_level`, `max_loyalty`, `level_up_loyalty`, `order_distance` | the highest companion level (never above the owner's); loyalty's most (a new companion has it) and what a level up adds; an order (`ptctl`) may send a companion at most `order_distance` cells |
| `[[stats]]` | `race`, `hp = { a, b, c, fixed }`, `mp = { d, a, g, z, fixed }`, `attack = { melee, ranged, magic }` (each `[a, b]`), `hit_rate = { melee, ranged }`, `dodge = [a, b]`, `defence_base`, `defence_growth` (`{ melee, ranged, magic }`, decimals) | the per-race values of the companion stats formulas ([`../companions/stats.md`](../companions/stats.md), task 6.5); a race without a row has every value 0; `fixed` replaces a curve (the objects' race) |
| `[experience]` | `level`, `pet_factor`, `partner_factor` | the base table (level `n` to `n + 1`, from 1; at least `max_level − 1` values); a pet's table is `level × pet_factor`, a partner's `level × partner_factor`, rounded down (`Companions::level_xp`) |
| | `owner = { pet_alive, pet_dead, partner_alive, partner_dead, both_alive, pet_alive_partner_dead, pet_dead_partner_alive, both_dead }` | the owner's experience multiplier by its team's state (`Companions::owner_multiplier`; 1 with no team) |
| | `share = { partner, partner_with_pet, pet, pet_with_partner }` | a living team member's share of the monster's experience, by whether the other kind's member lives (`Companions::share`) |
| `[revival]` | `pet_savers`, `partner_savers`, `saver_amount`, `instant_delay_ms`, `instant_percent` | instant revival with auto-revive on: the first saver of the list held, `saver_amount` of it, back after the delay with the percent of HP and MP |
| | `delayed_saver`, `delayed_saver_amount`, `delayed_delay_ms`, `delayed_percent` | without an instant saver |
| | `kennel_hp` | otherwise the companion goes to the kennel with this HP |
| `[regeneration]` | `interval_ms`, `sitting_interval_ms`, `after_damage_ms`, `after_skill_ms`, `standing`, `sitting` | timings; HP and MP per regeneration (out of combat standing, resting) |
| `[partner_gear]` | `weapons`, `armours`, `heroic_level` | the partner weapons and armours (gloves and boots: any); a heroic item needs a partner of `heroic_level` |
| `[partner_cards]` | `bar_ms`, `cooldown_ms`, `learn_bar_ms`, `learn_level`, `max_agility` | the partner's transformation bar and cooldown, the learning bar, the level learning needs and the agility it needs |
| | `agility = [{ within, gain }]` | a kill adds `gain` while the owner's level is below the monster's + `within` (first row that holds; `within` rising): `Companions::agility_gain` |
| | `ranks = [{ rank, chance, scale }]` | the seven ranks (1 F to 7 S, each once): the roll's weight and the scale of the skill's effect values (`scale` at most 10) |
| | `ranked_buffs_from` | a partner skill's buff card from this number on is ranked: the card + rank − 1 |
| `[[partner_card]]` | `morph`, `buff`, `attack_effect` | by the partner card's look (its item `morph`, not `specialist.morph`): the owner's buff while transformed (the card + the average rank over three skills, at least 1, − 1: `Companions::partner_owner_buff`), the transformed basic attack's effect |
| `[[pet_buffs]]` | `pet`, `cards` | a pet's monster and the buffs its owner holds while it is in the team (`Companions::pet_buffs`) |

Shares, multipliers and factors are 0 to 2. *Source:* both files of the content repository were converted once from
the reference server's code and data ([`import.md`](import.md) §17); the synthetic ones hold invented values. The
systems that read each value (specialists 6.2, sheet 6.3, companions 6.4–6.6) say what it means to the game.

### `upgrades/shells.toml`

```toml
[[option]]                # one per shell option the content uses
id = 1                    # the client's option code (`ShellOptionId`): 1–50 weapon, 51–96 armour
text = 1                  # its text (`client` table)
ranges = { c = [80, 100], b = [120, 150] }   # by grade: c, b, a, s, pvp; a grade left out has no range

[[category]]              # a named set of options of one grade, with optional weights (all 1 when absent)
name = "c_weapon"
grade = "c"
options = [1, 9]
weights = [3, 1]

[[draw]]                  # per shell kind, side and rarity: the category of each line, in order
shell = "full"
armor = false
rarity = 3
lines = ["c_weapon", "b_weapon", "b_pvp_weapon"]
chances = [100, 100, 50]  # per line, in percent; all 100 when absent (a line below 100 may be left out)
```

The option's meaning and side come from its code (`effects::ShellOption`), not from a field: a name could disagree with
it. *Source:* server-side data (D69): the reference server's shell option ranges (`c_range_values`, ...) and draw
configuration, converted once by the importer (`import.md` §10); the codes from the client's option texts.

- **Ranges are for a level-100 shell.** A line of a shell of level `L` draws `floor(uniform(least × L, most × L) / 100)`,
  at least 1 (reference server: the shell generation algorithm; its option configuration says the values are those of
  a level-100 shell). Settles §7 question 9 for the reference data; the official scaling is not known.
- **Chances.** A line with a chance below 100 is drawn only that often (the reference server's `is_random` lines are
  drawn one time in two: 50); a line whose category has no option left (each option once per shell) is left out.
- A chance outside 1–100, or a `chances` list of another length than `lines`, is refused (`Chance`, `Weights`).

### `upgrades/runes.toml`

```toml
weapon = { lines = 5, powers = 2 }   # the most plain lines and rune powers a weapon holds
armor = { lines = 3, powers = 2 }    # and an armour

[[rune]]                  # a carved rune line (`RuneId`)
id = 1
armor = false             # an armour rune, else a weapon rune
bcard = "3.1"
first = [20, 40, 80, 150, 200, 250]  # the value at each tier, from tier 1; `second`, `scale`, `second_scale`, `cast` as effects
power = false             # a rune power (counted apart from plain lines)
wand = true               # only on a wand (true), never on one (false); any weapon when absent
weight = 1                # its weight in the draw; 1 when absent

[[level]]                 # a carving step: reaching this level draws one line
level = 3
power = true              # a rune power, else a plain line
```

- **Carving** (reference server: its carving handlers and rune generation): each successful carving step raises the
  item's carved level by one and draws one rune of the step's kind (plain or power), of the item's side, by weight
  (wand rules on weapons). A rune the item already has rises one tier (up to its last); a new one comes in at tier 1,
  unless the item already holds the side's most lines of that kind, when the draw is repeated among the runes it has.
  In the reference data every third step (3, 6, …, 21) draws a power, the others a plain line; weapons hold 5 plain
  lines, armours 3, both 2 powers; every rune has 6 tiers.
- A rune power's `first` is the chance of the power and `second` the card it applies (catalogue: 105.x–106.x, 116.x–117.x
  "f = chance %; s = card id"); the reference server stores the line's tier as the weapon powers' chance.

*Source:* server-side data (D69): the reference server's carving configuration (bonus and power values per tier, the
side limits, the wand exceptions; the steps from its carving handler), converted once by the importer (`import.md` §10).
A rune without values, or with `second` values of another length than `first`, is refused (`Tiers`).

### `upgrades/cellons.toml` and `upgrades/tattoos.toml`

```toml
[[option]]                # cellons.toml: a cellon option (`CellonOptionId`, its meaning from the code)
id = 4
text = 2315               # `client` table
from_level = 6            # the first cellon level that has it; 1 when absent
ranges = [[1, 7], [8, 12]]   # the range at each cellon level, from `from_level`

[[tattoo]]                # tattoos.toml: a design, keyed by its item
item = 900
cast = 40                 # the skills' cast number
skills = [700, 701]       # the skills a tattoo of this design can be
```

*Source:* server-side data (D69). Tattoo designs are keyed by their item: the client has no design number.

A tattoo is a skill held while worn, so its skill's effect slots are decoded a second time as a tattoo
(`effects::Container::Tattoo` with each slot's cast type: passive while held, a proc by cast type and side,
`docs/spec/combat/effects.md` §3.2) and kept per version (`Content::tattoo_effects`, `View::tattoo_effects`): the stat
sheet reads a worn tattoo's effects there, never the skill's per-cast `effects`. They are rebuilt when the skills or
the designs change and counted in the coverage report. *Source:* catalogue §4.2 (tattoos are a container of their
own); council P4A.

### The upgrade files' cost and rate tables (format 5)

D147–D150: each table optional, rates in parts of 10,000 (`RATE_UNIT`), the items checked against the whole candidate.

| File | Section | Keys | Meaning | Source |
|---|---|---|---|---|
| `shells.toml` | `[identify]` | `pearl`, `levels_per_pearl` | identifying spends `level / levels_per_pearl + rarity` pearls (0: refused) | reference code: its shell identification (rainbow pearl 1429) |
| | `[apply]` | `loss`, `eraser` | putting a shell on an item that has lines loses the shell at this rate; the eraser removes every line | its code (one time in two; magic eraser 1430) |
| | `[[upgrade]]` | `weight`, `fail`, `downgrade`, `gold`, `materials` | the shell upgrade, by the total weight of the item's lines before the attempt; the downgrade lowers the last raised line | the second reference server's `shell_upgrade_configuration.yaml` (`ruin`: the downgrade) |
| | `[upgrade_modes]` | `premium`, `powerful`, `divine` = `{ scroll, protects, always_succeeds, success_bonus, gold_reduction, keep_materials }` | what each scroll changes: protection from the downgrade, a sure success, `success × bonus / 10,000` moved from the failure rate, the part of the gold taken off, the rate at which a failure keeps the materials | its code (scrolls 13448, 13589, 13590); the powerful mode's rates from its configuration (300, 5000, 5000) |
| | `[upgrade_items]` | `solvent`, `purifier` | the last raised line down one; every weight back to 0 | its code (13447, 13449) |
| | `[[option]]` | `upgrade_bonus` | what one weight adds to a line: the sheet reads `value + weight × bonus` | the second server's `shell_option_type_configuration.yaml` |
| `runes.toml` | `[carving]` | `weapon`, `armor` = `{ min_level, heroic, premium_bonus, super_premium_bonus }` | which items may be carved and the scrolls' success bonus, per side | `carve_rune/carve_rune_*_upgrade_configuration.yaml` (`item_level_minimum`, `needs_hero`, `premium_scroll_chance`; no super premium key: 0) |
| | `[[step]]` | `armor`, `level`, `fail`, `ruin`, `gold`, `materials` | an attempt on an item carved to `level`; ruin marks the item ruined unless protected | same (`upgrades`) |
| | `[scrolls]` | `fortune`, `fortune_bonus`, `premium`, `premium_gold_percent`, `super_premium`, `protected_materials`, `anvil`, `hammer`, `solvent` | the scrolls of each mode (tried in order), the protected normal attempt's bonus (500), the premium's gold (50 %), the rate at which a protected failure still spends the materials (one time in two), the anvil, hammer and solvent | its code |
| `cellons.toml` | `[[cost]]` | `level`, `item`, `gold` | the cellon of each level and the gold of putting it in | `cellon_configuration.yaml` (`price`); the cellon items 1017–1026 from its code |
| | `chances`, `eraser` | | the rate of success by the lines the jewel holds (index 0: none); the cellon eraser | its code (85, 75, 65, 50, 40, 30 %; 9581) |
| `tattoos.toml` | `[learn]` | `most`, `gold`, `materials` | at most this many tattoos; learning's cost | `tattoo/tattoo_add_configuration.yaml`; `most` 2 from its code |
| | `[[step]]` | `upgrade`, `fail`, `downgrade`, `gold`, `materials` | an attempt on a tattoo at `upgrade` | `tattoo/tattoo_upgrade_configuration.yaml` |
| | `[change]` | `scrolls`, `random_scrolls`, `protection`, `remover`, `crystals` | the design change scrolls (limited first), the protection scroll, the remover, the crystals of a change to another design (`tchange 0`, limited first) | its code |

### `upgrades/equipment.toml` (format 5)

One document (`UpgradeRules`, D143–D146), optional (`UpgradeRules::is_present`); rates in parts of 10,000.

| Section | Keys | Meaning | Source |
|---|---|---|---|
| `[protection]` | `scroll`, `gold_scroll = { item, percent, materials }`, `reinforcement_amulet`, `release` | the upgrade's protection scroll; the gold scroll, which takes `percent` of the gold and of the listed materials; the amulet that lets a fixed item be upgraded, a charge an attempt; the release scroll, which unfixes a fixed item | reference code (1218; 5369 halves gold and cella; 284; 1219: council P7B U11) |
| `[[upgrade]]`, `[[upgrade_heroic]]` | `upgrade`, `fixed`, `fail`, `gold`, `materials` | an attempt on a normal or heroic item at `upgrade`: the rates of fixing and failing (the rest succeeds), what it spends | `upgrade_normal_item_configuration.yaml`, `upgrade_phenomenal_item_configuration.yaml`; the cella (1014) and the soul gem (1015 below +5, 1016 from +5) from its code |
| `[rarity]` | `gold`, `materials`, `scroll`, `success = [{ rarity, rate }]`, `weights = [{ rarity, weight }]`, `amulet = [{ item, effect, heroic, bonus, shell }]` | gambling: an attempt's cost; the success rate by the rarity before (a rarity below 0 always succeeds); the new rarity's weights (a normal item draws up to 7, a heroic one up to 8: D146); the amulets: `protection` keeps the item on a failure, `increase` raises the rarity by one, `bonus` adds to the success rate, `shell` draws a shell on success (a new amulet's charges are its item's `uses`) | `gambling_configuration.yaml`; the scroll and amulets from its code (282, 283, 498, 4264: +1,000; 4262 also a shell; 259, 4261 with a shell, 4263: increase) |
| `[[sum]]` | `upgrade`, `gold`, `materials`, `success` | summing two gloves or boots whose upgrades sum to `upgrade` | `item_sum_configuration.yaml` (its percents × 100; river sand 1027) |
| `[partner_conversion]` | `gold_base`, `gold_per_level`, `material`, `result = [{ slot, classes, heroic, item }]` | turning an item into a partner's: gold `base + level × per_level`, `level` of the material; the result by slot (`weapon`, `secondary_weapon`, `armor`), class and heroic | its code (2000 + 300 × level, river sand × level; 990–997, 4777–4782) |
| `[perfume]` | `item`, `band = [{ min_level, max_level, heroic, gold, perfumes = [{ rarity, amount }] }]` | perfuming: the perfumes by the item's level band and rarity | `perfume_configuration.yaml` (a band without a row is not written); the heroic bands from its code: one per heroic level of the content, `rarity × 40 + level` perfumes and 100,000 gold |

### `dialogs.toml` (format 5)

```toml
[[dialog]]
id = 7                    # the dialog number placements name (`[[npc]] dialog`)
run = [[2, 0], [12, 41]]  # the `n_run <kind> <arg>` its buttons send, each once
shopping = [3]            # the `shopping <n>` its buttons send: n is the shop's sign, whose window the client opens

[[sign]]
id = 3                    # a shop sign (`shops/<map>.toml` `sign`, the client's `shoptype.dat`)
services = [1, 2, 4]      # the services its shop window offers as tabs
```

What the server may answer for an NPC (D131–D133): an `n_run` that neither the NPC's dialog nor its shop's sign
offers is refused, so a client can only ask for what its buttons and the shop window's tabs offer. A sign's services
send these runs (`content::SERVICE_RUNS`): 4 `n_run 2` (upgrade, any argument), 6 `n_run 12 7` (rarity), 10 `n_run
10` (jewellery), 12 `n_run 12 8` (sum), 13 and 21 `n_run 14` (production), 20 `n_run 12 9` (specialist upgrade), 45
`n_run 12 41` (perfection); the other services are item or skill tabs (`shopping <tab>`, checked against the shop's
own tabs) or systems of later phases. Written by `importer game-data` from the client's `npctalk.dat` and
`shoptype.dat` (`import.md` §18); page turns (`n_talk`) stay on the client. A dialog or sign number twice is refused
(`Duplicate`); a placement naming a dialog the file lacks is a gap, not a refusal (`Gaps::missing_dialogs`).

### `shops/<map>.toml` (format 5)

```toml
[[shop]]
npc = 1892                # an NPC placement of this map (`spawns/<map>.toml`)
name = "Armor Shop"       # the sign's text
menu = 0                  # the menu the client opens (1 a skill shop in the reference data)
sign = 3                  # the sign's look

[[shop.tab]]
tab = 10                  # `shopping <tab>`; for skills 0 all classes, else the class tab
items = [{ item = 2 }, { item = 12, price = 50, rarity = 1, upgrade = 2, design = 0 }]
# or: skills = [200, 201]
```

Item rows are numbered across tabs (the slot of `buy 1`), skill rows per tab (D134–D135). A row's `price` replaces the
item's (in reputation for an item priced in reputation). A shop's tabs are all items or all skills; a shop without a
tab is a sign only (the reference data's 50 "bet shops" and others: the NPC shows it, `shopping` finds nothing).
`Shops::get(npc)` finds a shop by its placement.

### `recipes.toml` (format 5)

```toml
[[recipe]]
id = 1                    # unique: the source of its item events
item = 6                  # what it makes
amount = 1                # how many (1 when absent)
producer_item = 1035      # or `npc = <placement>` or `npc_vnum = <vnum>`: exactly one
materials = [{ item = 1027, amount = 10 }, { item = 1035, amount = 1 }]
```

A producer item is spent like any material when the recipe lists it (the reference data's do). `Recipes::of(producer)`
is a producer's list in id order, `making(producer, item)` the recipe a `pdti` names. `rarity` (0 when absent: the
rarity a heroic result takes) is one the items take, −2 to 8 (`OutOfRange`; council P7A N12).

### `social.toml` (format 6)

One document (`SocialRules`, D159–D162, D165, D168), optional: absent, the rules are the official values below
(`SocialRules::is_present` false). Every key is required when the file exists.

| Section | Key | Official | Meaning | Source |
|---|---|---|---|---|
| `[chat]` | `say_max_chars`, `whisper_max_chars`, `group_max_chars`, `family_max_chars`, `friend_max_chars`, `hero_max_chars` | 60 each | a player's line on each channel is cut to this many characters | the chat references (map, whisper, family, friend and hero chat cut at 60; group chat is not cut there: a defect, D160) |
| | `speaker_max_chars` | 120 | a speaker's line, its header included | same |
| | `speaker_cooldown_ms` | 20,000 | between two speakers of a character | one chat reference's speaker cooldown |
| | `speaker_scope`, `hero_scope` | `realm` | who hears a speaker and hero chat: `realm` (every channel) or `channel` | plan owner question 3 (both references are single-channel servers) |
| | `speaker_items` | 10028, 2173 | the speaker items, in the order one is spent (the limited copy first) | the client's items (`Item.dat`: 2173 and its limited copy 10028, both `INDEX 2 4`); research 1 §1.7 |
| `[group]` | `invite_timeout_ms` | 60,000 | how long an invitation waits | ours (D161: the references never expire one) |
| | `max_members` | 3 | the leader included; 2 to 3 | all references; the client's `pinit` with two member bars |
| | `drop_owner_lock_ms` | 30,000 | how long a shared drop is its owner's (or the group's) alone | the references' pick-up handler |
| `[friends]` | `max_friends`, `max_blacklist` | 50, 50 | list sizes | the references' friend limit; the blacklist's is ours (they have none: D162) |
| `[notes]` | `title_max_chars`, `body_max_chars` | 30, 200 | a note's title and body | the references' note handler (D165) |
| | `send_cooldown_ms` | 5,000 | between two notes of a character (0: none) | same |
| | `max_inbox`, `max_outbox` | 50, 50 | notes kept received and sent | same (one reference counts the sender's only: a defect) |
| | `block_blacklisted` | true | a note from a character the receiver blacklists is refused | plan owner question 7 |

Checked: every length 1 to 1,000 (`Zero`, `OutOfRange`); the speaker cooldown, the invitation timeout and the drop
lock 1 ms to a day, the note cooldown 0 to a day; a group of 2 to 3; every list limit above 0; at least one speaker item
(`Missing`), each once (`DuplicateName`) and an item of the content (`Unknown`, the whole-content check). The systems
read the rules at use (D168: `ReadAtUse`).

### `families.toml` (format 6)

One document (`FamilyRules`, D163, D164, D168), optional: absent, the official values below. Every section is
required when the file exists.

| Section | Key | Official | Meaning | Source |
|---|---|---|---|---|
| | `faction_eggs` | 1626, 1627 | the head's eggs that set the family's faction (`guri 750`, a seam until Act 4) | the client's items; the references' egg handler |
| `[create]` | `fee` | 200,000 | the gold the founder pays | the client's text (Mimi Mentor) and the reference configuration |
| | `party_size` | 3 | the party that founds it, the founder included; 1 to 3 | same ("three adventurers ... in the same party") |
| | `name_min_chars`, `name_max_chars` | 3, 20 | a family name's length | the reference configuration |
| `[members]` | `base_capacity` | 50 | members without a members upgrade | the references' code (its configuration's 20 is stored, never the limit) and Salim's buttons' totals (50 → 70 → 100) |
| | `max_deputies` | 2 | at least `party_size − 1` (the founder's party become deputies) | the reference configuration; the client's text |
| | `rejoin_cooldown_hours` | 24 | before a member who left joins another family; up to a year | the client's text `zts5695` (an older text says three days: plan owner question 6) |
| `[texts]` | `notice_max_chars`, `today_max_chars`, `shout_max_chars` | 50 each | the notice, the quote of the day and a family shout are cut so | the references' handlers |
| | `today_min_level` | 30 | the level a member needs for the quote of the day | same |
| `[history]` | `max_entries`, `max_warehouse_entries` | 200, 200 | entries `ghis` and `fslog_stc` keep (the newest) | D163, D164 |
| `[experience]` | `levels` | 0, 100,000, 220,000, ... 89,550,000 (levels 1–20) | the least FXP of each level from 1: from 0, rising (`FamilyRules::level_of`, `level_span`) | the reference configuration's level table |
| | `level_up_above_level`, `level_up_step`, `level_up_factor` | 20, 10, 20 | a member's level-up above 20 at every tenth level gives `level × 20` FXP (`level_up_award`) | the references' level-up handler |
| | `hero_level_up_factor` | 20 | a hero level-up gives `heroLevel × 20` (`hero_level_up_award`) | same |
| `[[upgrade]]` | `kind`, `level`, `value` | attack and defence 1, 2, 4, 6, 8, 10 %; food 5, 10, 15; teleport 25, 50, 75; potions 5, 10, 15; warehouse 21, 49 slots; members 70, 100 | what each level gives (`upgrade_value`); the upgrade items themselves (price, family level, prerequisite) are the client's (`[[item]] family_upgrade`) | the reference configuration; the client's descriptions agree where they give a number (9679 "1%", 9682 "6%", 9694 "21 slots", 9695 "49", 9696 "70", 9697 "100") |

Checked: the fee within a signed 64-bit balance; the party 1 to 3; names at least 1 character, least not above most
(`Inverted`); capacities, lengths and histories above 0; the cooldown up to 8,760 hours; 1 to 255 levels, from 0 and
rising; the level-up step above 0; each kind's levels 1, 2, … with rising values above 0, a percent at most 100,
warehouse slots at most 500, a member capacity above the base; each egg once and an item of the content; every
`family_upgrade` item's prerequisite an upgrade item of its kind one level below, and its kind and level a row here
(the whole-content check: `Unknown`, `UnknownName`). Read at use by `families`; the stat sheet reconciles the attack
and defence upgrades (D168).

### `bazaar.toml` (format 6)

One document (`BazaarRules`, D167, D168), optional: absent, the official values below. Every key but
`expired_storage_days` is required when the file exists.

| Key | Official | Meaning | Source |
|---|---|---|---|
| `page_size` | 30 | listings per page of `c_blist` and `c_slist` | the reference configuration |
| `request_throttle_ms`, `list_throttle_ms` | 1,000, 3,000 | between two requests that change or search the bazaar; between two `c_slist` | same |
| `allow_specialist_cards` | true | unbound specialist cards may be listed | plan owner question 4 (the client's Specialist category) |
| `expired_storage_days` | none | how long an expired or sold listing is kept for its seller; none: until claimed | plan owner question 5 |
| `[without_medal]`, `[with_medal]` `max_listings` | 30, 100 | listings at once | the reference configuration (30); the client's text 11840 (100 with a medal; the configuration's 90 is not converted) |
| `max_amount` | 999, 999 | items in one listing | two references |
| `max_unit_price` | 1,000,000, none | the price per item | the client's text 11829 and one reference |
| `max_total_price` | 100,000,000, 1,000,000,000 | a listing's total | the client's text 3464; the references |
| `durations` | `[1]`, `[1, 7, 15, 30]` | days, by `c_reg`'s duration code from 1 (`duration_days`) | the references' register handler |
| `sale_fee_percent` | 5, 0 | of the sold total, at claim (`sale_fee`; D167: not the references' per-item fee times the sold share) | the client's text 3454 (no sale fee with a medal) |
| `listing_fee = { rate, step, per_day, min, max }` | `{ 50, 1, false, 500, 100,000 }`, `{ 5, 2,000, true, 50, 10,000 }` | `clamp(⌊⌊total / step⌋ × step × (days if per_day) × rate / 10,000⌋, min, max)` (`listing_fee`): the client computes the same and sends it in `c_reg` | one reference's fee functions, the ones an unmodified client computes (500 up to 100,000, 100,000 from 20,000,000, else half a percent; with a medal, the total rounded down to 2,000 × days × 0.05 %, 50 to 10,000) |
| `[[medal]]` `item`, `days`, `tier` | 5060, 9066: 30 days gold; 5061, 9067: 7 days silver; 5062, 9068: 1 day silver | the NosMerchant medals: `Item.dat` holds neither the days nor the tier (`DATA` all 0); `tier` is `wopen 32`'s medal (gold 2, silver 1) | the references' item reader (effects 1003 gold and 1004 silver with their days) |
| `[[category]]` `id`, `name`, `sub = [{ id, name }]` | the references' 12 categories and their subcategories (the specialist category's 52, numbered 1–59 with gaps) | `c_blist`'s category and subcategory codes (0, all, is implied) | the references' bazaar filter enums |

Checked: the page size, each tier's listings, amount and prices above 0; a unit cap not above the total cap; the
total within a signed 64-bit balance; 1 to 4 durations above 0, rising; the sale fee at most 100 %; the listing
fee's rate at most 10,000, its step above 0, its least not above its most (`Inverted`); throttles at most a minute;
`expired_storage_days` above 0 when written; each medal once with days above 0, an item of the content; each category
and subcategory code once and above 0, with a name (`Missing`). Read at use by `bazaar` (D168).

### `classes.toml`

One `[[class]]` per class, every class present when the file exists (D63; the values are the reference server's,
as `world.toml`'s):

| Key | Type | Meaning |
|---|---|---|
| `class` | string | `adventurer`, `swordsman`, `archer`, `mage`, `martial_artist` |
| `growth` | `{ melee, ranged, magic }` | how fast each value grows with the level, in tenths per level |
| `attack`, `defence` | same | added to the attack and the defence of each kind |
| `hit_rate`, `dodge` | same | added to melee and ranged hit rate and dodge (`magic` is not read) |
| `hp`, `mp` | i32 | the class's modifier of the HP and MP curves |

Every key but `class` defaults to 0, and each is bounded (`OutOfRange`; council P4B, Y9): `growth` 0 to 100, the
values added −10,000 to 10,000, `hp` and `mp` 0 to 100 (the reference server's are 0 to 8, 0 to 50 and 0 to 8), so
the formula stays far inside its numbers at any level; the formula also computes wide and saturates. The formula is
`rules::stats::base` (task 4.6), base speed stays in `world.toml`.
*Source:* reference server, battle entity algorithms (owner, 2026-12-04: its data is right).

### `formula.toml`

The damage pipeline's numbers and the placements the sources still disagree on (plan §8.3; phase 5 D91, D92). One
document, every table and key optional: a missing one, or a content without the file, takes the default, which is the
owner's decision where one exists, else the damage research's most likely option. Each default, its source and its
mark are in [`combat/damage.md`](../combat/damage.md) §4; task 5.5's evidence changes values here.

| Table | Keys | Default |
|---|---|---|
| `[base]` | `bonus` (−1,000 to 1,000) | 15 |
| `[upgrade]` | `pct`: 14 percentages, leads 0 to 13, never falling, at most 1,000 | 0, 10, 15, 22, 32, 43, 54, 65, 90, 120, 200, 220, 245, 300 |
| `[[hidden_defence]]`, `[[monster_bonus]]` | `from` (a level, strictly rising), `factor` (0 to 100): the value is level × factor of the highest band at or below the level | from 45 ×1, from 56 ×2, from 65 ×5 |
| `[element]` | `matrix`: 5 × 5 percentages (rows the attacker's element, columns the defender's: neutral, fire, water, light, shadow), at most 1,000 | `damage.md` §2.12 |
| `[hit]` | `slope_per_mille` (1 to 1,000), `offset_per_mille`, `morale_weight` (0 to 100), `min_pct` | 15, 2,000, 4, 40 |
| `[crit]` | `max_chance` (percent) | 100 |
| `[range_penalty]` | `max_distance` (cells), `pct` (−100 to 100) | 2, −30 |
| `[low_damage]` | `threshold`, `min`, `max` (`min` ≤ `max`, else `Inverted`) | 5, 1, 5 |
| `[pvp]` | `damage_pct`, `taken_cap` (percent) | 50, 75 |
| `[switches]` | the switches of `damage.md` §4, each a name | `damage.md` §4 |

A value outside its range is `OutOfRange` with the key; an unknown key or switch value is a syntax problem.
*Source:* ours (the structure); the values: `damage.md` §4.

### Texts and `bcards.toml`

- `texts/<lang>/<table>.txt`: one `<number>\t<text>` line per key, UTF-8, `\n` or `\r\n`; the number decimal without
  leading zeros; a key once per file. The text is kept as written, with the client's markers (`[n]`, `%s`). A missing
  key in a language falls back to `uk`; every key a definition names must exist in `uk`. *Plan (D59).*
- `bcards.toml`: per sub-type its texts and value format, the BCard templates the stats API renders:

  ```toml
  [[bcard]]
  id = "3.1"     # the sub-type
  text = 1       # the text for a value of 0 or more (`bcard` table)
  negative = 2   # the text for a negative value
  format = 1     # what fills the `%s` (catalogue §5, formats 0–8)
  ```

  *Source:* the client's `BCard.dat` (its text keys); the catalogue §5 for the formats.
- The `client` table holds the client's constant strings the content names (`NScliData`): shell and cellon option
  texts. *Plan (D59).*

## 3. Validation

Everything is checked when a version is built, from a directory, from `ContentBuilder` or from a change set applied to
a version, through the same code (`content::prepare`, [`reload.md`](reload.md) §1); every problem is listed (not only
the first) with its file (relative to the root; `ContentBuilder` writes `maps/builder.toml` and
`portals/builder.toml`), the line of the entry when known, the field, and a reason (`content::Reason`):

| Rule | Reason | Source |
|---|---|---|
| `content.toml` exists and says `format = 6` (the format this server reads); when it does not, this is the only problem | `Format` | plan (phase 3, D52; D73, D80, D125, D150, D168) |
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

The game data (format 2; plan phase 4, "Validation and cross-references"). Each file is checked alone when it is read
(its chunk keeps the decoded definitions); the references run over the whole candidate at every prepare
(`content::references`), so a change elsewhere that removes what a file names refuses the candidate.

| Rule | Reason | Source |
|---|---|---|
| a definition's ID is in its file's thousands; a thousands file name is canonical (`00`, `13`, not `013`) | `WrongFile`, `UnexpectedFile` | plan (D57) |
| one definition per ID within a kind (across files, also within a one-document kind: shell options, runes, cellon options, tattoo designs by item, templates by sub-type) | `Duplicate`, `DuplicateName` | plan |
| a `bcard` is in the client's table; `scale` and `second_scale` are known names | `BCard`, `Syntax` | plan; catalogue §0 |
| a slot decodes in its container (a value the decode table refuses, an option code the client does not have) | `Decode` (the decoder's message) | 4.1 (`effects::decode`) |
| a value a rune line's decode names as a card, skill, monster or item exists (the other definitions' slots: §3, "Gaps") | `Unknown` | plan; `effects::Decoded::references` |
| at most 5 effects on an item or a skill, 3 effects and 2 side effects on a card, 5 skills and 5 combos | `TooMany` | reference server: the client's row sizes |
| a monster's slot numbers are in their row (basic 1–10, card 1–4, mode 1–5), each once | `Slot` | the client's `monster.dat` rows |
| a wearable item has a slot its kind can have; another kind has none | `MissingSlot`, `SlotNotForKind` | plan; `ids::ItemKind::slots` |
| `attack`, `damage`, `hit_rate`, `crit` only on weapons; `shell` only on shells; `specialist` exactly on specialist cards | `NotForKind`, `Missing` | plan (D76) |
| a least value is not above its most (weapon damage, a shell item's levels, every upgrade range) | `Inverted` | plan |
| `stack` is not 0 | `Zero` | plan |
| a skill of kind `upgrade` names the skill it upgrades, which exists; no other kind does | `Missing`, `Unknown`, `NotForSkill` | plan |
| a monster's skills, a card's `on_expiry` card, a tattoo design's item and skills exist | `Unknown` | plan |
| a shell option's code is a client option; a category names options with a range at its grade; a draw names known categories; categories and draws are unique | `Decode`, `Unknown`, `NoRange`, `UnknownName`, `DuplicateName` | plan; D69 |
| weights are one per option, and a draw (a category, the weapon or the armour runes) can draw: at least one option, not every weight 0 | `Weights`, `NoDraw` | plan |
| a draw's `chances` are one per line, each 1–100 | `Weights`, `Chance` | ours: the reference server's optional lines (D69) |
| a rune has at least one value (`second` as many as `first`); levels are unique and not 0 | `Tiers`, `DuplicateName`, `Zero` | ours: a drawn line must have its values |
| every class has its constants when `classes.toml` exists | `MissingClass` | plan (D63) |
| every class constant within its bounds (§2, `classes.toml`) | `OutOfRange` | ours (council P4B, Y9) |
| a starting item exists, 1 to its stack of it (1 for a wearable); the carried ones of a class fit their pockets (48 slots, one each); a worn one has a slot no other starting item of its class is worn in, and a new character of its class can wear it: its class (not checked for jewellery, gloves and boots), level 1, job level 1, hero level 0, either sex (an item asking for one sex is refused) | `Unknown`, `Zero`, `Stack`, `NotWorn`, `CannotStartWorn`, `TooMany` | plan (D77, "Equip rules"); ours: a character cannot wear two items in one slot, nor carry more than its pockets hold |
| a text line is `<number>\t<text>`; a key once per file; UTF-8 | `TextLine`, `Duplicate`, `Read` | plan (D59) |
| every shell and cellon option text exists in `uk` (names, descriptions and template texts: §3, "Gaps") | `MissingText` | plan (D59) |

**Gaps.** The client's own data names texts its language files do not have (2,105 keys named 2,148 times: the names and
descriptions of about 1,600 items, 387 skill names, 41 monster names, 27 card texts, 25 BCard template texts) and an
effect slot names a card its data does not have (one: card 292, `import.md` §12), so these two are reported, not
refused: `Content::gaps()` lists each missing text key and definition with its uses, `importer check` prints them,
and a reader finds no text (the API falls back to `<table> <number>`) or no definition (Phase 5's effect code skips
the slot). A slot's missing definition is a gap only while the version a change is made from had it, named by as
many slots or more: a change that removes a card, skill or monster a slot still names (card 1483, which card 1482's
aura applies), or adds a slot naming one that does not exist, is refused (`Unknown`, at the first slot naming it;
D67, the plan's validation table). A rollback may bring back the gaps of its target, a version that was accepted
with them; a recording's replay applies that rule to every recorded change, the recorded version as the target
(`content::prepare_recorded`, `toolkit/recorder.md`). Content read from scratch (a folder at start, content built in code) keeps the client's own gaps as
reported gaps. Everything a field names by itself (a card on expiry, a monster's skill, a
skill's base, a tattoo design's item and skills, an option's text, a rune line's card) is always refused.
*Source:* the owner's client (task 4.3's import); plan D59, D67 and "Validation"; question 16.

The server data (format 3; plan phase 5, "Placement data"). Each file is checked alone when it is read; the
placements' maps, cells and vnums, their IDs across files, the drops' monsters and items and the map drops' maps run
over the whole candidate (`Spawns::check_all`, `content::references`), so removing a map, an item or a monster that the
server data names refuses the candidate (`probe::remove_map` and `remove_item` take the placements and drops along).
A refusal names the file, the line of the entry (placements and monster drop lists) and the field.

| Rule | Reason | Source |
|---|---|---|
| a placements file is named by a map that exists (`spawns/<n>.toml`, `n` without leading zeros) | `UnknownMap`, `UnexpectedFile` | plan (D80) |
| a placement's cell is inside its map's grid and walkable | `OutsideGrid`, `NotWalkable` | plan (D80) |
| a placement's vnum is a definition of `monsters/` | `Unknown` | plan (D80) |
| a placement's number once per kind, in the file and across files; NPC and monster numbers apart | `DuplicateSpawn` | plan (D80) |
| `dir` 0–7, `respawn` above 0; a monster has no NPC field and the reverse | `OutOfRange`, `Zero`, `Syntax` | ours |
| a monster's `ai` rows the server computes with, in range: `basic_cast_time` 0–600 (tenths), `basic_hit_chance` 0–5, `notice_range` 0–1,000 (cells), `respawn_time` 0–864,000 (tenths: a day); the client's own values lie well within (1–90, 1–5, 3–1,000, 10–72,000) | `OutOfRange` | ours: the AI's timing arithmetic never meets a value it cannot hold (council P5A); `monster::AI_ROWS` |
| a drop file's `chance_in` is above 0; each chance 1 to it; each amount at least 1 | `Zero`, `OutOfRange` | ours: a chance above its unit says nothing more than the unit |
| a monster drop list's vnum is a monster, in its file's thousands, once | `Unknown`, `WrongFile`, `Duplicate` | plan |
| a drop's item exists; a map drop's maps exist, at least one, each once; its number once | `Unknown`, `UnknownMap`, `MapList`, `Duplicate` | plan |
| `progression.toml`: each table 1–255 values above 0 and at least its highest level − 1; the highest levels above 0; the penalty steps falling from 100, `beyond` not above the last; `not_owner_divisor` above 0; gold's least not above its most; percents 0–100 (`paid_percent` 1–100); rates, intervals, `per_instance`, the AI timings (`attention_ms` too) and percents above 0, the thinks at most 60,000 ms, `attention_ms` at most 600,000, `chase_speed_percent` at most 1,000, `step_batch_percent` at most 100; `owner_ms` not above `lifetime_ms`; the standing bands rising and present; each class's regeneration once, none missing; the revive item exists | `OutOfRange`, `Zero`, `Missing`, `Duplicate`, `MissingClass`, `Unknown` | ours: values the rules divide by, index with or compare |
| `specialists.toml`: the timings and the drain's 1–600,000 ms; both pools above 0; `by_upgrade` 16–21 values never falling; the cap bands present, rising, each above 0; every cost and effect table a row at least, `up_to` rising, `from` not above `up_to`, `base` never falling, a cost table's `step` above 0; each kind's bonuses by rising level; `max_level` 2–99 and each experience table at least `max_level − 1` values above 0; the low-level bands rising with multipliers above 0; `character_job_percent` 0–100; wings designs above 0, each once, each with a card; the wings' and the no-drain cards exist | `OutOfRange`, `Zero`, `Missing`, `Duplicate`, `Unknown` | ours: values the rules divide by, index with or compare |
| `companions.toml`: `max_level` 2–110; loyalty above 0, the level-up loyalty not above it; the distances above 0; the level table at least `max_level − 1` values above 0; factors, multipliers and shares 0–2; the timings 1–3,600,000 ms; the revival percents 1–100 and amounts above 0; `learn_level` 1 to `max_level`; `max_agility` above 0; the agility rows by rising `within`; the ranks 1–7, each once and none missing, each chance above 0, each scale 0–10; each race, partner card morph and pet once, each pet with a card; the savers, gear items, partner card buffs, pets and pet buff cards exist | `OutOfRange`, `Zero`, `Missing`, `Duplicate`, `Unknown` | plan D125 (ranks 1–7, shares 0–2, references); ours for the rest |
| format 5: every rate at most 10,000, and rates that share a roll (`fixed + fail`, `fail + downgrade`, `fail + ruin`, `success + destroy`) summing to at most 10,000 | `Rates` | D143 |
| format 5: the tables read by a rising key rise (upgrades, weights, levels, rarities, perfection ranges); the costs never fall where the reference's do not (equipment, sum, cellon, tattoo and card gold) | `Duplicate`, `Inverted` | plan |
| format 5: a material's amount above 0; a perfection range with stones; a normal item's rarity weights not above 7 (a heroic's 8); a perfume band's levels in order and not overlapping | `Zero`, `OutOfRange`, `Inverted` | plan |
| format 5: every item, card and skill a shop row, recipe, cost table, scroll or amulet names exists; a shop's NPC is a placement of its own map; a recipe's NPC is a placement, its producer exactly one | `Unknown`, `Missing` | plan |
| a dialog a placement names that `dialogs.toml` lacks: a gap, not refused (`Gaps::missing_dialogs`) | — | plan |
| format 6: `social.toml`, `families.toml`, `bazaar.toml` and `progression.toml` `[groups]` as their sections say (§2): lengths, limits, timings and capacities above 0 and bounded, FXP levels from 0 and rising, upgrade levels 1, 2, … with rising values, fee bounds in order, rates at most 10,000, durations 1–4 rising, category codes once, shares within their denominator | `Zero`, `OutOfRange`, `Inverted`, `Missing`, `DuplicateName` | plan (D168) |
| format 6: every item the three files name exists (when the file does); a chat link's maps exist, differ, each pair once; a `family_upgrade` item's prerequisite is its kind's level below, at level 1 none, and `families.toml` (when present) gives its kind and level a value | `Unknown`, `UnknownMap`, `LinkedToItself`, `DuplicateName`, `Missing`, `UnknownName` | plan (D168) |
| A player specialist skill (`specialist_level` above 0) whose `upgrade_type` is no player card's item `morph`, or a partner skill whose non-zero `upgrade_type` is no partner card's `specialist.morph`: a gap ("Gaps", listed by `importer check` as `specialist skills of no card`) while the version the candidate is made from has it, refused when a change makes a new one (the full content has none: question 22) | `NoCard` | plan D125; ours for the gap (D67's rule) |

Not refused, reported by `content.status` and `importer check` (§6): a BCard whose meaning is unknown (it decodes to an
inert effect marked `unknown` in the coverage report: plan §8.1); a key a language lacks (it falls back to `uk`); a
text whose `%s` count differs from `uk`'s (filled as far as it goes: catalogue §5).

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
- **Large tables** (items, cards, skills, monsters; D58): a table is its files' chunks, sorted by thousands; a lookup
  is a binary search on the chunk, then on its rows. A chunk is the file's definitions, checked and with their effects
  decoded, with the line of each (for problems) and the file's coverage counts; `Source` keeps it in place of the serde
  document. An unchanged file keeps its chunk, a re-read file whose definitions and lines are equal is replaced by the
  previous chunk, and a table whose chunks are all the previous version's is shared. Item, card, skill and monster
  definitions are immutable and not `Clone`, like the others.
- **Texts** (D59): a text file's chunk is its bytes and a sorted `(number, offset, length)` index; a lookup returns a
  `&str` into the bytes. `text(lang, key)` falls back to `uk`. `template(id, sign, lang)` is the template's positive or
  negative text with its value format.
- **The small upgrade kinds and the class constants** are one document each, a table shared when equal.
- **Placements** (format 3): each `spawns/<map>.toml` is read alone into the map's placements (monsters then NPCs, each
  in ID order, with their lines); the table is the files in map order plus an index of every placement's map by its ID
  (`Spawns::get`). An unchanged file keeps its allocation, a re-read file equal to the previous one is replaced by it,
  and a table whose files are all the previous version's is shared. **Monster drop lists** are a large kind (chunks
  of 1,000 vnums); **map drops** and **progression** are one document each, the map drops with an index by map
  (`MapDrops::on`).
- **Indexes** (D55): tattoo designs by skill, shell options by grade and side, runes by level, and the coverage
  report, each kept when its inputs are shared.

## 5. Reload policies

A reader declares every part it reads with its own policy: the policy is the reader's, not the part's (phase 3 D37,
which replaces the phase 2 table of one policy per part). The parts, what a change of each is, the policy of each
reader and who reconciles are [`reload.md`](reload.md) §2–3; what the clients are sent is its §5.

What the readers that read at use see after a change:

- **`MapAttributes`**: name and music are seen at a player's next map join; flags at the next save. `linked` is read
  from the content version at each map broadcast (`World::linked_instance`, one look-up in the maps table), but what
  the clients draw across a link derives from it: the engine reconciles a changed link at once, both ways (`out` for a
  link gone, `in` and `cl` for a link made; until then the old links hold: [`reload.md`](reload.md) §5).
- **`WorldSettings`**: the start and the safe place at their next use; reach and cooldown at the next `preq`; walk
  tolerances at the next `walk`; idle time and save interval: timers already scheduled keep their deadline, the next
  ones use the new value. `[economy]` at its next use (a dialog, a purchase, a sale, a retry).
- **`Dialogs`, `Shops`, `Recipes`, `UpgradeRules` and the upgrade files' cost tables** (format 5): read at use; an
  attempt, a purchase or a craft reads one version from its check to its answer (`docs/plan/phase-7.md`, the reload
  table).
- **`SocialRules`, `FamilyRules`, `BazaarRules`** (format 6): read at use by chat, groups, friends, mail, families and
  the bazaar; the stat sheet reconciles `FamilyRules` (the attack and defence upgrades: D168). `[groups]` is
  `Progression`'s, `[[chat_links]]` `WorldSettings`', `family_upgrade` `ItemAttributes`'.

## 6. Importer

`tools/importer`, run by the owner on their own files; its tests build small synthetic inputs.

| Command | Does |
|---|---|
| `importer maps <NStcData.NOS> <content-dir>` | writes every grid of the client's archive to `grids/<n>.bin`; skipped entries are listed ([`maps.md`](../world/maps.md) §2) |
| `importer portals <map_portals-dir> <content-dir>` | converts the reference server's portal folder to `portals/imported.toml` |
| `importer game-data <NostaleData-dir> <content-dir>` | reads the client's `NSgtdData.NOS`, `NSlangData_<LANG>.NOS` and `NScliData_<LANG>.NOS` and rewrites `items/`, `cards/`, `skills/`, `monsters/`, `texts/` and `bcards.toml` ([`import.md`](import.md) §1–9); prints what it kept in `unknown` and why; writes nothing when a file cannot be read |
| `importer reference-data <reference-content-dir> <content-dir>` | converts the reference data's monster and NPC placements and map drops into `spawns/` and `drops/maps.toml`, once (D80; [`import.md`](import.md) §15), with a report of what was left out and the comparison of the monsters' drop lists |
| `importer social-data <reference-content-dir> <content-dir>` | converts the reference data's family and NosBazaar configuration into the values of `families.toml` and `bazaar.toml` it holds, once (D168; [`import.md`](import.md) §19), keeping the rest of each file (or the official values) |
| `importer upgrades <reference-systems-dir> <content-dir>` | converts the reference server's configuration of shells, carved runes, cellons and tattoo designs into `upgrades/*.toml`, once (D69; [`import.md`](import.md) §10) |
| `importer grid-from-text <drawing.txt> <grid.bin>` | writes the grid of a drawing (synthetic content) |
| `importer check <content-dir>` | loads and validates a directory, lists every problem; exit code 1 when refused. When accepted it prints the game data's counts, the coverage report and the texts' report (below) |
| `importer diff <old-dir> <new-dir>` | prints what changed from the first directory to the second: the files written and removed, then the diff per part ([`reload.md`](reload.md) §2), for a content pull request's description; the second directory is prepared against the first, as a reload would; exit code 1 when either is refused |

Exit codes: 0 done, 1 failed (the message says why), 2 a usage error.

How the owner fills `NosVibeEMU-content` from their own client (paths are examples):

```sh
cargo run -p importer --release -- maps "<game folder>/NostaleData/NStcData.NOS" ../NosVibeEMU-content
cargo run -p importer --release -- game-data "<game folder>/NostaleData" ../NosVibeEMU-content
# write maps/*.toml and world.toml by hand; upgrades/*.toml and classes.toml came once from the reference server
# (import.md §10–11), spawns/ and drops/maps.toml from its data (§15) and progression.toml from its code (§16), and are
# edited by hand. Then:
cargo run -p importer --release -- check ../NosVibeEMU-content
```

What `importer check` prints for an accepted folder (the synthetic content's, three coverage lines left out):

```text
synthetic-content: 5 maps, 7 portals, 1240 bytes of grids
items 12, cards 2, skills 5, monsters 2, shell options 3, runes 3, cellon options 3, tattoo designs 2, classes 5, texts 70, bcard templates 4
coverage: decoded 5 ids (14 uses), dormant 0 ids (0 uses), inert 0 ids (0 uses), unknown 0 ids (0 uses)
  3.11: uses 5, decoded, verified (reference)
  25.11: uses 2, decoded, assumed
texts: no file for cz es fr it pl tr; fall back to uk: de 4; %s differs from uk: 0
```

The coverage lines are per server id (`<type>.<sub-type><sign>`): its uses in the content's slots, its class
(`decoded`, `dormant`, `inert`, `unknown`) and its verification (4.1's `effects::Verification`). `importer diff`
prints the new parts in its diff (`reload.md` §2): `item stats`, `item attributes`, `cards`, `skills`, `monsters`,
`shells`, `runes`, `cellons`, `tattoos`, `base stats`, `texts`, `bcard templates`, and of format 3 `spawns` (with the
maps of the changed files), `drops`, `map drops`, `progression`, and of format 4 `specialists`, `companions`. The
counts' second and third lines are the server data's:

```text
spawns: 3 monsters and 2 npcs on 2 maps; drops: 2 in 1 monster lists, 2 map drops; progression: present
specialists: card level 10, 2 wings designs; 3 cards, 1 skills with a card level; companions: level 10, 2 races, 1 partner cards, 1 pets with buffs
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
6. **Stack sizes.** The client's item data has no stack size. Ours: 1 in the equipment, specialist and costume pockets,
   else 9999 (the official inventory's limit; the reference server's 999 is its own setting). An item may write
   `stack`. To check against the official client when the inventory lands (task 4.5). The import confirms the client
   holds none: no position of `Item.dat` is a stack size ([`import.md`](import.md) §4).
7. *Settled for card durations.* **Units of card durations and intervals, skill cast times and cooldowns.** Written as
   the client stores them. A card's duration is in tenths of a second: the 14 cards whose description says how long
   they last ("for 10 minutes", "for 3200 seconds") store exactly ten times it (client, `Card.dat` and the uk card
   texts; the 5 others store 0 and are timed by their item). Intervals, skill cast times and cooldowns: no client text
   states them; the reference server reads them as tenths too, which Phase 5 confirms in game. A card slot's
   `interval` is read as the reference server does, `interval × 2` seconds between ticks (task 5.7,
   [`../combat/buffs.md`](../combat/buffs.md) §3, question 7); a card's `side_effects_delay` in tenths of a second.
8. *Settled* (no rule). **The plan's combo rule.** The plan refuses "a combo naming a missing skill", but a combo row (`hit`, `animation`,
   `effect`) names no skill in the client's `Skill.dat`: there is nothing to check. If the importer (4.3) finds a
   combo position that is a skill, it gets a field and the rule. It found none: `FCOMBO` is a flag and five steps of
   (hit, animation, effect) (reference server: its skill codec; [`import.md`](import.md) §6).
9. *Settled for the reference data* (§2, `upgrades/shells.toml`). **Shell option level scaling.** The ranges are those of
   a level-100 shell and scale linearly with the shell's level (reference server, shell generation). Whether the
   official game scales the same way is not known.
10. *Settled for the reference data* (§2, `upgrades/runes.toml`). **Carving levels.** The reference server draws one line
    per carving step (a power every third step), raising a line it draws again one tier; the official values (tiers,
    limits, the power steps) are unknown and win when the owner finds them.
11. *Settled for the rows read* ([`import.md`](import.md) §7, [`../monsters/ai.md`](../monsters/ai.md)). **Monster AI
    rows.** `ai` is a map of named integers, named after the reference server's monster reader. Phase 5 reads
    `hostility` (1 notices players; every other value passive until its phase), `notice_range` (cells, the notice
    zone's radius), `behaviour` (bit 1: cannot walk), `basic_hit_chance` (× 20 % per attack think),
    `basic_cast_time` (tenths of a second), `respawn_time` (tenths of a second, task 5.2), with the basic attack's
    `attack.range` (cells) and `attack.cooldown` (tenths). A row not written is 0. The other rows (`group_attack`,
    `mode_*`, `collect_*`, `cell_size`, ...) stay unread: their phases settle them.
12. *Written* ([`import.md`](import.md) §11). **Class constants.** `classes.toml` holds the reference server's per-class constants; the HP and MP curves
    themselves and the critical constants stay in the formula (`rules::stats::base`, task 4.6). A difference the owner
    finds in the official character window wins (D63).
13. **BCard 85.6.** The plan bounds sub-types at 5 (1 for type 132), but the client's table has a sixth sub-type of
    type 85 (`effects::BCardId`, 4.1); the content accepts it. The client's data never uses it: `BCard.dat` gives type
    85 six value formats but five texts (`LIST1`–`LIST5`), and no slot of the import names 85.6 (`import.md` §12).
14. **Unknown positions.** Every `unknown.<row>` the importer writes is a question until a source settles it; the
    content keeps any row name and never reads it. [`import.md`](import.md) §14 lists each position with its count.
15. *Settled (task 4.4):* **Counting the instances of a removed item.** Item instances are stored, and the dry run
    counts them (`ItemRepository::count_by_vnum`, and the shards' live ones); production refuses a removal with
    instances, or whose count could not be read, and counts again at the commit (council P4B, Y2) ([`reload.md`](reload.md) §2, [`../items/instances.md`](../items/instances.md) §8).
16. **Gaps.** The client's own data has one slot naming a missing card and 2,148 names without text (§3, "Gaps"):
    they load as reported gaps, and a change may close them but never open or widen one (a removal of a definition a
    slot names is refused, as the plan says). Whether a reload from the folder that starts from scratch (no base
    version) should refuse new slot gaps too is open: today it cannot tell the client's gaps from new ones.
17. **The highest levels.** `progression.toml` writes level 99, job level 99, an adventurer's job level 20 and hero
    level 60. The reference server's configuration allows level 110 (its level table goes on to 150 with values that
    fall after 99, its own curve); the official game's highest levels in the client this content serves are to be
    checked by the owner (task 5.8 reads them).
18. **Drop slots of no item.** 93 monsters of the client have `ITEM` slots the content cannot take: 201 slots of item
    -1 that hold a chance and an amount, 3 chances above 100,000, 4 amounts of 0 ([`import.md`](import.md) §7). Their
    rows stay whole in `unknown.item`; the reference server skips such slots. Whether the official server reads
    something in them (a gold drop?) is not known.
19. **NPC fields not converted.** The reference data's NPC placements also hold `can_attack` (4, Phase 11's guards),
    `custom_name` (6) and `quest_dialog_id` (12, Phase 9): counted by `importer reference-data`, converted by the
    phases that read them, from the reference data again. `item_shop` (87) and `skill_shop` (3) became `shops/` in
    task 7.1 ([`import.md`](import.md) §18).
20. **The reference's specialist tables, kept as written.** Converted exactly (D69's rule), with their oddities:
    the defence cost table's row for 361–400 points starts at level 97 where the previous row ends at 94 and reaches
    102 before the next row restarts at 99; the defence effect table's row for levels 101–115 counts from 110 (level
    101 gives 534, below level 100's 550); the normal experience table drops at card level 20 (23,000 after 195,000);
    the companions' base table drops at level 100. Levels above 100 need an upgrade above +15 (Phase 7), so the first
    two do not matter yet. Whether the official game's tables differ is for the owner's checks (`Assumed` in the
    sheet, D110).
21. **Values Phase 6 converts but no task reads yet.** `[free_points]` `by_upgrade` and `level_cap` up to +20, the
    cost and effect rows above level 100 (Phase 7's upgrades); `revival.delayed_saver` amounts as the reference
    configures them (5 Seeds of Power).
22. **Skills tied by the item morph.** *Settled (task 6.3):* a player card's skills are tied by its item `morph`, not
    `specialist.morph` (card 900: item morph 1, skills 800–810 of `upgrade_type` 1; the reference server's rule). Keyed
    so, the full content has no specialist skill of no card (6.1's key by `specialist.morph` reported 30, `upgrade_type`
    29, 35, 42, 49, 58: the angler's and the chef's) ([`import.md`](import.md) §17).
23. **Items the reference's code names that the client lacks.** The sigil (an item of effect 10,000) and the +18 to +20
    upgrade buffs (cards 4516–4518) are not in the owner's client: `[sigil]` and `[[upgrade_buff]]` are empty in the
    content. Whether the official game has them under other numbers is not known.
24. **Rune carving gold falls.** The reference data's carving gold falls at five steps (99,000 at +2, 55,000 at +3;
    280,000 at +5, 220,000 at +6; …): kept as written, so `runes.toml` `[[step]]` gold is not checked for order.
25. **Shops whose map lacks its placements.** A shop is checked against its map's placements only when the map has a
    placements file; a map whose `spawns/` file is refused has its shops unchecked until it loads (the refusal says
    why).
26. **The recipe's heroic rarity.** The reference draws a random rarity 0–9 for some heroic results; 9 is outside the
    item range. `[[recipe]] rarity` is written by hand where wanted; none converted.
27. **The teleport and ship upgrade's unit.** `families.toml` writes 25, 50 and 75 for the teleport and ship cost
    upgrade, as the reference configuration does; the reference subtracts the value from the cost as gold, the client's
    text only says it "reduces the costs". Format 6 calls it a percent (at most 100); the system that reads it (a
    later phase's teleports and ships) settles the unit against the official game.
28. **The medals' tiers.** The 30-day medals give gold, the 7- and 1-day ones silver in the reference's item reader;
    the client's data holds no tier. Both tiers allow the same (D167); which the official game shows is for the play
    test (`wopen 32`'s medal field).
29. **The founding party.** The reference configuration does not require a party (`creation_is_group_required:
    false`); the client's text does, and `families.toml` writes `party_size = 3` (D163). The class and Act 1-1
    requirement is the families system's (plan owner question 6), not a content value yet.
