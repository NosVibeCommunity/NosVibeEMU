# Later: small things to fix

Small defects and loose ends found in play tests or reviews that the owner chose to fix later, so they are not lost.
Each entry: what is wrong, where it was found, what is known, and where it is tracked in the specs. When one is fixed,
remove it here and settle its spec question.

## Open

1. **An invisible game master still sees itself as visible.** *Found:* the owner's play test of Phase 2,
   2026-12-04. `$invisible` hides the game master from the other players (they get its `out`; the command answers
   `invisible: true`), but its own client keeps drawing it as visible. *Known:* the reference server also sends the
   game master a `cl` packet (its character, invisible, game-master invisible) when it hides; we do not send it to the
   game master yet, and what the client does with the game master's own `in` when it shows again is unchecked.
   *Spec:* [`spec/world/visibility.md`](spec/world/visibility.md) §5 question 2. *When:* with the game-master
   commands' next round, or earlier if it gets in the way of testing.
2. **Creating the other classes.** The special creation screen (`Char_NEW_JOB`) sends which of four class buttons
   was pressed; every button creates a martial artist (level 81, 60,000 reputation, as official). *Owner,
   2026-12-04:* the other classes are a task for much later. *Spec:*
   [`spec/characters/selection.md`](spec/characters/selection.md) §7 question 8,
   [`spec/connection/packets.md`](spec/connection/packets.md) §6 question 9.
3. **Command answers in chat are raw JSON.** *Found:* the owner's play test of Phase 3, 2026-12-04: `$content.status`,
   `$content.plan`, `$reload` and the other commands answer a game master with the same JSON as MCP, long and hard to
   read in the chat window. *Wanted:* a short readable answer per command for the `$` front end (MCP keeps the JSON).
   *Owner, 2026-12-04:* later. *Spec:* [`spec/toolkit/commands.md`](spec/toolkit/commands.md) §6.

4. **Step spikes with about 100 fighting players on one map.** *Found:* the first fight-swarm run (owner's request,
   2026-12-06; `docs/spec/toolkit/swarm.md`): 99 geared bots hitting one boss on map 1 (125 hits/s, 37,000 packets/s to
   the bots). The shard step's p50 stayed at 0.3-0.5 ms and its p99 mostly at about 1.2 ms (CPU 7-10 %), but 23 of 252
   seconds had a single step of 3-16 ms. *Measured* (Phase 5 performance pass, `perf/plan.md` §1.A: every step of
   1 ms or more timed by phase, 200 bots on map 1 and 100 on maps 2 and 20): not timers, saves, reconcile or the
   inbox. A single-map spike had two halves: the flush (0.3-2 ms: after a boss area hit grew 200 output buffers, the
   next quiet step shrank them all at once, plus two hash lookups, a mutex and a writer wake-up per session) and the
   map tick (0.6-2.3 ms: one boss hit on up to 50 bots, each hit's modifier sums, broadcasts copying 200-300
   recipients, and stat rebuilds as buffs clear on death). *Removed by the pass:* shrinks spread over steps (at most 8
   buffers per flush), coalesced writer wake-ups, zero-copy broadcast recipients, faster hit sums and stat rebuilds:
   the single-map worst step went from 3.9 to 2.5 ms. *Remains:* peaks of about 7-12 ms from mass enter and revive
   bursts (about 50 bots at once) and from a map's activation (a new map with hundreds of placements: spawning, A*
   searches and the pathfinder's first page faults in one tick). *Spec:* `docs/spec/toolkit/budgets.md`. *When:*
   before the showcase video (spread the enter, revive and activation work over steps).

5. **A partner can transform again with a card a reload made invalid.** *Found:* Devin on pull request #17,
   2026-12-06. A reload that turns a worn partner card into a non-partner item turns the partner back (2c0e173), but
   after the cooldown `psl` accepts the same item again and puts its learned skills on the bar; using them does
   nothing (`u_ps` checks the card). *Wanted:* check the worn card against its definition before starting and
   completing a partner transformation; extend the reload test to retry after the cooldown. *Brain, 2026-12-06:* not
   worth a review round (needs an operator reload of a worn card). *Spec:*
   [`spec/companions/partner-cards.md`](spec/companions/partner-cards.md).

## Decided to leave as they are

- **Region 7 (Russian) text encoding:** mapped to Windows-1251, which the reference server does not support; owner,
  2026-12-04: not worth time now ([`spec/connection/protocol.md`](spec/connection/protocol.md) §7 question 3).
