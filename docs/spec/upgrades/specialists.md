# Upgrades: specialist cards (upgrade, perfection, wings, the dragon blessing)

Task 7.7 (`docs/plan/phase-7.md`, D138, D139): the card upgrade +1 to +20 with its scrolls, the free scrolls and the
sigil; destroyed cards; perfection; the point caps above +15; the +18 to +20 buffs and the +20 blessing; the wings items
and looks. Code: `crates/systems/upgrades/src/{cards,perfection,wings}.rs`; the sheet's part
`crates/rules/src/stats/sources/specialist.rs`; the kept buffs `crates/systems/specialists/src/{transform,reconcile}.rs`
and `crates/systems/buffs/src/end.rs`. The system's routing, the attempt shape, the rolls and the held answer:
[`equipment.md`](equipment.md) §2. Content: `specialists.toml` (format 5: [`../content/format.md`](../content/format.md),
converted once from the reference data; the code's own tables hand-written). A card's values: D145,
[`../specialists/cards.md`](../specialists/cards.md) §1.

"ref" below is the reference server; every rule is `Assumed` until the owner's play test unless it names the client.

## 1. Packets

| Packet | Direction | Fields | Source |
|---|---|---|---|
| `up_gr 9 <pocket> <slot>` | C→S | the card upgrade, unprotected | ref (upgrade packet handler, `SP_UPGRADE`) |
| `up_gr 25 / 26 / 90 <pocket> <slot>` | C→S | protected by the lower, higher, dragon scroll (the server picks the step's scroll: §2) | ref (`SP_UPGRADE_SCROLL_BLUE/RED/DRAGON`) |
| `up_gr 35 / 38 / 42 <pocket> <slot>` | C→S | the chicken, pyjama, pirate free scroll | ref (`FREE_*_UPGRADE`) |
| `up_gr 41 <pocket> <slot>` | C→S | perfection | ref (`SP_PERFECTION`) |
| `wopen 9 0`, `wopen 41 0` | S→C | the NPC's card upgrade and perfection windows (`n_run 12 9`, `n_run 12 41` when the NPC's dialog has the button) | ref (window types 9, 41); task 7.3 |
| `wopen 35 0` (`38`, `42`) | S→C | the free scroll's `u_i`: its window, recorded as the scroll's own (D133) | ref (general item handler) |
| `u_i <kind> <user> <pocket> <slot> <a> <b> <c> <card pocket> <card slot>` | C→S | the sigil and the dragon gems: the card in the seventh and eighth fields after the header (`cellons::target`) | ref (sigil and gem handlers: their split's fields 8 and 9, which count the keep-alive number) |
| `qna #u_i^1^<id>^<pocket>^<slot>^3 <text>`, answered `u_i 1 <id> <pocket> <slot> 3` | S→C, C→S | the wings items' question; the answer field (fifth after the header) not 0 confirms | ref (wings handlers) |
| `slinfo …` | S→C | §8 | ref (`slinfo` generation) |
| `c_mode`, `in` | S→C | the morph upgrade 2 field: the design shown (§6) | ref (`MorphUpgrade2`) |
| `eff 1 <id> 3005` / `3004`, `msg 0`, `say`, `msg 5` (shout), `shop_end 1` / `2`, `guri 6 1 <id> 0 0`, `modal 1` | S→C | as in [`equipment.md`](equipment.md) §1 | ref |

## 2. The card upgrade (`up_gr 9`, `25`, `26`, `90`)

| Rule | Source |
|---|---|
| Windows: 9 (`n_run 12 9`) for every type; a scroll type also from its own window code (25, 26, 90) opened by `n_run 12`, as the equipment's scroll variants. In reach, busy refused | plan D144; *ours* (the reference checks no window) |
| The card: a specialist card of the content, not a partner's, at a pocket place (any pocket: the full content keeps cards in the equipment pocket, the synthetic one in the specialist pocket). Anything else, or no step for its upgrade (+20, or a row the content lacks): only the guri | ref |
| A destroyed card: "You can't upgrade Specialist Card with a dead soul!" in the middle, the guri | ref (`ITEM_SHOUTMESSAGE_CANT_UPGRADE_DESTROYED_SP`) |
| The step (`[[upgrade]]` of the card's upgrade, +0 to +19): its card level, else "Specialist must have at least level {n} to upgrade!" in the middle | ref (`SpLevelNeeded`; the client's "Dragon Card Protection Scroll … a specialist card of level 15-19") |
| Checked together before anything is spent, the first missing named ("Not enough gold." / "Not enough items - {n}x {item}." in yellow): the gold, the step's materials (angel feathers 2282, full moon crystals 1030), the souls of the card's groups (`souls` rows with the card's `group`, and those without a group), and for a protected attempt one of the step's scrolls | ref (its order: level, gold, feathers, moons, souls, scroll); D144 |
| The scroll: the first of the step's `scrolls` the player holds (the limited copy is listed first: 9463 before 1363 to +10, 9464 before 1364 to +15, dragon 9287 to +20); none held: the last is named missing. The `up_gr` type does not choose the scroll | ref (`GetSpProtectionScrollToUse`); plan D138 |
| Spent first: the gold, the materials, the scroll (source `upgrade card`) | ref |
| Roll (D143): a number in `0..10000`: below `success` succeeds, the next `destroy` destroys, the rest fails. Forced `success`, `destroy`; any other forced outcome fails | ref (its weighted bag: success, fail `10000 − success − destroy`, break `destroy`); the reference's event bonus and pity not copied (D151) |
| The souls are spent after the roll, unless the attempt is protected and does not succeed | ref (`RemoveSpecialItems` on success, on an unprotected break, on an unprotected fail) |
| **Success:** one upgrade more; `eff 3005`; "Specialist Card upgraded successfully!" in green in the chat and the middle; from +15 the shard's shout "Congratulations! {player} has upgraded their {item} to +{n}!" (`msg 5`) | ref (`UPGRADE_MESSAGE_SP_SUCCESS`, the shout at `Upgrade >= 15`) |
| **Destruction, unprotected:** the card stays in its pocket with `specialist.destroyed` (not the reference's rarity −2, D138); "Specialist Card soul has been destroyed!" in red. **Protected:** kept as it was; `eff 3004`; "Specialist Card upgrading failed but item was saved." in red | ref (`UPGRADE_MESSAGE_SP_DESTROYED`, `…_FAILED_SAVED`) |
| **Failure:** nothing changes; "SP upgrading failed!" in red | ref (`UPGRADE_MESSAGE_SP_FAILED`) |
| Every outcome: the card's `changed` event, `ItemChanged` (the sheet, `slinfo`, a transformed look), its `ivn`, the end of the animation and `shop_end 2` after a protected attempt, `shop_end 1` otherwise; held until saved (D141) | ref; plan D141 |
| Detail: `{"roll":…,"of":10000,"outcome":"success|fail|destroy","upgrade":[before,after],"protected":…,"destroyed":…}` | plan D142 |

### 2.1 A destroyed card

`specialist.destroyed` (D145, `items.lines` v3): the card stays in its pocket. It cannot be worn ("You can't wear
destroyed Specialist Card." in the middle: the inventory's equip rules), transformed into (the same line at `sl 0`/`sl
1`: ours, the reference cannot wear one), upgraded or perfected (§2), take a sigil or a gem (§3, §7). `slinfo` sends it
(§8). *Ref: rarity −2 and its checks; the mark is ours (D138).*

A player card stored at rarity −2 by the earlier code (before `specialist.destroyed`) is settled when its character
enters the world: destroyed in its progress (made when it had none), its rarity 0, saved so; every check reads the one
flag. Equipment of rarity −2 is not touched (the content's kind tells a card). The settle is logged as an item
`changed` event (`{"rarity":[-2,0],"destroyed":1}`, source `enter: destroyed card settled`) and saved with the
inventory, so the item's history ends at the stored rarity (the audit). *Ours: PR #19 B2.*

A **soul revival stone** (`revival`: 1365, 9039), `u_i` pointed at a destroyed player card (§1; an intact card:
nothing, the stone kept): busy refused; the stone spent (`upgrade card revival`), the card intact again (`changed`
`{"destroyed":[true,false],"points":…}`), the daily specialist points full; "Your Specialist Card soul has been
resurrected!" in the middle, `guri 13 1 1 <character>`, `sp`, the card's `ivn`, held until stored (D141). *Ref: the
upgrade item handler (rarity −2 back to 0, the basic points to their maximum); council P7B U11.*

## 3. The free scrolls and the sigil

| Rule | Source |
|---|---|
| A free scroll (`[[free_scroll]]`: 5107 → `up_gr 35`, 5207 → `38`, 5519 → `42`), used (`u_i`, kind special, effect 0): `wopen <type> 0`, the window recorded as the scroll's (its place checked at the attempt). Nothing spent | ref (general item handler: `SCROLL_CHICKEN` and the others) |
| `up_gr 35|38|42` in that window: the card must be one of the scroll's `cards` (907, 900, 4099); else only the guri. Destroyed: the message. No step: the guri | ref (the card's number checked); plan D138 |
| No level, gold, material or soul: the scroll alone is spent (not the reference's souls of every card on a success: a defect not copied) | ref (the free path); plan D138 |
| A protected attempt (§2's roll and outcomes, `shop_end 2`), source `upgrade card free` | ref |
| The sigil (`[sigil] item`, `below`): `u_i` pointed at a card (§1) below `below`; else "You can't use this item." in the middle, the sigil kept. A free protected attempt, the sigil spent (source `upgrade card sigil`). **The client has no sigil** (`item = 0`): the use never matches until the content names one | ref (sigil handler: effect 10,000, below +15) |

## 4. Above +15 (D139)

| Rule | Source |
|---|---|
| The steps +15 to +19 are content rows like the others (card level 51, the dragon scroll, the souls of every card: 2630) | ref data (`sp_upgrade_configuration.yaml`); the client's dragon scroll text |
| A kind's effective level is capped by the upgrade's band (`[free_points] level_cap`): 100 to +15, 105, 110, 115, 120 at +16 to +19, the last band reaching +20 (120) | ref (`GetSlMax`) |
| The free points of +16 to +20 (`by_upgrade`: 188, 203, 218, 233, 249) and the cost and effect rows above level 100 are rows of `[free_points]`, `[costs]`, `[effects]`: no code reads a level of 100 | ref (`SpPointsBasic`, `SlPoint`, the damage, defence, element and HP tiers); [`../specialists/points.md`](../specialists/points.md) |
| `$item` makes cards up to +20 | plan D138 |

## 5. Perfection (`up_gr 41`)

| Rule | Source |
|---|---|
| Window 41 (`n_run 12 41`), in reach, busy refused | plan D144 |
| The card as §2 (a partner's or another item: only the guri); destroyed: §2's message. 100 perfections or no row for the count: the guri | ref |
| No stone for the card's groups (`[[stones]]`): the guri | ref (stone 0: never held) |
| Every value at 50: "This Specialist Card can't be perfected any further." in the middle, nothing spent | *ours* (the reference's draw has nothing left and throws) |
| Checked, then spent (source `upgrade card perfection`): the row's gold and `stones` of the group's stone | ref |
| Roll (D143): below the row's `success` succeeds; forced `success` succeeds, anything else fails. On success, in this order: the points, drawn in `[least, most]` (`most − least + 1` choices); the value, drawn by `[perfection_weights]` (attack, defence, element, HP/MP 4; the four resistances 1) among the values **below 50** | ref (`PerfUpgradeConfiguration`, its count then its stat bag skipping values ≥ 50) |
| The value gains the points **up to 50** (none passes 50: the reference's does, a defect not copied); one perfection more | plan D139 |
| **Success:** `eff 3005`; "Perfection successful: {value} +{points}" (the points gained) in green, chat and middle. **Failure:** "SP Perfection failed!" in red. Both: `changed`, `ItemChanged`, the card's `ivn`, `shop_end 1`, held | ref (`PERFECTSP_MESSAGE_SUCCESS`, `PERFECTSP_<value>`, `PERFECTSP_MESSAGE_FAILURE`) |
| Detail: `{"roll":…,"of":10000,"outcome":…,"value":"attack","points":[before,after],"count":[before,after]}` | plan D142 |

**On the sheet** (transformed only, D76; `../stats/sheet.md` §3.6): each value times `[perfection_effects]` (hand-written
from the reference's code: attack × 10 to `attack.flat.all`, defence × 10 to `defence.flat.all`, element × 1 to
`element.fairy`, HP/MP × 100 to `hp.specialist` and `mp.specialist`, each resistance × 1 to its resistance), each a
contribution `specialist perfection <value>`; a stored value above 50 counts as 50. *Ref: `SpDamage × 10` damage,
`SpDefence × 10` defence, `SpElement` element rate, `SpHP × 100` HP and MP, `Sp<resistance>`.*

## 6. Wings

| Rule | Source |
|---|---|
| A wings item (kind special, effect 650, the design in its value): the player transformed with a card ("You are not wearing a Specialist Card!"), not already with these wings shown ("You can't use the same wings!"), the card at +1 or more ("To change the wings of the Specialist Card, it must have an upgrade level higher than 0."), all in the middle | ref (wings handler, its order) |
| The question first (`qna`, "Do you want to change your specialist wings?"); the answer: busy refused, the item spent (source `upgrade wings`), the card's design set (`wings`) and its look reset (`wings_look` 0); `changed`, `ItemChanged`: the look (`c_mode`), `slinfo`, the design's buffs (the specialists system lands them, the buffs system ends the old design's, D114). Held until saved | ref (old buffs removed, the design, `c_mode`, the stats, new buffs) |
| A look item (`[[wings_item]]`: random wings 9591 designs 1–20, the retro colour changer 9781 21–26, the mecha one 13247 30–35): transformed; the card has wings ("Your Specialist Card needs wings to use this."); +1 or more; a colour changer only on a card showing a design of its `needs` (21–27, 30–36: "You only can use this item if you are using a Retro Wings." in yellow); the question; then the item spent (`upgrade wings look`) and the look drawn among the designs **other than the one shown** when there is another (one draw, D143), stored in `wings_look`. Only the look: the buffs stay the design's | ref (random, retro and mecha handlers; their draws one past the last and the retry by `+1` not copied); `needs` hand-written from their checks |
| The design shown (`c_mode` and `in`'s morph upgrade 2, presence): `wings_look` when set, else `wings` | ref (`MorphUpgrade2`) |

## 7. The +18 to +20 buffs and the dragon blessing (D139)

| Rule | Source |
|---|---|
| A dragon gem (`[blessing] gem`: 9288 fire, 9289 water, 9290 light, 9291 shadow), `u_i` pointed at a card (§1): a player's card, not destroyed (ours), at `[blessing] upgrade` (+20) or more, else `modal 1 Only Specialist Cards upgraded to +20 or higher can be enchanted with a dragon element.` and nothing spent; busy refused; the gem spent (`upgrade card gem`), `gem_element` set; "The Specialist Card has been enchanted with a dragon element." in the middle | ref (dragon gem handler) |
| While transformed, the card keeps running (`Specialists::transformed_cards`): its wings design's buffs (D114), its upgrade's buff (`[[upgrade_buff]]`: +18, +19, +20; the client has no 4516–4518, so the table is empty today), and from `[blessing] upgrade` the blessing of its gem's element (943–946), 942 without a gem. Each lasts while transformed (no end, kept on death, ended on turning back) | ref (the transform handler: the blessing's BCards, the upgrade's buff `NO_DURATION`, the wings' buffs; untransform removes them) |
| They land after a transformation's buff changes (`CardApplied`); a change of the card (`ItemChanged`: wings, gem, `sp.set`) lands those missing and ends those it no longer gives; a commit of `SpecialistRules` does the same for every transformed player (the specialists system's reconciler: `CardEndRequested`, then `CardApplied`) | plan, reload table (`SpecialistRules`: Reconcile) |
| The blessing is a buff here (its BCards on the sheet as the buff's, its icon in `bf`); the reference adds its BCards to the card's own (no icon): question 2 | ours; D139 |
| The blessing's BCards (54.2–54.5, 55.5) decode as the dragon extra-hit procs (`ExtraHit::{Dragon, FireDragon, IceDragon, MoonDragon, LightDragon}`); the combat system carries them out (`combat::procs::dragon_hit`, council P7B U9): after a **skill's** hit (cast ID other than 0) that did damage to a target still alive, the dragons that fired (each its chance) give **one** extra hit for the largest percent among them (`rules::procs::dragon_damage`: percent × damage / 100, rounded down; through the damage path, `DamageRequested`), and the blessing card's `breath` buff (`[blessing] card`: 947 fire, 948 ice, 949 moon, 950 light; the neutral 942 none) lands on the attacker | reference (the dragon blessing's hit: `CastId == 0`, no damage or a dead target, nothing; the largest second value, never summed; the breath on the caster) |
| The dragon's own `su` (the reference broadcasts one with its dragon effect for the extra damage) is not sent: the extra damage reaches the client as the damage path's HP change; question 7 | ours |

## 8. `slinfo`

| Field | Sent | Source |
|---|---|---|
| 30 destroyed | `specialist.destroyed` | ref (`IsDestroyed`: rarity −2 there) |
| 35 stone upgrade | the perfection count | ref (`SpStoneUpgrade`) |
| 36–43 stones | the eight perfection values (attack, defence, element, HP/MP, fire, water, light, shadow) | ref (`SpDamage` … `SpDark`) |
| 44 gem element | `gem_element` (0 none, 1 to 4) | ref (`SpGemElement`) |
| 45 wings | the wings item of the design (`[[wings_look]] look` of `wings`; 0 without) | ref (`EquippedWingsVNum`: the wings item used) |
| 46 wings look | the look item of `wings_look` (0 without) | ref (`AppearanceWingsVNum`) |
| 47 resettable | `wings_look` set | ref (`CanResetWingsAppearance`: set by the look items) |

## 9. Open questions

1. **Sigil.** No sigil in the client; the code follows the reference's handler (below +15, protected, free) and waits
   for the content to name one.
2. **The blessing's form.** The reference adds the blessing card's BCards to the card's own effects (no buff icon);
   the plan makes it a buff lasting while transformed (with `bf`). The client's view of 942–946 settles it.
3. **The free scrolls' level.** The reference's free path checks no card level; neither do we. The official game may.
4. **The upgrade buffs 4516–4518** are not in the client's cards: the table is empty, the code applies a row when the
   content adds one.
5. **The scroll variants' windows.** A card scroll's `u_i` opens its window (`guri 12 1 <character> <window> 0`: 27
   lower, 28 higher, 100 dragon, the reference's codes); `up_gr 25`, `26`, `90` are gated by the step's scroll (the
   handler checks it), not by a window (council P7B U4). Which window a scroll opens follows the card rows: the first
   set of scrolls in upgrade order is the lower, the second the higher, every later one the dragon (the content names
   no range); the play test confirms the client's window for each.
6. **Retro and mecha colour changers** need the shown design in 21–27 and 30–36 (`needs`, from the reference's
   checks, whose second half compares the upgrade by mistake).
7. **The dragon's `su`.** The reference shows the dragon's extra damage as its own `su` with a dragon effect; here it
   is the damage path's HP change only. The effect's number is not in the content; the play test shows whether the
   client needs it.
