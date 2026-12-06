# Monster and NPC AI, paths on the grid

What monsters and NPCs do on their own once a map instance is active: wander, notice players, chase them, attack at
their basic attack's rhythm, give up and walk home; how they find their way on the grid; what it costs. Damage is not
dealt here: an attack is an event (`Event::MonsterAttacks`) that combat answers (task 5.6).

Code:

- `crates/systems/monsters/src/ai.rs` (the thinks), called by the map tick (`spawning::tick`) after the respawns.
- `crates/world/src/path.rs` (A*, routes, the straight step), `World::search_path`, `World::for_each_within`.
- `crates/game-api` (`Event::Damaged`, `Ctx::search_path`, `Ctx::for_each_within`), `crates/packets/src/monsters/`
  (`eff`).
- Tests: `crates/world/tests/path.rs`, `crates/systems/monsters/tests/ai.rs`; scenarios `scenarios/monsters/`; budgets
  in `crates/testkit/tests/cases/budgets.rs` and `crates/server/tests/cases/budgets.rs`.

Each rule names its source:

- **reference server**: the working server the owner provides; its map's monster and NPC systems, path finder and
  position helpers, named in prose.
- **plan**: `docs/plan/phase-5.md`, "AI and pathfinding", D84–D87.
- **ours**: a choice made in this task, with its reason.

## 1. When a monster thinks

| Rule | Source |
|---|---|
| The monsters system thinks on the shard tick (100 ms) of each active instance only: a warm instance does not tick, so its monsters stand until a player is there again | plan (D85, D87) |
| Each tick walks the instance's monsters, then its NPCs, in key order, and thinks for each whose `next_think` is due; each think sets the next one. Thinks run after the tick's respawns | plan (D85) |
| A monster or NPC that comes to life (an instance opening, a respawn, a reload's replacement, a game master's spawn) first thinks at a random time within one idle think (`idle_think_ms`), so a map's monsters do not all think in the same tick. An NPC that stands never thinks and draws nothing | reference server, respawn (`now + Random(1000)`) |
| When an instance turns active (its first player joins: it was warm, or just opened), every monster and moving NPC whose think fell due while nothing ticked draws its next think within one idle think again; one whose think is still ahead keeps it. Without it, a map left warm for a while thinks all its monsters in its first tick and keeps them in step (one wave of wanders, many searches at once) | reference server: a map's wake-up (`NextTick = now + Random(1000)`); council P5A |
| Without `progression.toml` (no `[ai]` constants) nothing thinks: the monsters stand | ours: no constant is guessed |
| Every number of a think is read at use: the monster's definition (its `ai` rows, speed, basic attack), its skills, `[ai]`. A reload applies at the next think | plan (`Monsters`, `Progression`, `Skills`: ReadAtUse for the AI) |
| Every draw comes from the shard's generator; a recording replays the thinks (the recorder keeps each monster's state, rhythm and route: [`../toolkit/recorder.md`](../toolkit/recorder.md)) | plan (D85; `AGENTS.md` §1.6) |

### The constants (`progression.toml` `[ai]`)

| Constant | Real content | Meaning | Source |
|---|---|---|---|
| `idle_think_ms` | 1000 | an idle or returning monster, and a walking NPC, thinks again after this | reference server: `NextTick + 1000` after an idle update |
| `chase_think_ms` | 1000 | after a step batch toward its target | reference server: `NextTick + 1000` after approaching |
| `reposition_ms` | 200 | after a think that did not act (attack not ready, hit-chance draw failed, target lost) | reference server: `NextTick + 200` |
| `wander_radius` | 4 | an idle walker's goal is at most this far from its spawn on each axis | reference server: each axis's reach `RandomNumber(0, 5)` |
| `attention_ms` | 15000 | an engaged monster gives up this long after its attention was last refreshed | reference server: `AttentionTime = now + 15 s` |
| `chase_speed_percent` | 150 | chasing or returning, it walks at this percent of its speed, rounded down | reference server: `Speed + Speed / 2` |
| `step_batch_percent` | 40 | a step batch is this percent of the speed in cells, rounded up, at least one (in integers; the reference server's float `0.4f` gives the same for every speed 0–255) | reference server: `⌈speed × 0.4⌉`, at least 1 |
| `return_blocked_steps` | 5 | a returning monster stands where it is once more batches than this left it where it was | reference server: `ReturnTimeOut > 5` stops the moves home |

The synthetic content's values are invented and differ on purpose.

## 2. States

`world::AiState`: `Idle`, `Chasing { target, until }`, `Attacking { target, until }`, `Returning { blocked }`. A dead
monster has no state: it leaves its table (task 5.2's despawn). `until` is when its attention runs out.

| Rule | Source |
|---|---|
| **Idle.** A hostile monster first looks for a player (§3). Else, when it walks, 60 % of its thinks draw a goal and walk one step batch toward it at its own speed; the others stand. The goal: each axis's reach drawn in `0..=wander_radius`, then a cell in that box around the spawn cell; refused when it is blocked, outside the grid or a cell without monster aggro, or when the row or the column walked from the spawn cell to it crosses a blocked cell (no walk this think) | reference server: idle update (`RandomNumber() < 60`), free position around the first position, walk around |
| A monster walks when its placement says it moves, its speed is above 0 and its `ai.behaviour` lacks bit 1 (cannot walk). One that does not walk still notices, turns engaged and attacks what comes in reach | reference server: movement pre-checks, behaviour flag `CannotWalk` |
| **Chasing / Attacking.** Each think re-checks the target (§3), then draws the attack (§4). Out of its reach: `Chasing`, one step batch toward the target at chase speed, next think after `chase_think_ms`. In reach: `Attacking`, its attention is refreshed, and it attacks when its rhythm allows (§4) | reference server: fight, approach |
| An engaged monster whose target it may no longer keep (§3), or whose attention ran out, turns `Returning` and drops its route; a hostile one looks for another player at once | reference server: target removal, then the idle branch's new target search or the move to the first position |
| **Returning.** A step batch toward its spawn cell at chase speed every `idle_think_ms`; on the spawn cell it is `Idle`. A batch that leaves it where it was counts as blocked; one that moves resets the count. Past `return_blocked_steps` blocked batches it stands where it is, still `Returning`, until something engages it (a player noticed, a hit). A hostile returning monster notices players | plan ("Returning": give up after 5 blocked steps and stand there); reference server: move to the first position, return time-out |
| A returning monster gets no HP back: nothing restores HP on the way or at home (HP regeneration of monsters, if any, is task 5.6's) | plan; reference server: the move home changes no HP |
| An NPC that moves wanders as an idle monster, at its own speed, every `idle_think_ms`; it never notices or engages anyone (guards are Phase 11's) | plan ("NPCs"); reference server: the NPC update's walk around |

## 3. Noticing, targets, attention

| Rule | Source |
|---|---|
| A monster is hostile when its `ai.hostility` is 1 ("attack in range"). Its other values (4 pets, 23 and 24 factions, 100 the amulet, above 20000 quest monsters, 7) are passive until their phases. Players and their companions (task 6.6) are the only targets | plan ("Hostility values for factions, pets and quests are parsed and treated as passive"); reference server: hostility types |
| A hostile idle or returning monster notices the nearest player within its notice zone: the square of `ai.notice_range` around it (the spatial index, D84) with its corners cut (radius 0–1: the square; 2–4: `dx + dy < 2r`; 5 and up: `dx + dy ≤ r + r/2`). Nearest by the reference distance (§4), the first found among equals (the spatial index's order) | reference server: hostile target finding, characters in range (the area check), the nearest first |
| A player may be a target when it stands on the monster's instance, is not an invisible game master and stands on a cell with monster aggro (grid bit 3 clear) | reference server: target checks (same map, not hidden, `IsMonsterAggroDisabled`) |
| **Companions** (task 6.6, D120). A companion (`Entity::Mate`) may be a target when it lives (its record's HP above 0), stands on the monster's instance, its owner is not an invisible game master, and its cell allows monster aggro (`target_cell`). A monster notices players only; whenever it notes a player (noticed, or a hit) it notes that player's team members standing there as well, and a companion noted (a hit by it) brings its owner and the other team member: one side (`note_with_team`; each still checked as above). The list's bound of 8 holds them all; the nearest of the list is followed as for players, so a monster may turn on a companion standing nearer than its owner. A monster's attack on a companion goes through combat as on a player ([`../combat/hits.md`](../combat/hits.md) §4; [`../companions/combat.md`](../companions/combat.md) §5) | reference server: a character's mates join a monster's targets with it, a mate brings its owner and the other mate; a mate is a battle entity with the same target checks |
| A noticed player joins the monster's attackers and becomes its target (`Chasing`, attention `attention_ms` ahead); the monster acts in the same think. The player is sent `eff 3 <monster id> 5000` (the mark over the monster), to that player only, unless the monster's race is "other" (7) or "fixed" (8), or it noticed the player on its way home (`Returning`) | reference server: aggro logic (the "targeted" effect, 5000, to the player; none for the races Other and Fixed, none while returning to its first position, none for a target added by a hit); the target set, then the fight in the same update |
| **Attackers.** Each monster keeps a list of its attackers: every player it noticed and every one that hit it, each once, with the time it was last seen to fight (noticed, hit, or in reach). At most `ATTACKERS` = 8: a ninth takes the place of the one seen longest ago (the first listed among equals); the list keeps those that dealt damage first, in the order of their first damage, then the others in the order first seen (council P5B: the drop owner is the first to deal damage). It lives in the instance's pool, not in the monster's row, so an idle monster costs nothing for it and an engaged one allocates nothing once the pool is warm; it goes with the monster. Systems read it (`Ctx::attackers`, `World::attackers`): combat (task 5.6) for experience and drop ownership | reference server: a monster's target set and its damagers (unbounded there); ours for the bound (council P5A: a group of players and their companions fit) |
| **Following.** At each engaged think the monster drops the attackers it may no longer keep (gone from the instance, an invisible game master, on a cell without monster aggro, or seen more than `attention_ms` ago) and follows the nearest of the rest by the reference distance (§4), the first listed among equals; a new target drops its route. With none left its attention ended: it forgets the list and turns `Returning`. The reference server's distance checks (twice and three times the notice range) apply only to an attention set more than 15 s ahead, which it never sets: there is no distance limit here. A player has no death state before task 5.6, which adds "alive" to these checks | reference server: target removal (gone or dead), the nearest target followed at each update (`TryApproachToClosestTarget`), the attention's expiry ending the chase when no target is left; council P5A (question 3) |
| **`Event::Damaged { target, attacker }`** (raised by combat, 5.6) of a monster by a player it may target: the player joins its attackers (or is seen again now) and its attention runs `attention_ms` from now; a monster not engaged turns to the attacker (`Chasing`, route dropped), an engaged one keeps its state; it thinks at the next tick, where it follows the nearest. A passive monster is engaged this way. No mark is sent | reference server: target refresh on attack (the attacker joins the targets, attention 15 s ahead, the next tick sooner, the nearest target followed); plan ("every monster adds whoever hits it to its target list") |
| Attention runs out `attention_ms` after an attacker was last seen: noticed, a hit taken, or a think with it in reach. A chase that never reaches its target gives up after that, unless another attacker is still fresh | reference server: `AttentionTime` set on a hit and in reach, the approach's expiry check |

## 4. Attacks

| Rule | Source |
|---|---|
| Each engaged think draws evenly among the skills the monster can use now, then uses the drawn one when a second draw (0–99) falls under its chance; else the basic attack. A skill it can use is in the version, costs at most the monster's MP, and its skills' cooldown is over (`skills_ready`); with none, no draw and the basic attack. So a monster whose skills wait chases to its basic attack's reach (`ai::choose_skill`) | reference server: fight (`skills[Random(0, count)]`, `Random() < Rate`); the draw among usable skills is ours (PR #14, D1): the reference server replaces an unusable skill after the range check, which with the basic attack's own reach checked (combat, `hits.md` §4) left the monster standing at the skill's reach |
| A monster casting (`cast` set by combat, `hits.md` §4) stands still: a think during the cast (a hit brings it forward) neither moves it nor draws an attack; it thinks again when the cast lands | ours (PR #14's review): the cast lands from where it began |
| Reach of a drawn skill, by its target, hit and affected kinds: its area when its range is 0 or it is aimed at the monster itself (an area around it: the client's 464, 465, 620, 622, 1201, 1309, range 50 and area 4–5, reach 4–5), else its range; from anywhere, cast in place without a step, when it is aimed at the monster and hits only it (a buff on itself: 407–409, 430, 436, 481, 556), or hits enemies in an area of range 0 around it, or buffs allies. The basic attack's reach is `attack.range`. In reach when the reference distance is at most the reach (`ai::skill_reach`) | reference server: monster fight's effective range (`range == 0 \|\| target == self ? area : range`; aimed at itself with hit "target only", or "enemies in area" with range 0, the largest range; a buff for allies never walks), `IsInRange` |
| The reference distance between two cells: the octile distance rounded down, `⌊min(dx, dy) × √2⌋ + max − min` | reference server: position distance |
| In reach: its next attack waits for its rhythm (`next_attack`); it thinks again at the rhythm's end or after `reposition_ms`, whichever comes first | reference server: `NextAttackReady` |
| Then a draw (0–99) under `ai.basic_hit_chance × 20` decides whether it attacks now; else it thinks again after `reposition_ms`. A monster without `basic_hit_chance` never attacks | reference server: fight (`BasicHitChance == 0 || Random() >= BasicHitChance × 20`) |
| A monster sharing its cell with another monster steps toward its target instead, 60 % of the time (a step batch, never onto the target's cell), and thinks again after `chase_think_ms` | reference server: fight (another monster on its cell, `Random() < 60`) |
| An attack raises `Event::MonsterAttacks { monster, target, skill }` (`None`: the basic attack). Its rhythm: the next attack no sooner than `max(800, (2 + basic_cast_time + 2 × attack.cooldown) × 100)` ms; it thinks again after `max(200, (2 + basic_cast_time) × 100) + basic_cast_time × 100` ms. Times in tenths of a second (`monster.dat`) | reference server: fight (`tickToAdd`, `castTick`, the next tick after the cast) |
| A skill's cooldown and MP cost are combat's: it starts the cooldown and takes the MP when it answers the event, and replaces a skill that cannot be used now by the basic attack in the same attack, within the basic attack's reach ([`../combat/hits.md`](../combat/hits.md) §4). The AI does not track cooldowns; it only reads the readiness (`skills_ready`, MP) to draw. Question 4, settled | reference server: fight (`replacedBasic`); combat owns skills |

## 5. Movement and paths

| Rule | Source |
|---|---|
| A step batch moves a walker up to `⌈speed × step_batch_percent / 100⌉` cells along its path (at least one), with one `mv <type> <id> <x> <y> <speed>` to the instance for the batch, `speed` being the speed it walked at. Its cell changes through `World` (the spatial index stays right) | reference server: movement (the path's first `speedIndex` cells, one `mv`); plan (D81) |
| A batch never ends on the target's cell: it ends on a random neighbour one allowed step from the target (walkable, no corner cutting: §5) instead (or stays when there is none) | reference server: movement (a random free neighbour of the target); plan D86 (the corner rule, PR #13) |
| **A\*** (`world::path`) on the map's grid: the eight neighbours, costs 10 straight and 14 diagonal, the octile estimate, so a path is a shortest one; a cell outside the grid or not walkable is never entered; a diagonal step needs both cells beside it walkable (no corner cutting); ties go to the cell nearer the goal, then to the lower index (row, then column) | plan (D86); ours for the costs and ties |
| The reference server lets a diagonal pass a wall's corner (it checks only the cell stepped on) and weighs a step by the cell's flag byte. Ours follows D86. Open question 1 | reference server: its path finder |
| A search expands at most 4,096 cells (`MAX_NODES`); the shard runs at most 64 searches per tick (`SEARCHES_PER_TICK`), and its searches of one tick expand at most 16,384 cells together (`TICK_CELLS`): a search runs only while a whole search's cap still fits in that budget. A walker refused thinks again at the next tick, its state kept, and the refusal is counted (`PathStats::deferred`) | plan (D86); the cell budget: question 2, settled (council P5A) |
| The scratch belongs to the shard (`World` holds one `PathFinder`): one 6-byte node per cell of the largest grid searched so far, kept; the open list and the read-back buffer keep their capacity. A search allocates nothing once warm. The largest grid of the full content (350 × 401) takes 842 KB | plan (§6, D86) |
| A walker keeps a `Route`: the path's first 21 steps (3 bits each, 8 bytes) and the cell the path ends on. A chaser searches again only when its route is empty or its target stands more than 2 cells (on either axis) from the route's end; a returning monster when its route is empty; an idle walker for every new goal. A step the grid no longer allows (a reload) empties the route | plan (D86: re-plan after 2 cells); ours for the 21 steps (they fit 8 bytes, more than any batch) |
| A search that finds nothing gives one straight step toward the goal: the diagonal when allowed, else along the longer axis, else the other; none when none is allowed | plan (D86) |

## 6. Packets

| Packet | Rule | Source |
|---|---|---|
| `mv 3 <id> <x> <y> <speed>` / `mv 2 <id> …` | each step batch of a monster or NPC, to the whole instance | reference server: `mv` |
| `eff 3 <id> 5000` | to the player a monster noticed | reference server: effect packet, "targeted" effect |

Codecs: `packets::movement::Moved`, `packets::monsters::EntityEffect` (golden lines in
`crates/packets/tests/cases/monsters.rs`).

## 7. Budgets

Measured 2026-12-06 on the agent machine (release, [`../toolkit/budgets.md`](../toolkit/budgets.md)):

| Budget | Measured | Gate |
|---|---|---|
| `ai_tick_ns`: the map tick alone, synthetic field, 200 hostile monsters chasing 100 players who walk back and forth, p99 | 17–57 µs over eight runs | 85994 ns |
| `ai_tick_full_content_ns` (reported): the full content's busiest map (260: 438 monsters, 382 engaged), 100 players on its hostile placements | 63–75 µs | — |
| `path_search_ns`: one search at the 4,096-cell cap on a 350 × 401 grid | 372–394 µs | 587453 ns |
| `busy_map_tick_p99_ns`: the live shard step p99, 100 bots patrolling the town among 200 monsters (455,000 packets to the bots in 10 s) | 197–213 µs | 294910 ns |
| `ai_tick_ns` with a pet for each player (task 6.6: the monsters take them as targets too), on a loaded machine | 97–117 µs over six runs (64–115 µs without, interleaved) | 136377 ns (the gate at 6.6, unchanged) |
| `ai_tick_allocations` (with the pets since 6.6) | 0 | 0 |
| `monster_entity_bytes` | 112 (with the state's `until`, `next_attack`, the route, the version of its maxima; the attackers live in the instance's pool) | 128 |

## Open questions

1. **Corners.** The reference server's monsters pass a wall's corner diagonally; D86 forbids it. Does the client's own
   walking cut corners? If it does, monsters here take a cell more around corners than in the official game. A
   capture of a monster walking around a corner settles it.
2. **The worst case of a tick.** *Settled* (council P5A): D86's caps alone allowed 64 × 4,096 cells, about 25 ms on
   the largest grid, beyond plan §11's 2 ms per busy map tick. A budget of 16,384 cells per shard tick (`TICK_CELLS`,
   about 1.5 ms at 0.39 ms per 4,096 cells) bounds it, with the per-search cap of 4,096 kept: a search runs only while
   a whole cap fits, so a tick never expands more; the others wait for the next tick, counted (§5).
3. **One target.** *Settled* (council P5A): the reference server's behaviour is kept, a list of attackers with the
   nearest followed at each think (§3), bounded to eight (ours) so it allocates nothing; combat reads it.
4. **Monster skill cooldowns.** *Settled* (task 5.6, PR #14 D1): combat owns cooldowns and MP: it starts the
   skills' cooldown (one per monster, `hits.md` question 3), takes the MP, and uses the basic attack in the same
   attack when the skill cannot be used now ([`../combat/hits.md`](../combat/hits.md) §4). The AI reads readiness
   without owning it: every engaged think it draws by chance among the skills usable now (`skills_ready` past, MP
   enough), so it chooses its distance from an attack it can use and never stands at an unusable skill's reach.
5. **Hostility 7 and the amulet (100).** Two monster kinds of the client hold hostility 7, which the reference
   server does not name; none holds 100. Both are passive here.
