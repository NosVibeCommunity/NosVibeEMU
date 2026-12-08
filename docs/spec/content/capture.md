# Content from the capture: portals, placements, shops, recipes

The world data the client's files do not hold comes from `data/client/packet.txt`, a capture of the packets of a session
on the official server (French server, about 2016; "the capture" below). The importer's `capture` module
(`tools/importer/src/capture/`) reads it once and writes, in the content format of [`format.md`](format.md):
`portals/portals.toml`, `spawns/<map>.toml`, `shops/<map>.toml` and `recipes.toml`, each starting with the generated
header. Hand-written inputs live in `data/importer/capture/` (§7); the server never reads them. A row the content would
refuse (a map it lacks, a blocked cell, an unknown monster, item or skill) is listed in the report, never written. The
same inputs give the same bytes.

Sources: **the capture** (a rule read from its packets), **hand-written** (a file of `data/importer/capture/`),
**ours** (a choice of this importer where neither settles it; each one is listed in §8).

## 1. The capture's format

- UTF-8 with a byte-order mark; one packet per line, each followed by an empty line; no timestamps, no direction marks.
  Both directions are interleaved: a packet's direction is known by its header (`walk`, `shopping`, `n_run`, `pdtse`
  are the client's). *The capture.*
- Lines starting with `//` are notes of whoever made the capture ("// Act7", "//MORCOS"): the excerpts are joined
  there, so nothing carries over a note line (map, cell, open list). The map does change across them (after
  "//Tidus \"Bataille Arc en Ciel\"" the arena's excerpt is followed by NosVille's and Port Alveus' skill teachers), so
  a row after a note has no map until the next `at` or `c_map`; a shop listing so is tied by its NPC alone (§5).
  *The capture; ours.*
- About 2,000 lines lost their non-ASCII characters (U+FFFD, or `?` in a few): names only, never numbers. No captured
  text reaches the content (§5). *The capture.*
- Several sessions on several server versions: in-game IDs are not stable across them (§4.3). *The capture.*

| Packet | Fields read | Used for |
|---|---|---|
| `at <char> <map> <x> <y> <dir> <_> <music> …` | map, cell, music | the map context; the player's arrival after a crossing; the map's music ([`import.md`](import.md) §0) |
| `c_map 0 <map> 1` (`0`: leaves) | map | the map context: rows after it belong to it; leaving another map than the player's ends a crossing (§3) |
| `walk <x> <y> …` (client) | cell | the player's last cell before a crossing |
| `preq` (client) | | the player asks to take the portal it stands on (§3) |
| `gp <x> <y> <to map> <type> <n> <disabled>` | all | portals (§3) |
| `in 3 <vnum> <id> <x> <y> <dir> <hp> <mp> 0 0 0 <owner> …` | vnum, id, cell, dir, owner | monster placements (§4) |
| `in 2 <vnum> <id> <x> <y> <dir> <hp> <mp> <dialog> 0 0 <owner> …` | the same and dialog | NPC placements (§4) |
| `mv <2\|3> <id> <x> <y> <speed>` | id | NPCs that walk |
| `eff 2 <id> <effect>` | id, effect | an NPC's effect |
| `shop 2 <npc> 1 <menu> <sign> <name…>` | all | shop signs (§5) |
| `shopping <tab> 0 2 <npc>` (client) → `n_inv 2 <npc> 0 <percent> <rows…>` | tab, rows | shop tabs (§5) |
| `n_run 14 <n> 2 <npc>` (client) → `m_list 2 <items…> -100` | npc, items | an NPC's production list (§6); another `m_list` (4, 5) ends the wait |
| `pdtse 1 <item>` (client) → `m_list 3 <amount> (<material> <count>)… -1` | all | a recipe (§6) |
| `raidmbf`, `rboss`, `dg` | map | the report lists maps showing them that are not excluded |

## 2. Maps and exclusion

- Rows belong to the map of the last `c_map 0 <map> 1`, or of the last `at` before it. *The capture.* 24 entries name
  another map in `c_map` than in the `at` before them (`at 2107` / `c_map 2108`–`2112`, `148`/`155`, `2644`/`2645`–
  `2648`, minilands `137`/`20034`): the client is drawn on the `at` map's grid while the server's map is the `c_map`
  one. The `c_map` map is used. *The capture.*
- Every row of an excluded map is left out and counted in the report; a portal leading to an excluded map too (unless
  `portals.toml` says where it leads instead: §3). A shop window or production list seen on an excluded map is left
  out *before* it is tied to a placement, so it never goes to another map's NPC of the same ID; nor are the recipes
  shown in such a list used for another NPC's list. *Ours.*
  `data/importer/capture/exclude.toml`: `from` (every map from it on) and `maps`. *Hand-written*, from the capture:
  - minilands: every map from 20000 on;
  - raid and dungeon instances, the maps where the raid packets arrive (`dg`: 135–142; `raidmbf`/`rboss`: 213, 220,
    2511, 2512, 2514, 2521, 2522, 2537, 2538, 2588, 2589, 2602); maps 2520, 2553 and 2587 show only `raid`/`rdlst`
    (the lobbies) and are kept;
  - the Celestial Spire's floors 2644–2648 (an instance: `at 2644` while `c_map` names the floor);
  - 4995–4998: portal targets that are no map of the client (no grid, no `MapIDData` row);
  - maps without a grid in `data/client/maps`: 155, 2108–2112, 2515, 2567.

## 3. Portals

- One portal per (map, cell, target map), first sighting; `type` and `disabled` from `gp`. Numbered from 1 in that key
  order. *The capture; ours (numbering).*
- **A crossing** is the `at` after the player left a map, with its last walked cell there, tied to the portal nearest
  to that cell among those to the map it entered, when within 4 cells (both axes summed). Not used: a crossing where
  the player did not walk since arriving (its last cell is only the one `at` gave: there client packets are missing,
  and pairing them gave swapped destinations), and one whose leave packet (`c_map 0 <map> 0`) names another map than
  the one the player walked on (packets are missing before it: on map 104 the player asked for the portal to 103 and
  the client then left map 3, arriving on 103's portal to map 3). *The capture; ours (the reach, both conditions).*
- **Destination**, in order: *hand-written* (`portals.toml`); else the player's arrival after a portal request: a
  crossing with a `preq` since the player arrived on the map it left, the most frequent arrival cell, the lowest of
  equals; else the cell of the one portal of the target map that leads back (several or none: no rule); else the
  arrival of the other crossings, likewise. An arrival after a request that differs from the return portal's cell
  wins and is noted: today one, portal 153 (135, 171) to 134, arrived on (140, 4), walkable, where the return portal
  stands on (140, 11) (`packet.txt` about line 312,713). A portal still without a destination is refused. *The
  capture (on today's content the return rule agreed 430 of 431 times; the arrivals after a request agree with it but
  for that one); ours (the order).*
- **A target that is no map of the client** (4995–4998, excluded): `portals.toml`'s `leads_to = <map>` with `to_x`
  and `to_y` gives the map and cell it leads to; the portal is written with them and its captured type. The arenas'
  exits (2006 (37, 15), 2106 (38, 2): to 4998) and the lobbies' (2536, 2553, 2556, 2587, 2590: to 4996) were their
  maps' only exits; they lead to NosVille (52, 63), the cell the capture shows the player arriving on from both
  arenas. The lobbies' exits are captured as raid exits (type 8), which a base map refuses (`docs/spec/world/portals.md`): their rows set `type = -1`, an ordinary portal. *Hand-written; the capture (the cell).* (Open question 11.)
- `portals.toml` may also give `cell = [x, y]`: the portal stands there instead (the capture's cell is not walkable);
  the return rule then uses that cell. *Hand-written.*
- Both cells must be walkable cells of maps the content has. *Content rules.*

## 4. Monster and NPC placements

### 4.1 One placement per sighting
- One placement per (kind, map, in-game ID), at its **first sighting**: vnum, cell and direction of the first `in`; a
  monster's later cells are where it wandered to. *Owner decision (2026-12-08); the capture.*
- `in` rows with an owner (field 12 not `-1`) are players' pets and partners: not placements. *The capture.*
- NPC: `dialog` from `in 2` (0: none); `moves = true` when it was seen on another cell or in an `mv`; `effect` the
  effect `eff 2` showed on it most often (the lowest of equals); `effect_delay` then the default of §7. *The capture;
  ours (most often).*
- Monster: `moves` stays the format's default (true) and `respawn` absent (the monster's own `ai.respawn_time` from
  `monster.dat`); the capture shows neither. Overrides may set both. *Ours.*

### 4.2 Strays: monsters that are not placements
The server numbers a map's monsters in one batch when it loads the map; event monsters, bosses and summons get numbers
later. Per map, monster IDs are split where two neighbours differ by more than 1,000 (`STRAY_GAP`); the largest batch
is the map's, and a smaller batch none of whose monsters is one of the largest batch's is left out as strays. In the
capture: 14 (map 99/101's cursed colossus and devil lady, map 260's bushi and bushtails, map 263's lightning, map
2615's mini-inferno…). A batch of the map's own monsters seen in another session is kept (map 206). *The capture;
ours (the rule and the gap).* NPCs are not filtered this way (owner filter only).

### 4.3 Numbers
A placement's number is its in-game ID (the shops' and recipes' NPC references stay the client's). The capture's
sessions reuse IDs on other maps (maps 401–413 against 2615–2617, 246 against 260): the placement seen first keeps the
ID, a later one gets the next number after the highest of its kind; the report lists them (132). *The capture; ours.*

### 4.4 Fixes by hand
`spawns.toml`: `[defaults] effect_delay`; `[[monster]]`/`[[npc]]` (`map`, `id` of the capture, and any of `vnum`, `x`,
`y`, `dir`, `moves`, `respawn` for monsters, `dialog`, `effect`, `effect_delay` for NPCs) set fields of that placement,
or add one the capture lacks (`vnum`, `x`, `y` required); `[[remove]]` (`kind`, `map`, `id`) leaves one out.
*Hand-written.*

## 5. Shops

- A shop is an NPC with a sign (`shop 2`) or a listing (`n_inv 2`), on the placement of that map and ID, else the only
  NPC placement of that ID (a window opened just after a map change, or a listing after a note line, which has no
  map: the skill teachers of NosVille, 1893, and Port Alveus, 8905, are seen so); else it is reported. *The
  capture.*
- `menu` and `sign` from the sign. A shop without a tab is a sign only. *The capture.*
- **A skill listing** (rows, none of them an item row) has its tab in its fourth field: 0 the passive skills, 1 the
  class's, whatever the client's `shopping` asked (it asks 1 and gets the field-0 listing first, then the field-1
  one); the server lists a skill shop's tab so (`n_inv 2 <npc> 0 <class tab> <skills>`, class tab 1 for any tab but
  0: `crates/systems/shops/src/listing.rs`). A skill tab lists the skills of the asking character's class: a tab is
  every listing's skills, in order of first sighting (NosVille's and Port Alveus' teachers: every class's). *The
  capture.*
- **An item listing's tab**: the `<tab>` of the client's last `shopping` for that NPC before the listing. A listing
  without one: the same rows as a paired listing are that tab again; an NPC never asked for a tab gets tab 0 (the
  window's first, which every single-tab shop of the capture asks for); otherwise the listing is reported. An empty
  listing adds nothing, so it never wins over one with rows. *The capture; ours (tab 0).*
- **Item rows** `<inventory>.<slot>.<vnum>.<rarity>.<upgrade>.<price>` (equipment) or `<inventory>.<slot>.<vnum>.-1.<price>`,
  read whole: every field a number, the short form with its `-1`, else the row is refused ("item row not
  understood"). Rows in listing order (the content numbers its own slots). Per tab the listing at percent 100 is
  kept, else the lowest percent; others are noted. *The capture.*
- **The fourth field** of an item `n_inv` is 100 in most item listings, 110 or 150 in others, and every price there is
  that percent of the price at 100 (item 2072: 400 at 100, 600 at 150; 8897's rows at 100 and 110). A row's price is
  the shown one at 100 (`shown × 100 / percent`; one that is not whole is refused); it is written only when it differs
  from the item's own. The server applies its own percent when it lists (the dignity tax, `[economy]`), so a price
  stored at 150 would be shown at 150 % of it again. Today no row of the capture differs from its item's price at
  100: the shops of maps 130 and 131 (always at 150) are written without prices. *The capture.* (Open question 1.)
- **Name**: English. *Owner decision.* The hand-written name (`shops.toml` `[names]`, by the capture's NPC ID); else the
  English (`uk`) text of the key whose French text equals the captured name (a lost character matches any one), in the
  client's `npctalk` and `monster` tables; else the shop is refused. No captured text is written. *The client's
  language files; hand-written.*
- **Listings by hand** (`shops.toml` `[[shop]]`, by the capture's NPC ID: `npc`, optional `menu`, `tab = [{ tab,
  items = [<vnum>, …] }]`): for a shop whose sign the capture shows but never its listing. Its `menu` replaces the
  sign's, each tab replaces the capture's tab of that number, items at their own price; an item the content lacks is
  refused; a listing whose NPC has no shop is listed as unused. Item and skill tabs are counted after it (a hand
  listing that replaces a captured skill tab leaves an item shop). Today: the family managers (Salim, 1904 on map 1
  and 10556 on map 189; Olorun Village's, 14760 on map 2628), every `menu = 5` shop of the capture, sell the family
  upgrades 9679–9697 in the family shop's menu 5 (`../shops/shops.md` §10): the capture shows their signs, the
  server's family shop and `n_run 1602..1605` need the rows. *Hand-written; the client's items (`family_upgrade`).*

## 6. Recipes

- A production list is the `m_list 2` answering an `n_run 14 … 2 <npc>`; an NPC's list is every item its lists showed.
  A recipe is the `m_list 3` answering a `pdtse 1 <item>`: amount and materials. *The capture.*
- For each item of an NPC's list: the recipe shown at that NPC's list, else the one recipe shown for that item
  anywhere (shared lists show their recipes once), else it is not written (counted). *The capture; ours.*
- Lists opened by using an item (no `n_run 14` before them: 21) are not written; their recipes cannot be tied to the
  producer item, so `producer_item` recipes are hand-written (`recipes.toml`: `item`, `amount`, exactly one of `npc`,
  `npc_vnum`, `producer_item`, `materials`), numbered after the capture's. *Hand-written.*
- `m_list 3` without a `pdtse` before it (172, where the capture lacks the client's lines) are not used. Another
  `m_list` (4, 5: 49 lines) between an `n_run 14` and its list ends the wait, so a later list is not that NPC's. *The
  capture.*
- A recipe naming one material twice is refused (the content would refuse it). *Content rules.*
- Numbered from 1: NPCs by map and ID, items in list order, then the hand-written ones. *Ours.*

## 7. `data/importer/capture/`

| File | Holds |
|---|---|
| `exclude.toml` | `from`, `maps`: §2 |
| `portals.toml` | `[[portal]]` `map x y to_map` and `to_x to_y` and/or `cell`, `leads_to` with `to_x to_y`, `type`: §3 (26 destinations, 7 targets, 5 types, 1 cell) |
| `spawns.toml` | `[defaults] effect_delay = 4750` (the value of every NPC effect delay so far; the capture has none), fixes: §4.4 |
| `shops.toml` | `[names]`: English names the language files lack (70); `[[shop]]`: listings the capture lacks (3, §5) |
| `recipes.toml` | item-producer recipes: the 5 of item 1035 |

Any other file, key or value is refused with every problem. An override that finds nothing to apply to is listed.

## 8. The report

`importer build` prints, after the client import's report: what the capture holds and its conflicts, the counts per kind,
per map what was written (monsters, NPCs, portals, shops: the coverage), the rows of excluded maps per map, the strays,
every refused row with its reason, every override used and unused.
`importer build` on `data/` (2026-12-09; the content checked against is the one generated from `data/client/` in the
same run): 501 portals on 240 maps (459 by the return portal, 9 by an arrival, 33 by hand), 11,478 monsters and 1,206
NPCs on 216 maps, 14 strays left out, 104 shops (44 with tabs, 53 tabs, 708 item rows, none with its own price, 332
skill rows), 260 recipes (5 by hand); excluded: 1,504 monster, 46 NPC and 53 portal rows; refused (58): 42 placements
on blocked cells (13 monsters, 29 NPCs), a portal on a blocked cell and one whose destination is blocked, 10 portals
without a destination, 4 shops whose NPC is not placed (7143, seen after a note line and only as a monster's ID; 7210
on map 88; 10621 on map 189; 14829 on map 2631).

## 9. Open questions

1. **Prices with a percent**: are the 110 and 150 listings a modifier of the shop (the shops of maps 130 and 131 are
   always at 150) or of the player (dignity: the server's own tax)? Today prices are taken back to 100 and the server
   applies its tax; if the 150 is the shop's, a shop-wide percent would need a format field.
2. **The fourth field** of an item `n_inv`: confirmed as a price percent only by the rows above.
3. **Item-started recipes**: the capture never shows which item opened a list; the 21 lists so opened (arena
   accessories, 5934…) are lost; the producer-item recipes are hand-written.
4. **Respawn times** and monsters that never move: not in the capture; the monster's own values apply.
5. **Effect delays**: `eff 2` gives the effect, not its period.
6. **Maps drawn on another grid** (`at` ≠ `c_map`, §2): 2108–2112 (drawn as 2107), 155 (148), 2110 (2104), 2515
   (2550), 2567 (2553), 2645–2648 (2644). They could become content maps with `client_map`, keeping their rows.
7. **Portals without a destination** (10: maps 21, 154, 228, 233, 236, 262, 2604) and the pair 243 (65, 246) ↔ 248
   (35, 34) on blocked cells.
8. **Strays**: the 1,000 gap and the vnum test are read from this capture only.
9. **Shops the capture never opened**: the old content's Forestore (7389, map 108) listed three items; the capture
   shows the NPC but no sign or listing, so no shop is written. A source for it (a capture of its window) would add it
   (§5, listings by hand).
10. **Maps seen only in part**: the capture walked many maps only partly, so their placements are thinner than the
    game's. Monsters captured against the old content on comparable maps: 11,304 against 13,708; e.g. map 197 69
    against 268, 192 40 against 161, 194 38 against 152, 185 56 against 183, 180 51 against 156, 109 92 against 184,
    47 87 against 149: Act 5 maps play thinner. The report's coverage lines list each map's counts; a fuller capture
    of those maps (or hand-written placements in `spawns.toml`) would fill them.
11. **Portal targets 4995–4998**: no map of the client (no grid, no `MapIDData` row). Seen: 4995 (type 3) from
    NosVille (48, 132), Port Alveus (9, 171) and 2628 (60, 120); 4996 (type 8) from raid lobbies and their like (2500,
    2510, 2520, 2530, 2536, 2540, …); 4998 (type −1) from the arenas 2006 and 2106 and the miniland. After leaving an
    arena the capture shows the player back where it came from (maps 31, 145, 1, 211, 210, 189): they look like "back
    where you came from" (4998), a raid's exit (4996) and the arena (4995); the server would need a destination kind for
    them. Today only the 7 exits that were their maps' only ones are written, to NosVille (§3).
