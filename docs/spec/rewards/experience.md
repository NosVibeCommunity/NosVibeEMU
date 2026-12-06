# Experience and levels

The rewards system (`crates/systems/rewards`, task 5.8; plan D99). Its numbers are `progression.toml`'s
([`../content/format.md`](../content/format.md), `[experience]`, `[rates]`), read at use; the content repository's
were written once from the reference server's code. Drops and gold are [`drops.md`](drops.md).

## 1. Who gets a kill's experience

On `Died` of a monster whose killer is a player ([`../combat/death.md`](../combat/death.md) §1, the monster still
standing with its attacker record: [`../combat/hits.md`](../combat/hits.md) §5):

| Rule | Source |
|---|---|
| A monster killed by no player (no dealer, a monster) gives nothing; nor one whose definition the version no longer has | reference server: the kill bonus (only a player's kill) |
| The **owner** is the monster's first damager when that is a player standing on the monster's instance; else the killer | reference server: the kill bonus (the drop owner: the first damager, if online on the same map instance, else the killer) |
| The killer, if alive, gets its experience; divided (below) when it is not the owner, with the chat line "You didn't deal the first blow, so you receive only a part of the experience." (yellow) | reference server: the experience generation (`INTERACTION_CHATMESSAGE_XP_NOT_FIRST_HIT`) |
| When the owner is not the killer, the owner gets its own experience, divided too | reference server: the experience generation ("give experience to the monster's owner", decreased) |
| Groups and the share of their members are Phase 8 (D104): `drops::owner` is the seam | plan D104 |

The reference server splits nothing by damage for a player alone: the damage record decides only the owner here. Its
rule "at least 5 % of the monster's HP to receive a drop" applies only where drops go straight into the inventory
(act 4, drop-to-inventory maps and monsters), which Phase 5 has none of ([`drops.md`](drops.md) question 3).

## 2. How much

For each kind, of the monster's experience: its definition's `xp` and `job_xp` (the client's monster file holds
offsets, negative ones too) added to a base of its level, `60 × level` below level 20 and `70 × level` from it, and
`120` (job) up to level 60, `105` above; each at least 0 (`experience::monster_experience`). *Reference server: a
monster's experience (its "additional" experience on the level's base); council P5B (W20): NosVille's monster 333,
level 1 with no offsets, gives 60 and 120.*

`floor(floor(value × rate) × penalty / 100) × low`, then `÷ not_owner_divisor` (integer division) for a non-owner.

| Rule | Source |
|---|---|
| `rate`: `[rates] xp`, `job_xp`, `hero_xp` | reference server: its rates (`MobXpRate`, `JobXpRate`, `HeroXpRate`) |
| `penalty`: by how many levels the player stands above the monster, its level counted up to `max_level`: 100 up to `free`, then `steps`, then `beyond` (the content: ≤ 5: 100, 6: 90, 7: 70, 8: 50, 9: 30, ≥ 10: 10) | reference server: the experience penalty (the player's level capped at 99) |
| Job experience has no penalty from a monster of `job_free_from_monster_level` (70) on | reference server: the job penalty (monster level 70 and above: 1) |
| `low`: `low_level` for experience and hero experience (×3 up to level 5, ×2 up to 18), `low_job` for job experience (×3 up to level 12, ×2 up to 20), by the player's level | reference server: the "low level" multipliers of its experience extension |
| Hero experience is given only to a hero (hero level above 0) | reference server: the final experience (none at hero level 0) |
| `not_owner_divisor`: 3 | reference server: the experience generation (`experience /= 3`) |

Not applied (their systems do not exist yet): experience buffs and shells, partners and pets, specialists' job
experience, the map kinds the reference server gives none or a tenth (raids, events), hero experience only on maps
flagged for it (question 2), dignity regained by a kill of a higher monster (question 3).

## 3. Adding up

| Rule | Source |
|---|---|
| Each kind adds to the experience towards its next level (`Earned::level_xp`, `job_xp`, `hero_xp`); while it covers what the level needs (`Progression::level_xp`, `job_xp`, `hero_xp`), that is taken off and the level rises | reference server: the final experience and the level-up handler (the need taken off, the level raised) |
| At the highest level (`max_level`, `max_job_level`, an adventurer's `max_adventurer_job_level`, `max_hero_level`) nothing is added, and the experience is 0 | reference server: the level-up handler (0 at the highest) |
| An adventurer's job levels follow `adventurer_job` | reference server: its job experience table for adventurers |
| Several levels at once when the experience covers them | ours: the reference server raises one level per gain and keeps the rest for the next gain (question 1) |
| Up to level `refill_tenths_up_to_level` (20), passing a tenth of the level's bar (`xp / (need / 10)` before and after) refills HP and MP (combat's heal path) with effect 5 to the player | reference server: the final experience (`ShinyStars`) |

## 4. What the player is shown

| Rule | Source |
|---|---|
| A level or hero level up: `LevelChanged` (the sheet rebuilds: maxima), then full HP and MP (`HealRequested`, after the rebuild), `levelup <character>` and `msg 0` "Your level has been increased!" ("You hero level has been increased!") to the player, `eff 1 <character> 6` and `eff 1 <character> 198` to the map | reference server: the level-up handler (full HP and MP after the new maxima, `levelup`, `INFORMATION_SHOUTMESSAGE_LEVELUP`, `INFORMATION_HERO_LEVELUP` with its spelling, effects 6 and 198 in range) |
| A job level up: `LevelChanged`, `levelup`, "Your job level has been increased!", `eff … 8` to the map | reference server: the level-up handler (`INFORMATION_SHOUTMESSAGE_JOB_LEVELUP`, effect 8); its reset of the skill cooldowns is not done (question 4) |
| `lev` after each gain, and at every map join (`MapJoinSlot::Level`, moved here from presence) | reference server: "refresh level" after each kind's experience |
| `lev <level> <xp> <job level> <job xp> <level need> <job need> <reputation> <skill points> <hero xp> <hero level> <hero need> 0`: the experience and the need in thousands above level 92; an adventurer reads `adventurer_job` (by its class, at its highest job level too: question 8); the need is 0 at the highest level; a character who is not a hero is shown what hero level 1 needs; reputation and skill points 0 (not kept yet) | reference server: the `lev` generator |

Levels, experience and gold are saved with the character ([`../world/saves.md`](../world/saves.md)).

## 5. Commands

`player.level <level> [<job level>] [<player>]` (`$level`) sets the levels (1 to the highest of each), the experience
towards the next level 0 (and the job's when a job level is given), then as a level up: `LevelChanged`, full HP and
MP, `lev`. `player.xp <amount> [level|job|hero] [<player>]` (`$xp`) gives experience of one kind without rate,
penalty or multiplier, levelling up as a kill does; refused for the dead. *Plan, "GM commands".*

## 6. Tests

`crates/systems/rewards/tests/rules.rs`: the amounts against the synthetic tables (penalty steps, floors, the low-level
multiplier, the cap at the highest level, the division of a non-owner, hero experience), adding up (several levels,
the highest level, an adventurer's job table, the refill's tenths). `play.rs`: a kill's `lev` and refill; a level up's
packets and full HP; `player.level`. Scenario `scenarios/rewards/experience` (both modes): a kill, a level up, a job
level up, the penalty, a relog keeps all.

## 7. Open questions

1. **One level per gain.** The reference server raises one level per gain and keeps the rest; here as many as the
   experience covers (only a game master's `player.xp` or a huge kill differs).
2. **Hero experience on which maps.** The reference server gives hero experience only on maps flagged for it; the
   maps have no such flag yet. Heroes are reachable in Phase 11.
3. **Dignity** regained (+1 up to 100) by a kill of a monster above the player's level (reference server): dignity is
   not in the world yet ([`../combat/death.md`](../combat/death.md) question 1).
4. **A job level up resets the skill cooldowns** on the reference server; not done.
5. **Floating point.** The reference server multiplies by the penalty as a fraction in floating point (`0.9`, `0.7`,
   ...); here in integers (`× percent / 100`, floored). They can differ by one where the fraction is not exact in
   binary (`0.7 × 10`).
6. **The low-level multipliers** are the reference server's; whether the official game has them, and with which
   bands, is to be checked in game.
7. **`lev` per kind.** The reference server sends `lev` after each kind of experience of a kill (up to three); here
   once.
8. **An adventurer's need at its highest job level.** The reference server's `lev` reads the other classes' job table
   once an adventurer reaches its highest job level (a need above 0 for a job level that can no longer rise); here the
   table is chosen by the class, so the need is 0 as at every other highest level (PR #14 review). What the official
   client shows is to check.
