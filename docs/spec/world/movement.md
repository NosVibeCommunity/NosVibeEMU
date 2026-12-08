# Movement: walking, sitting, turning

How a player moves on its map and how the others see it. Code: `crates/systems/movement` (`walk`, `rest`, `turn`),
the arithmetic in `crates/rules` (`position`). The packets (`walk`, `mv`, `cond`, `tp`, `rest`, `dir`) and their
fields are in [`packets.md`](packets.md) §2; who is on a map is [`visibility.md`](visibility.md); saves are
[`saves.md`](saves.md).

Sources are named per rule: **reference server** (the working server the owner provides; handler named in prose),
**plan** (`docs/plan/phase-2.md`), **here** (a choice made in this task, with its reason).

## 1. Audiences

As everywhere in this phase, "the map" is every player of the player's map instance (plan D19), and of its linked
instance when the map is linked to another (the town and its sea twin: [`visibility.md`](visibility.md) §1; owner,
2026-12-04), so `mv`, `tp`, `rest` and `dir` cross the link as they are broadcast on the map. An invisible game master
is shown to nobody: nobody else receives its `mv`, `tp` or `rest` (§2.6, §3), and it does not turn (§4).

## 2. Walking

### 2.1 What the server reads

`walk <x> <y> <check> <speed>` (C→S). The target cell and the speed are read; **the check value is not**: the
reference server ignores it, and so does ours, so an altered client is not told apart by it (*reference server: walk
packet and handler*; open question 1). A line that does not read (a missing field, a negative or too large number) is
dropped without an answer and counted (`runtime.md` §4).

A player standing on no map (between two maps) has its walk dropped the same way.

### 2.2 The check, in order

*Reference server: walk handler.*

0. **Held.** A player under a "cannot move" state (a running buff's, `../combat/buffs.md` §3) is refused as below
   (`cond`, now showing it cannot move, and `tp` on its cell). *Reference server: the walk handler refuses a
   character that cannot move.*
1. **Speed.** When the line's speed is not the player's, the walker gets its `cond` (with its own speed), and the
   check goes on; the walk is checked and, if accepted, shown at the player's speed, never the client's.
2. **Target cell.** A cell that is not walkable (bit 0 set, or outside the grid: [`maps.md`](maps.md) §1) is refused.
3. **Distance.** The distance from the cell the server expects the client on (§2.3) to the target is compared with
   the tolerance (§2.4); above it, the walk is refused.
4. **Budget.** The walks since the player's movement budget started may run at most its allowance ahead of the
   clock (§2.7); a walk that would run further is refused. *Here: the reference server has no such step (owner,
   2026-12-08: chained short walks crossed a map almost at once).*
5. **Way.** A way from the cell the distance is measured from to the target, at most 1.5 × the tolerance long, must
   exist on the grid (§2.8); a walk through a wall is refused. *Here: the reference server checks only the target
   cell (owner, 2026-12-08).*
6. Otherwise the walk is **accepted** (§2.5).

Every refusal, whichever step makes it, answers the same way (§2.6). Steps 4 and 5 come last, the way search last of
all, as the dearest.

A player in a trade is held like one in a "cannot move" state: refused, put back (task 8.7, D166,
[`../trade/exchange.md`](../trade/exchange.md) §6; reference server, the walk handler refuses in an exchange).
Steps of the reference server this phase has nothing for: an action that kills on movement (a buff), an open shop,
meditation and sacrifice skills. Each comes with its system (open question 2). Its `stat`
refresh after refusing a held player is not sent (open question 2).

### 2.3 Where the distance is measured from

*Reference server: walk handler, its expected client-side position.*

The server keeps the last accepted walk: where it started, its target, when it was accepted and when it ends (its
length at the speed of that time, §2.5). The distance is measured from **the cell the client is expected on along
that walk at the time of the new one** when all of these hold:

- the player sat down or stood up at most **1000 ms** ago (`rest`, §3; `REST_WINDOW_MS`);
- the last walk is not over (its end is not before now);
- it was on the same map (a map join forgets it: `runtime.md` §6, "Join");
- the player still stands on its target (nothing moved it since).

Otherwise, which is nearly always, it is measured from **the player's cell**: the target of the last accepted walk.

The expected cell is `from + (to − from) × elapsed / length` on each axis, rounded to the nearest cell, a half to the
even one (the reference server converts a double to a 16-bit number, which rounds so), on the target once the walk
is over or when it takes no time.

That straight line is a guess: the client walked its own way (§2.8), round a wall's foot perhaps, so the expected cell
can lie in the wall. **When the expected cell is not walkable, or no way (§2.8) leads from it to the target, the walk
is measured from the player's cell instead** (distance, budget and way), as outside the rest window: an honest walk is
never refused for where the server guessed the client was (*here, council R1-9 of the commands batch; the reference
server measures from the guess whatever it is, and checks no way*). A walk too far or too fast from the expected cell
is refused as before, not measured again (the test
`after_a_rest_an_expected_cell_inside_a_wall_falls_back_to_the_players_cell`).

The first condition reads as if it were reversed, but it is what the reference server does, and the real client works
with it (*owner, 2026-12-04: the rest window rule of task 2.7 is accepted*): a client sends its next `walk` while still
on its way, from a cell the server would expect it behind, and measured from the expected cell such walks would be
refused (the test `walks_in_a_row_are_measured_from_the_last_accepted_target`). Ours does the same.

So the distance alone limits one walk, not a chain of them: each new walk may land a tolerance beyond the last
target, however little time passed (owner, 2026-12-08: the exploit this rule left open). Measuring every walk from the
expected cell would refuse the real client's walks sent ahead, as above; the time side is the movement budget's
instead (§2.7), which keeps the distance rule as it is.

### 2.4 The tolerance

*Reference server: walk handler (`speed × 0.4 + 3 + 2`, plus `3` on a vehicle; refused when the distance is above
it). The numbers are world settings ([`../content/format.md`](../content/format.md) §2, `[walk]`).*

```
limit (cells) = base_distance + speed × distance_per_10_speed / 10 (+ vehicle_margin on a vehicle)
             = 5 + speed × 0.4 (+ 3)
refused when  √(dx² + dy²) > limit
```

A speed of 0 counts as 1. Integer form (`rules::position::WalkTolerance`): the limit in tenths of a cell,
`tenths = (base + vehicle) × 10 + speed × per_10`, and the walk is allowed when `100 × (dx² + dy²) ≤ tenths²`. It
is exact; compared with the reference server's double arithmetic for every speed 0–255, on foot and on a vehicle,
and every `dx`, `dy` up to 139, the two agree everywhere.

| Class (base speed) | Limit | Straight walks | Diagonal boundary |
|---|---|---|---|
| mage (13) | 10.2 | 10 cells accepted, 11 refused | (10, 2) accepted (√104 ≈ 10.198), (10, 3) refused |
| swordsman, adventurer, martial artist (14) | 10.6 | 10 accepted, 11 refused | (10, 3) accepted (√109 ≈ 10.44), (7, 8) refused (√113 ≈ 10.63) |
| archer (15) | 11.0 | **11 accepted** (the limit itself), 12 refused | (9, 6) accepted, (10, 5) refused |

No vehicles exist in this phase; the margin is applied to nobody (open question 3).

### 2.5 What an accepted walk does

*Reference server: walk handler.*

- The player stands on the target at once (`Ctx::move_player`), which marks it for the next save: the periodic one,
  a map change's or the exit's. Only a base map's position is saved (`runtime.md` §6, "Saves"; *reference server:
  it keeps the saved position only on a base map*).
- The last walk becomes: from the cell measured from (§2.3), to the target, now, until now plus the walk's length:
  `⌊√(dx² + dy²) × cell_ms_at_speed_1 / speed⌋` ms (`2500` ms per cell at speed 1: `distance / speed × 2.5` s in the
  reference server; ours in whole milliseconds, rounded down, where it keeps fractions of one).
- The player now owes the walk's charge on top of what it owed (§2.7).
- The map but the walker gets `mv 1 <id> <x> <y> <speed>` (the player's speed), unless the walker is an invisible game
  master.
- The walker gets `cond 1 <id> 0 0 <speed>`, after every accepted walk.

### 2.6 What a refused walk does

*Reference server: walk handler, its refusal.*

- The position, the last walk, what the player owes (§2.7) and the save state do not change.
- The walker gets `cond 1 <id> 0 0 <speed>`, then the whole map, the walker included, gets `tp 1 <id> <x> <y> 0` on
  the cell the player stands on: its client draws it back there, and the others' clients, which saw no `mv`, keep it
  in place. An invisible game master's `tp` goes to itself only (*owner, 2026-12-04*; the reference server sends it to
  the map, so the others would learn it is there).

| Case | Walker receives | The rest of the map receives |
|---|---|---|
| accepted | `cond` | `mv` |
| accepted, another speed announced | `cond`, `cond` | `mv` (the player's speed) |
| refused | `cond`, `tp` | `tp` |
| refused, another speed announced | `cond`, `cond`, `tp` | `tp` |
| invisible game master, accepted / refused | `cond` / `cond`, `tp` | nothing |
| unreadable line, no map | nothing | nothing |

### 2.7 The movement budget

*Here (owner, 2026-12-08; the shape suggested by the owner: "accept a walk only when enough time has passed since the
last one, `distance × 2500 / speed` ms, with some slack"). The length of a walk in time is the reference server's
(§2.5). Arithmetic: `rules::position::WalkBudget`.*

A player owes walking time. Each accepted walk is charged its length in time (§2.5) shortened by the **rate slack**,
back to back: from the end of what the player already owes, or from now when that is past. A walk is accepted only
while the new end lies at most the **allowance** after the time the walk arrives:

```
charge(walk)   = ⌊length_ms(walk) × 100 / (100 + rate_slack_percent)⌋
start          = max(now, owed_until)
owed_until'    = start + charge(walk)            refused when owed_until' − now > allowance
allowance      = 2 × ⌊tolerance_tenths × cell_ms_at_speed_1 / (10 × speed)⌋ + burst_ms
rate_slack_percent = 20, burst_ms = 1000          (rules::position::WALK_RATE_SLACK_PERCENT, WALK_BURST_MS)
```

- **Short walks in a row gain nothing.** Whatever the walks, what a player covers in a time `t` is at most what its
  speed allows in `t` at 1.2 times its rate, plus the allowance once (at speed 14: 32 cells ahead at most, then
  6.7 cells a second). The owner's "enough time since the last walk" with the slack carried over from walk to walk, so
  that packets bunched by the network pass (a hard gap between two packets would refuse them).
- **The allowance: two tolerance lengths and a burst.** The real client sends its next walk while still on its way
  (§2.3): it may owe the rest of the walk it is on (at most a tolerance long) and the one it sends (at most a
  tolerance long again). The burst, 1000 ms, covers a network stall that delivers a second of walks at once. At
  speed 14 the allowance is 2 × 1892 + 1000 = 4784 ms.
- **The rate slack, 20 %**, covers a client that walks a little faster than the reference server's 2.5 s per cell at
  speed 1 (open question 7): such a client would owe more and more over a long walk at its true rate, and be refused
  in the end. A client within 20 % never is.
- **The speed** is the player's (`Player::speed`: its class, its stat sheet, or a game master's speed override), the
  one the tolerance takes; the allowance follows it at every walk.
- **Where it is kept.** Four bytes on the player (`walk_owed_ms`: how long after the last accepted walk's time it still
  owes), read only with the last walk. **It starts again** (nothing owed) whenever the last walk is forgotten or the
  player no longer stands on its target: a map join (portals, map changes, a revive, `runtime.md` §6), a teleport
  on the map (portals' and the game masters' `tp`), a reload that moves the player off a blocked cell (§7), a push or
  a pull (the player was moved, so the client's walk was cut short: the push forgets the last walk and the time owed
  at once, so neither comes back when a later push puts the player on that walk's target again; council R1-10). None of these is the player's to repeat at will.
- **A rest does not start it again.** Sitting down and standing up costs two packets and nothing else: a rest that
  forgave the debt would let `rest`, `rest`, `walk` chains cross a map as before (the test
  `sitting_down_and_standing_up_does_not_refill_the_budget`). The client that sits mid-walk still owes the rest of that
  walk, and its next walk (measured from the expected cell, §2.3) at most a tolerance more: within the two tolerance
  lengths of the allowance, as a walk sent ahead is.
- **A refused walk is not charged**, and what is owed falls with the time: a player refused stands still for a moment
  and walks again (the scenario `movement/speed_hack`).

| Honest chains (`crates/rules/tests/position.rs`) | Result |
|---|---|
| speeds 10–59, walks of 1, 2, 5 cells and of the tolerance's length, each sent as the last arrives, half way through it, or as it starts, 200 in a row | none refused |
| the same, sent as each starts, with one second of walks held back by the network and delivered at once | none refused |
| ten-cell walks at 14 every 1500 ms (19 % faster than the speed), 500 in a row | none refused |
| ten-cell walks at 14 every 1400 ms (27 % faster) | refused within a minute |
| one-cell walks every 10 ms at 14 | refused within a second, under 40 cells covered |

### 2.8 The way to the target

*Here (owner, 2026-12-08: a walk could pass through walls). Search: `world::path::PathFinder::walkable_within`; its
length: `rules::position::walk_path_limit`.*

A walk is refused when no way of walkable cells leads from the cell the distance is measured from (§2.3; the player's
cell when the expected one is not walkable or has no way) to the target at most **1.5 × the tolerance** long, counted as the path search
counts (10 a straight step, 14 a diagonal, in tenths of a cell).

- **Why a search and not a straight line.** The client walks between the points it sends by its own way, and nothing
  we have says those ways are straight lines (open question 6). A line test would refuse an honest walk round a
  corner; a search does not. The bound: any target within the tolerance that one corner hides is reached by an
  L-shaped way, whose two legs add up to at most √2 × the distance (rounded up to 3/2). A walk through a wall whose way
  round is longer is refused; one whose way round is shorter is accepted, and the movement budget charges its
  straight length.
- **Corners.** A diagonal step needs its cell walkable and at least one of the two cells beside it, not both (the
  monsters' paths need both, `../monsters/ai.md` §5): a client may cut a corner, but nobody slips between two blocked
  cells that touch at a corner (a wall drawn as a diagonal staircase stays a wall). Open question 6.
- **Cost.** An A* with the octile estimate, cut where the estimate passes the bound, in the world's path scratch (no
  allocation once warm, §6), outside the monsters' searches per tick (a walk cannot wait for the next tick). On a
  clear line it expands about the walk's length in cells; round a wall at most the cells within the bound's ellipse
  (about 200 at speed 14, about 1,450 at the game masters' top speed of 59). A search that expands its 4,096
  cells without an answer accepts the walk: no player's tolerance gets there.

The synthetic content has no wall long enough to need a way round beyond the bound: the tests and the scenario
`movement/wall` add a map of their own (map 8, a wall on column 11 from row 1 to row 10, open below; the scenario
through `content.edit`, the Rust tests from a copy of the synthetic content).

## 3. Sitting down and standing up

*Reference server: sit handler and player rest event.*

`rest <count> <kind> <id> ...` (C→S). For each **player** entry of the line, whatever the count says and whatever ID
the entry names, the player's sitting state toggles, the time of the rest is kept (§2.3), and the whole map, the
player included, gets `rest 1 <id> <1|0>`. Two player entries sit it down and stand it up again, two lines. A mate
entry (`2 <id>`) naming one of the player's own mates on its map sits it as the player when a player entry came
before it on the line, else toggles it; the map gets `rest 2 <id> <1|0>` (task 6.4; *reference server: sit handler,
mate rest event*). A line that does not read (a broken pair, more than three pairs, an
unknown kind) is dropped and counted. An invisible game master's `rest` goes to itself only (*owner, 2026-12-04*; the
reference server sends it to the map).

- A player leaving a map stands up, so it arrives standing on the next one (*reference server: leave map event*).
- A newcomer sees a sitting player sitting (`in` field 16; [`visibility.md`](visibility.md) §2).
- Walking does not stand a player up, and a sitting player may walk: the reference server checks neither (open
  question 4).

Not in this phase: the reference server refuses to sit within 4 s of using a skill or of being hit, and on a vehicle
or in a form (with a chat line); those come with combat and vehicles.

## 4. Turning

*Reference server: direction handler.*

`dir <direction> <kind> <id>` (C→S). The player faces the direction and the whole map, the player included, gets
`dir 1 <id> <direction>`; a newcomer sees it facing that way (`in` field 7). Dropped and counted: a direction of 8 or
more (the reference server tells its game masters), an entry naming another player, an NPC entry naming none of the
player's mates, a monster or an object. An NPC entry naming one of its own mates turns the mate, `dir 2 <id>
<direction>` to the map (task 6.4; *reference server: direction handler*). An invisible game master does not turn at all, not even for itself (as the reference server).

## 5. Position rules shared with portals

`rules::position` holds the arithmetic both movement and portals (task 2.8) use: `distance_squared`, `within_reach`
(at most `reach` cells on each axis: *reference server: portal request handler*), `WalkTolerance`,
`walk_duration_ms`, `expected_cell`, and movement's own `WalkBudget` and `walk_path_limit` (§2.7, §2.8). The player's position is its `Location` in the world (the last accepted
walk's target); a portal is taken from there, not from an expected cell (*reference server: portal request handler
reads the player's position*).

## 6. Cost

No allocation per `walk`, `rest`, `dir`, `mv` broadcast or answer once the shard is warm (plan, "Budgets switched
on"), by construction: the lines decode into `Copy` values borrowed from the line; the check is integer arithmetic on
the stack, but for the way search (§2.8), which uses the world's path scratch (sized once for the largest grid, kept
between searches); the player's row changes in place; every answer goes through `Ctx::send` and `Ctx::broadcast`, which write
into the shard's scratch text and the world's output buffers, all of which keep their capacity between steps
(`runtime.md` §3). Measured on every pull request: `walk_allocations` is 0 per accepted or refused walk, and
the walk's time and instruction count are nightly gates ([`../toolkit/budgets.md`](../toolkit/budgets.md) §3-4). The
benches' players walk within their speed (one cell each 200 ms, `StepBench::wait`), so they measure accepted walks;
`walk_owed_ms` stays in the player row's padding (`player_entity_bytes` unchanged).

## 7. Content

Declared as `system_movement::Reads` and read through `ctx.view::<Reads>()` ([`../content/reload.md`](../content/reload.md)
§3):

| Part | Policy | Read for |
|---|---|---|
| `MapGrid` | `ReadAtUse` (movement keeps nothing; the engine reconciles the cells it keeps) | the target's walkability and the way to it, at every walk |
| `WorldSettings` | `ReadAtUse` | the walk tolerances and the length of a cell, at every walk |

The budget's rate slack and burst (§2.7) are constants of `rules::position`, not world settings: `[walk]` is read
with unknown fields refused, so a new setting would be a content format change, in the content repository too. To
move them into `[walk]` with the next format change (open question 7).

**On a reload** ([`../content/reload.md`](../content/reload.md) §5, engine reconcilers):

- A player whose cell is no longer walkable is put on the nearest walkable cell (at most 32 steps; else a random
  position of the map), its walk in flight forgotten, and the map gets `tp` on its new cell (only the player, for an
  invisible game master), as a refused walk sends it (§2.6). A player whose cell stays walkable keeps its cell and its
  walk: the next `walk` is checked on the new grid, from where the server expects it.
- The player's speed is the base speed of its class, set by the engine at entry (`runtime.md` §6, "Enter"). A new
  base speed reaches every player of the class at the commit, for the whole shard at once, with a `cond` to the
  player (if its speed changed and it stands on a map); the other players see it in its next `mv`. Phase 4's stat
  sheets take this reconciler over.
- New walk tolerances apply from the next `walk`, and so does a new grid to the way search. A player moved off a
  blocked cell starts its movement budget again (§2.7).

## 8. Tests

`crates/rules/tests/position.rs` (the arithmetic against the reference server's formulas, at the boundaries) and
`crates/systems/movement/tests/` (the simulator with the game's systems on the synthetic corridor, map 3: each speed
class one cell inside and one outside, refusals and what everyone receives, chained walks, the expected cell within a
second of a rest and at its boundary, saves, invisibility, hostile lines, `rest`, `dir`, the same run twice; the
budget: an honest walker for 1000 cells at three cadences, a speed hack refused from its twentieth walk and accepted
again after a pause, rests that do not refill it, a map change that does; the wall map's refusal and its corner).
`crates/rules/tests/position.rs` runs the budget at every speed 10–59 and `crates/world/tests/path.rs` the way search
(the bound, corners, a blocked target, no allocation once warm). The live
test of the binary (`crates/server/tests/cases/live.rs`) walks and is refused a walk; the headless client walks too.
The scenarios of `scenarios/world/` show the same end to end in both modes: `walk`, `walk_too_far`, `walk_blocked`,
`walk_speed`, `walk_saved`, `walk_after_rest`, `rest`, `dir`, `invisible_moves`, `unreadable_moves`, `linked_moves`,
`linked_invisible`, and `scenarios/movement/`: `speed_hack`, `wall`; the boundaries of each speed class stay in the
Rust tests. The bots of the swarm walk the town's ring without a refusal: no `tp` reaches them
(`crates/testkit/tests/cases/swarm.rs`, a walk every 100 ms; the live `step` budget of `crates/server`, 100 bots, a
walk every 500 ms).

## 9. Open questions

1. **The `walk` check value** is ignored, as the reference server does ([`packets.md`](packets.md) open question 16).
   Refusing a wrong one would catch an altered client; nothing says the real client always sends the right value.
2. **Holds of other systems.** An open NPC window holds nothing (task 7.3, D133: each request it allows checks the
   reach at use, [`../npcs/windows.md`](../npcs/windows.md)). A frozen battle, an open shop, an action that kills on movement,
   meditation and sacrifice: refusals and side effects of the reference server's walk handler for the systems that
   set them. A held player (step 0) is refused without the `stat` the reference server sends after it.
3. **Vehicles** add `vehicle_margin` (3 cells) to the tolerance; nothing puts a player on one yet.
4. **Walking while sitting** is accepted and the player stays seated in the server's eyes until it sends `rest`. Does
   the real client always stand up first? The live rung will show.
5. **Rounding against the reference server.** The expected cell is exact here; the reference server's doubles land
   one cell off at 2 of 263,376 compared cases (a value like 7.4999… for an exact 7.5). A walk's end is in whole
   milliseconds here, in 100 ns ticks there. Neither changes a decision outside a one-cell, one-millisecond margin.
6. **The client's ways between two walks.** Does the real client walk straight lines between the points it sends, and
   may it cut a corner between two blocked cells? Nothing we have says (no recorded client traffic in `evidence/`; the
   client's packet notes give the `walk` layout only). The way search (§2.8) accepts any way within 1.5 × the
   tolerance and refuses only the slip between two cells touching at a corner. The owner's play test will show
   whether a walk along a staircase wall is ever refused.
7. **The client's cadence and rate.** When does the real client send its next `walk` (as it arrives, or before), and
   does it walk exactly 2.5 s per cell at speed 1? The budget (§2.7) assumes at most two tolerance lengths ahead, a
   one-second network burst, and a client at most 20 % faster than the reference server's formula. To confirm in the
   owner's play test (long walks, a laggy connection): a walk refused there means a constant to raise. The constants
   move into `[walk]` with the next content format change.
8. **Refusals counted for a kick.** A refusal is answered and forgotten; nothing counts them per player yet. A later
   kick for repeated refusals needs a counter on the player (or the session) and a rule for how many in what time;
   with the play test's numbers of honest refusals (expected: none).
