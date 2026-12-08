# Synthetic content

The small content set every test and scenario of the server uses (plan §13.2: the full content runs only on the
self-hosted runner). Nothing here comes from the game: the maps are drawn by hand, every number and every text is made up except the
world settings and the class constants (`classes.toml`), which are the reference server's values. The format is `docs/spec/content/format.md`.

| Map | Size | What it is for |
|---|---|---|
| 1, town | 24 × 14 | the start point (12, 6), radius 2, some of it blocked on purpose; portal 1 east to the field, portal 2 west to the corridor; linked to map 5 |
| 2, field | 32 × 20 | an open field with walls; portal 3 back to town, portal 4 to a random cell of the safe room |
| 3, corridor | 40 × 5 | walk checks: 38 cells long, 3 wide, one pillar at (20, 2); portal 5 back to town, portal 7 on the east end to (5, 2) of the corridor itself (a portal on the same map) |
| 4, safe room | 8 × 8 | the safe place (3, 3); portal 6 back to town |
| 5, twin town | 24 × 14 (the town's grid) | linked to the town (`linked`): the players of each see those of the other; no portals; its map chat and the town's reach each other (`world.toml` `[[chat_links]]`, colours 30 and 31) |
| 7, plaza | 12 × 8 | format 6: the social NPCs of Phase 8 (placements 10 Mimi Mentor, dialog 3; 11 Salim, dialog 462, the family shop; 12 the NosBazaar NPC, dialog 200), on a map of their own so no other map's view changes; no portals (a test teleports there) |
| grid 6 (no map) | 32 × 20, the field's size | used by no map, so never read: a test that draws the field (or the twin) on it carries its file in the change set (a changed client map, `docs/spec/content/reload.md` §1) |

Each arrival cell on another map is next to a portal back, never on it. `content.toml` names the format
(`format = 6`).

## Game data

A few invented rows of each kind, enough for every rule and every part's probe mutation:

| Files | What is there |
|---|---|
| `items/00.toml`, `items/01.toml` | a sword (1, its slot names card 1), a bow (8), armour (12), a hat (20), a ring (30), a fairy (40), a specialist card (50); for the equip rules (task 4.5) a timed costume suit (60), a costume hat (61), gloves (62) and boots (63) of no class, a mask for women (64), a heroic sword (65), level-50 armour (66), an archer's bow (67), a timed necklace with cellon slots (68), an amulet with uses (69), a timed mini-pet (70), wings (71), a timed weapon skin (72), a bracelet (73), a crossbow of job level 30 (74); two tattoo design items (900, 901); in the second thousands a potion (1001), a material (1002), the revival's price (1003, `progression.toml`) and a shell (1100) |
| `cards/00.toml` | fourteen buff cards: 1 and 2 (card 2 may be followed by card 1); for the buffs (task 5.7) a bleeding (3), a higher level of card 1's group (4), a hold that stops walking (5) and a saved hour of maximum HP (6); a stun that stops attacking (7), a fury of critical damage and the fairy's element (8), a last stand that cannot die (20), courage (21), a gamble whose start effect has a chance (22), two poisons whose side effect takes HP once, delayed (23) or not (24), another saved hour of card 6's group (25) |
| `skills/00.toml` | a player skill (1), its upgrade (2), three tattoo skills (700–702), an adventurer's combat skills (200–203: basic attack, a skill with a cost and a self-cast attack, an area skill, a skill with a cast time), a passive skill (204), a special area's skill (205), a buff aimed at self or target (206), a skill whose card goes to every target it hits (209), and two monster skills: a debuff with a cast time (207) and a buff on the monster itself (208) |
| `monsters/00.toml` | a monster with a skill and an effect slot (1), an NPC (2), and two monsters placed nowhere (`monster.spawn`): a caster of skill 207 that regenerates its MP (30) and one that buffs itself with skill 208 (31) |
| `upgrades/*.toml` | three shell options with categories and draws, three runes over three carving levels, two cellon options, two tattoo designs |
| `classes.toml` | the five classes' constants |
| `spawns/1.toml`, `spawns/2.toml` | the server data of format 3: an NPC (2) in the town at (20, 2) facing 6; on the field three of monster 1 (placements 1 and 2 moving, 3 standing with its own respawn of 50) and an NPC with a dialog |
| `drops/monsters/00.toml`, `drops/maps.toml` | monster 1 drops two rings (30) or a hat (20), in 100,000; the map drops a ring on the field and a hat on the field and the safe room, in 10,000 (the corridor and the twin, which tests remove, have none) |
| `progression.toml` | small invented tables: level 10, job level 10 (adventurers 5), hero level 3, every other section |
| `specialists.toml`, `companions.toml` | the server data of format 4: small invented tables (card level 10, companion level 10, two races, wings designs 1 and 2, partner card morph 5, pet 40) |
| Phase 6 rows | specialist cards 50 (swordsman, neutral, morph 1) and 1051 (archer, fire, morph 3), the partner card 1055 (morph 5); their skills 300–302 (class 32 and 33) and the partner skills 310–312; the pet 40 with its skill 320 and the partner 41; the partner weapon and armour 1080, 1081; the companions' savers 1082 and 1083 |
| Phase 8 rows (format 6) | two speakers (1270 limited, 1271), a NosMerchant medal (1272), two faction eggs (1273, 1274), the family upgrades 1280–1284 (`family_upgrade`: attack and defence levels 1 and 2, warehouse levels 1 and 2, members level 1); `social.toml` (the official values, the synthetic speakers), `families.toml` (a fee of 1,000, five levels 100 FXP apart, base capacity 5), `bazaar.toml` (the official fees, 3 and 5 listings, pages of 2, medal 1272, two categories), `progression.toml` `[groups]` (the official shares) |
| `bcards.toml` | the templates of the twelve sub-types the slots use |
| `texts/uk/`, `texts/de/` | every text the rows name in English; German lacks four keys on purpose (they fall back to `uk`) |

`cargo run -p importer -- check synthetic-content` prints the counts, the coverage report and the texts' report.

## Changing a map

The grid of map `n` is drawn in `drawings/<n>.txt` (`.` walkable, `#` blocked, one line per row) and stored as the
client stores grids in `grids/<n>.bin`. Edit the drawing, then write the grid again:

```sh
cargo run -p importer -- grid-from-text synthetic-content/drawings/<n>.txt synthetic-content/grids/<n>.bin
cargo run -p importer -- check synthetic-content
```

A test (`crates/content/tests/synthetic.rs`) fails when a grid is not its drawing, and when the set does not load.
