# The hit trace

Three front ends over one breakdown (plan D93): `combat.trace` (`$trace`), `combat.explain`, and `damage-lab
explain` ([`damage.md`](damage.md)). The pipeline's `Trace` receives every stage, modifier and roll; with tracing
off it is `Off`, which costs one call per hit.

## 1. `combat.trace on|off|<hit> [<player>]` (`$trace`)

| Rule | Source |
|---|---|
| `on`: every hit the player deals or takes is kept with its full breakdown (the last 16, numbered from 0) and followed by one chat line to the game master who asked (`say` in yellow, said by itself, cut to 100 characters): `#<n> <attacker> -> <target> <damage> <landing>: base .. def .. phys .. el .. total ..` | plan D93 (the short line, the last 16 hits); ours (the width and the form) |
| A refused skill use of the traced player gets a line too: `<name>: skill <cast id> refused (<reason>)`, the reason one of [`skills.md`](skills.md) §3 | ours |
| `<hit>`: the answer is that hit's full breakdown, a JSON array of lines (the form of `damage-lab explain`: the outcome, then each stage with its output, rounding and inputs, each modifier with its side, target, value, how and its verification mark, each roll) | plan D93 |
| `off`: the log is freed. A player names itself by its name; an operator's `on` keeps the hits without chat lines | plan D93 |
| A trace is not recorded: a replay starts with tracing off | ours |
| A monster is named `#<vnum>(<client id>)`, a player by its name | ours |

## 2. `combat.explain <attacker> <target> <skill> [<rolls>]`

One hit of a player (by name) on a monster of its instance (its client ID) or another player (a name), with a skill
of the content, run on the live world without changing it (the generator included). `rolls`: `expected` (default:
lands, no crit, no procs, the middle of every range), `min`, `max`, `crit` (expected with a crit), `seeded` (drawn
from a copy of the shard's generator).

```json
{"schema":1,"hit":"Ada -> #1(1)","skill":200,"rolls":"expected","landing":"normal","damage":41,"hp_loss":41,
 "values":{"roll":..,"base":..,"defence":..,"physical":..,"level_correction":..,"morale":..,
           "physical_after_b":..,"element":..,"sum":..,"total":..},
 "stages":[{"step":"..","output":..,"rounding":"..","inputs":{"name":value,..}},..],
 "modifiers":[{"step":"..","side":"attacker","layer":0,"index":3,"target":"..","value":..,"via":"..",
               "verification":".."},..],
 "rolls_drawn":[{"kind":"range","low":..,"high":..,"value":..},..]}
```

`schema` changes when a field changes meaning. *Plan D93.*

## 3. Open questions

1. **A modifier's source and text.** The plan's `combat.explain` names each modifier's source with its client text;
   the answer gives its side, layer and contribution index (the sheet's `stats.get` resolves them). The text joins
   when the sheet's contributions are reachable from the hit (a follow-up of task 5.7, whose buff layers add
   theirs).
