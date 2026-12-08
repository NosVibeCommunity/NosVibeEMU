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
| A killer in a group with another member on its instance: the experience is split between those members (§6b), not given as above | plan D161 (task 8.4) |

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

Not applied (their systems do not exist yet): experience buffs and shells, partners and pets (task 6.6), the map
kinds the reference server gives none or a tenth (raids, events), hero experience only on maps
flagged for it (question 2), dignity regained by a kill of a higher monster (question 3). A transformed player's job
experience goes to its card (§6).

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
| `lev <level> <xp> <job level> <job xp> <level need> <job need> <reputation> <skill points> <hero xp> <hero level> <hero need> 0`: the experience and the need in thousands above level 92; an adventurer reads `adventurer_job` (by its class, at its highest job level too: question 8); the need is 0 at the highest level; a character who is not a hero is shown what hero level 1 needs; the skill (class) points are the character's (`game_api::skills::class_points`, the skill shop's check: 40 for a class but the adventurer, 2 per job level, less the learned non-passive skills' `cp_cost`); reputation 0 (not kept yet). `lev` follows a skill bought or sold at a shop (`SkillsTaught`) | reference server: the `lev` generator (the class points); council P7A N7 |

Levels, experience and gold are saved with the character ([`../world/saves.md`](../world/saves.md)).

## 5. Commands

`player.level <level> [<job level>] [<player>]` (`$level`) sets the levels (1 to the highest of each), the experience
towards the next level 0 (and the job's when a job level is given), then as a level up: `LevelChanged`, full HP and
MP, `lev`. `player.xp <amount> [level|job|hero|card] [<player>]` (`$xp`) gives experience of one kind without rate,
penalty or multiplier, levelling up as a kill does (`card`: the card it is transformed with, §6); refused for the
dead. *Plan, "GM commands".*

The reference server's level setters (`../toolkit/commands.md` §7; each answers JSON with the player's name):

| Command | Does | Source |
|---|---|---|
| `player.hero_level <level> [<player>]` (`$hlvl`, `$hlevel`, `$herolevel`) | the hero level, 0 to the content's highest (`max_hero_level`; above refused), its experience 0; `LevelChanged` (the sheet: `sc`, `stat`), full HP and MP, `lev`; no `levelup`, message or effect | reference server: its `hlevel` (hero experience 0, full HP and MP, `stat`, `st`, `sc`, `lev`; it takes any byte: ours the content's range); its role a game administrator's, ours a game master's (D174: progress setters) |
| `player.job_level <level> [<player>]` (`$jlvl`, `$jlevel`, `$joblvl`, `$joblevel`) | the job level, 1 to the content's highest (an adventurer's `max_adventurer_job_level`), its experience 0; `LevelChanged`, `lev`, `eff 1 <id> 8` to the map (to the player alone when invisible) | reference server: its `jlevel` (refuses 0 and an adventurer's above 20; `lev`, effect 8 in range). Not copied: its reset of every learned skill to the class's first ones (the skills are the combat system's, plan mismatch 3); its `in` and `gidx` to the others (neither shows the job level) |

`player.level` (`$level`, `$lvl`) and `player.xp` (`$xp`, `$addxp`) answer the player's name too (`player.xp` also
the `amount` and `kind` given).

## 6. A transformed player's card (task 6.3, D112)

| Rule | Source |
|---|---|
| Transformed (the card the transformation names still worn), a kill feeds the card: the monster's job experience × the job rate × the job penalty (§2) × the card's low-level multiplier (`specialists.toml` `[experience] low_level`: ×10 up to card level 9, ×5 up to 17, else 1), divided for a non-owner like the rest | ref: the experience generation (the card's job experience with its own multiplier, `LowJobSp`) |
| The character keeps `character_job_percent` (50 %) of its own job experience from card level `character_job_from_level` (20), none below. `Assumed`: question 9 | ref: the transformed player's job rate (halved from card level 20, 0 below) |
| The card climbs by its table (`specialist.xp_table`: normal, fun or side job), the rest carried over, nothing at the highest card level (`max_level` 99, its experience then 0) | ref: the specialist's experience and level up |
| A card level up: `ItemChanged` (the sheet's free points, `slinfo`, the card's skills: `ski` and "You learned a new skill!" when one opens: [`../specialists/skills.md`](../specialists/skills.md) §1), `msg 0 Specialist level increased!`, `eff 1 <character> 8` to the map; then `lev` | ref: the specialist level-up handler (`SPECIALIST_SHOUTMESSAGE_LEVELUP`, the job level-up effect, the card's skills learned again; `lev` after) |
| `lev`'s job fields are the card's while transformed: its level, its experience, what its level needs; `lev` follows `Transformed` and `TurnedBack` | ref: the `lev` generator (`UseSp`: the card's level and experience) |
| `player.xp <amount> card` gives the card experience (§5); refused for a player not transformed with a card (the same lookup as a kill's), nothing given | ours (a game master's test) |
| Quest job experience into the card waits for quests (Phase 9) | plan D112, D130 |

## 6a. Companions (task 6.6, D121)

The rules are [`../companions/combat.md`](../companions/combat.md) §6 (`crates/systems/rewards/src/companions.rs`);
here what changes for the player:

| Rule | Source |
|---|---|
| A companion's kill is its owner's: the owner is the killer (and the first damager when the companion dealt the first damage), so §1 applies to the owner | plan D120; ref: a mate's kill credited to its owner |
| The monster's experience a player starts from (the level and hero experience, which both start from it; not the job experience) is `⌈xp × the team's multiplier⌉` before rates and penalty, the multiplier by the state of its pet and partner in the team (alive, dead, absent; `companions.toml` `[experience] owner`; 1 without a team) | ref: the experience generation (`Math.Ceiling(monsterXp × mates)` for the level and hero experience) |
| After the killer's (and the owner's) experience, the owner's living team members get their share (`companions.rs::give`), then the partner's card its agility | ref: the experience generation's mate part; the partner kill bonus |

## 6b. Groups (task 8.4, D161)

A kill whose killer is in a group with at least one other member on the killer's map instance (`rewards::shared`;
the groups: [`../social/groups.md`](../social/groups.md)):

| Rule | Source |
|---|---|
| The members sharing it: every member of the killer's group on the instance (whatever their distance), `N` of them, `ΣLevels` the sum of their levels; the dead count in `N` and `ΣLevels` but get nothing | ref: the experience generation (`MembersOnMap`, `MembersLevel`; alive members only rewarded) |
| Each living member gets its own `experience::kill_experience_split`: each kind's `value × rate × penalty` (its own level's penalty) × its share in one product, floored once, then the low-level multiplier: level and hero experience × `level / denominator`, job experience and the card's × `job / denominator` of the `[groups] share` row for `N` (69/120 and 75/120 for 2, 52/120 and 60/120 for 3), × `memberLevel × N / ΣLevels` | ref: the experience generation's group penalty (`levelPenalty`, `jobPenalty`, `memberLevel × N / ΣLevels`; the one reference that keeps the official formula, research 1 §2.6) |
| The first damager (the owner, §1) outside the group: every member's part ÷ `[groups] outside_owner_divisor` (3), the killer told ("You didn't deal the first blow…"), and the owner gets its own divided part as alone | ref: the decrease unless the monster's owner is a member; `GiveExpToMonsterOwner` (two references) |
| Each member's living team members get their share of the member's split of the monster's experience (`xp` × the level share) | ref: hero, specialist, mate and fairy experience use the same per-member factor |
| No row for `N` (the table starts at 2; a group is at most 3): each **living** member gets the kill unscaled, as alone, under the same rules otherwise (a dead member gets nothing; divided only when the owner is outside the group, never because a teammate is the owner) | ours (review R1-9) |
| Alone (no group, or alone on the instance): exactly §1–§6 (every solo golden transcript unchanged) | plan D161 |

## 7. Tests

`crates/systems/rewards/tests/rules.rs`: the amounts against the synthetic tables (penalty steps, floors, the low-level
multiplier, the cap at the highest level, the division of a non-owner, hero experience), adding up (several levels,
the highest level, an adventurer's job table, the refill's tenths). `play.rs`: a kill's `lev` and refill; a level up's
packets and full HP; `player.level`. Scenario `scenarios/rewards/experience` (both modes): a kill, a level up, a job
level up, the penalty, a relog keeps all. The card's share: `rules.rs`
(`a_kill_while_transformed_feeds_the_card_and_shares_the_job_experience_by_its_level`), scenario
`scenarios/specialists/sheet` (a card level up opening a skill, `lev`). Companions: `tests/companions.rs` (the gain
and the share), `crates/systems/companions/tests/fight.rs` (a pet's kill, its share and level up, the owner's
multiplied experience). Groups: `rules.rs` (`a_grouped_kill_splits_the_experience_by_level`), scenario
`scenarios/groups/sharing` (two members on the instance, a third on another map). The level setters:
`scenarios/rewards/{hero_level,job_level}` (`lev`, the effect, the content's limits, an adventurer's).

## 8. Open questions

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
9. **The character's job share while transformed.** The reference halves the character's job rate from card level 20
   (`Assumed`, `specialists.toml`); here the character's job experience, with its own low-level multiplier, is
   halved after the floors, which can differ by one from the reference's order. Whether the official game shares it
   so is for the owner's checks.
10. **The group formula (research G5).** One reference keeps 69/120 and 52/120 (job 75/120, 60/120); the two others
    disable the group penalty (each member gets the solo experience): the plan follows the first (D161). The values
    are `progression.toml`'s. Whether dead members count in `N` officially, and whether the official game has a
    distance limit, is to check in game.
