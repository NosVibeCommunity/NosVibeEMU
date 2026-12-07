# Specialist cards: transforming and turning back

The specialists system (`crates/systems/specialists`, task 6.2; plan D107, D108, D113, D114): the bar, the
transformation and its refusals, turning back and the cooldown, the look others see. The point pool and its drain are
[`points.md`](points.md); the card's progress [`cards.md`](cards.md); the card on the sheet, its skills and quick bars,
its experience and bars are task 6.3's.

## 1. State

| Rule | Source |
|---|---|
| A transformed player holds `Player::specialist: Option<Box<Transformation>>`: the card's instance number, its definition, its item `morph` (the look and the quick bar), when it transformed, the card's skills (inline, filled by task 6.3), the bar value (D115, task 6.3), the drain's next tick and its count. `None` untransformed; turning back drops the box | plan D107; ours: the morph is kept for the quick bar and repaired by the reconciler (§6) |
| The bar's start (`Fight::specialist_bar`) and the cooldown's end (`Fight::specialist_ready`) are times on the player's `Fight`: they run while no transformation exists. Ours, not the plan's "bar start in the transformation": a transformation exists only once transformed, so every reader asks one thing | plan D107 (cooldown in `fight`); ours (the bar) |
| **Timers are data.** The bar, the cooldown and the drain are times read by the specialists system's map tick: nothing is scheduled, nothing to cancel on death, logout, a map change or a reload; a recording keeps them (format 12) | brief; as combat (`../combat/skills.md` §5) |
| Not saved: a login starts untransformed; leaving the world drops the transformation and the bar silently (`LeavingWorld`) | plan D107 |
| A map change keeps the transformation, its drain and the cooldown; a bar not finished is dropped (`LeftMap`) | reference server (the specialist survives a map change); ours (the bar: the client drops its delay on a map change) |
| **Death does not turn back**; the drain stops while dead (§ points) | plan D107 (reference) |

## 2. `sl 0` and `sl 1`: the order of the checks

`sl <type> ...`. In order (each refusal changes nothing; "dancing ends" is `guri 6 1 <id> 0 0` to the map):

| # | Check | Answer | Source |
|---|---|---|---|
| 1 | no card worn | `msg 0 You are not wearing a Specialist Card!` | ref: transform packet handler |
| 2 | dead (sealed: none yet) | silent | ref |
| 3 | `sl 10` | spending points: [`points.md`](points.md) §4 | ref |
| 4 | sitting | stands up first (`rest 1 <id> 0` to the map), not a refusal | ref |
| 5 | a debuff held (`disposition = "bad"`) | `msg 0 You can't remove the Specialist Card because of a negative effect.`, dancing ends | ref |
| 6 | on a vehicle; morphed by something else | none exist yet: the checks have no state to read (question 5) | ref |
| 7 | transformed: casting, or a skill within `turn_back_after_skill_ms` (3 s) | silent; else **turn back** (§3) | ref |
| 7b | the worn card is destroyed (`specialist.destroyed`, D138) | `msg 0 You can't wear destroyed Specialist Card.`, dancing ends (at `sl 0` and `sl 1`) | ours (the reference cannot wear one): [`../upgrades/specialists.md`](../upgrades/specialists.md) §2.1 |
| 8 | the cooldown after turning back runs | `msg 0 Specialist Card is in cooldown - <s> second(s).` (whole seconds left, rounded down) | ref |
| 9 | a skill within `after_skill_ms` (2 s, inclusive) | silent | ref |
| 10 | `sl 0`: the bar starts | `delay <bar_ms> 3 #sl^1` to the player, `guri 2 1 <id> 0` to the map | ref (`GuriType.Transforming` = 3; the "in exploration" guri) |
| 10 | `sl 1`: the bar did not run `bar_ms` (2 s) since `sl 0` | silent | ref (the delayed action "wear specialist") |
| 11 | `sl 1`: casting | silent | ref: transform event handler |
| 12 | a partner's card (or an inert one, or one without a look: ours) | dancing ends | ref |
| 13 | a skill still cooling down | `msg 0 You need to wait until all cooldowns finish!`, dancing ends | ref |
| 14 | the reputation icon below the card's `reputation_level` | `msg 0 Not enough reputation!`, dancing ends — **not checked yet** (question 1) | ref |
| 15 | a fairy worn whose element the card does not accept (`Specialist::accepts_fairy`: a neutral card any; else its `fairy_elements` or its own; no fairy always) | `msg 0 The fairy element is different than the SP element!`, dancing ends | ref; plan D113 |
| 16 | the cooldown | its message, dancing ends | ref |
| 17 | transforms (§3) | | |

The job level is checked when the card is worn ([`../items/equipment.md`](../items/equipment.md), rule 6), not here.
The timings are `specialists.toml` `[transform]` (owner question 3: the cooldown 10 s as content).

## 3. Transforming and turning back: the packets

| | In order | Source |
|---|---|---|
| **Transform** | the bar dropped; the transformation set; `sp` to the player; `Event::Transformed` → presence: `c_mode` to the map (§4); specialists: dancing ends and `eff 1 <id> 196` to the map, then the buffs the card keeps (`CardApplied`, cast by the player at its level, lasting while transformed: its wings design's `[wings]`, question 6; its upgrade's `[[upgrade_buff]]` at +18 to +20 and the `[blessing]` of its gem's element at +20, task 7.7); stats: `stat`, `sc`, `cond` when they change; combat: (task 6.3: `ski`, the quick bar); buffs: every buff not `kept_on_specialist_change` ends (`bf … 0`) | ref: transform event handler (`sp`, `c_mode`, the end of the dancing, `lev`, the effect, `stat`, `sc`, `cond`, `ski`, quick list, wings last); plan D114. Ours: the buffs end after the look, not before (subscribers run in the game's system order; the client is told the same) |
| **Turn back** | the transformation dropped, the cooldown starts (`cooldown_ms`); while draining `scp 0` and `sp`; both pools empty: `msg 0 You have no SP points left! You can't transform now!`; `Event::TurnedBack` → presence `c_mode` with no form; specialists: dancing ends, `say … 11 Specialist transformation in cooldown: <s> sec.`, `sd <s>`; stats; buffs: the buffs not kept end (the wings' buffs with them) | ref: untransform handler (`scp 0`, the chat line and `sd 10`, `c_mode`, `guri 6`) |
| **The cooldown ends** | on the tick: `say … 10 Specialist transformation cooldown finished.`, `sd 0` | ref: the character system's specialist cooldown |
| **Turning back happens on** | `sl 0` transformed; both pools empty at a drain tick; the card it transformed with no longer worn (`TakenOff`/`Equipped` of the specialist slot: a game master's command); a reload (§6); `Event::TurnBackRequested` (an effect's `AbortTransformation`: the opponent of the attack it fires on; combat and buffs carry the order) | plan D107 |

## 4. The look (D108)

`c_mode 1 <id> <morph> <upgrade> <wings> <arena winner> <size> <wings costume morph>`; the player's `in 1` carries the
same three (`morph`, `morph_upgrade` = the card's upgrade, `morph_upgrade_2` = the wings' design shown: the look a
look item drew, else the design, task 7.7); `c_info` its
`morph`, `specialist_upgrade` and `morph_upgrade` (both the card's upgrade). All `0` untransformed. Presence builds
them from `Player::specialist` and the worn card (`look::form`), at every map join and on `Transformed`/`TurnedBack`
(to the map, to the player alone when invisible). The morph is the card's **item** `morph` ([`cards.md`](cards.md)
§5). *Source: reference server, `c_mode`, `in` and `c_info` generation (`Morph`, `MorphUpgrade` = the card's
`Upgrade`, `MorphUpgrade2` = its `Design`, all while the card is used).* **Not copied:** the reference's `c_mode`
builder overwrites the morph with a constant (200) before sending it (a defect, plan "Reference defects"). The size
(100), the arena mark and the wings costume's morph (0) are not kept yet. A card's own skin is Phase 7.

## 5. Equipment while transformed

| Rule | Source |
|---|---|
| No specialist card is put on while transformed (silent) | ref: equip handler (`UseSp` returns) |
| A fairy whose element the card does not accept is not put on: `msg 0 The fairy element is different than the SP element!` | ref: equip handler; plan D113 |
| The specialist card is not taken off while transformed: `say … 10 You can't change Specialist Card now!` | plan D107 (question 4) |

## 6. Reload (D126)

The specialists system reads `ItemStats` and `ItemAttributes` with `Reconcile` (a transformation keeps its card's
morph), `SpecialistRules` at use. On a commit that changes items, every transformed player of every open instance:
its card no longer a player's card that gives a look (removed, inert, another kind, a partner's, morph ≤ 0) → turns
back; its item morph changed → the transformation takes it and `c_mode` goes to the map again. The checker reports a
transformation whose card does not give the morph it keeps. The timings, maxima and drain are read at use.

`SpecialistRules` is reconciled too (task 7.7): on its commit every transformed player ends the buffs lasting while
transformed that its card no longer gives (`CardEndRequested`) and lands those it now gives (its wings design's, its
upgrade's, the blessing: `Specialists::transformed_cards`). No checker: a card the content lacks never lands.

## 7. Open questions

1. **Reputation.** Reputation ranks are game data of a later phase (presence sends icon 0); the check (row 14) has no
   icon to compare and lets every card through. With icon 0 it would refuse every card above level 0.
2. **A late `sl 1`.** A bar not followed by `sl 1` stays until the next `sl 0`, a map change or a logout; `sl 1` any
   time after it transforms (the reference's delayed action may expire: not checked). An `sl 1` after the bar spends
   it whether it transforms or is refused (rows 11–16): a later `sl 1` needs a new bar (reference: the delayed action
   completed before the transform event's checks; council P6A).
3. **The `guri 6` of turning back.** The reference sends `guri 6 0 0 0 0` (entity 0 of kind 0); we send the player's
   end of the dancing. The owner's live test decides.
4. **Taking the card off while transformed.** D107 refuses it; the reference's take-off handler turns the player back
   first (after its own checks). Kept as the plan says.
5. **Vehicles, seals and other morphs** have no state yet; their checks come with them.
6. **The wings' buffs' duration.** *Settled (council P6A, reference):* they last while transformed, whatever their
   card's duration: `CardApplied { while_transformed: true }` lands them without an end (`bf … 0.<card>.0`), a death
   keeps them (it does not turn back), turning back ends them whatever their card's marks, a logout never saves them;
   a recording marks them (`/t`, `../toolkit/recorder.md`).
7. **The refusal order of `sl 1`.** The packet handler's checks (§2 rows 1–9) run again before the event handler's
   (rows 11–16), as the reference does.
