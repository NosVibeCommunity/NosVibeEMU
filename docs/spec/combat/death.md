# Death and revival

The combat system (`crates/systems/combat/src/death.rs`, task 5.6).

## 1. A monster's death

| Rule | Source |
|---|---|
| At 0 HP: `die 3 <id> <killer type> <killer id>` to its instance (the monster itself as the killer when nobody dealt the blow) | reference server: death packet |
| `Died { entity, killer, first_damager }`, then `DespawnMonster { respawn: true }`: the monsters system takes it off (`out`) and lists its placement's respawn. `Died`'s subscribers run first and find it standing with 0 HP and its attacker record ([`hits.md`](hits.md) §5) | plan D90; [`../monsters/entities.md`](../monsters/entities.md) §5 |
| `monster.kill [radius] [player]` (`$kill`) kills the monsters around the player through the damage path, the player as the dealer | plan ("GM commands") |

## 2. A player's death

| Rule | Source |
|---|---|
| At 0 HP: dead from now; its cast is dropped, it stops regenerating and stands up; its MP goes to 0 | reference server: character death (MP set to 0, a second later there: question 2) |
| `die 1 <id> <killer type> <killer id>` to its map (itself as the killer for damage without a dealer), to its instance only when the killer is a monster (a client ID only the instance knows: a linked map would read another); `Died { killer, first_damager: None }` | reference server: death packet; council P5B (the audience) |
| The dead do not walk (`walk`), sit (`rest`), use skills (`u_s`, `u_as`: `dead`), take damage or heals; monsters do not target them and the chase ends | reference server: alive checks |
| A player that arrives on a map with 0 HP and not dead (saved dead: it left between its death and its revival) is dead from its arrival, and its revival follows | ours (the reference server revives the dead it saves; question 6) |
| `player.kill [player]` (`$die`) kills a player through the damage path without a dealer: for testing deaths and revivals | ours |
| The death penalty (dignity lost above level 20: the level, at most 50) is not applied (question 1) | reference server: base map death |
| Its buffs end, but those kept at death (the buffs system on `Died`: [`buffs.md`](buffs.md) §5) | reference server: base map death (buffs removed) |

## 2a. A companion's death (task 6.6, D122)

At 0 HP: `die 2 <id> <killer type> <killer id>` to its instance, its owner's `MateDeath` effects (and
`AllMatesDown`'s when no team member of the owner lives any more), then `Died { entity: Mate, … }`; the companions
system decides its fate (a saver or the kennel). `mate.kill <pet|partner> [player]` kills one through the damage path
without a dealer. A player's death does not touch its companions. Every rule: [`../companions/combat.md`](../companions/combat.md) §7.

## 3. Revival

A death's revival depends on the kind of the instance: a **revival policy** (`death::RevivePolicy`) chosen by
`death::policy(instance)`. This phase has one kind, the open world (`OpenWorld`); time-spaces, arenas, raids and the
miniland add theirs behind the same seam. A policy says when the dialog comes and when the forced revival does, what
each answer and the forced revival give, and the dialog's text. *Brief (the policy by map kind, a small seam).*

The open world, with the content's numbers (`progression.toml` `[revive]`, the map's save point `[[respawn]]`:
[`../content/format.md`](../content/format.md)):

| Rule | Source |
|---|---|
| On a map whose save point asks (`ask = true`): the dialog `dialog_delay_ms` after death, `dlg #revival^0 #revival^1 <text>`; without an answer, the forced revival `forced_delay_ms` after death | reference server: base map revival (the dialog after 2 s, the forced revival after 30 s) |
| On a map whose save point does not ask (the reference server's NosVille): no dialog, the forced revival `dialog_delay_ms` after death | reference server: NosVille (forced after 2 s with half the HP and MP) |
| The text up to `free_up_to_level`: "Do you want to revive? It will be free until level {level}."; above it: "Do you want to revive? It will cost you {amount} Seeds of Power" | reference server: `REVIVE_DIALOG_FREE`, `REVIVE_DIALOG_SEEDS_OF_POWER` (English) |
| `revival 0` (pay): up to `free_up_to_level` in place with full HP and MP; above it, `item_amount` of `item` (the Seeds of Power) taken from the main and etc pockets, then in place with `paid_percent` of the maxima; without them, at the save point | reference server: revival (free up to 20; 10 Seeds of Power, half; else the respawn) |
| `revival 1` (do not pay) and the forced revival: at the save point with its `percent` of the maxima (0: 1 HP and 1 MP) | reference server: revival (1 HP and MP; half in NosVille) |
| `revival` from a living player, or before the dialog was offered, does nothing | reference server: revival handler (the dead only) |
| A revival: HP and MP set, `revive 1 <id> 0` to the map, `stat`; at the save point the player is moved to a walkable cell drawn within its radius (`tp` on its own map, a map change to another); `Revived { player }`; it regenerates | reference server: revival (restore, respawn, revive packet, stat refresh) |
| A paid revival logs its items: `changed` for a stack that shrank (detail: the amounts before and after), `destroyed` for one used up, source `revival`; each slot's `ivn` | ours ([`../items/instances.md`](../items/instances.md) item events) |

The dead player's deadlines are data on its row (`Fight::dead_since`, `revive_asked`) that the map tick reads
([`skills.md`](skills.md) §5): a recording keeps them.

## 4. Open questions

1. **Dignity.** The reference server takes dignity (the level, at most 50) from the dead above level 20 on base
   maps. Dignity is not in the world yet (it lives in `extra`, unread): not applied.
2. **MP at death.** The reference server sets MP to 0 a second after death; here at once.
3. **The save point per character.** The reference server keeps a respawn per character (its home); here it is the
   map's (`[[respawn]]`). A character's own save point is Phase 9.
4. *Settled (task 5.7).* **Buffs at death** end on `Died`, but the cards kept at death ([`buffs.md`](buffs.md) §5);
   a monster's too (it leaves right after).
5. **Other kinds of instance** (time-spaces and their lives in `revive`, arenas, raids, the miniland): later phases,
   each a policy.
6. **Leaving while dead.** A player that leaves dead is saved with 0 HP and is dead again at its next arrival (the
   dialog and the forced revival start over). The reference server's handling of a disconnection while dead is to be
   checked (it may revive at the save point before saving).
