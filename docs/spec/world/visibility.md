# Visibility: who sees whom

Which players a player is told of, and when. Code: `crates/systems/presence` (`visibility`). What the joiner itself
receives is [`entry.md`](entry.md); the `in`, `out` and `mapout` packets are in [`packets.md`](packets.md).

Sources are named per rule: **reference server** (the working server the owner provides; handler named in prose),
**plan** (`docs/plan/phase-2.md`, decision number), **here** (a choice made in this task, with its reason).

## 1. The audience is the map instance, and its linked instance

Everyone on the same map instance sees everyone else on it, wherever they stand; nobody on another map, channel or
shard is seen (*plan D19; reference server: map join and leave events broadcast to every session of the map
instance*). There is no range rule. The spatial index of task 5.2 (`World::within`) serves AI notice, area skills,
kills and pickups, never visibility (*plan, phase 5, D83, D84*): every monster and NPC of the instance is sent at join
and every change of one goes to the whole instance ([`../monsters/entities.md`](../monsters/entities.md) §6).

**Linked maps.** Two maps the content links (`linked`, [`../content/format.md`](../content/format.md): the town, map 1,
and its sea twin, map 228, in the real data) hear each other: the audience of a map's base instance is its own players
and those of the linked map's base instance **on the same channel** (`World::linked_instance`; a staging or later
instance kind has none; the link is read from the content version at each broadcast, nothing of it is kept:
[`../content/format.md`](../content/format.md) §5). Every map broadcast goes through that one function
(`World::broadcast`, `Audience::Map` and `MapExcept`), so what a map is told crosses: a leaver's `out`, `mv`, `tp`,
`rest`, `dir`, a game master showing or hiding; chat will too (task 2.9). What goes to one player stays there: the
joiner's own map join and its `gp`s (each map has its own portals), and the monsters' and NPCs' lines (`in 3`, `in 2`,
their `out`, `tp`, later `mv`), which belong to their instance (`Audience::Instance`: not across a link; *here: the
reference server joins only the two maps' players, nothing else*). What must not cross, or differs across the link,
goes to one instance's players (`Audience::Instance`, `InstanceExcept`), written once for all of them: the joiner's `in`
(§2: its entry effect differs across the link) and the `cl` that follows it. The joiner also gets the players of the
linked instance (§2), each with a `cl` that draws it as invisible, and those players get the joiner's `in` with the
same `cl`. Invisible game masters stay hidden across the link as on their own map (§4). *Owner, 2026-12-04: the
game's behaviour, as a map setting. Reference server: map join (the players of maps 1 and 228 get each other's `in`
and a forced `cl`, unless invisible), walk handler (`mv` to the other map), normal chat; hard-coded for that one pair.
It sends no `out`, `tp`, `rest` or `dir` across, which leaves a player who left the other map standing in the
client's view: ours sends every map broadcast across, as the owner asked (in and out, and the moves as broadcast on
the map).*

## 2. Arriving

When a player joins a map instance (entering the world, changing maps, moved to safety after a fault):

| Who | Receives | Source |
|---|---|---|
| the joiner | one `in` per player already on the instance that it may see, in the order they arrived, after its map join packets; entry effect field `0`; then the same for the players of the linked instance (§1), each `in` (field `0`) followed by `cl <character> 1 <game master invisible>` | reference server: map join, "broadcast and receive join information" |
| each player already there | the joiner's `in`, entry effect field `1`, unless the joiner is an invisible game master | same |
| each player of the linked instance | the joiner's `in` with the effect shown, field `0` (as the joiner gets theirs), then its `cl <character> 1 0`, unless the joiner is an invisible game master; each written once for all of them (`Audience::Instance`) | reference server: map join (its branch for the town and its sea twin sends both sides the `in` with the in-effect shown, then the forced `cl`) |

Each receiver gets these in the reference server's order: the joiner gets its own map join, then the others' `in`;
each other player gets one `in`. The reference server interleaves the two directions per player present; per session
the order is the same.

`in` of a player in Phase 2: its name, character, cell, direction (`2` until it turns, as its own `at` says: *reference
server: player entity, whose direction starts at 2*), `2` for a game master, gender, hair, class, nothing
worn, HP and MP in percent of the stat sheet's maxima (`⌊current × 100 / maximum⌋`, `0` at none, at least `1` while any
is left, at most `100`; `100` while the sheet is not built: council P4B Y7, *reference server: `in`'s percentages*), sitting, no group,
fairy, form (task 6.2: the morph, the card's upgrade and the wings' design while transformed: [`../specialists/transformation.md`](../specialists/transformation.md) §4), family or title, level and hero level, size `100` (*reference server: player `in` generation*).

## 3. Leaving

When a player leaves a map instance (changing maps, leaving the world):

| Who | Receives | Source |
|---|---|---|
| the leaver | `c_map 0 <name> 0`, then `mapout` | reference server: map leave event |
| each player left on the instance, and each player of the linked instance (§1) | `out 1 <character>`, unless the leaver is an invisible game master | same; across the link: owner (§1) |

A player whose map instance fails is moved with everyone of that instance; nobody is left there to tell. The
players of its linked instance saw them: each gets the `out` of every evacuee it saw (not of an invisible game
master) before the instance is dropped, sent by the engine itself so that no system runs during the recovery
(`crates/shard`, `dispatch`). *Here (council B R3): otherwise the twin's clients keep drawing players who are gone.*

A content commit can change a link (add it, remove it, remove the linked map) while players stand on both maps. What
the clients draw across a link derives from it, so the engine reconciles it (`docs/spec/content/reload.md` §5): until
its link item runs, every broadcast and every join reads the links of the version before (the departures of that
time, a fault's evacuees included, are heard by the players who drew them); the item then tells each side of a link
gone the other's players left (`out`) and raises `Event::Linked` for each link made, on which presence draws each side
to the other (`in` with the effect shown, field `0`, then `cl <character> 1 <gm>`, as a join across the link does).
An invisible game master is never shown. *Here (council P3A): otherwise a removed link leaves ghosts on both sides,
and a new one sends `mv` and `out` of players the other side never drew.*

## 4. Invisible game masters

A game master can be invisible (`PlayerFlags::invisible`), set by the command `player.invisible [on|off] [<player>]`
(`$invisible` in game; `docs/spec/toolkit/commands.md` §7):

- Others are never sent its `in` or `out`, so it is in nobody's view (*reference server: map join and leave events
  test the game master's invisibility before each*).
- It is still sent everybody else's `in`: it sees the map as anyone.
- Its own `c_info` carries `invisible` = 1 and its `eq` the game master mode `6` ([`entry.md`](entry.md) §2).
- `in`'s own `invisible` field is the invisibility of a skill, which no player has in Phase 2: always `0`
  (*reference server: player `in` generation writes the character's skill invisibility, not the game master's*).

- Turning invisible, it is sent its `eq` (mode `6`) and everyone else on the map its `out`; turning visible again, its
  `eq` (mode `2`) and every session of the map, itself included, its `in` with the appearing effect (field `0`). Asked
  for the state it already has, nothing is sent. A player who is not a game master is refused. *Reference server: the
  game master's `invisible` command (a toggle; here `on` and `off` too, so a script knows the outcome).* Then
  `VisibilityChanged`: what it brings with it is taken off or drawn again the same way (its mates, `out 2` and `in 2`
  to the others of its map: `docs/spec/companions/entities.md` §3).

**For every system:** a packet that shows what an invisible game master does (`mv`, `say`, `rest`, `dir`, ...) is not
broadcast; the test is `!player.flags.invisible` (presence: `is_seen`). *Here: the reference server keeps its
invisible game masters out of every audience its handlers build; one rule, written once.*

## 5. Open questions

1. **The entry effect field.** The reference server sends `0` in the `in`s the joiner receives and `1` in the
   joiner's `in` the others receive; its packet definition comments the field as "0 when the in effect is shown".
   What the client draws with each is for the live rung.
2. **Hiding and showing: `cl`.** *Owner's play test, 2026-12-04:* others stop seeing an invisible game master, but
   the game master still sees itself drawn as visible; to fix later ([`../../later.md`](../../later.md)). The reference server's `invisible` command also sends the game master a `cl` (its
   character, invisible, game master invisible), which this command does not send yet (`packets` has it now, §1);
   without it the client may not draw the game master as hidden to itself. To add with the game master commands, checked
   on the live rung. Its showing `in` also reaches the game master itself, as here; what the client does with its own
   `in` is unchecked.
3. **What the reference server also sends with `in`.** Per player present: its family (`gidx`), its title (`tit`),
   its constant effects, its shop, its mates' `in`. (An NPC's shop sign follows the NPC's `in` since task 7.3:
   [`../npcs/dialogs.md`](../npcs/dialogs.md) §4.) Each comes with its system; the mates' `in 2` came with task 6.4
   (after each player's `in`, both ways: [`../companions/entities.md`](../companions/entities.md) §3), an invisible
   game master's mates are not shown to the others.
4. **Anonymous players on faction maps.** On Act 4 maps the reference server sends players of the other faction
   under a fixed name and without family; with the faction phase.
