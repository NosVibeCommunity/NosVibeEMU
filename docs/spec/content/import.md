# Content: importing the client's data

How `tools/importer` turns the owner's own client files into the content format ([`format.md`](format.md)), and how the
server-side data the client does not hold (upgrades, class constants; placements, map drops, progression tables) came
in once. The importer is run by the owner on
their own files; the content repository (`NosVibeEMU-content`) holds the result. No game data is in this repository:
the tests build small archives themselves (`tools/importer/tests/`). Plan: task 4.3 of
[`../../plan/phase-4.md`](../../plan/phase-4.md) (D57–D59, D63, D69, D75).

Sources: **client** (the owner's client files, read by the importer: what they hold is the evidence), **reference
server** (file and method in prose: its client file codecs and resource adapters for what the client's positions mean,
its configuration folder for server-side data), **catalogue** (the owner's BCard catalogue, outside the repositories),
**ours** (a choice of this repository, with its reason).

## 1. Text archives and packed text

`NSgtdData.NOS` (the data files), `NSlangData_<LANG>.NOS` (the texts of each data file) and `NScliData_<LANG>.NOS`
(the client's constant strings) are text archives:

```text
i32 LE   record count (0–4096)
count × { i32 ID; i32 name length, name; i32 packed (1) or stored (0); i32 payload length, payload }
12 bytes, when present: a date (f64) and the marker EE 3E 32 01 (not read)
```

- A **packed** payload is a run of rows: control byte `0xFF` ends a row; a control byte `0x80 | n` is followed by
  `(n + 1) / 2` bytes holding `n` characters two per byte, high nibble first, from the table
  `[none, ' ', '-', '.', '0'–'9', row end, none]`; any other control byte `n` is followed by `n` bytes, each XOR `0x33`.
  A run cut by the end of the payload is refused with its offset.
- A **stored** payload is text up to its first NUL; its `\r\n` and `\r` line ends become `\n`.
- Records are found by name without ASCII case (`item.DAT` finds `Item.dat`).

*Source:* reference server (its text archive reader and text decoder); client: every packed record of the owner's
archives decodes to the full length of its payload. Tests: `tests/text_archive.rs` (the encoder `text_archive::encode`
exists only so tests can build archives).

## 2. Rows, blocks and what is kept

A data file's line starting with a tab is a **row**: its key, then values separated by tabs. Other lines are
separators (`#====`), the end mark `~`, or **text lines** (an item's or a skill's description keys). A definition is the
block from its `VNUM` row to the next; lines before the first block (`Card.dat`'s header of `KIT` and `Z_ETC` text
tables) are not a definition. The data files are ASCII; any other byte is kept as one Latin-1 character. *Source:*
reference server (its codecs of `Item.dat`, `Card.dat`, `Skill.dat`, `monster.dat`, `BCard.dat`).

**Nothing is dropped** (plan D57): each mapping takes its rows by key and their values by position
(`dat::Take`). A row goes whole, as stored, to `unknown.<row>` (key in lower case, `/` as `_`: `hp_mp`) when:

- a position no field takes holds anything but 0 (noted `<row>[<position>]`);
- a value is not written exactly: out of its field's range, a code outside the field's names, a slot that does not
  come back to its stored values (noted `<row> (not exact)`);
- no mapping reads the row at all (noted `<row> (row)`; a row of only zeros says nothing and is not kept; a second row
  of a key becomes `<row>_2`).

A short row reads as zeros past its end, as the client reads it. What the import does not keep, on purpose: which of
the two empty-slot markers (`0` or `-1`, §3) a slot used; a text's trailing carriage return (§8); rows of only zeros.
The import report counts every kept row and why (§12).

## 3. BCard slots

The client stores a slot as a type (1–132; `0` or `-1` with every other value 0 is an empty slot), a 0-based sub-type,
two values times 4 whose remainder is the scaling, and a cast type. The content writes `"<type>.<sub-type + 1>"`, each
value split by `effects::Scale::split_stored` (remainder 0 flat, 1 level, 2 level ÷ value; a negative value keeps the
client's sign and selects the negative meaning), and the cast type (format.md §2, "Effects").

- A slot is **exact** when writing it back (`4 × value + r`; a negative value as the client writes it: remainder 0, -3
  or -2) gives the stored values; otherwise its whole row is kept (`buff (not exact)` and the like).
- A type `0` or `-1` holding any other value (a sub-type, a value, a cast type; on a card, a chance or an interval),
  a type or sub-type outside the client's table (`effects::BCardId`), or a value that does not split is
  **unwritable**: the slot is left out and the row kept, so no value vanishes (council P4A).
- Items, cards and skills write their slots as a list: a slot after an empty one keeps the row (the list cannot say
  where it was). Monsters write each slot with its number.

*Source:* catalogue §0 (the stored form); reference server (its readers of the four kinds: the field order of each
slot, `-1` as empty in its writers). Tests: `tests/gamedata.rs`.

## 4. `Item.dat` → `items/<nn>.toml`

| Row | Positions → fields |
|---|---|
| `VNUM` | 0 `id`, 1 `price` |
| `NAME` | `name` (`zts<n>e`) |
| `INDEX` | 0 the inventory tab → `pocket` (0 equipment, 1 main, 2 etc, 3 miniland; 4, 8 equipment, 9 main, 10 etc: kept), 1 the item type → `kind` (`pocket code × 10 + type`, `-1` a weapon), 2 `sub_kind`, 3 `slot` (wearable kinds; else kept when not 0), 4 `icon`, 5 `morph` (a special item of effect 305 takes its morph from `DATA` 2; an `INDEX` morph it replaces, other than -1 or 0, keeps the row) |
| `TYPE` | 0 a weapon's `attack` (0 melee, 1 ranged, 2 magic), 1 the class mask → `classes` (1 adventurer, 2 swordsman, 4 archer, 8 mage, 16 martial artist) |
| `FLAG` | 3 `cannot_sell`, 4 `cannot_drop`, 5 `cannot_trade`, 6 `miniland_actionable`, 7 `warehouse`, 8 `warn_on_use`, 9 `time_space_reward_box`, 10 `show_description_on_hover`, 12 `follow_mouse_on_use`, 13 `bound_when_equipped`, 14 `colorable`, 15/16 `sex` (female/male), 18 `play_sound_on_pickup`, 19 `price_in_reputation`, 20 `heroic`, 22 `limited` (each 0 or 1; any other value keeps the row) |
| `DATA` | by kind and slot, below |
| `BUFF` | five slots of (type, first, second, sub-type, cast) → `effects` |
| `LINEDESC` | 0 the description's line count; the text line after it → `description` (a count other than 1 keeps the row) |

`DATA` (reference server: its item adapter, by item type):

| Kind or slot | Positions → fields |
|---|---|
| weapon | 0 `level`, 1–2 `damage`, 3 `hit_rate`, 4–5 `crit`, 8 `upgrade` |
| armour | 0 `level`, 1–4 `defence` (melee, ranged, magic, dodge), 8 `upgrade` |
| fashion | 0 `level`, 1–4 `defence`; costume hat, suit and weapon skin: 11 hours → `duration` |
| amulet | 0 `level`; 2 what it counts: 100 uses (1 → `uses`), 1000 and above hours (11 → `duration`), else tenths of a second (1 → `duration`); a count kind other than 0 or 100 keeps the row (it has no field) |
| fairy | 0 `element`, 1 rate; `max_rate` from the reference server's table (by item and rate: server-side data) |
| mini pet | 0 `level`; 2 ≥ 1000: 11 seconds → `duration` (kept: the count kind) |
| other jewels | 0 `level`, 1 cellon level, 2 cellon slots → `cellons` |
| specialist | 3 speed, 11 points, 12 morph (a partner's + 1), 13–16 `resistances`; a partner's (sub-type 4): 1–2 element and rate, 17 partner class, 18 `level`; a player's: 18 `job_level`, 19 `reputation_level`; and the server data of format 4 (§17): a player's `element` (its highest resistance or a forced element), `xp_table`, `fairy_elements` |
| shell | 1–2 levels, 3 kind (0 half, 1 full, 2 special, 3 pvp, 4 perfect), sub-type 1 an armour shell |
| box | 0–1 `usage`, 2 `level`; a speed booster (sub-type 7): 2 hours → `duration` too |
| food, potion, snack | 0 `heal.hp`, 2 `heal.mp` |
| event | 0–1 `usage` |
| magical | 0 effect; effect 99: 2 `level`, 3 value; else 2 value |
| special | 0 effect; effect 305: 2 `morph`, 3 value; else 2 value; the family upgrades 9679–9697 (format 6, §19): 0 `min_family_level`, 1 `requires` (0: none), 2 `kind`, 3 level from 0 → `family_upgrade` |
| upgrade, main, production, map, partner item, fish | 0 effect, 2 value → `usage` |
| any miniland-pocket item | 0 points, 6 → `usage.value`, 7–8 width and height → `miniland` (a stored 0 is written 1: the client's one-cell side, as the reference server reads it) |
| gloves and boots of the equipment pocket | 5 fire, 6 water, 7 light, 9 dark → `resistances` |

What the reference server derives or overrides by item number is not imported (§13).

## 5. `Card.dat` → `cards/<nn>.toml`

| Row | Positions → fields |
|---|---|
| `VNUM`, `NAME`, `DESC` | `id`, `name`, `description` |
| `GROUP` | 0 `group`, 1 `level` |
| `STYLE` | 0 `category` (0 none, 1 magic, 2 poison, 3 disease), 1 `disposition` (0 good, 1 neutral, 2 bad), 2 `element` (0 none), 3 `constant`, 4 `partner_level` |
| `EFFECT` | 0 `visual_effect`, 1 `icon` |
| `TIME` | 0 `duration` (tenths of a second: question 7 of format.md), 1 `side_effects_delay` |
| `1ST`, `2ST` | 3 and 2 slots of (type, sub-type, chance, interval, first, second) → `effects`, `side_effects` |
| `LAST` | 0 the card on expiry, 1 its chance → `on_expiry` |
| (server data) | `saved` for cards 121, 122, 131, 146, 340, 393; `kept_on_death` for card 684 (`importer::gamedata::card::SAVED`, `KEPT_ON_DEATH`); `kept_on_specialist_change` for cards 4310–4316 (`KEPT_ON_SPECIALIST_CHANGE`, format 4, §17) |

*Source:* reference server (its card codec and adapter; the two marks: the buffs its item handlers give with the
flags "keep on logout" (one-hour item buffs: Ancelloan's blessing, guardian angel, fairy booster, soulstone blessing,
ice flower, fairy experience potion) and "not removed on death" (Tart Harpdem)). Its NPC buffers also give card 27
with "keep on logout", a card that is a freeze in the client: left out (`../combat/buffs.md` question 6). The category and disposition codes are the client's own: the
`KIT` tables of `Card.dat`'s header name them (general, magic, poison, disease; good, neutral, bad, in code order).

## 6. `Skill.dat` → `skills/<nn>.toml`

| Row | Positions → fields |
|---|---|
| `VNUM`, `NAME` | `id`, `name` |
| `TYPE` | 0 `kind`, 1 `cast_id`, 2 `class`, 3 `attack`, 4 `secondary_weapon`, 5 `element` |
| `COST` | 0 `cp_cost`, 1 `price`, 2 `special_cost`, then cells 30–39 |
| `LEVEL` | 0 `level`, 1–4 `class_levels` (adventurer, swordsman, archer, mage) |
| `EFFECT` | 0 `icon`, 1 `cast_effect`, 2 `cast_animation`, 3 `hit_effect`, 4 `hit_animation` |
| `TARGET` | 0 `target`, 1 `hit`, 2 `range`, 3 `area`, 4 `affects` |
| `DATA` | 0 an upgrade's `upgrade_of`, a passive skill's `passive_bonus`; 1 `upgrade_type`; 4 `cast_time`; 5 `cooldown`; 8 `mp_cost`; 9 `dash_speed` |
| `BASIC` | five rows of (slot, type, sub-type, first, second, cast) → `effects` (a row whose slot number is not its place keeps the rows; a position past the sixth holding anything keeps them too) |
| `FCOMBO` | 0 whether it uses combos, then five steps of (hit, animation, effect) → `combos` (trailing empty steps left out) |
| `CELL` | 0–1 width and height (kept when set), cells 0–29 as (x, y, flag) → `cells` with `COST`'s cells 30–39 (trailing empty cells left out), 92 one more value (kept) |
| `Z_DESC` | 0 the line count; the text lines after it → `description` (a count other than the keys' keeps the row) |
| (server data) | `specialist_level` of a specialist class's player skills, by their order and the reference server's overrides (format 4, §17) |

*Source:* reference server (its skill codec and adapter; the client reads `COST`'s and `CELL`'s cells as one table of
40). The five `BASIC` rows are read as one row `basic` for `unknown`: each row padded to the widest of the five (at least
6 values), so 30 values when no row is longer and nothing past a slot is dropped.

## 7. `monster.dat` → `monsters/<nn>.toml`

| Row | Positions → fields |
|---|---|
| `VNUM`, `NAME`, `LEVEL` | `id`, `name`, `level` |
| `RACE` | 0–1 `race` |
| `ATTRIB` | 0–1 `element`, 2–5 `resistances` |
| `HP/MP`, `EXP` | `hp`, `mp`; `xp`, `job_xp` |
| `PREATT` | 3 `speed`; 0 `ai.hostility`, 1 `ai.group_attack`, 2 `ai.notice_range`, 4 `ai.respawn_time` |
| `SETTING` | 0 `ai.icon`, 1 `ai.spawn_or_color`, 2 `ai.required_item` (race 8, sub-types 6 and 7 only), 3 `ai.sprite_size`, 4 `ai.cell_size` |
| `ETC` | 0 `ai.behaviour` (a bit mask), 2 `ai.percent_damage`, 3 `ai.last_skill_only`, 5 `ai.drops_to_inventory` |
| `PETINFO` | race 8 sub-type 7: `ai.collect_tries`, `collect_cooldown`, `collect_amount`, `collect_dance_time`; race 8 sub-type 5: `ai.teleport_item`, `teleport_amount`, `teleport_consumes`; other races: 0 `ai.hp_factor`, 1 `ai.ranged_dodge_factor`, 2 `ai.mp_factor` |
| `EFF` | `ai.attack_effect`, `ai.permanent_effect`, `ai.death_effect` |
| `ZSKILL` | 0 `attack.kind`, 1 `attack.range`, 2 `ai.basic_hit_chance`, 3 `ai.basic_cast_time`, 4 `attack.cooldown`, 5 `ai.basic_dash_speed` |
| `WINFO` | 1 `ai.weapon_info`, 2 `attack.upgrade` |
| `WEAPON` | 0 `attack.level`, 2–3 `attack.damage` (added, not a range), 4 `attack.hit_rate`, 5–6 `attack.crit` |
| `AINFO` | 1 `defence.upgrade` |
| `ARMOR` | 0 `defence.level`, 1–4 `defence.added` |
| `SKILL` | five (skill, chance, kind) → `skills` (skill 0 empty; a kind other than 0 has no field and keeps the row) |
| `BASIC`, `CARD`, `MODE` | 10, 4 and 5 slots → `basic_effects`, `card_effects`, `mode_effects`; `MODE` 25–31: `ai.mode_trigger`, `mode_limiter`, `mode_threshold`, `mode_range`, `mode_morph`, `min_attack_range`, `hits_required` |
| `ITEM` | 20 slots of (item, chance, amount) → the monster's list in `drops/monsters/<nn>.toml`, `chance_in = 100000` (owner, 2026-12-06: the client's lists are the monsters' drops; the reference server rolls these chances out of 100,000). A slot of item 0 or -1 holding nothing else is empty; a slot the content cannot take (values in a slot of no item, an item the client lacks, a chance outside 1–100,000, an amount below 1) is not written and keeps the row whole in `unknown.item` (the other slots are written) |

`ai` values of 0 are left out. *Source:* reference server (its monster codec and adapter; the `ai` names are its
fields' names in `snake_case`; which ones Phase 5 reads, and their units, are its question: format.md question 11).
All 20 `ITEM` slots are read: the reference server's loader reads 19 (§13), a slip of its loop, not a rule.

`drops/monsters/` is one of the folders a re-import replaces whole (`gamedata::OWNED`).

## 8. Texts

For each language of `content::Lang` (cz, de, es, fr, it, pl, tr, uk), each of its two archives that exists, on its
own (a missing one is reported by name, `missing archives`, and the texts it would give are not written: the
content's files for them stay as they are):

- `NSlangData_<LANG>.NOS`: records `_code_<lang>_Item.txt`, `_Card`, `_Skill`, `_monster`, `_BCard` → `texts/<lang>/`
  `item.txt`, `card.txt`, `skill.txt`, `monster.txt`, `bcard.txt`. Rows are `zts<n>e\t<text>`.
- `NScliData_<LANG>.NOS`: record `conststring.dat` → `texts/<lang>/client.txt`. Rows are `<n>\v<text>` (a vertical tab),
  the number decimal without leading zeros.
- Each text is decoded from its language's code page to UTF-8 (`proto::Codepage`): cz and pl Windows-1250, tr
  Windows-1254, de, es, fr, it, uk Windows-1252. *Source:* reference server (its client tools' encoding per locale);
  client: the Czech, Italian and Turkish texts read as words in these code pages and not in the others.
- A row without the separator or with a key the client does not read is skipped (counted); a key twice keeps its first
  text (the client's lookup finds the first); a text's trailing carriage return is dropped (counted: the text file
  cannot keep one at a line end). Texts are kept as written, markers included (`[n]`, `%s`).

**A re-import** (`importer game-data`, council P4A) is assembled beside the content first, in a hidden folder inside
it (`.import-staging`, removed afterwards): every file the import does not own is linked there (`gamedata::OWNED`:
`items/`, `cards/`, `skills/`, `monsters/`, `bcards.toml`), the imported files are written over them, and the
result is loaded and checked (`content::load`) with the destination's retained files (world, upgrades, classes,
maps, the texts no archive replaces). Only a result the content accepts replaces anything: each owned folder and file
is renamed into place, each imported text file renamed over the content's. A refused result or a failed write
leaves the content as it was. *Ours.*

The replacement is journaled (`importer::publish`, review of PR #11): each owned folder or file, and each text file
the import writes over, is first moved to a second hidden folder (`.import-backup`), then the staged one is moved in;
a step that fails (a language folder that cannot be written) undoes every step before it, the last first, so the old
definitions and texts are back. The backup folder is deleted only once the whole replacement is in place (or wholly
undone). When undoing fails too, the command says so and keeps `.import-backup`, whose files sit at their paths in
the content folder; the next import refuses to run while it exists, so it is never overwritten. A data record that
has no `VNUM` block at all (`Item.dat`, `Card.dat`, `Skill.dat`, `monster.dat`, `BCard.dat`) is refused: it would
replace its kind's folder with nothing. A symbolic link anywhere in the content folder is refused before anything is
staged: the staging would write through it into the folder it points at. *Ours.*

## 9. `BCard.dat` → `bcards.toml`

Per type's block: `LIST<k>-1` is sub-type `k`'s text, `LIST<k>-2` its negative text (the text itself when absent),
`DESC`'s `k`-th value its value format. A sub-type without a text row, or outside the client's table, is left out
(counted). *Source:* reference server (its BCard codec); catalogue §5 (formats 0–8).

## 10. `importer upgrades`: shells, carved runes, cellons, tattoos

Server-side data the client does not hold (D69), converted **once** from the reference server's configuration folder
into `upgrades/*.toml`, then ours and edited by hand. Each file says so in its header comment.

| Reference file | Becomes |
|---|---|
| `shell_option_type_configuration.yaml` | `shells.toml` `[[option]]`: the code from each `- id: <Name> # <code>` line, ranges per grade (`c_range_values`, ... `pvp`) |
| `shell_categories_config.yaml` | `[[category]]`: `CNormalWeapon` → `c_normal_weapon`, grade C; an option without a range at the category's grade is left out of it |
| `shell_level_effect_configuration.yaml` | `[[draw]]` per shell type (`FullShellWeapon` → full, weapon), rarity: its lines' categories; `is_random: true` → chance 50 |
| `carve_rune/carve_rune_{weapon,armor}_bonus_configuration.yaml` | `runes.toml`: `max_bonus_count`/`max_buff_count` → `weapon`/`armor` `{ lines, powers }`; each effect a `[[rune]]` with its six tiers; types 105, 106, 116, 117 are powers; `exception_type` 1 → `wand = false`, 2 → `wand = true` |
| `carve_rune/carve_rune_{weapon,armor}_upgrade_configuration.yaml` | `[[level]]`: one carving step per upgrade from 1; every third step a power |
| `cellon_configuration.yaml` | `cellons.toml` `[[option]]`: per cellon type its range at each level, from its first |
| `tattoo/tattoo_books_configuration.yaml` | `tattoos.toml` `[[tattoo]]`: the pattern item, its skills, the skills' cast number (from the content's `skills/`) |

- **Shell option texts** are the client's constant strings: weapon codes 1–48 are keys 2827–2874, armour codes 51–92
  keys 2875–2916, in code order (client: each text names its option, "Enhanced Damage: %s" for 1, "Increased all
  elemental resistances" for 78). **Cellon option texts:** HP 484, MP 485, HP recovery 486, MP recovery 487, MP cost
  2315, critical damage decrease 2316 (client: the cellon labels and the two templates after the cellon summary).
- **Rune powers:** a weapon power's first value is its tier (the reference server's chance of the power is the line's
  tier) and its second the card; an armour power's first is the reference's secondary value (its chance), the second
  the card (reference server: its rune generation; catalogue: 105.x–106.x and 116.x–117.x "f = chance %; s = card id").
- Not converted, reported: a rune's `level_multiplier` (105.1, 105.3, 105.4, 105.5, 106.2, 106.4 have one: the
  client's rune texts carry the scaling), the gold and items each carving step costs (task 4.7 sets prices).
- The YAML is read by a small reader of its own (`upgrades/yaml.rs`): block mappings and sequences, flow lists of
  scalars, comments, quoted scalars without escapes; anything else is refused at its line, and nothing is written
  when a file cannot be read.
- The four files are written as a re-import is (§8): assembled with the destination's other files in
  `.import-staging`, loaded and checked, then put in place with the same journal. A reference entry naming a skill or
  item the destination lacks (a tattoo design's skill or pattern item, a rune power's card) is **refused, not left
  out**: the command fails with the content's problem (`tattoos.toml tattoo.skills: unknown skill …`) and writes
  nothing. Leaving it out with a report line would also drop nothing silently, but the conversion runs once (D69) and
  its files are ours from then on, so an entry left out would be lost for good; an absent skill or item means the
  destination is not the imported client (`importer game-data` comes first) or the reference entry is wrong, and both
  are fixed before the run, not after (review of PR #11). *Ours.*

*Source:* reference server (its configuration folder; its shell generation, carving handlers and rune generation for
what the values mean: format.md §2). Tests: `tests/upgrades.rs`.

## 11. `classes.toml` and the starting items

Written **by hand once** from the reference server's per-class constants (its battle entity algorithms: per class the
growth of melee, ranged and magic values in tenths per level, the values added to attack, hit rate, defence and dodge,
and the HP and MP curve modifiers), with a header comment saying so (D63; owner, 2026-12-04: its data is right). The
formula itself stays in `rules::stats::base` (task 4.6). No importer command: five short tables.

`world.toml`'s `[[start.items]]` (D77) were written the same way from the reference server's starting inventory
(`base_inventory.yaml`: items 1, 12, 8 worn, 10 × 2024 and 2081 in etc, for every new character but a martial artist;
`base_inventory_martial_artist.yaml`: 5826 and 5832 in main, for a martial artist; its character creation handlers
give one set or the other). Each item is in the client import.

## 12. The owner's client, imported (2026-12-05)

`importer game-data` on the owner's `NostaleData` (8 languages), then `importer upgrades` on the reference
configuration, then `classes.toml`; `importer check` accepts the result. Re-imported after the council's fixes
(2026-12-05): 16 more card rows and 342 monster rows kept (empty-typed slots holding values: X10), miniland sides of 0
written 1 (X20); nothing else changed. Re-imported for format 3 (2026-12-06, task 5.1): the `ITEM` rows became drop lists
(§7), 938 monsters with 2,919 drops; 93 monsters keep their `ITEM` row in `unknown` (201 slots of item -1 holding a
chance, 3 chances above 100,000, 4 amounts of 0: `format.md` question 18), so `item` below reads 93; nothing else
changed.

| Kind | Definitions | Effect slots | Kept in `unknown` (row: definitions) |
|---|---|---|---|
| items | 7,820 | 5,333 | `linedesc` 4,777, `index` 2,102, `flag` 1,684, `data` 1,112, `type` 243, `buff` 225 |
| cards | 2,787 | 5,670 | `1st` 141, `effect` 66, `2st` 53 |
| skills | 1,965 | 3,917 | `data` 1,412, `z_desc` 464, `basic` 231, `effect` 179, `cell` 155, `level` 5 |
| monsters | 2,724 | 2,669 | `item` 93 (2,724 before format 3), `weapon` 2,684, `winfo` 864, `setting` 500, `race` 447, `etc` 429, `skill` 333, `petinfo` 279, `basic` 246, `card` 52, `mode` 44, `zskill` 13, `ainfo` 3 |

- **BCard templates:** 656 (3 sub-types without a text, 1 outside the table, 277 whose negative text is their text).
- **Texts:** 248,500 in all; per language about 11,540 item, 4,190 card, 3,250 skill (tr 2,867), 2,798 monster, 1,398
  BCard and 7,922 constant strings (uk 7,967). Rows the client skips: 0–2 per language; trailing carriage returns
  dropped: 5–6 per language.
- **Upgrades:** 80 shell options (codes 1–40, 42, 43, 51–88), 48 runes, 21 carving steps, 6 cellon options, 5 tattoo
  designs; classes 5.
- **Coverage** (`importer check`): decoded 709 server ids (17,474 uses, the tattoo skills' slots counted again as
  tattoos), dormant 23 (167), inert 5 (25: 27.51, 44.41,
  49.11, 49.21, 51.11), unknown 3 (4: 61.11, 63.21, 74.21).
- **Texts report:** keys a language lacks, falling back to uk: cz 122, de 50, es 62, fr 54, it 64, pl 60, tr 449; 29
  texts whose `%s` count differs from uk's.
- **Gaps** (format.md §3): 2,105 text keys uk lacks, named 2,148 times (item names 856 and descriptions 812, skill
  names 387, monster names 41, card names 20 and descriptions 7, BCard texts 25); one definition: card 292, named by a
  skill's slot 25.1 (`skills/01.toml`), which `Card.dat` does not have.
- **Load:** `content::load` of the whole folder takes 374 ms (release build; 1,242 ms before two fixes in the content
  crate, so the binary cache of D48 is not needed), the server idles at 98.4 MB resident, the texts take 18.2 MB; a
  one-portal reload takes 10.4 ms and a one-item reload 25.5 ms end to end
  ([`../toolkit/budgets.md`](../toolkit/budgets.md) §1).

## 13. The client against the reference server's content

The client import was compared with the reference server's own converted content (its `definitions/`), item by item:

- **The client is newer:** items 8919–8931, 13861, 13862 (15), cards 4454–4462 (9), skill 2018 and monster 1750 are
  only in the client; nothing is only in the reference content.
- **Agreeing:** the price, name and icon of every item both have; every monster's level, HP, XP and speed; every
  skill's cast number, MP cost, cooldown and range; every card's level, duration and group.
- **Not imported, the reference server's own overrides** (in its code, not its data: each is an open question, §14,
  question 2): items 4101–4105 get a forced equipment slot; amulets 4503 and 4504 forced effect values; the effects and
  values of special items set by item number; the effect values of upgrade scrolls by item number; fairies' class
  forced to 15; skill 1316's extra summons; posture skills normalised; monsters' drops read from 19 of the 20 slots;
  combos read for 4 of the 5 steps. (The specialists' forced elements and the specialist skills' levels by order are
  imported since format 4: §17.)

## 14. Open questions

1. **Unknown positions** (format.md question 14). Every position kept, with its definitions: items `data[0]` 424 (titles
   214, specialists 139, quest items 66), `data[1]` 42, `data[2]` 236 (titles 208), `data[3]` 448 (titles 201, food
   71), `data[4]` 242 (titles 108, food 66), `data[5]` 63, `data[7]` 66, `data[8]` 61, `data[9]` 14, `data[10]` 69
   (weapons 57), `data[11]` 95 (masks 72, wings 22), `data[16]` 20 (costume hats), `data` not exact 96 (amulet and mini
   pet count kinds), `flag[2]` 3, `flag[11]` 1,426, `flag[21]` 19, `flag[24]` 236, `type[0]` 243 (a non-weapon's attack
   type), `index` 2,102 (tabs 4, 8, 9, 10; a slot on a kind that is not worn), `linedesc` 4,777 (description line
   counts above 1: not the text's `[n]` count), `buff` 225 (slots not exact); cards `effect[2]` 66, `1st` 141 and `2st`
   37 (slots not exact or after a gap); skills `data[0]` 24 (other kinds), `data[2]` 35, `data[3]` 68, `data[6]` 2,
   `data[7]` 13, `data[10]` 4 (an item, by the reference server), `data[11]` 1,058, `data[12]` 935, `data[13]` 10,
   `data[14]` 10, `effect[5]` 15, `effect[6]` 161, `effect[7]` 6, `cell[0]`/`[1]` 88 (width, height), `cell[92]` 84,
   `level` 5 and `basic` 231 (not exact), `z_desc` 464 (a count other than the keys'); monsters `race[2]` 447,
   `setting[2]` 500 (outside race 8), `etc[1]` 242, `etc[6]` 192, `etc[7]` 14, `petinfo[0–4]` 41/41/40/113/212 (race
   8 others and position 3–4), `weapon[1]` 2,684, `winfo[0]` 864, `ainfo[0]` 3, `zskill[6]` 13, `skill` 333 (a skill
   kind). The reference server names most of them only by position (`winfo 0`, `etc 6`); a source that settles one
   gives it a field and a re-import moves it out of `unknown`.
2. **The reference server's overrides** (§13). Each is a server rule in its code, not data; the system that reads the
   item, skill or monster (4.5–4.7, Phase 5) decides whether it is right, against the official game.
3. *Settled (owner, 2026-12-06; plan phase 5 question 2):* **Monster drops.** The client's 20 drop slots are the
   monsters' drop lists (`drops/monsters/`, §7); the map drops are the reference data's (§15). The reference data's
   per-monster lists are compared with the client's in `importer reference-data`'s report, for information: they are
   the same (§15).
4. **Rune level multipliers and carving costs** (§10): not converted; task 4.7 and the rune system decide.
5. **The texts the client lacks** (§12, "Gaps"): 856 item names among them; whether the official client shows a
   fallback for them is not known.

## 15. `importer reference-data`: placements and map drops

Server data the client does not hold (D80 of [`../../plan/phase-5.md`](../../plan/phase-5.md)), converted **once**
from the reference server's content folder, then ours and edited by hand (D69's rule); each file says so in its header
comment. `spawns/` and `drops/maps.toml` are replaced whole (`reference::OWNED`), with the journal of §8; the monsters'
drop lists (`drops/monsters/`) are the client's (§7) and not touched.

| Reference file | Becomes |
|---|---|
| `systems/map_monster_placement/map_<n>_monsters.yaml` | `spawns/<n>.toml` `[[monster]]`: `map_monster_id` → `id`, `vnum`, `map_x`/`map_y` → `x`/`y`, `position` → `dir` (default 2), `can_move` → `moves` (default true); no respawn of its own |
| `systems/map_npc_placement/map_<n>_npc.yaml` | `[[npc]]`: `map_npc_id` → `id`, `vnum`, `pos_x`/`pos_y`, `direction_facing` → `dir` (default 0), `can_move` → `moves` (default false), `dialog_id`, `effect_vnum`, `effect_delay` (0 is none) |
| `systems/global_drops/*.yaml` (or `.yml`) | `drops/maps.toml` `[[drop]]`, numbered from 1 in file order: `item_vnum` → `item`, `chance`, `quantity` → `amount`, `map_ids` → `maps`; `chance_in = 10000` (its kill handler rolls a map drop out of 10,000) |
| `definitions/monsters/<vnum>.yaml` `drops` | nothing: compared with the client's lists in the report |

- **Every input is required**: the source must be a folder, and each of the four folders above must exist with at least
  one YAML file; else the command fails (exit 1) naming what is missing, and nothing is written. A mistyped source
  would otherwise read as no placements and no map drops and empty `spawns/` and `drops/maps.toml` (council P5A).
  A YAML file is a `.yaml` or a `.yml` file, for the check and for every reader alike (as `importer portals` reads them;
  PR #13).
- **Every file has its keys and shapes**, else the command fails naming the file and the key, and nothing is written
  (PR #13): a placement file is a mapping of `map_id` and its list (`monsters`, `npcs`) only, a map drops file of
  `drops` only (a misspelled key is refused, not read as a missing list); the list is a non-empty sequence of
  mappings; each map drop has `item_vnum`, `chance`, `quantity` and a `map_ids` list; a monster definition's `drops`,
  when written, is a non-empty sequence of mappings (most definitions have none: that is no drops). The reference
  data has no empty list in these files, so an empty one is a broken source that would replace placements or map
  drops with less. A placement *row* with a field missing stays a row left out (below): the reference data has 35.
- The map is the file name's (a `map_id` that differs refuses the file). Files are read in map order.
- **Checked against the destination**, every row the content would refuse left out and listed with its file, number,
  vnum and cell: a map the content lacks, a vnum that is no monster of `monsters/`, a cell outside the grid or blocked,
  a field missing, a direction outside 0–7, `is_disabled: true`; a map drop's maps the content lacks are taken out of
  its list (a drop left with none, or whose item the content lacks, is left out).
- **Numbers.** The reference data numbers placements per map: the same `map_monster_id` is on several maps (903
  placements). The first in map order keeps its number; each later one gets the next number above the highest of its
  kind, listed (`renumbered`). The IDs are ours from then on (`format.md` §2).
- **Fields not converted** are counted per key: quest dialogs (Phase 9), `can_attack` (Phase 11), `custom_name`. The
  shops (`item_shop`, `skill_shop`) are converted since format 5 (§18).
- The YAML is read by the importer's reader (`upgrades/yaml.rs`, §10), which also takes flow sequences over several
  lines (the map drops' map lists, with a comment at each line's end) and the empty mapping `{}` (an empty drop slot).
  Of a monster definition only its `id` and `drops` block are read.
- **The comparison** (owner question 2, for information): per monster, the reference data's list against the client's
  (its `unknown.item` row when the import kept it, else its `drops/monsters/` list), empty slots left out on both sides:
  monsters with a list in both or one only, equal lists, and per drop the same, only in one, another chance, another
  amount; each differing monster listed.

**Run on the owner's data (2026-12-06):**

| | Converted | Left out |
|---|---|---|
| monster placements (14,649 on 176 maps) | 14,578, 903 of them renumbered | a field missing 34 (33 without a vnum), a blocked cell 37 |
| NPC placements (1,215 on 119 maps) | 1,175 | a map the content lacks 7, a blocked cell 32, a field missing 1 |
| maps with placements | 214 | |
| map drops (135) | 134 | an item the content lacks 1 |

Not converted: NPC `item_shop` 87, `quest_dialog_id` 12, `custom_name` 6, `can_attack` 4, `skill_shop` 3. The
comparison: 938 monsters have a list in both, none in one only, every list equal (2,926 drops the same, none
differing): the reference data's per-monster lists are the client's own slots; the difference §13 names (19 of the 20
slots) is in its loader, not its data. *Source:* the reference server's placement and drop objects (field names,
defaults) and its kill handler (the chance units). Tests: `tests/reference.rs`.

## 16. `progression.toml`

Written **by hand once** from the reference server's code and configuration, with a header comment and a comment per
section naming the source (D69's rule; as `classes.toml`, §11): the experience tables (its character algorithm: level
1–98, job level 1–98, an adventurer's job level 1–19, hero level 1–59, for the highest levels of
[`format.md`](format.md) question 17), the penalty and its rules (its experience handler), gold and the drop penalty
(its kill handler), regeneration per class and by level band (its character algorithm; the timings of plan phase 5),
the revive choices (its revival configuration), ground items (its map items) and the AI timings (plan phase 5, "AI and
pathfinding", which task 5.3 checks). Rates are 1 (the official game; the reference server runs its own). No importer
command: values in code are not a data file to convert, and the tables are short. The synthetic content's file holds
invented values of the same shape.

## 17. `specialists.toml` and `companions.toml` (format 4)

Server data the client does not hold (D125 of [`../../plan/phase-6.md`](../../plan/phase-6.md)), converted **once**
from the reference server (D69's rule), then ours and edited by hand. Each file has two kinds of section:

- **The tables in its code**, written **by hand once** (as `progression.toml`, §16), each value from the method the
  table below names. No importer command: values in code are not a data file to convert.
- **The lists in its data**, converted by `importer reference-data` (`tools/importer/src/tables.rs`) into the
  destination's existing file: it replaces those sections and keeps the hand-written ones (a destination without the
  file is not written, and the report says so). The content repository ran it once into a scratch copy and took the
  two files from it (its `spawns/` and `drops/maps.toml` are ours and not converted again).

| Section | From | Reference |
|---|---|---|
| `specialists.toml` `[transform]` | code | its delay manager (the 2 s bar), its transform handler (refused within 2 s of a skill; turning back within 3 s), its turn-back handler (10 s: owner question 3, the official game waits 30 s) |
| `[points]` drain and `sp` timings, `no_drain_cards` | code | its character system's point drain (every 1 s while a skill was used within 15 s; `sp` every 5 s; buff 115, the rainbow energy, stops it: the only one) |
| `[points]` `max_normal`, `max_additional` | data | `game_min_max_configuration.yaml` (`max_sp_base_points`, `max_sp_additional_points`) |
| `[free_points]` | code | its specialist point algorithm (`(level − 20) × 3` above level 20, the upgrade's bonus +1 … +20; the level cap 100 to +15, then 105 … 120) |
| `[costs]`, `[effects]` | code | its point-to-level tables per kind and its damage, defence, element and HP/MP getters, row by row (format.md question 20) |
| `[bonuses]` | code | its specialist stats component (the bonuses at levels per kind) |
| `[experience]` tables, `low_level`, `character_job_*` | code | its character algorithm's specialist experience (normal, fun, side job: `5,000 + level × 10,000`), its experience extension (×10 to card level 9, ×5 to 17; the character's job experience 0 below card level 20, half from it) |
| `[experience]` `max_level` | data | `game_min_max_configuration.yaml` `max_sp_level` |
| `[[wings]]` | data | `sp_wing_info.yaml` (design → buffs, every one permanent) |
| `companions.toml` `[limits]` `max_level`, `max_loyalty` | data | `game_min_max_configuration.yaml` (`max_mate_level` 110, `max_mate_loyalty` 1,000) |
| `[limits]` the rest | code | its level-up handler (+100 loyalty), its `ptctl` handler (20 cells) |
| `[[stats]]` | code | its battle-entity algorithm's per-race tables (HP, MP, attack, hit rate, dodge, defence; the objects' race 8 fixed HP 7 and MP 4) |
| `[experience]` | code | its character algorithm (the level table to 109, × 0.05 for pets, × 0.2 for partners), its experience extension (the owner's multipliers), its experience handler (the shares) |
| `[revival]` savers, amounts, `delayed_delay_ms` | data | `game_revival_configuration.yaml` `mate_revival_configuration` |
| `[revival]` the rest | code | its mate system (instant revival after 1.5 s with full HP and MP), its revive handler (half HP and MP), its death handler |
| `[regeneration]` | code | its mate system (every 2 s, 1.5 s resting; out of combat 4 s after a hit, 2 s after a skill; +20 standing, +50 resting) |
| `[partner_gear]` | code | its partner equip handler (the six weapons and six armours; heroic items need level 80) |
| `[partner_cards]` bars, cooldown, learning, agility, scales, `ranked_buffs_from` | code | its delay manager (5 s), its partner turn-back handler (30 s), its skill-learning handler (level 30, agility 100), its kill bonus handler (+2 within 15 levels, +1 within 30), its rank scales (0.3 … 2.5), its buff handlers (cards from 2,000 ranked) |
| `[partner_cards]` rank chances | data | `partner_specialist_skill_roll_configuration.yaml` |
| `[[partner_card]]` | data | `sp_partner.yaml` (`buff_id`) and `partner_specialist_basic_configuration.yaml` (`attack`), by morph |
| `[[pet_buffs]]` | data | `mates_buffs.yaml` |

- **Every input is required** (the seven files of `systems/` above): a missing file, a key missing or out of range
  fails the command, nothing written. A wings or pet buff card, a pet or a saver the destination lacks is left out and
  listed; a wings design or a pet left without a card too; a partner card with neither a buff nor an attack effect is
  not written.
- **Not converted:** the partner cards' names (`sp_partner.yaml` `name`, the reference's own keys), the loyalty lost at
  a companion's death (`loyalty_death_penalization_*`: disabled in the reference's code, D122). The card upgrade
  tables, the +18 to +20 upgrade buffs and the +20 blessing are format 5's (§18).

**Run on the owner's data (2026-12-06, content `ecd6d5f`):** written: pools 10,000 and 1,000,000, card level 99,
41 wings designs, mate level 110 and loyalty 1,000, the 7 rank chances, 22 partner cards (buffs and basic-attack
effects), 40 pets with buffs, the savers 10016, 2089 (pets) and 10050, 2329 (partners), 5 × 1012 delayed. Left out
(cards, pets the client lacks: the reference's own or newer cards): 62 wings cards, so 42 designs without a card
(the angel, demon, fire and ice wings 1–4 among them: cards 4514–4521), 4 partner card buffs (4693, 4700, 4707,
4714), 19 pet buff cards (their 19 pets then without a buff), 7 pets (10000–10006). Not converted: 37 partner card
names, the loyalty lost at death (2 keys). `game-data` then wrote 227 specialist skills' card levels, 7 xp tables, 7
kept-on-change cards and the renegade's fairy elements; `importer check` accepts the folder. Keyed by the item `morph`
(below) no specialist skill is of no card (0 gaps; 30 when 6.1 keyed them by `specialist.morph`).

**Which morph ties a skill to its card: the item `morph`** (`INDEX` 5; task 6.3, checked on the full content
2026-12-06). A player card's item `morph` is its `specialist.morph` (`DATA` 12) + 1, and a card's skills have the item
morph as `upgrade_type` and 31 + it as class: card 900 (item morph 1, `specialist.morph` 0) has skills 800–810 of
`upgrade_type` 1, class 32; card 901 (item morph 2) has 811–821 of `upgrade_type` 2, class 33 (the reference server
picks a card's skills by its item `Morph`). Keyed so, every one of the client's player specialist skills (class above
31) is a card's: the 30 skills of `upgrade_type` 29, 35, 42, 49, 58 that 6.1's key by `specialist.morph` left without
a card (the angler's, the chef's) are the angler 4562 and 8429's and the chef 4580, 4486, 8569, 8580, 8892's.

### The new fields of `game-data` (format 4)

`importer game-data` writes them with the client's rows (a re-import keeps them):

- item `specialist.element` of a player card: its highest resistance (the first of fire, water, light, shadow on a
  tie; neutral when none is above 0), or the reference server's forced element (901 fire, 903 water, 906 and 909
  light: `gamedata::item::FORCED_ELEMENTS`); a partner card's is its row's.
- item `specialist.xp_table`: `fun` for 900, 907, 4099, `side_job` for 4562, 4575, 8429, 8438 (the reference server's
  card lists), else `normal`.
- item `specialist.fairy_elements`: light and shadow for the renegade card 4489 (the reference server's one exception).
- skill `specialist_level` (player skills of a class above 31): by the place among its class's skills in file order
  when its number is at most the first's + 10 (places 0–5: 0, then 4, 8, 12, 16, 20), else its own `level`; then the
  reference server's overrides (the angler's, the draconic fist's and the renegade's skills:
  `gamedata::skill::SPECIALIST_LEVELS`). Every skill of the class counts for the places, whatever its kind.
- card `kept_on_specialist_change`: cards 4310–4316 (the Act 10 owner-only equipment buffs, the reference's only
  "not removed on specialist change" flag); every `saved` and `kept_on_death` card survives a change as well (the
  reference keeps its "big" buffs), so the definition derives it from them.

## 18. Format 5: dialogs, shops, recipes and the upgrade tables

Task 7.1 of [`../../plan/phase-7.md`](../../plan/phase-7.md) (D131–D150). Three sources, each converted once (D69's
rule) and ours from then on but the dialogs, which are the client's and re-imported.

### `importer game-data`: `npctalk.dat` → `dialogs.toml`

The record `npctalk.dat` of `NSgtdData.NOS` (`gamedata::dialogs`), text lines decoded as the other records (§1):
`% <id>` starts a dialog; `t`, `s`, `c` are its title, pages and text (the client draws them, not kept);
`b <text>  . <action>` is a button. Of the actions, `n_run <kind> <arg> …` and `shopping <tab> …` go to the server and
are kept, each once per dialog, sorted; `n_talk <page> …` turns a page on the client and is counted, not kept; any
other first word is counted by word. An action's `&@…` suffix is a comment of the client's authors (`n_run 13 0&@`):
dropped. A `%` line whose value is not a number is a line its authors commented out (`% c`, `% //c …`): counted and
skipped, the lines after it staying in the dialog before. A dialog number twice, or a button before any dialog, fails
the import; a button whose numbers do not read is listed (`unread`). `dialogs.toml` is replaced whole (`OWNED`).
*Source:* the client's file; what the reference server answers for `n_run` and `shopping` (D131–D133).

The record `shoptype.dat` of the same archive (`gamedata::dialogs::signs`, every import too) goes into the same file
as `[[sign]]` tables: each line `<sign> <service> …` (up to six services), lines starting with `#` are its authors'
comments (the list of service names, the shop each sign is for), `~` ends it. A service twice is kept once; a sign
twice, or a line that is not numbers, fails the import; a file without a sign fails it too (a re-import would remove
them all). The owner's client: 128 signs. *Source:* the client's file (council P7A N1: the dialogs' `shopping <n>`
names the sign, and the upgrade, rarity, sum, jewellery, specialist and production windows are its service tabs).

### `importer reference-data`: shops and recipes

- **Shops** (`shops.rs`): an NPC placement's `item_shop` or `skill_shop` mapping becomes its `[[shop]]` in
  `shops/<map>.toml`: `name`, `menu_type` → `menu`, `shop_type` → `sign`, each of `tabs` a `[[shop.tab]]`
  (`shop_tab_id` → `tab`, 0 when absent; tabs of one number merged), `item_vnum` (and `price`, kept only when written)
  or `skill_vnum` rows in order. A shop follows its placement: a placement left out (§15) leaves its shop out
  (listed), a renumbered one takes its shop to its new number. A placement with both keeps the skill shop (none in
  the reference data). A row whose item or skill the content lacks, or whose price is not above 0, is left out and
  listed; a tab left empty goes, a shop whose tabs all went too; a shop written without a tab is a sign only and kept.
  `shops/` is replaced whole (`reference::OWNED`).
- **Recipes** (`systems/recipes/*.yaml`): `recipes`, each `item_vnum` → `item`, `quantity` → `amount`,
  `producer_item_vnum` → `producer_item` or `producer_map_npc_id` → `npc`, `items` → `materials`; numbered from 1 in
  file and list order. A producer NPC is mapped through the conversion's own numbers: a reference number that several
  placements had (renumbered, §15) is ambiguous and left out, as is one whose placement is not converted; an item or
  material the content lacks, an amount of 0, or a recipe without materials is left out. Without a recipes folder,
  `recipes.toml` is kept.

### `importer reference-data`: the upgrade tables (`economy.rs`)

Each upgrade file also holds tables that live in the reference server's code (the scrolls, amulets and protection
items, the cellon chances, identification and application, free scrolls, the blessing, the wings looks): those are
**written by hand once** in the destination (`format.md` §2 names each value's source) and kept. The conversion
replaces only the tables the reference data holds, in a destination file that exists (a missing one is not written and
the report says so; its hand-written tables come first). A reference file that is absent leaves its part as the
destination has it (a rune side's steps included). Every item a converted row names must be in the content, else the
command fails, nothing written. The items the reference's code names for a row are constants of `economy.rs`: the
cella 1014, the soul gems 1015 (below +5) and 1016, river sand 1027, the feather 2282 and full moon 1030, the limited
card scrolls 9463 and 9464 (tried before 1363 and 1364), the cellons 1017–1026.

| Reference file (`systems/`) | Becomes |
|---|---|
| `upgrade_normal_item_configuration.yaml`, `upgrade_phenomenal_item_configuration.yaml` | `upgrades/equipment.toml` `[[upgrade]]`, `[[upgrade_heroic]]`: `up_fix` → `fixed`, `up_fail` → `fail` (the heroic file's in parts of 1,000, × 10: its +9 row succeeds 1 %, read as parts of 10,000 90 %; council P7B U8), `gold`, `cella` and `gem` → `materials` |
| `gambling_configuration.yaml` | `[rarity]` `gold` (`gold_price`), `materials` (`cella_used`), `success` (`gambling_success`), `weights` (`gambling_rarities`) |
| `item_sum_configuration.yaml` | `[[sum]]` (`success_chance` in percent × 100; `river_sand`) |
| `perfume_configuration.yaml` | `[perfume]` bands (a band without a row is not written: none perfumes there); the heroic bands from its code |
| `carve_rune/carve_rune_{weapon,armor}_upgrade_configuration.yaml` | `upgrades/runes.toml` `[carving]` (`item_level_minimum`, `needs_hero`, `premium_scroll_chance`, `super_premium_scroll_chance` when written) and `[[step]]` (`upgrade` → `level`, `fail`, `ruin`, `gold`, `required_items`) |
| `cellon_configuration.yaml` | `upgrades/cellons.toml` `[[cost]]` (`cellon_level`, `price`) |
| `tattoo/tattoo_add_configuration.yaml`, `tattoo/tattoo_upgrade_configuration.yaml` | `upgrades/tattoos.toml` `[learn]` `gold`, `materials`; `[[step]]` |
| `sp_upgrade_configuration.yaml` | `specialists.toml` `[[upgrade]]` (`sp_upgrade_range.minimum` → `upgrade`, `sp_level_needed` → `level`, `success_chance`, `destroy_chance`, `gold_needed`, feathers and full moons, `special_items_needed` → `souls` by group, `scroll_vnum` → `scrolls`) and `[[card_group]]` |
| `sp_perfection_configuration.yaml` | `[[perfection]]` (percents × 100), `[perfection_weights]`, `[[stones]]` and their groups |
| `sp_upgrade_buff_configuration.yaml` | `[[upgrade_buff]]` (a card the content lacks left out and listed) |
| second reference server: `shell_upgrade_configuration.yaml`, `shell_option_type_configuration.yaml` | `upgrades/shells.toml` `[[upgrade]]` (`upgrade` → `weight`, `ruin` → `downgrade`), the powerful mode's `success_bonus`, `gold_reduction`, `keep_materials`; each option's `upgrade_bonus` by its code (the comment of its `- id:` line) |

- **Card groups**: one group per distinct `sp_vnums` list, named by role and order (`souls_1`, `stones_3`); the cards
  the content lacks are left out of a group and listed; a soul row without `sp_vnums` applies to every card.
- **The second reference server** is the optional third argument (owner question 2 of the phase 7 plan): only its
  shell upgrade is read. Without it, the shell upgrade is not converted and the report says so.
- The destination files are rewritten whole in the compact form of §17 (sections, then lists of rows), their header
  comment kept: the first conversion reorders the hand-written keys alphabetically.

**Run on the owner's data (2026-12-07, content `1570cf5`):** first the hand-written tables (`format.md` §2) and
`[economy]`, `content.toml` format 5; then `game-data` into a scratch copy (only `dialogs.toml` changed: 4,506
dialogs, 1,529 with a server action, 2,356 `n_run` and 97 `shopping`, 1,643 page turns not kept, 38 lines commented
out), then `reference-data` with the second folder into another, and the new and changed files taken (`spawns/` and
`drops/maps.toml` came out equal to the content's, so the shops' NPC numbers are the content's):

| | Converted | Left out |
|---|---|---|
| shops (90 in the reference data) | 87 on 22 maps: 34 item shops, 3 skill shops, 50 signs only; 744 rows (533 items, 211 skills) | 3 on NPCs not placed (maps 2111, 2112 and 2631) |
| recipes (10) | 10 (5 at NPC 1892, 5 with producer item 1035) | none |
| equipment | upgrade 10 and heroic 10 rows, rarity success 11 and weights 8, sum 6, perfume 7 bands and 44 heroic | the band of levels 1–24 (no row) |
| runes, cellons, tattoos | 42 carving steps, 10 cellon costs, 9 tattoo steps, learning's gold and 5 materials | none |
| specialist cards | 20 upgrade steps, 10 perfection steps, 11 stones, 14 card groups | the upgrade buffs 4516–4518 (not in the client) |
| shells (second server) | 8 upgrade steps, `upgrade_bonus` on all 80 options | none |

`importer check` accepts the result (`economy: 4506 dialogs; 87 shops (533 item rows, 211 skill rows); 10 recipes;
upgrade rules: present`); the gap list gains the dialogs placements name that `dialogs.toml` lacks (10: 9, 99, 999,
20007, 20010, 20011, 20014, 20015, 20016, 20020; the reference data's own numbers, which the client has no dialog
for: a warning, `format.md` §3). Tests: `tests/gamedata.rs` (dialogs), `tests/reference.rs` (shops, recipes, every
table, the second folder).

## 19. Format 6: the family upgrades, families and NosBazaar

Task 8.1 of [`../../plan/phase-8.md`](../../plan/phase-8.md) (D168). The client holds the family upgrade items;
the reference data holds the family and NosBazaar configuration, converted once (D69's rule) and ours from then on;
`social.toml`, `progression.toml` `[groups]` and `world.toml` `[[chat_links]]` hold what only the reference servers'
code holds, written by hand once (`format.md` §2 names each value's source).

### `importer game-data`: the family upgrades' `DATA`

The client's items 9679–9697 (`INDEX 1 4`, icons 2501–2506: Salim's family upgrades) read `DATA` as
`[minFamilyLevel, previousVnum, type, level]` (the reference servers' family upgrade buy handler reads the same
positions): `family_upgrade = { min_family_level, requires, kind, level }`, `requires` none for 0, `kind` from the
type (0 attack and defence, 1 food, 2 teleport, 3 potion, 4 warehouse, 5 members: `FamilyUpgradeKind::from_code`),
`level` the client's + 1. A type no code names writes no field and keeps the row (`unknown.data`). Nothing else in
`Item.dat` marks them: the range is the client's (`gamedata::item::FAMILY_UPGRADES`). Before format 6 the importer
read their `DATA` as a special item's usage (`usage = { effect = <min level>, value = <level> }`), which none was.

The NosMerchant medals (5060–5062, 9066–9068: `INDEX 1 4` and `9 4`) hold nothing the server reads: `DATA` all 0. Their
days and tier are the reference's item reader's own (effect 1003 gold 30 days for 5060 and 9066, 1004 silver 7 days
for 5061 and 9067, 1 day for 5062 and 9068): `bazaar.toml` `[[medal]]` writes them.

### `importer social-data`: `families.toml` and `bazaar.toml`

`importer social-data <reference-content-dir> <content-dir>` (`social.rs`) reads two files of the reference data and
replaces only the values they hold; the rest of each destination file is kept, or, without the file, is the official
values (`FamilyRulesDoc::default`, `BazaarRulesDoc::default`). Both files must exist with every key, else nothing is
written; the result must load (`publish::replace`).

| Reference file (`systems/`) | Becomes |
|---|---|
| `family_configuration.yaml` | `families.toml` `[create]` `fee` (`creation_price`), `party_size` (`creation_group_members_required`), `name_min_chars`, `name_max_chars`; `members.max_deputies` (`deputy_limit`); `members.rejoin_cooldown_hours` (`time_between_family_rejoin`, a time span `d.hh:mm:ss` of whole hours); `experience.levels` (each level's `experience_range.minimum`, the levels 1, 2, 3, … in order); `[[upgrade]]` (`upgrade_type` → `kind` by the reference's names, `upgrade_level` + 1, `value`) |
| `bazaar_configuration.yaml` | `bazaar.toml` `without_medal.max_listings` (`maximum_listed_items`), `page_size` (`items_per_index`), `request_throttle_ms` and `list_throttle_ms` (`delay_server_…` and `delay_client_between_requests_in_secs` × 1,000) |

Not converted, listed in the report: `creation_is_group_required` (false there; the client's text requires the party),
`keeper_limit` (999: no limit), `default_membership_capacity` (20: stored by the references, never the limit, which
is 50 without an upgrade), `maximum_listed_items_medal` (90: the client's text 11840 says 100). The three reference
servers' family and bazaar configurations are the same files (research 2 §0): one is read. Written in the compact
form of §17, keys in alphabetical order.

**Run on the owner's data (2026-12-07, content `e6af0d7`):** `content.toml` format 6 and `progression.toml` `[groups]`
by hand, `world.toml` `[[chat_links]]` (1 → 228 colour 30, 228 → 1 colour 31) and `social.toml` by hand; then
`game-data` from the owner's client (only `items/09.toml` changed: the 19 family upgrades gained `family_upgrade` and
lost a usage and an `unknown.data` row each), then `social-data`: `families.toml` (fee 200,000, party 3, names 3–20,
2 deputies, 24 h, 20 levels, 19 upgrade levels) and `bazaar.toml` (page 30, throttles 1,000 and 3,000 ms, 30 listings
without a medal; the rest the official values). `importer check` accepts the result (`social rules: present; family
rules: present; bazaar rules: present`), the gaps unchanged. Tests: `tests/gamedata.rs` (the family upgrades'
`DATA`), `tests/social.rs` (the conversion, the kept values, the official values, the refusals).
