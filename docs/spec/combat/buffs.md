# Buffs and the effect engine at run time

The buffs system (`crates/systems/buffs`, task 5.7; plan D96, D97): cards running on players and monsters, their
groups, ends, periodic effects and states, on the sheet and in the client's packets. A card's effects are decoded by
the content ([`effects.md`](effects.md)); the sheet folds them ([`../stats/sheet.md`](../stats/sheet.md)); HP and MP
change only through combat's paths ([`hits.md`](hits.md) §2, §3).

## 1. Running buffs, and the version they keep

| Rule | Source |
|---|---|
| An entity's running buffs are `world::Effects`: per card its group and level, its caster and the caster's level, when it landed, ends and starts its side effects, its marks (`bad`, `saved`, `kept_on_death`), the card that may follow it, the content version it came from; and the decoded effects of its slots. A player's are on its row (`Player::effects`, `None` until one lands), a monster's in its instance's pool (`Population`, by slot), so the monster's row stays within `monster_entity_bytes` and an unbuffed entity costs one empty option | plan D96; brief (monster buffs off the entity record, as its attackers) |
| **The version a buff started with** (D51): its slots' decoded effects are copied onto the entity when it lands and read from there until it ends; a reload that changes the card changes only the buffs that land after it (scenario `buffs/reload`). The values that scale with a level are resolved with the caster's level when the sheet folds them (plan §8.4) | plan D51, §8.4 |
| **A copy, not a content pin** (ours; the plan's reload table says `Pin`): the stats system reads a player's buffs into its sheet and cannot read another system's pins; a monster's buffs go with their instance when it winds down, with no event to let a pin go; and a recording carries the copy as data (§9). The buffs system declares `Cards` and `Monsters` `ReadAtUse`: it reads a card when it lands, a monster's level and element when its overlay is rebuilt | ours (question 1) |
| **No timers** (brief): a buff's end, its side effects' start and each periodic effect's next tick are times on the entity, which the buffs system's map tick checks every 100 ms (§3), as combat keeps its deadlines ([`skills.md`](skills.md) §5). A deadline acts on the first tick at or after it; nothing has to be cancelled when a buff or its holder goes; a recording writes them down | brief; ours |

## 2. A card lands (`CardApplied`)

Any system asks with `Event::CardApplied { target, card, caster, level }` (a skill's or a proc's card, a saved buff
at entry, `buff.apply`); the buffs system answers it. In order:

| # | Rule | Source |
|---|---|---|
| 1 | The card exists in the version, and the holder lives (a player in the world, on a map, not dead; a monster with HP). Else nothing (`refused`) | reference server: buff add (a null buff is skipped) |
| 2 | A card of an element (not neutral) lands only on a holder of that element: a player's worn fairy's, a monster's own | reference server: buff add (element check) |
| 3 | A bad card (`disposition = "bad"`) is resisted with the holder's chance: its sheet's `debuff_resist.all` plus the card's category's (`general`, `magic`, `poison`, `disease`), each effect counted only when its level limit reaches the card's level; a roll under 100 below the chance resists it (`resisted`) | reference server: the resistance check ("never a bad effect" by category up to a level); catalogue §6.4.8 (every bad card goes through it); ours: the chances add (question 3) |
| 4 | **Groups (R1).** A card of the same group runs: the same card starts over (`renewed`: its time, its periodic effects, the new caster and level); one of a higher level stays and this one does not land (`outranked`); any other is replaced (`replaced`: it ends, `bf` with time 0). No card of its group: it lands (`landed`); cards of other groups stack. A `saved` card (a one-hour item buff) is out of the group rule: it lands beside the cards of its group (saved or not), and only the same card starts over | catalogue §2.1 R1; reference server: buff add (the same card removed first; by group: a higher level stays, the same level and card refreshes, anything else replaces; the group rule skipped when either buff is "big", the one-hour item buffs kept on logout); council P5B |
| 5 | It runs from now: its end after its `duration` (tenths of a second; negative: it never ends), its side effects after `side_effects_delay` (tenths) | reference server: a buff's duration (`× 100` ms, negative never expires) and its second BCards' delay (`× 100` ms) |
| 6 | `bf` to a player holder (§4); `bf_e` twice to the instance for a `constant` card | reference server: buff add (the buff packet; a constant card's effect broadcast with time 0 then its duration) |
| 7 | Its effects that act once at the start (`Activation::OnApply`) are carried out (§6), each rolling its slot's chance (when not 0) and its proc's chance (when under 100); its side effects that act once are carried out when their delay is over (on the tick), at once without a delay | reference server: buff add (its first, non-periodic, non-trigger BCards executed), the BCard tick system (the second BCards executed once after their delay), each BCard's handler rolling its chance; council P5B |
| 8 | `BuffsChanged { entity }`: the stats system rebuilds a player's sheet; a monster's overlay was rebuilt (§3); a `saved` card is written to the player's progress (§5) | plan D95, D96 |

**Ends** (`bf` with time 0, `BuffsChanged`): its time runs out (then the card it names `on_expiry` follows with its
chance, cast as it was: a roll under 100 below the chance), another card of its group replaces it, its holder dies
(§5), a game master clears it (`buff.apply clear`). *Reference server: the BCard tick system's expiry (the "timeout"
card) and the buff remove handler.*

## 3. While it runs

| Rule | Source |
|---|---|
| **On the sheet.** A player's running buffs are the sheet's last source, `buff` (`Source::Buff { card, level, effect }`), after the passive skills; their values resolve with the caster's level (`StatSheet::effect_at`). Rebuilt on `BuffsChanged`, never per hit | plan D96; catalogue §0 (a buff scales with its caster's level) |
| **A monster's overlay** (D88): a sheet of its buffs' contributions alone (`StatSheet::rebuild_overlay`, its kind's level as the holder's), rebuilt on every change, kept (empty) when the last buff ends so its buffers stay warm. In a hit it is the monster's first layer, and its always-on flat values join the numbers the pipeline starts from (attack, hit rate and critical chance by the monster's attack kind; defences, dodge, resistances), as a player's sheet's join its profiles (`hit::with_buffs`) | plan D88; [`hits.md`](hits.md) §1 |
| **Counts.** A side of a hit counts its good and bad buffs (`Fighter::buffs`, `debuffs`: conditions "per buff", "per debuff") | plan §8.3 |
| **States** (`StateFlag`) are the sheet's (a player's) or the overlay's (a monster's) state set. Read now: `cannot_move` refuses `walk` ([`../world/movement.md`](../world/movement.md) §2.2) and holds a monster where it is; `cannot_attack` refuses `u_s` and `u_as` (`held`, [`skills.md`](skills.md) §3) and keeps a monster from attacking; `cannot_attack.melee`, `.ranged`, `.magic` refuse the skills of that kind; `cond` shows "cannot attack" and "cannot move" and is sent again when either changes. The pipeline reads the rest (crits, dodge, morale, ...) as it reads every layer's states | reference server: `cond` generation, the walk handler, the skill handler's first check, the monster AI's checks; ours: the per-kind refusals (question 5) |
| **Side effects** start at their time: they join the sheet (`BuffsChanged`), a periodic one acts at once, and one that acts once acts then, as the buff's copy holds it (a reload meanwhile changes nothing, §1) | reference server: the BCard tick system (second BCards added after the delay) |
| **Periodic effects** (`Activation::Periodic { every }`): every `every × 2` seconds, the first on the first tick after the buff landed; a slot with a chance acts when a roll under 100 is below it. What it does is §6 (a bleeding: `DamageRequested` in its caster's name; a regeneration: `HealRequested`). At its end the buff ends before a tick due at the same time | reference server: its card reader (tick period `interval × 2` s), the BCard tick system (expiry first; a tick when its period passed, the first at once; the chance rolled); `effects.md` question 27 |
| The tick's order per entity: buffs that ran out end (at most 16 per tick: a chain of cards without time waits for the next), side effects start, then each periodic effect due acts (at most 16 per tick) | reference server: BCard tick system; ours: the bounds |

## 4. Packets

| Packet | When | Source |
|---|---|---|
| `bf <type> <id> <charge>.<card>.<tenths> <caster level>` to the holder (a player) | a card lands or starts over (its time left in tenths; 0 for one that never ends) or a saved card is started again at entry | reference server: the buff packet and its generators; golden lines `bf 1 <id> 0.<card>.<time> <level>` |
| `bf <type> <id> 0.<card>.0 <caster level>` to the holder | a buff ends | reference server: the buff packet sent with time 0 when a buff is removed |
| `bf_e <type> <id> <card> <time>` to the instance | a `constant` card lands: with time 0, then its duration in milliseconds | reference server: the constant buff effect packet |
| `st … <card>.<caster level> …` | `ncif` on a buffed player or monster lists its running buffs in the order they landed | reference server: the status packet (each running effect) |
| `cond` | a change of speed, "cannot move" or "cannot attack" (the stats system) | reference server: `cond` generation |

A monster's buffs show only in `st`: the reference server sends `bf` to a session, so to a player holder alone. The
reference server's `vb` (the window of "big" buffs: the one-hour item buffs) is not sent (question 2).

## 5. Death, logout, entry (D97)

| Rule | Source |
|---|---|
| At `Died` every buff of the dead ends (`bf` with time 0 to a player), but the cards marked `kept_on_death` (every `saved` card is) | reference server: a death removes the buffs but those flagged "not removed on death" and the "big" ones (the one-hour item buffs) |
| At `Transformed` and `TurnedBack` every buff ends (`bf` with time 0) but the cards marked `kept_on_specialist_change` (content, task 6.1); a buff that lasts while transformed (`CardApplied { while_transformed }`: the wings' buffs) has no end, survives a death and ends at `TurnedBack` whatever its marks; the effect `AbortTransformation` turns its opponent back (`rules::procs` `Order::TurnBack` → `TurnBackRequested`: [`../specialists/transformation.md`](../specialists/transformation.md) §3) | reference server: the transform and untransform handlers remove the buffs not flagged to stay; plan D114 |
| A running `saved` card is kept in the player's progress with its end (`Progress::buffs`), written on every change; a save writes its time left (`characters.extra` version 3, [`../characters/data.md`](../characters/data.md)). Any other buff ends with the session | reference server: buffs flagged "keep on logout"; plan D97 |
| At `EnteredWorld` each saved buff with time left lands again, cast by the player at the level it was cast at, ending when it ended before (`bf` with its time left in the world entry); one whose card the content no longer has is dropped. A player who left dead gets them too (a death keeps every saved card), so they survive a relog while dead | reference server: the character load (each saved buff created again with its remaining time); council P5B | reference server: the character load (each saved buff created again with its remaining time) |
| The marks are content: `cards/*.toml` `saved = true` (cards 121, 122, 131, 146, 340, 393: Ancelloan's blessing, the guardian angel, the fairy booster, the soulstone blessing, the ice flower, the fairy experience potion) and `kept_on_death = true` (684: the Tart Harpdem level), set by the importer from the reference server's flags ([`../content/import.md`](../content/import.md) §5) | reference server: its item handlers' buffs with "keep on logout", its "not removed on death" buff |

## 6. What a fired effect does (`rules::procs`)

A proc of a hit (`HitOutcome::actions`: the attacker's effects and the skill's on attack, the target's on defence), a
skill's per-cast effects on its caster (once per use, catalogue §6.4.2: those cast on the caster, and for a skill
aimed at allies or at its user those cast on the target: no groups yet, the caster is its only ally), a buff's start
or periodic effect: `rules::procs::order` turns its action into orders, and the combat and buffs systems turn them
into events. One level of chaining: what an order causes runs as its own event, never inside the hit. A skill that
lands on someone without a hit (a monster's debuff: [`hits.md`](hits.md) §4) runs its effects aimed at the target on
each of them, each rolling its chance. A skill's action cast on "every target around" (cast type 3, party `around`)
lands on each target the skill reaches: the opponent of each of its hits or debuffs (council P5B; reference server: a
skill's cast type 3 BCards run on each of its targets).

| Action (its stable name: `effects::Action`'s `Display`) | Order | Event | Source |
|---|---|---|---|
| `apply_card(holder \| opponent \| caster \| killer \| opponent_and_holder)` | the card of the args on the holder, the other side (the target of its hit, its attacker, a buff's caster), or both | `CardApplied`, cast by the holder at its level; a tattoo's card offset by the tattoo's level | decode table; reference server: a tattoo's 25.1 card plus its level ([`../stats/sheet.md`](../stats/sheet.md) question 8, `Assumed`) |
| `restore(hp \| mp, basis, party)` | points given (positive) or taken (negative): `flat`, `pct_max`, `pct_missing`, `pct_current` of the receiver's pool (truncated toward zero) | `HealRequested` (given); `DamageRequested` in the holder's name for HP taken (none for itself) | decode table; reference server: its recovery handlers |
| `damage(basis, party)` | HP taken, as `restore` | `DamageRequested` | decode table |
| `move(pull \| push_back)` (40.2, 40.1: cells, then the slide speed) | the opponent moved: pulled to `cells` from the holder on the line between them when the whole line from it is walkable and it stands further (each coordinate `holder − cells × (holder − target) / distance`, octile, truncated), or pushed back `cells` further on the line through both, stopping before a blocked cell or the grid's edge; nothing for a monster that cannot be pushed (`behaviour` bit 2048), one dead, or on another instance. A skill's only: a buff's tick moves no one | the move on the world; `guri 3 <type> <id> <x> <y> 3 <speed> 2 -1 0` and `eff <type> <id> 212` (push smoke) to the instance; a monster pulled by a player or a companion: `Damaged` (0 HP: it takes the puller as a target) and `eff 3 <id> 5000` when the puller was not among its attackers | reference server: the special actions "draws enemies" and "push back", the push away from the sender, the push packet; owner's play test 6 (2026-12-06: Provoke drew no one) |
| every other (`modify_hit` is the pipeline's; areas, summons, other movements, resources, cooldowns, specials, monster hooks, boss scripts) | none: inert, as the sheet counts it | — | plan D96 (only what the play test reaches gets code in Phase 5) |

Percent bases that need what only a hit knows (`pct_of_damage`, `pct_of_mp_spent`) and the per-effect ones
(`per_buff`, `per_debuff`) give nothing yet (question 4). MP taken has no path yet (question 4).

## 7. `buff.apply` (`$buff`)

`buff.apply <card> [<level>] [<monster>] [<player>]` puts a card on the player, cast by itself at its level (or
`level`), or with `monster` on that monster of its map (its client ID), cast by the player; the answer names what
became of it (§2: `landed`, `renewed`, `replaced`, `outranked`, `resisted`, `refused`). `buff.apply clear` ends every
buff of the player or the monster (`{"cleared":n}`). Game masters. *Plan ("GM commands"); ours: the monster target,
for game masters to see a monster's `st` and for the probe.*

## 8. Cost

A card landing, starting over or ending allocates nothing once warm: the entity's lists keep their capacity, the
sheet refills its own buffers, packets go through the engine's buffers (a monster's first buff makes its pool entry
and its overlay, kept until it leaves). Measured: `buff_cycle_allocations` 0 (a card landing over itself: its end and
its start, `bf`, the sheet rebuilt), `buff_cycle_ns` 699 (budget 1049) ([`../toolkit/budgets.md`](../toolkit/budgets.md)).
The map tick reads each player's, buffed monster's and buffed mate's earliest deadline (a mate's buffs: debuffs from monsters, its own skills' cards; council P6B) and does nothing more for the others.
`st` with buffs allocates its list (an answer to `ncif`, not a hot path).

## 9. Recording

Running buffs are in a recording's snapshot (format 10, [`../toolkit/recorder.md`](../toolkit/recorder.md)): per buff
what a restore cannot take from its card (card, caster level, caster, start, end, side effects' start, version, each
effect's next tick); the rest is copied again from the card in the recording's content, and a monster's overlay is
rebuilt. A snapshot is refused while a buff copied from an older version runs (as for older pins).

## 10. Open questions

1. **Pins.** The plan's reload table says `buffs: Pin`; the running buff keeps the card it landed with by a copy
   instead (§1). Equivalent for the game; to confirm with the owner.
2. **"Big" buffs.** The reference server shows its one-hour item buffs with `vb` in a window of their own and keeps
   them at death; here they are ordinary buffs with `bf` that survive death by their mark. To check in the client.
3. **Debuff resistance.** The chances of the holder's resistance effects add; the reference server sums the
   "never" and "increase" chances of a category the same way but its use of the sum is not settled; specialised
   resistances against one card group (type 79) and "cannot receive good effects" (89.3) are not applied.
4. **Bases and pools.** `pct_of_damage`, `pct_of_mp_spent`, `per_buff`, `per_debuff` give nothing; a periodic or
   proc loss of MP has no path (combat's paths change HP, and MP only by a skill's cost): both wait for a card the
   play test reaches.
5. **Per-kind attack states.** `cannot_attack.melee`, `.ranged`, `.magic` refuse the skills of that kind (ours); the
   reference server's handling is not checked. `cast_fails`, `hp.no_recovery` and the other states are the
   pipeline's or not read yet.
6. **Card 27.** The reference server's NPC buffers give card 27 with "keep on logout"; in the client it is a freeze:
   left out of the `saved` list.
7. **The periodic unit** (`effects.md` question 27): `interval × 2` seconds is the reference server's reading;
   to check in game with one bleeding card (synthetic card 3 bleeds every 2 s at interval 1).
8. **Counters and charges** (R6): no card the play test reaches keeps a counter or a charge; `bf`'s charge is 0.
9. **Removals by effects** (`remove_card`, `cleanse`) are inert until a card the play test reaches uses them.
