# Specialist cards: the point pool

The character's specialist points (task 6.2, D109): two pools, drained while transformed and fighting, the daily
pool refilled each day. A card's own points (task 6.3, D110): spending them (`sl 10`, §4), the free points and each
kind's effective level (§5), what a level gives on the sheet (§6).

## 1. The pool

| Rule | Source |
|---|---|
| `Progress::points: PointPool { normal, additional, refilled_day }`; the normal pool at most `max_normal`, the additional at most `max_additional` (`specialists.toml` `[points]`: 10,000 and 1,000,000) | plan D109; reference data |
| Saved in `characters.extra` (version 4): `sp_points`, `sp_additional_points`, `sp_refilled_day` (written from the world now) | plan, "Persistence" |
| A new character's pool: the normal pool full (10,000), never refilled (`refilled_day` 0); its first refill sets it to `max_normal`, so a new character never holds more than the content allows | reference server: new character values; ours (council PR #16: a smaller `max_normal`) |
| `sp <additional> <max additional> <normal> <max normal>`: at world entry (slot "specialist points", after the refill), on every change shown (transforming, the drain's start and stop, `sp.points`, a refill), every `show_interval_ms` (5 s) while draining (the drain's ticks counted from the last `sp`, back to 0 at each, so any interval works) | ref: specialist point packet and the drain |

## 2. The drain

| Rule | Source |
|---|---|
| While transformed, alive, and a skill was used within `drain_window_ms` (15 s): one tick every `drain_interval_ms` (1 s), the first at once. `scp 1` when it starts | ref: the drain (`LastSkillUse + 15 s`, every second, `scp 1` on the first removal) |
| A tick that finds both pools empty turns the player back (`msg 0 You have no SP points left! You can't transform now!`); else it takes the card's `specialist.points` from the normal pool, the rest from the additional pool | ref (its order: empty check, then the removal); **owner question 4**: the normal pool first, then the additional one (the reference drains only the normal one: not copied) |
| No skill within the window: the drain stops, `scp 0`, `sp`; it starts again at the next skill. Dead: it stops the same way | ref |
| A buff of the content's `no_drain_cards` held: the ticks are skipped (the drain neither runs nor stops) | ref: the "rainbow energy" buff; plan D109 |
| The ticks are times on the transformation (`drain_at`): a late tick does not drain twice | ours (timers are data) |

The reference also stops when no skill is cooling down; we follow the plan's 15 s window only (question 1).

## 3. The day and the daily refill

| Rule | Source |
|---|---|
| Game crates have no wall clock. The host tells each shard the day: `Inbound::DayChanged { day }` at the shard's first step and whenever the shard's wall-clock time enters a new one (a manual clock change into a new day tells it before the work the change made due); `day` = days since 1970-01-01 in the configured zone, counted from `[world] day_starts_at` (00:01). The world keeps it (`World::day`); the recorder writes the message and the snapshot's day, so a replay refills alike | plan D109; reference server: the refill at 00:01 |
| The simulator starts on day 1 (`FIRST_DAY`) and changes it on demand (`Simulator::change_day`) | ours |
| **The refill:** a player whose `refilled_day` is before the world's day (and the day known: not 0) gets its normal pool back to `max_normal` (a pool refilled before that is above it, from a game master or a larger table, keeps its points; one never refilled is set to it), `refilled_day` = the day: at world entry before `sp` (an offline character catches up once) and on the map tick for online players (`sp` after it), **before** that tick's drain: the first drain tick of a day takes from the refilled pool and does not turn back a player whose pools were empty before it | plan D109; council P6A |
| A refill that changes no points (the pool full) does not mark the progress for a save: the new day is written with the next save, and an entry before it refills (to the same) again. A first refill (`refilled_day` 0) is the exception: it is marked for the save even when the points stay, so a later entry under a lowered `max_normal` does not take it for a first refill again and cut the balance | ours (PR #16 review) |

## 4. Spending points (`sl 10`) (task 6.3)

`sl 10 0 0 <card> <attack> <defence> <element> <hp>`, answered by `transform::spend_points`:

| Rule | Source |
|---|---|
| Untransformed, or `<card>` not the transport number of the card it is transformed with (its instance number, which `slinfo` sends): `msg 0 You need to be transformed into a Specialist to do this!` | ref: the transform handler's type 10 |
| A negative value: refused, nothing said | ref |
| The spent points plus the asked ones above the card's free points (§5): refused, nothing said | ref (`SpPointsBasic`) |
| Spent: each kind's points added to the card's progress (`items.lines`), its item event `changed` (`packet sl 10`), `ItemChanged` (the sheet rebuilt: `stat`, `sc`; `slinfo` again), then `msg 0 Points set.` | ref (the points added, the stats, `slinfo`, `INFORMATION_SHOUTMESSAGE_SP_POINTS_SET`) |
| A game master's `sp.set points` sets them unchecked (`cards.md` §3) | plan D127 |

## 5. Free points and effective levels (D110)

| Rule | Source |
|---|---|
| **Free points** of a card: `max(0, level − from_level) × per_level + by_upgrade[upgrade]` (`specialists.toml` `[free_points]`: from level 20, 3 a level; +1 5 … +15 173), less what it spent (never below 0). The sheet shows the first two as `specialist.free_points` contributions (parts `level`, `upgrade`) | ref: `SpPointsBasic`; plan D110 |
| **Effective level** of a kind: the points spent turned into a level by the kind's cost table (`[costs]`: a row's `base + (points − from) / step`, past the last row its last level), plus the sheet's `sp_points.<kind>` and `sp_points.all` values (BCards and buffs added; the weapon shells give, per option, the higher of the two weapons' values, not their sum: +15 main and +14 secondary give 15), within 0 and the upgrade's cap (`level_cap`: 100 up to +15, then 105, 110, 115, 120 at +16 to +19, 120 at +20: task 7.7) | ref: `SlPoint`, the specialist statistics (each shell option's highest value on the two weapons, BCards added, capped by the upgrade) |
| `slinfo` shows each kind's level by its cost table alone, without the sheet's points (the reference's `SlPoint`); the weapon shell's points are its `shell_points`, 0 here (question 4) | ref: `slinfo` generation |

## 6. What a level gives (D110; `../stats/sheet.md` §3.6)

| Kind | By its effect table (`[effects]`) | Source |
|---|---|---|
| Attack | tiered damage added to both attacks (`attack.flat.all`): +5 a level to 10, then 6, 7, … (the table) | ref: the damage while transformed |
| Defence | tiered defence on the three defences (`defence.flat.all`): +1 a level to 10, then 2, 3, … | ref: the defence while transformed |
| Element | the element rate: `p` up to 50, `50 + (p − 50) × 2` above (`element.fairy`) | ref: the specialist element rate |
| HP and MP | `+p %` on the HP and MP base, doubled above 50 (`hp.specialist_pct`, `mp.specialist_pct`, applied before the other percents) | ref: the maximum HP and MP while transformed |

**Fixed bonuses** (`[bonuses]`): every row at or below a kind's effective level adds (damage, hit rate of melee and
ranged attacks, critical chance and damage, dodge, defences, magic defence, resistances, element rate, HP, MP), each
its own contribution `bonus` with its kind and level. *Ref: the specialist statistics' thresholds (the HP and MP kind's
damage rows included, as written there).* The card's perfection values add their own contributions (task 7.7, D139:
[`../upgrades/specialists.md`](../upgrades/specialists.md) §5). Every value is `Assumed` until the owner's checks (plan
D110).

**The card's own definition** while transformed: its resistances and its `specialist.speed` (`move.speed.flat`), its
BCards. The attacker's element is the card's when it has one (else the fairy's), the rate `element.fairy`'s total (D110,
`../stats/sheet.md` §3.6).

**Rebuilt** on transforming and turning back, points spent, the card's level or upgrade changed (`ItemChanged`), a
commit of `SpecialistRules` (the stats system's reconciler: transformed players) or of the card's definition
(`ItemStats`); never per hit.

## 7. Open questions

1. **The drain's second condition.** The reference drains only while some skill is cooling down, besides the 15 s
   window. Not copied (the plan's rule).
2. **The server's time zone.** `[world] utc_offset_minutes` is a fixed offset: summer time is not followed (the
   standard library has no time zones; a time-zone dependency would be a contract change).
3. **The critical dodge of the defence and HP bonuses.** The reference server computes it and never reads it; the
   sheet leaves it out (the table keeps it). Whether the official game lowers the critical chance against a card's
   holder is for the owner's checks.
4. **`slinfo`'s shell points.** The reference sends what the weapon shell and the BCards add to each kind's level
   (`shell_points`); the inventory does not read the sheet (no dependency on `rules`), so they are 0 and the window's
   levels leave them out (the sheet counts them).
5. **The levels' effects on the hit.** The reference lowers a transformed defender's magic damage taken by its element
   level (×0.95 from 20, 0.9 from 50, 0.85 from 80, 0.8 at 100) and its least damage by its defence level (×0.85, 0.5,
   0.25, 0 from 10, 40, 80, 100). Neither is in the pipeline: a stage change for the owner to settle
   (`../combat/damage.md`).
6. **The defence table between levels 101 and 109.** The reference's tiers skip them (from 100 the next row counts
   from 110); the content keeps the reference's rows. Levels above 100 need an upgrade above +15 (task 7.7: the caps
   105 to 120 are content bands, so these rows now count).
7. **A transformed player's passive HP** is added after the card's percent (the reference: before it):
   `../stats/sheet.md` question 13.
