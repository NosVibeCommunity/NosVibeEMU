# Companions: stats

A companion's stat sheet (task 6.5; plan D119, D126). Code: `crates/rules/src/stats/sources/companion.rs` (the base
and a transformed partner's card), `StatSheet::rebuild_companion`, `crates/systems/companions/src/sheet.rs` (when it
is built, what the windows show), `world::items::MateGear` (what it reads of the owner's inventory). Tests:
`crates/rules/tests/stats/companion.rs` (worked values and every table boundary), `crates/systems/companions/tests/`
(`gear.rs`, `cards.rs`); scenario `scenarios/companions/gear.luau`.

"Ref" is the reference server; "ours" marks a rule no source settles, decided here.

## 1. The sheet

| Rule | Source |
|---|---|
| A team member standing on a map has **its own `StatSheet`** on its mate (`Mate::sheet: Option<Box<StatSheet>>`); combat reads it (`World::mate_sheet`). A companion in the kennel has none: its window is shown from a sheet built for the occasion (untransformed, without buffs) | plan D119 |
| The sheet's sources: the companion's base (`Source::CompanionBase { vnum, level }`, kind `companion`), a partner's worn items (`Source::Item` with their equipment slot: weapon, armour, gloves, boots; shells and runes as a player's), a transformed partner's card (`Source::Item` of the specialist slot: its element, rate and effects), its buffs | plan D119 |
| It is **built when the mate is placed**, before `in 2`, `pst` and the windows go out (by the companions system itself: an event would run after the packets); **rebuilt** when its level changes, a partner's equipment changes (`PartnerGearChanged`), its card transforms or turns back, its buffs change, and on a reload of its monster, the companion tables, items, shells or runes (`reconcile`, checker `check_sheets`); never per hit | plan D119, D126 |
| Every build and rebuild cuts the record's HP and MP to the sheet's maxima (a living one keeps 1 HP): a record above them (a reload, a gear or card change, a lower level, a saved record) shows and regenerates within them; regeneration never passes them | ref: a mate's statistics refreshed (HP and MP within the maxima); PR #17 |
| A companion has its monster's **one attack kind** for both attacks (`companion_kinds`): magic aims with concentration; a monster without a kind attacks in melee. Codes: melee 0, ranged 1, magic 2 (`sc_n`) | ref (the mate's attack type is its monster's); ours: no kind is melee |
| Its numbers are profile fields `companion.min`, `companion.max`, `companion.hit`, `companion.crit_chance`, `companion.crit_damage`, folded into the main attack (`StatSheet::main`) as a class's base would be | ours (the sheet's shape, D119) |
| Its element is in the fairy slot (`sheet.fairy()`): its monster's, or a transformed partner's card's | ref (the partner card gives the element while used) |
| A new companion starts with its sheet's most HP and MP (without equipment) | ref (a new mate is full) |
| The windows (`sc_p`, `sc_n`), gauges (`pst`), `cond` and the speed show the sheet's values (`sheet::Shown`) | ref (the mate windows read the mate's statistics) |
| Size: a transformed level 50 partner with full gear and its card, 6448 bytes; budget `mate_sheet_bytes` 9672 (1.5×); its warm rebuild allocates nothing | plan phase 6 budget table |

## 2. The base (`CompanionBase`)

Evaluated as the reference does, in binary floating point in its order of operations; the per-race constants
(`a`, `b`, `c`, `d`, `g`, `z`, fixed HP and MP) are content (`companions.toml` `[[stats]]`, by the monster's race);
the constants written for every race (7.2, 3.2, 4.8, 0.08, 0.36, 0.04, 70) are code. `L` is the companion's level;
the growth factors `melee_hp`, `ranged_dodge`, `magic_mp` are the monster's (`hp_factor`, `ranged_dodge_factor`,
`mp_factor` from its `ai` values, imported from `PETINFO`).

| Rule | Source |
|---|---|
| **Curve growth** `⌊(L − 1) / (decimal)(10.0 / k)⌋`: the binary quotient is converted to a decimal of 15 significant digits, then divided; emulated exactly (`curve_growth`). Where `10 / k` has more digits the result is one below the exact value at the period's levels: `k = −3` from level 11 every 10, `k = 6` from 6 every 5, `k = 7` from 11 every 10, `k = 15` from 3 every 2, `k = 18` from 6 every 5 | ref: battle entity algorithm (the decimal division); tests |
| **HP**: the race's curve `x² / 2 + (15.5 + b) x + c` of `x = L + curve_growth(L, melee_hp + a)` (no level bands: those are the wild monsters'), or the race's fixed HP; then the monster's own `hp`, floored | ref: battle entity algorithm, basic HP of a mate |
| **MP**: `⌊(5.25 + g) x + d⌋ + (k + 1) × 2 × (m + 1 + 2k)` of `x = L + curve_growth(L, magic_mp + a) + z` (`z` only when the growth is not 0), `k = ⌊(x − 6) / 4⌋`, `m` the remainder of `x − 2` by 4 (the reference's sign); or the race's fixed MP; then the monster's own `mp` | ref: battle entity algorithm, basic MP of a mate |
| **A pet**: weapon level `w = L + monster level − weapon level`, armour level `v = L + monster level − armour level`; least damage `⌊L + (a − 7.2) + 3.2w + ⌊(L − 1)(f + b) / 10⌋ + added + c⌋`, most `⌊L + a + 4.8w + … + added − c⌋` with `f` its kind's factor and `c = ⌊(L + 2) / (info − 1)⌋ + 1` for a weapon info above 1; hit rate melee `L + 4w + a + ⌊(L − 1)(r + b) / 10⌋ + added`, ranged `2L + 4w + …`, magic `70 + added`; dodge `L + 4v + a + ⌊(L − 1)(r + b) / 10⌋ + added`; defence `⌊2v + base + ⌊(v + 5) t⌋ + (L − 1)(10f + growth − 5f) / 100 + added⌋` with `t` 0.08 (melee), 0.36 (ranged), 0.04 (magic) | ref: battle entity algorithm, "not wild" (question 1) |
| A pet's **critical** chance and damage: its monster's plus 4 and 70 | ref: the mate's statistics refresh |
| **A partner**: `g(f) = L + 9 + ⌊(L − 1) f / 10⌋`; damage `g` of its kind's factor (least and most alike, no added damage); hit rate melee `g(r)`, ranged `2g(r)`, magic 0; dodge `g(r)`; defence `⌊g(f) / 2⌋` per kind's factor; **no critical hits** | ref: battle entity algorithm (the partner branches), the mate's statistics |
| A monster without a race row gets no base (only its monster's added numbers); a monster the version lacks gets no sheet | ours |
| A pet's attack and defence upgrades are its monster's; a partner's are its weapon's and armour's | ref: the mate's statistics |

## 3. A partner's equipment and card

| Rule | Source |
|---|---|
| A partner's worn items (`ItemPlace::Partner { mate, part }`, D118) add as a player's do: numbers, rarity, upgrade, shell and rune lines (`MateGear` maps a part to its equipment slot) | ref: the mate's statistics (the partner's weapon, armour, gloves, boots) |
| The card counts **only while the partner is transformed**: its element and rate replace the monster's, its definition's effects add | ref: the mate's statistics (the card counts while used); plan D119 |
| The card skills' ranks scale the skills' effects where they are resolved (combat), not on the sheet | plan D123 |

## 4. `stats.get` and `$stats`

`stats.get mate=pet|partner` and `$stats mate=…` answer with the team companion's sheet standing on its map
(`../stats/api.md` §3): `mate` and `monster` instead of `class`; its `companion` source renders `monster` and `level`.
A companion off the map: `not_found` (`mate`).

## 5. Open questions

1. **A pet's weapon and armour levels** are `L + monster level − weapon level` in the reference (the level relative to
   the monster's, added to the companion's); this looks like an inversion of `L − (monster level − weapon level)`.
   Copied as written until the client's numbers say otherwise.
2. **A monster without a race row**: the reference has a row for every race; ours gives such a monster only its added
   numbers (a content check could forbid it).
3. **Mate buffs on transform**: the reference does not clear a partner's buffs when it transforms or turns back;
   neither do we, so a buff of the untransformed partner stays on the transformed one.
