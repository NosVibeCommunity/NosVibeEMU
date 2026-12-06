# The gold log and the audit

Task 7.2 (`docs/plan/phase-7.md`, D140, D142): every change of gold is in an append-only log, and an audit checks a
character's stored gold and items against its logs. Code: `crates/persistence/migrations/0006_gold_events.sql`,
`crates/persistence/src/gold.rs` (the event, the audit's data and rules), `crates/persistence/src/postgres/gold.rs`,
`crates/persistence/src/memory.rs`, `crates/runtime/src/commands/economy.rs` (`audit.check`),
`crates/testkit/src/sim/store.rs` (the simulator's store).

## 1. `gold_events` (migration 0006, D140)

| Column | Meaning |
|---|---|
| `character_id` | the character (a live or deleted row: the log stays) |
| `at` | when, wall-clock (the host converts the shard's time) |
| `delta` | the change, never 0 |
| `balance` | the gold after it, never below 0 |
| `source`, `detail` | what did it; a JSON object or null |
| `save_version`, `seq` | the key: the first snapshot that carried it and its order among that snapshot's gold events; unique per character |

Written inside the character's versioned save, in the same transaction as the core columns, the items, the item
events and the mates: a stale save writes none of it; an event carried again by a later snapshot is stored once (`ON
CONFLICT DO NOTHING`). Both stores keep the same rules (the shared suite, `crates/persistence/tests/gold.rs`). A save
refuses, writing nothing, an event whose delta is 0, whose balance or key does not fit, or whose detail is not an
object. *Plan D140.*

## 2. The audit (D142)

`audit.check [<player>]` (`$audit`; MCP; a game master's, read only) reads, in one repeatable-read snapshot of the
store, the live character of that name (without case): its stored gold and items, its gold log and its item events,
each by key (the order the world logged them). It answers JSON:

```json
{"character":7,"name":"Ada","clean":false,"gold":100,"gold_events":4,"items":5,"item_events":9,
 "mismatch":{"kind":"gold_stored","balance":80,"gold":100}}
```

The checks, in order; the first that fails is the answer's `mismatch` (`null` when clean):

| Kind | Rule |
|---|---|
| `gold_chain` | each gold event's `balance` is the previous one's plus its `delta`; the first one's start (`balance - delta`: the history before the log) is not below 0 |
| `gold_stored` | the last event's `balance` is the stored gold (no events: nothing to chain) |
| `not_created` | every stored item has a `created` event |
| `stored_but_destroyed` | no stored item has a `destroyed` event |
| `changed_without_values` | every `changed` event's detail is a JSON object |
| `values` | the last `rarity` and `upgrade` the item's `created` and `changed` details name (a number, or the last of `[before, after]`) are its stored ones |
| `lost` | every item created and never destroyed is stored |

Item events of no item (tattoo changes) are not checked. What the world has not saved yet is not in the store: an
audit of a player in the world checks its last stored state, which is whole (a save is one transaction). *Plan D142;
ours: the `lost` check and the order (the plan names the first three).* The simulator audits its own store with the
same rules (`SimStore::audit`; the scenario API's `world.audit`).

**Details of an attempt** (7.5 onwards): the roll, its range, the outcome, the values before and after:
`{"roll": 4231, "of": 10000, "outcome": "fixed", "upgrade": [5, 5]}`; the audit reads `upgrade` and `rarity` there.

## 3. Open questions

1. **Nightly soak.** The plan runs `audit.check` on every bot at the end of the economy soak (plan §13.2); the swarm's
   `--economy` comes with the upgrades.
2. **Items that leave a character** (Phase 8: trades, mail, bazaar) need an event of their own (or `destroyed` with
   the receiver's `created`), or the `lost` check reports them.
