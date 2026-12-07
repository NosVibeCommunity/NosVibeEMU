# Companions: records, mates on the map, persistence and packets

The companions system (`crates/systems/companions`, task 6.4; plan D116, D117, D118 for the places, D126–D128): a
player's pets and partners, the team that follows its owner across maps, the client's orders, the team actions of
`n_run 4`, the mate windows and the party list. Stats, partner equipment and partner cards are task 6.5's
(`stats.md`, `partner-cards.md`); combat, experience, death and revival task 6.6's.

"Ref" is the reference server; "ours" marks a rule no source settles, decided here.

## 1. State

| Rule | Source |
|---|---|
| **The record** (`world::Companion`) is on its owner: `Player::companions: Option<Box<Companions>>`, `None` for a character without companions (the box costs the player 8 bytes). It holds the kind and slot (its key), the monster, level, experience, loyalty, HP, MP, the name its owner gave it (`None`: its monster's), the team mark and the skin. It is the only copy of what is saved | plan D117 |
| A companion is a **pet** (kind code 1) or a **partner** (kind code 0); slots are per kind: pets 0 to 89, partners 0 to 31 (the client's windows: 9 pages of 10 pets, 32 partner slots) | ref: the mate type enum (partner 0, pet 1), the pet slot; ours: the partner bound (the partner places of migration 0005, §2) |
| A character has at most `max_pets` pets and `max_partners` partners (`characters.extra`, default 10 and 3: `MateLimits`); a slot at or above its kind's limit is refused | plan D117; ref (the free slot below the maximum) |
| **At most one pet and one partner in the team** (`Companions::set_team`, `insert`, `restore`: the second team mark of a kind is dropped on restore) | plan D117; ref (one team member per mate type) |
| **A mate** (`world::Mate`) is a team member standing on its owner's map instance: owner, record key (kind and slot), client ID (the instance's counter), cell, direction, sitting, `Option<Box<Effects>>` (buffs, task 6.6), `Option<Box<StatSheet>>` (task 6.5). It holds no saved value: level, experience, loyalty, HP and MP are read from the record it names (`World::mate_record`). 40 bytes (`mate_entity_bytes`, budget 128) | plan D117, D128 |
| The record names its mate (`Companion::mate`, never saved): kept by `World::spawn_mate`, `remove_mate` and `remove_player` | ours |
| `Entity::Mate(MateKey)` and `Local::Mate`: a mate is in the spatial index and found by its client ID as an NPC-kind entity (`EntityKind::Mate`) | plan D117 |
| **The kennel**: a record without a mate is in the kennel (Miniland is a later phase: owner question 2). A team member is off the map while its owner is between maps, dead in task 6.6's sense, or its monster is gone (§8) | plan D117 |
| **Timers are data**: `n_run 4`'s bar is a time on the records' owner (`Companions::delay: Option<TeamDelay>`: which companion, summon or send back, when the bar ends), read when the client's answer comes; nothing is scheduled. Not saved; a recording keeps it (format 12) | ours, as the specialists' bar |

## 2. Persistence

| Rule | Source |
|---|---|
| **Migration 0005** (contract): table `mates` (`character_id`, `kind` 0 or 1, `slot` (partner 0–31, pet 0–89), `vnum` (`bigint`, a monster number's whole `u32` range, as `items.vnum`), `level` 1–255, `xp` ≥ 0 (`bigint`), `loyalty` 0–65535, `hp`/`mp` 0–4294967295, `name` `NULL` or 1–30 characters, `in_team`, `skin` 0–65535), primary key `(character_id, kind, slot)` | plan D117 ("unique per character and slot": ours per kind too, as the client numbers slots per kind) |
| A partner's equipment lives in `items.place` `200 + slot × 8 + part` (part: weapon 0, armour 1, gloves 2, boots 3, specialist card 4), slot `0`: `ItemPlace::Partner { mate, part }`; the check of `items.place` takes those places only | plan D118 |
| The companions are written inside the character's versioned save, like its items: a save that carries them (`CharacterSnapshot::mates: Some`) replaces every row of the character (`DELETE` then one `INSERT … UNNEST`); `None` leaves them. A stale save (version at or below the stored one) writes none of them | plan D117; as items (`../world/saves.md`) |
| The rows are checked before anything is written (`persistence::check_mates`): a slot twice or beyond its kind's, two team members of a kind, level 0, a name empty or above 30 characters, experience above `i64::MAX`: the save is refused naming the column, nothing of it written. The team rule is checked here, not by a partial unique index: the save rewrites every row, so a swap of the team mark is one save | ours |
| The memory store keeps the same rows and rules; the shared repository suite (`persistence/tests/mates.rs`) runs on both | brief |
| `characters.extra` `max_pets` / `max_partners` become `Progress::mate_limits` (`runtime::convert`) | plan D117 |
| **Not saved**: mates' cells and directions (they join next to their owner), sitting, the bar | plan ("Not saved") |

## 3. Moving with the owner

| Rule | Source |
|---|---|
| **Map join** (`MapJoinSlot::Mates`, after `Players`): each living team member whose monster the version defines and that stands on no map is placed next to its owner: a partner at (x − 1, y + 1), a pet at (x + 1, y + 1); when that cell is not walkable, on the owner's own cell. Each placement raises `Event::MateJoined` | ref: the mate's teleport near its character (the owner's cell when the cell is blocked); plan D117 ("nearest walkable cell": the reference's owner cell is walkable, so taken) |
| Then the joiner gets every mate of the map (`in 2`, table order; an invisible game master's mates are left out for the others), its own mates' `ctl` and `cond`, its windows again when a member was placed (`p_clear`, `sc_p`, `sc_n`: their IDs are the map's), and when it has a team on the map or a group the party list (`pinit`, then each `pst`; a group's members after the mates: [`../social/groups.md`](../social/groups.md) §4) | ref: map join's party information (`pst`, then per living team member teleport near, `in`, `ctl`, `cond`, then `pinit`); ours: `pst` after the mates (the reference's mates keep their IDs, ours are the map's), windows again |
| The slot is idempotent: a `mapclear` redraw (`Request::RefreshEntities`) runs it per player (`MapJoinSlot::is_entity`, not shared) and places nobody twice | ours |
| **The others** see the joiner's mates after its `in` (`Event::JoinedMap`, the companions system after presence): `in 2` to the instance but the joiner | ref: map join (the mates after the player) |
| **Leaving** (`Event::LeftMap`): the owner's mates leave its map with it; the players left there get `out 2 <id>` (none for an invisible game master's) | ref: map leave event |
| A game master turning invisible (`VisibilityChanged`): the others of its map get its mates' `out 2`; turning visible again, their `in 2` (it keeps seeing them). A map's redraw (`mapclear`) leaves an invisible game master's mates out for the others, as a join does | ref: the game master's `invisible` command (`out` to the others, `in` again); its map join (no invisible game master's entities to the others); council P6B |
| A **portal or teleport to a map**, a **revival on another map**, a **rejoin** are map changes: leave then join | engine (`../world/entry.md`) |
| A **teleport on the owner's own map** (`tp`) keeps the mates where they are | engine; ref (a teleport on the map moves the mates only when asked to) |
| **Logout**: the final save carries the records (`mate` key dropped); `LeftMap` takes the mates off (`out 2`); `World::remove_player` removes any left | engine |
| A **channel move** saves then leaves: the records go with the save, the team joins next to its owner on the other channel | plan D117 |
| The **owner's death**: its mates stay where they are while it is dead; its revival in place keeps them, a revival on another map is a map change | ref (nothing moves the mates at death); `../combat/death.md` |
| **Follow**: the client walks the team after its owner and sends each step (`ptctl`, at most `order_distance` cells from the mate's cell here); a mate slower than its owner trails behind. The server never moves a mate on its own (no follow teleport), however far behind it is | ref: its mate system (a pet's or partner's cell changes only on `ptctl`, a map change, a revival; only the summoned wolf is teleported back); the client's `ptctl` while its owner walks (play-test log, 2026-12-06: one mate step per order, the mates trailing); owner's play test 6 (2026-12-06: our follow teleport at 20 cells yanked a mate slower than its running owner over and over) |
| Mates are not shown across a map link (the linked instance's players do not see them) | ours (open question 3) |

## 4. Packets

Every field, in order; "id" is the mate's client ID on the map.

### `in 2` (a mate)

`in 2 <vnum> <id> <x> <y> <dir> <hp%> <mp%> 0 0 3 <owner> 1 <sitting> <morph> <name> <kind + 1> -1 0 0 0 0 0 0 0 0 0 0 0`

| Field | Value | Source |
|---|---|---|
| 1 | `2` (NPC kind) | ref: the mate's `in` (NPC packet) |
| 2 | the companion's monster | ref |
| 3 | id | ref |
| 4–6 | cell, direction | ref |
| 7, 8 | HP, MP in percent of the maxima (its sheet's once task 6.5 builds it, its monster's until then): 0 at none, at least 1 while any is left, at most 100 | ref (as a player's) |
| 9, 10 | `0`, `0` (faction) | ref |
| 11 | `3`: owner kind (a character) | ref (`OWNER_KIND`) |
| 12 | the owner's character | ref |
| 13 | `1`: no entry effect | ref (`NoEffect` 1) |
| 14 | sitting `0`/`1` | ref |
| 15 | form: the skin, else `-1` (the partner card's morph: task 6.5) | ref (card morph, skin, −1) |
| 16 | `@` (the client's own name of the monster); a custom name without spaces (none are made yet: open question 4) | ref |
| 17 | kind + 1: `1` partner, `2` pet | ref (`Unknown16` = mate type + 1) |
| 18–29 | `-1`, then eleven `0` | ref (the NPC packet's time-space tail) |

The partner transformed by its card (`PartnerCardIn`, 25 fields: its card's morph and name, its three skills and rank
S markers 4237–4239) is in `packets` already; task 6.5 sends it.

### The owner's packets

| Packet | Fields | Source |
|---|---|---|
| `ctl 2 <id> 3 0` | the client drives the mate | ref: the mate control packet (visual type 2, `3`, `0`) |
| `cond 2 <id> <cannot attack> <cannot move> <speed>` | its sheet's `cannot_attack` and `cannot_move` states (its buffs) and speed (its monster's, a transformed partner's card's, its buffs') | ref: the mate's `cond` (the battle entity's `CanAttack`, `CanMove`, speed); council P6B |
| `pst 2 <id> <kind> <hp%> <mp%> <hp> <mp> 0 0 0 <buffs>` | kind: partner 0, pet 1; each running buff `card.level` followed by a space (none: the line ends with the space before the field; buffs on mates are task 6.6's) | ref: the mate `pst` and its template |
| `pinit <n> <entry>…` | entry `2\|<id>\|<kind>\|<level>\|<name>\|-1\|<vnum>\|1\|0\|1\|0`; the name `^` for every space (its own, else its monster's text in English); partner first; then a group's members (`1|…`, [`../social/groups.md`](../social/groups.md) §1), one builder for both systems (`game_api::party`) | ref: the party list (`pinit`, the mate sub-packet) |
| `p_clear` | empties the mate windows | ref (`p_clear`, then `sc_p`, `sc_n`) |
| `sc_p_stc <pet pages> <partner slots>` | `max_pets / 10 − 1`, `max_partners − 3` (a new character: `0 0`) | ref: the slot count packet |
| `sc_p` (40 fields) | slot, vnum, window id (§5), level, loyalty, experience, attack kind (melee 0, ranged 1, magic 2), attack upgrade, damage min and max, hit rate, critical chance and damage, defence upgrade, melee defence and dodge, ranged defence and dodge, magic defence, element, fire, water, light, dark resistance, HP, most HP, MP, most MP, team mark, the experience its level needs (`companions.toml` `[experience]`; `0` at the highest level), can pick up (`0`), name, summonable, seven `0` | ref: the pet window packet; its note on fields 33–39 (the client drops a pet without them) |
| `sc_n` (28 fields) | slot, vnum, window id, level, loyalty, experience, weapon and armour `<vnum>.<rarity>.<upgrade>`, gloves and boots `<vnum>.0.0` (each `-1` when none), `0`, `0`, attack kind, the weapon's upgrade, damage min and max, hit rate, critical chance and damage, the armour's upgrade, melee defence and dodge, ranged defence and dodge, magic defence, element, the four resistances, HP, most HP, MP, most MP, team mark, the level's experience, name, form (`-1`), summonable, card `<vnum>.<agility>` or `-1`, its three skills `<skill>.<rank>` (`0.0` for an empty slot; `-1 -1 -1` without a card), `0`, `0`, the card's upgrade | ref: the partner window packet |

The fighting numbers come from the companion's sheet once task 6.5 builds it; until then from its monster's shared
sheet (`Ctx::monster_sheet`), so the window is never blank. A new companion has its monster's maxima as HP and MP
(6.5 replaces them with its own sheet's).

### The map's packets

| Packet | When | Source |
|---|---|---|
| `out 2 <id>` | a mate leaves the map (its owner leaves, goes back to the kennel, is removed, its monster removed) | ref |
| `mv 2 <id> <x> <y> <speed>` | an accepted `ptctl`, to the instance but the owner (its client moved it) | ref: `ptctl` (movement broadcast except the sender) |
| `rest 2 <id> <0/1>` | a `rest` with a mate entry | ref: the mate rest event |
| `dir 2 <id> <dir>` | a `dir` with a mate entry | ref: the direction handler |
| `say 2 <id> 2 <text>` | `say_p` (colour 2: mate) | ref: `say_p` handler, chat colour "mate" 2 |

## 5. Window IDs

| Rule | Source |
|---|---|
| A team member on the map is named in its window by its client ID. A companion in the kennel has no entity: its window carries `0x7000_0000 + kind × 256 + slot` (a pet in slot 1: 1879048449), far above any client ID an instance gives and below `i32::MAX` (the client reads entity IDs as signed 32-bit numbers); `n_run 4` reads it back, among the player's own companions only | ours (the reference numbers every mate from one counter for its whole life; open question 1) |
| The windows are sent at world entry (the `Companions` entry slot: `sc_p_stc`, each pet's `sc_p`, each partner's `sc_n`), again at a map join that placed a team member, on `npinfo`, and after every team change | ref: character load (slot counts, pet list, partner list); `npinfo` handler (`p_clear`, the page's pets, `sc_n`) |
| `npinfo <page>`: `p_clear`, the pets of the page (slots `10 × page` to `10 × page + 9`; all without a page), every partner | ref |

## 6. The client's orders (D116: no server AI)

| Order | Rule | Source |
|---|---|---|
| `ptctl <map> <n> {<id> <x> <y>}` | for each triple naming one of the player's mates on its map: skipped when dead; the owner gets its `cond`; skipped when it may not move (its `cannot_move` state), the cell is not walkable or more than `order_distance` (20) cells (octile, rounded down) from the mate; else it moves and the others get `mv 2` at its sheet's speed. Triples to the end of the line, at most 4; another ID is skipped | ref: `ptctl` handler (alive, may move, the cell not blocked, distance at most 20, `cond` first); plan D116 |
| `say_p <id> <text>` | one of the player's mates says its first 60 characters to the map, the player included; nothing for an empty line or another ID | ref: `say_p` handler (cut at 60) |
| `rest <n> {<kind> <id>}` | a mate entry naming the player's own mate sits it as the player when a player entry came before it on the line, else toggles; the map gets `rest 2` (an invisible owner: itself) | ref: sit handler and mate rest event |
| `dir <dir> 2 <id>` | the player's own mate faces the direction; the map gets `dir 2`. Another ID: `NotNow` | ref: direction handler |

Not checked yet (task 6.6): the mate's 4 s after a skill or a defence before it may sit (ref: mate rest event), a
mate that may not move.

## 7. `n_run 4` (team actions) and the commands

`n_run 4 <action> 3 <id>`: the player's companion named by its window ID; nothing for a dead one or another run kind.

| Action | Rule | Answer | Source |
|---|---|---|---|
| 2, 3 | the Miniland's (company or send back, stay) | nothing outside it | ref (returns outside the owner's Miniland) |
| 4 (team member) | asks | `qna #n_run^4^5^3^<id> Do you want to send your NosMate back to the Miniland?` | ref (`PET_DIALOG_ASK_SEND_BACK`) |
| 5 (team member) | the bar: `TeamDelay` 3000 ms | `delay 3000 10 #n_run^4^6^3^<id>` | ref (delayed action 3 s, guri "send back" 10) |
| 6 (team member, its bar over) | back to the kennel: `out 2` to the map, out of the team, the windows and `pinit` again, `CompanionChanged` | `say … 11 <text>` and `msg 0 <text>`: `Your NosMate has returned to the Miniland.` (pet), `Your Partner has returned to the Miniland.` (partner) | ref (`PET_MESSAGE_KICKED`, `PARTNER_MESSAGE_KICKED`, chat red and middle) |
| 7 (kennel, its monster defined) | another of its kind in the team: refused; else the bar | refused: `say … 11` and `msg 0 Your NosMate is already in the team.`; else `delay 3000 11 #n_run^4^9^3^<id>` | ref (`PET_MESSAGE_ALREADY_IN_TEAM`; guri "summon" 11) |
| 9 (kennel, its bar over) | above the owner's level (a game master excepted): `msg 0 Your NosMate's level is higher than yours!`; another of its kind in the team: as 7; else it joins the team next to its owner (`in 2` to the map, `ctl`, `cond`, windows, `pinit`, `pst`, `MateJoined`, `CompanionChanged`) | | ref: summon event (`PET_SHOUTMESSAGE_HIGHER_LEVEL`) |

A bar is used once: the second answer does nothing. Summoning from the kennel needs no scroll until the Miniland
exists (`summonable` is `1` for every kennel companion; open question 5).

| Command | Rule |
|---|---|
| `mate.add` (`mate`) `<vnum> [level] [pet\|partner] [team\|kennel] [player]` | the lowest free slot of its kind; level 1 by default, up to `limits.max_level`; full loyalty; HP and MP its monster's maxima; in the team unless `kennel`, another of its kind in the team or its level above its owner's (`team` then refuses) |
| `mate.remove <kind> <slot> [player]` | off the map first; refused while a partner wears equipment (taken off first: task 6.5's rules) |
| `mate.level <kind> <slot> <level> [player]` | experience 0; the window and the party list again; `CompanionChanged` |
| `mate.list [player]` | every companion as `mate.add` answers it |

Ours: the plan's `mate.remove <slot>` and `mate.level <slot> <level>` take the kind too (slots are per kind).
Answers and roles: [`../toolkit/commands.md`](../toolkit/commands.md) §7.

## 8. Reload (D126)

| Rule | Source |
|---|---|
| The companions system reads `Monsters` under `Reconcile` (a mate shows its companion's monster), `CompanionRules`, `MapGrid` and `Texts` at use | plan (reload table) |
| A commit that **removes** a team member's monster: it goes to the kennel (`out 2`, out of the team, windows, `pinit`): the record is kept, inert (D67's rule): its window shows its monster's number with the name `@`, it cannot be summoned, a map join does not place it | plan D126 |
| A commit that **changes** it: the mate is drawn again (`out 2`, `in 2`: the share of HP and MP it shows), its owner gets its `ctl`, `cond` (its speed) and window again; `CompanionChanged` (the stats system rebuilds its sheet, task 6.5) | plan D126 |
| The checker: a mate whose record does not name it back, that stands away from its owner's instance, is not in the team, or shows a monster the version does not define | ours |
| The probe's standing player has a partner and a pet of the content's first monster, whose level the `Monsters` mutation changes while they stand on the map | plan ("a companion's definition changed while out") |

## 9. Open questions

1. **Kennel IDs.** The reference gives every mate one ID for its whole life (its `n_run` and windows use it); ours
   are the map's client IDs, and a kennel companion gets a number of ours (§5), from `0x7000_0000`: the client reads
   entity IDs as signed 32-bit numbers, so the numbers stay below `i32::MAX` (the first ones, from `0xF000_0000`, read
   as negative). Whether the real client accepts a window ID above every entity ID, and whether it keeps window
   entries across a map change before the windows come again, is to be checked in the client.
2. **Follow.** *Settled (play test 6, 2026-12-06):* no; the client walks its mates and the server only follows its
   `ptctl` (§3), as the reference does.
3. **Linked maps.** Should mates be shown across a map link (the town and its sea twin)? The reference sends only
   the players across.
4. **Names.** A custom name with spaces: the reference writes `@` in `in 2` then (the client's own name); ours too.
   Renaming (the pet name item) is a later task.
5. **Summonable** in `sc_p`/`sc_n`: the reference's mate flag (a summoning scroll's); ours is every kennel companion
   until the Miniland exists.
6. **`pst` before `in`.** The reference sends `pst` before the mates' `in` at a map join; ours after, as our IDs
   are the map's.
