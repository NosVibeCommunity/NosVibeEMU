# Specialist cards: the point pool

The character's specialist points (task 6.2, D109): two pools, drained while transformed and fighting, the daily
pool refilled each day. Spending a card's points (`sl 10`) and what they give are task 6.3's (§4).

## 1. The pool

| Rule | Source |
|---|---|
| `Progress::points: PointPool { normal, additional, refilled_day }`; the normal pool at most `max_normal`, the additional at most `max_additional` (`specialists.toml` `[points]`: 10,000 and 1,000,000) | plan D109; reference data |
| Saved in `characters.extra` (version 4): `sp_points`, `sp_additional_points`, `sp_refilled_day` (written from the world now) | plan, "Persistence" |
| A new character's pool: the normal pool full (10,000), never refilled | reference server: new character values |
| `sp <additional> <max additional> <normal> <max normal>`: at world entry (slot "specialist points", after the refill), on every change shown (transforming, the drain's start and stop, `sp.points`, a refill), every `show_interval_ms` (5 s) while draining | ref: specialist point packet and the drain |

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
| Game crates have no wall clock. The host tells each shard the day: `Inbound::DayChanged { day }` at the shard's first step and whenever the shard's wall-clock time enters a new one; `day` = days since 1970-01-01 in the configured zone, counted from `[world] day_starts_at` (00:01). The world keeps it (`World::day`); the recorder writes the message and the snapshot's day, so a replay refills alike | plan D109; reference server: the refill at 00:01 |
| The simulator starts on day 1 (`FIRST_DAY`) and changes it on demand (`Simulator::change_day`) | ours |
| **The refill:** a player whose `refilled_day` is before the world's day (and the day known: not 0) gets its normal pool back to `max_normal` (a pool above it, from a smaller table, keeps its points), `refilled_day` = the day: at world entry before `sp` (an offline character catches up once) and on the map tick for online players (`sp` after it) | plan D109 |
| A refill that changes no points (the pool full) does not mark the progress for a save: the new day is written with the next save, and an entry before it refills (to the same) again | ours |

## 4. Spending points (`sl 10`)

`sl 10 0 0 <card> <attack> <defence> <element> <hp>`: untransformed, `msg 0 You need to be transformed into a
Specialist to do this!` (reference). The rest (the free points by level and upgrade, the check `Σ ≤ free`, the
effective levels, `msg 0 Points set.`, `slinfo`) is task 6.3's: `transform::spend_points` answers it.

## 5. Open questions

1. **The drain's second condition.** The reference drains only while some skill is cooling down, besides the 15 s
   window. Not copied (the plan's rule).
2. **The server's time zone.** `[world] utc_offset_minutes` is a fixed offset: summer time is not followed (the
   standard library has no time zones; a time-zone dependency would be a contract change).
