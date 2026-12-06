# The hit trace

Three front ends over one breakdown (plan D93): `combat.trace` (`$trace`), `combat.explain`, and `damage-lab
explain` ([`damage.md`](damage.md)). The pipeline's `Trace` receives every stage, modifier and roll; with tracing
off it is `Off`, which costs one call per hit.

## 1. `combat.trace on|off|<hit> [<player>]` (`$trace`)

| Rule | Source |
|---|---|
| `on`: every hit the player deals or takes is kept with its full breakdown (the last 16, numbered from 0) and followed by one chat line to the game master who asked (`say` in yellow, said by itself, cut to 100 characters): `#<n> <attacker> -> <target> <damage> <landing>: base .. def .. phys .. el .. total ..` | plan D93 (the short line, the last 16 hits); ours (the width and the form) |
| A refused skill use of the traced player gets a line too: `<name>: skill <cast id> refused (<reason>)`, the reason one of [`skills.md`](skills.md) §3 | ours |
| `<hit>`: the answer is that hit's full breakdown, a JSON array of lines (the form of `damage-lab explain`: the outcome, then each stage with its output, rounding and inputs, each modifier with its side, target, value, how, its verification mark, its source and its client text, each roll) | plan D93, §8.2 |
| Every stage traces its modifiers, Step 0's (hit rate, dodge, morale) too. An always-on total's mark is its contribution's decode row's (`-` for our own numbers: a base value, an item's own number) | plan §8.2; council P5B |
| A modifier's source and text are resolved when the hit is rendered, right after it, from the side's layer it names (a player's sheet, a monster's buff overlay: the contribution's source and its text in the client's words, `rules::stats::explain`, English) or the skill's effect: `base`, `item <slot> <part>[ <line>] (<item>)`, `tattoo <skill> <level>`, `passive <skill>`, `buff <card>`, `skill <skill>` | plan §8.2 (every modifier with its source and client text) |
| A proc's roll names its source and text the same way (`source`, `text` in `rolls_drawn`): what rolled, the card it would cause in the client's words | plan §8.2; council P5B |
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
               "verification":"..","source":"buff 21","text":"Morale is increased by 5."},..],
 "rolls_drawn":[{"kind":"range","low":..,"high":..,"value":..},
                {"kind":"proc","low":..,"high":..,"value":..,"source":"skill 209","text":"..."},..]}
```

A modifier's `via`: `total` (part of its layer's always-on total), `conditional`, `proc`, `apart`, `skill`, or
`profile`: already in the profile number the stage starts from (the attack's range, the defence, the hit and dodge
rates, the element), shown where it acts and not added again. `profile` is traced for a transformed player's card
(`Source::Specialist`: its points' effects and their fixed bonuses), so a check sees what the card gives each stage
(council P6A); other always-on sources folded into a profile are explained by `stats.get`.

With `mate=<pet|partner>` (task 6.6) the hit is the attacker's team companion of that kind standing on its map
(its side from its own sheet, `hit` beginning `mate `), and `skill` 0 its basic attack
([`../companions/combat.md`](../companions/combat.md) §9).

`schema` changes when a field changes meaning. *Plan D93.*

## 3. Open questions

1. **A modifier's source and text.** Settled (council P5B): each modifier names its source and client text
   (`source`, `text`; left out when its index names nothing, as the lab's plain layers); a proc's roll too.
