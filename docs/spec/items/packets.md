# Items: packets

Every packet of the inventory and the equipment, as the server writes it and the client sends it: the pockets
(`exts`, `inv`, `ivn`), what is worn (`equip`, `eq`, the items of `in`, `pairy`), the information window (`e_info` in
each form, `slinfo`), the questions (`qna`, `dlg`) and the client's requests. Task 4.5 of `docs/plan/phase-4.md`
("Client packets"). The rules that send them are [`inventory.md`](inventory.md) and [`equipment.md`](equipment.md).

Code: `crates/packets/src/items/` (`pocket.rs`, `requests.rs`, `info.rs`), `crates/packets/src/world/appearance.rs`
(`eq`, `equip`, `pairy`), `crates/packets/src/ui.rs` (`qna`, `dlg`). Round trips: `crates/packets/tests/cases/items.rs`.

**Sources.** *ref* = the reference server (`AGENTS.md` §1.1), its part named in prose; *client notes* = the client
reverse-engineering notes kept with it; *plan* = `docs/plan/phase-4.md`; *ours* = a choice made here, with its reason.
Every field below is written as the reference server writes it; a field whose value we do not keep yet is written as
it writes it for an item without that value, and is listed in §7.

## 1. Pockets

| Packet | Form | When | Source |
|---|---|---|---|
| `exts` | `exts 0 <equipment> <main> <etc> <raid>`: `exts 0 48 48 48 0` | world entry, before `inv` | ref: inventory extensions packet (its sizes without backpacks; the raid pocket is not ours); 48: `instances.md` §3 |
| `inv` | `inv <pocket> <entry> <entry> ...`; `inv <pocket>` alone for an empty pocket | world entry: one per pocket, in the order equipment (0), main (1), etc (2), miniland (3), specialist (6), costume (7); every pocket sent, empty ones too | ref: the startup inventory |
| `ivn` | `ivn <pocket> <entry>` | one slot changed (moved to, moved from, emptied, taken off into) | ref: inventory add and remove packets |

An entry's form follows its pocket (the client reads each pocket's entries its own way; `PocketEntry::decode_in`):

| Pocket | Entry | Source |
|---|---|---|
| equipment, on `inv` | `<slot>.<vnum>.<rarity>.<upgrade>.<extra>.<rune level>`; a specialist card has no rune part: `<slot>.<vnum>.<rarity>.<upgrade>.<stone upgrade>` | ref: the startup inventory |
| equipment, on `ivn` | `<slot>.<vnum>.<rarity>.<upgrade>.<extra>.<rune level>` on every line; the rune level is that of a weapon or an armour (main, secondary, armour slot; an inert item's too), else `0`; `extra` is `1` for a bound item of sub-type 7, else `0` (a specialist card: its stone upgrade, the perfection count) | ref: inventory add packet of the equipment pocket |
| main, etc | `<slot>.<vnum>.<amount>.0` | ref |
| miniland | `<slot>.<vnum>.<amount>` | ref |
| specialist, costume | `<slot>.<vnum>.<rarity>.<upgrade>.<stone upgrade>`: the card's perfection count (`0` in the costume pocket); a destroyed card's rarity is `-2` (on `inv` and `ivn`, wherever it lies) | ref (a destroyed card's rarity −2, its `SpStoneUpgrade`); council P7B U12 |
| emptied (`ivn` only) | `<slot>.0.0.0.0` | ref: inventory remove packet; *client notes*: an equipment, specialist or costume slot empties on item `0`, a main or etc slot on amount `0`, so one form empties any pocket's slot |

`upgrade` is a dyeable item's design in the reference server; we do not keep designs yet (`instances.md` open question
1), so it is the upgrade. An inert item (its definition removed, D67) is listed with its number: the client draws it
from its own files.

## 2. What is worn

**`equip`** (the equipment window): `equip <main weapon marks> <armour marks> <worn> <worn> ...`, `equip 0 0` with
nothing worn. Marks are the item's upgrade and rarity written together (`137`: +13, rarity 7; `0` for none). Each worn
item: `<slot>.<vnum>.<rarity>.<upgrade>.0.<carved rune level>`, by slot code. Sent at every map join and after every
change of what is worn. *Ref: "refresh equipment" and its equipment list.* Example (`scenarios/items/entry.luau`):
`equip 137 50 0.1.7.13.0.2 1.12.0.5.0.0 5.8.-2.0.0.0 7.30.0.0.0.0`.

**`eq`** (how a character looks): `eq <character> <gm mode> <gender> <hair style> <hair colour> <class> <items>
<main weapon marks> <armour marks>`. `gm mode`: `0` a player, `2` a game master, `6` an invisible one. `items`: eleven
item numbers joined by `.`, `-1` for an empty slot, in the order hat, armour, main weapon, secondary weapon, mask,
fairy, costume suit, costume hat, weapon skin, wings, mini-pet. The marks are written on two digits (`00`, `50`,
`137`). *Ref: `eq` generation and the equipment list of the character packets.*

**`in` of a player** carries the same eleven items and marks, and the fairy: its flag (`4` with a fairy, `0`
without), its element, its look (morph). The rest of `in` is [`../world/visibility.md`](../world/visibility.md).
*Ref: player `in` generation.*

**`pairy`**: `pairy 1 <character> <fairy> <element> <rate> <morph>`; without a fairy `pairy 1 <character> 0 0 0 0`.
With one: `4`, the character's element (its fairy's without a specialist card), the element rate (the definition's
plus the instance's `fairy_rate`), the fairy's look (`ItemAttributes.morph`). An inert fairy (definition removed)
shows `4 0 0 0`. *Ref: fairy packet.*

## 3. The information window

`eqinfo <kind> <slot>` from the client (§5); the server answers one `e_info` form by the item's kind and slot, or
`slinfo` for a specialist card. *Ref: `e_info` generator and its packets.* Every value is the definition's (read at
use) plus the instance's: rarity bonus, upgrade, lines.

| Item | Form | Fields after `e_info` |
|---|---|---|
| weapon | `0`; `1` for a main weapon of archers alone or a secondary weapon of adventurers or swordsmen alone; `5` for a main weapon of mages alone | form, vnum, rarity, upgrade, fixed (`1` when the item rolled "fixed", D145), level, damage min, damage max, hit rate (each the definition's plus the rarity bonus), crit chance, crit damage, ammo `0`, max ammo `0`, price, original `-1`, shell rarity `0`, bound character (`0` none), shell count, shell part, rune level, runes ruined (`1` when a carving ruined it, D145), rune count, rune part |
| armour | `2` | form, vnum, rarity, upgrade, fixed (D145), level, melee, ranged, magic defence, dodge (each plus the rarity bonus), price, original `-1`, shell rarity `0`, bound, shell count, shell part, rune level, runes ruined (D145), rune count, rune part |
| costume suit | `2` | form, vnum, rarity, upgrade, fixed (D145), level, melee, ranged, magic defence, dodge, price, `-1`, not bound (`1` when not bound), hours left, skin `0` |
| costume hat | `3` | form, vnum, level, melee, ranged, magic defence, dodge, fire, water, light, shadow resistance, price, `-1`, not bound, hours left, skin `0` |
| other fashion (hat, gloves, boots, mask, weapon skin, wings) | `3` | form, vnum, level, melee, ranged, magic defence, dodge, fire, water, light, shadow (the definition's plus what a sum fused in, D146), price, upgrade, `0`, `-1` |
| amulet, mini-pet | `4` | form, vnum, level, duration (an amulet: its charges left (`Lines::charges`, D145), else a new one's uses, else its time × 10; a mini-pet: its time), left kind `0`, `0`, price |
| fairy | `4` | form, vnum, element, rate (definition + instance), `0`, xp `0`, price, trade (`0`; for a fairy of 70, 80 or 90 %: `1`, `2` when bound), state (`1` at its highest rate, else `2` when bound, else `0`), monsters left `0`, bound, runes downgraded `0`, fixed (D145), `0` |
| necklace, ring, bracelet | `4` | form, vnum, level, max cellon level, max cellons, cellon count, price, then each cellon line `<option> <level> <value>` (nothing when none) |
| shell (the shell kind, not applied) | `9` | form, vnum, upgrade, rarity, price, shell count, then each shell line `<rank>.<option>.<value>` as in §3.1 (nothing when none). *Ref: the shell's information packet; review R1-8 (a listed shell's NosBazaar body)* |
| specialist card | `slinfo 0 ...` | §3.2 |
| partner card (`specialist.partner`) | `pslinfo ...` | §3.3 |

The weapon form is picked by the item's class mask compared whole (*ref: `e_info` generator*: 4 archer, 8 mage; 1, 2
adventurer, swordsman), so a weapon of two classes is form `0`. Hours left (costumes): the definition's duration in
hours, `0` when it does not expire (the time left of a bound timed costume needs the wall clock: §7).

### 3.1 Shell, rune and cellon parts

- **Shell part**: a leading value the client shows as `(n%10/n/10)` when positive (always `0`: shell rarity is not
  kept, §7), then each line `<rank>.<option>.<value>`, **each line with its own grade's rank** (a shell mixes grades: its draw
  table names a category per line; council P4B, Y4). Rank by grade: C `1`, B `2`, A `3`, S `4`, PvP `9`. An armour
  option is written less 50 (the content numbers armour options from 51, the client from 1). *Ref: shell lines of
  `e_info` and its shell effect categories (armour categories written less 12).* The leading value is always written
  so the client never reads the rune level in its place.
- **Rune part**: each carved rune line `<type>.<sub-type>.<first × 4>.<second × 4>.<level>`, then one closing number
  (`0`: the client hides it; a positive one is shown as a percentage). The type, sub-type and values are the rune's
  BCard at the line's level, as the client stores BCards (× 4); the content's rune table writes them the same way.
  **The sub-type is sent from 0** (`3.0` is type 3's first), where the content's BCards number it from 1: the wire
  writes the content's sub-type less 1 (council P4B, Y3; *ref: rune lines of `e_info`, whose sub-types are the
  client's, 0 to 4*).
  A line whose rune or level the content no longer has is left out. *Ref: rune lines of `e_info` and the client notes
  on its fields.* **This settles `instances.md` open question 4**: a rune line's second number (`tier`) is the line's
  level, 1 to the rune table's highest, which selects the BCard values and is shown as the fifth field.
- **Cellon line**: `<option> <level> <value>`. The instance keeps the option and value, not the level: the jewel's
  highest cellon level is written (§7). *Ref: cellon lines of `e_info`.*

### 3.2 `slinfo`

`slinfo 0 <vnum> <morph> <level> <job level> <reputation level> 0 <speed> 0 0 0 0 0 <points> <fire> <water> <light>
<shadow> <xp> <xp needed> <skills> <transport> <free points> <spent ×4> <upgrade> -1 0 <destroyed> <shell points ×4>
<stone upgrade> <stones ×8> <gem element> <wings> <wings look> <wings resettable>`. `0` for a card the player holds
(equipment or specialist pocket, or worn), `2` otherwise. Skills: their numbers joined by `.`, `-1` for none. The
morph is the item's `morph`; level, xp, the skills (the card's, by its morph), the spent points and the wings come
from the card's progress (task 6.2, [`../specialists/cards.md`](../specialists/cards.md) §2); xp needed and free points
(task 6.3); the destroyed mark, the stone upgrade and stones (the perfection count and values), the gem element, the
wings item of the design, the look item and its reset mark (task 7.7,
[`../upgrades/specialists.md`](../upgrades/specialists.md) §8); the shell points `0`. Re-sent when a worn card's
instance changes.
*Ref: specialist card information packet.*

### 3.3 `pslinfo`

`pslinfo <vnum> <element> <element rate> <level> <speed> <fire> <water> <light> <shadow> <skill.rank ×3> <stone
upgrade> <stones ×8>`: a partner card, worn by a partner (`eqinfo 7`) or in a pocket. Element, rate, level, speed and
resistances are the definition's; the three skills are the card's progress by slot (`<skill>.<rank>`, `0.0` for an
empty slot); the stone upgrade and stones `0` (a partner card has none). *Ref: the partner specialist information
packet and its generator; council P6B.*

## 4. Questions

| Packet | Form | Source |
|---|---|---|
| `qna` | `qna #<header>^<arg>^<arg>... <text>`: Yes sends `<header> <args>` back | ref: question packet |
| `dlg` | `dlg #<yes header>^<args> #<no header>^<args> <text>` | ref: dialog packet |
| `say` (information line) | `say 1 <character> 10 <text>`: yellow, said by the player itself | ref: information messages |
| `msg` | `msg 0 <text>`: the middle of the screen | ref |

Texts are the reference server's English game dialog texts ([`equipment.md`](equipment.md) §4).

## 5. The client's requests

| Packet | Form | Source |
|---|---|---|
| `wear` | `wear <slot> <pet> [<bind>]`: the equipment pocket's slot; `pet` `0` for the player, else a partner's slot plus one (`equipment.md` §8); `bind` `1` answers the bind question | ref: `wear` handler |
| `wear_pc` | `wear_pc <slot> <partner>`: a partner puts on the card of the specialist pocket's slot; `partner` its slot plus one (`0` ignored) (task 6.5) | ref: the partner card wear packet |
| `remove` | `remove <worn slot> <pet>`: `pet` as `wear`'s; for a partner the worn slot is the equipment slot of its part | ref: `remove` handler |
| `mvi` | `mvi <pocket> <slot> <amount> <to>` | ref: `mvi` handler |
| `mve` | `mve <pocket> <slot> <to pocket> <to>` | ref: `mve` handler |
| `b_i` | `b_i <pocket> <slot> [<step>]`: none, the first ask; `1` the first Yes; `2` the second Yes; `5` a No | ref: `b_i` handler |
| `eqinfo` | `eqinfo <kind> <slot> [...]`: `0` a worn slot, `1` the equipment pocket, `10` the specialist pocket, `11` the costume pocket; `7 <slot> <partner>` a partner's worn item (task 6.5: `partner` its slot plus one); `5 <index>` the trade partner's listed item (task 8.7); other kinds (shops, warehouses) are later phases | ref: `eqinfo` handler |

Pockets travel as their codes; a code no pocket has is the handler's to refuse.

## 6. Orders

| After | The client receives | Source |
|---|---|---|
| world entry | `exts`, then the six `inv` (other entry packets between them: [`../world/entry.md`](../world/entry.md) §3) | ref: character load |
| map join | `equip` (slot "equipment"), `eq` (slot "equipment look"), `pairy` (slot "fairy") in the slot order | ref: map join |
| `wear` into an empty slot | `ivn` (the pocket slot emptied), `equip`; then the map `eq` (and `pairy` for a fairy) | ref: equip handler |
| `wear` over a worn item | `equip`, `ivn` (the item taken off, in the freed slot); then the map `eq` (and `pairy`) | ref: equip handler |
| `remove` | `equip`, `ivn` of the pocket slot; then `eq` (and `pairy` for a fairy) | ref: take-off handler |
| `mvi`, `mve` | `ivn` of the slot moved from, then of the slot moved to; a swap by `mvi`: moved to first | ref: item move |
| `b_i` step 2 | `ivn` emptied | ref: `b_i` handler |
| a partner's `wear`, `wear_pc`, `remove` (task 6.5) | `ivn` of the pocket slot (emptied, or the item taken off in it); then the partner's window `sc_n`, and when it stands on the map its gauges `pst` and `cond` (from the companions system, on `PartnerGearChanged`) | ref: the partner equip and take-off handlers |

`sc` (and `stat`) after an equipment change are the stats system's (task 4.7): it sends them on the event, after the
packets above (the reference server sends `sc` before `equip`). *Ours: the stats system follows the event.*

## 7. Open questions

1. **Shell rarity** (`e_info` weapon and armour, and the shell part's leading value): the instance keeps a shell's
   grade, level and lines but not its rarity. Sent `0`.
2. **The PvP shell rank**: the reference server's PvP categories are 9 to 12 by letter; the content has one PvP grade.
   Sent `9`.
3. **A cellon line's level**: not kept by the instance; the jewel's highest cellon level is sent.
4. **Hat design and the hidden hat** (`upgrade` of `inv`/`ivn` for dyeable hats; the hat of `eq` and `in` is sent even
   when hidden), **a costume's skin** (`e_info` skin `0`, the items of `eq` show the costume itself), and **the
   `original` of a weapon or armour skin** (`-1`): not kept.
5. **Ammunition** (`e_info` ammo, max ammo): not kept; `0`.
6. **Fairy experience and monsters left** (`e_info` fairy): not kept (fairy levels are Phase 6); `0`.
7. **An amulet's left kind** (`e_info` `4`): the definition's kind of count is not in the content; `0`.
8. **Hours left of a bound timed item**: needs the wall clock, which game crates do not read (`AGENTS.md` §1.6); the
   definition's full duration is sent. Expiry is Phase 6 (D78).
9. **Specialist card progress** (`slinfo`): level, experience, skills, spent points and wings since task 6.2; the
   experience needed, the free points and the stones are task 6.3's and later.
10. **Shell items** (`e_info 9` in the reference server, a shell before it is put on): not answered; shells are Phase 6.
11. **What the live rung settles**: every form above is the reference server's; that the client draws each one
    (especially `e_info` 5, the rune part's closing number and `slinfo`) is for the owner's test in game at the end
    of the phase.
