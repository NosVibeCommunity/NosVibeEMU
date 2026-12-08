# Hits, the HP paths, monster attacks, regeneration

The combat system (`crates/systems/combat`, task 5.6). The damage formula itself is `rules::combat`
([`damage.md`](damage.md)); this file is how the world feeds it and what a hit does to the world.

## 1. The hit context

`hit::strike` builds a `HitContext` from the world and the version and runs `rules::combat::hit` once. Nothing in the
world changes but the shard's generator. Plan D91: the combat system builds the context, the rules never touch the
world.

| Field | From | Source |
|---|---|---|
| a player side | `Fighter::player` over its stat sheet: the main attack profile, or the secondary for a skill of the secondary weapon; its HP | plan D62, D91 |
| a monster side | its kind's shared sheet (D88): level, race, element and rate, damage range, hit rate, crits, defences (its armour the same: it wears none), dodge for melee and ranged, resistances, upgrades; its HP. Its buffs' overlay is its first layer, its always-on flat values added to those numbers, its critical damage and fairy element rate too (the pipeline reads those two from the fighter: council P5B) (task 5.7, [`buffs.md`](buffs.md) §3); its definition's own effects are not a layer yet (question 2) | plan D88; `damage.md` §2 (the lab's default armour) |
| the skill | its kind (melee, ranged, magic; "other", "charge" and "dash" hit as the attacker's main attack), its element, basic (cast ID 0, or a monster's basic attack), secondary weapon, its decoded effects (every slot's, self-cast ones included: `damage.md` question 10) in a stack array | reference server: skill info; plan D91 |
| a companion side (task 6.6, D120) | `Fighter::mate` over its own stat sheet (`World::mate_sheet`, [`../companions/stats.md`](../companions/stats.md) §1): its main profile, kind `Mate`, its level, its record's HP. Its basic attack (no skill) hits with its sheet's attack kind and element; a partner's ranked card skill has its effects' values and amounts scaled by its rank (`hit::scaled`; chances untouched, D123) ([`../companions/combat.md`](../companions/combat.md) §4) | plan D120, D123 |
| a monster's basic attack | no skill: its sheet's attack kind (melee when it names none) and element | reference server: a monster's basic skill (`AttackType`, `BaseElement`) |
| the distance | the octile distance of the two cells, truncated | reference server: distance (octile, truncated) |
| the rolls | `SeededRolls` over a copy of the shard's generator, put back after the hit | plan D91 |
| the trace | `Off`, unless a side is traced ([`trace.md`](trace.md)) | plan D93 |

## 2. The damage path

| Rule | Source |
|---|---|
| A hit that lands takes its `hp_loss` from the target, at most what it has; a miss takes nothing and raises nothing | plan D90 |
| A target under `cannot_die` (its sheet's states for a player, its buffs' overlay for a monster) loses at most all but 1 HP, whatever the damage (a hit, a periodic effect, `player.kill`, `monster.kill`) | BCard 39.1 (verified: [`effects.md`](effects.md)); council P5B |
| `Damaged { target, attacker, amount }` follows for damage with a dealer (the monsters system's attention reads it) | plan D90 |
| A monster's attacker record adds the damage of the player who dealt it (§5) | reference server: damage per player |
| A player is told its `stat`; it regenerates again later (§6) | reference server: "refresh stat" |
| A companion's HP are its record's (on its owner); it is hurt now (its regeneration waits) and its owner is told its `pst`. A companion's damage to a monster counts in the monster's record as its owner's (§5): the owner is the dealer for drops, experience and the first damager; `Damaged`'s attacker stays the companion (the monster turns on it) | plan D120 (kill credit); reference server: a mate's damage credited to its owner ([`../companions/combat.md`](../companions/combat.md) §5–6) |
| At 0 HP the target dies ([`death.md`](death.md)): `Died` after the hit's `su` and `Damaged` | plan D90 |
| **God mode** (`player.godmode`, `$godmode`: a game master override of the world's side table, D175; not saved, kept across maps, gone when the player leaves the world): the damage path takes nothing from the player, whatever the damage (a hit, a periodic effect); its regeneration is not held back; a hit is still shown, its `su` with damage 0 and the HP unchanged; `Damaged` follows (the monster's attention as for any hit); debuffs and their effects still land; `player.kill` is refused | reference server: its `godmode` toggle (`HasGodMode`: the damage set to 0 in the damage handler; reflections and defence triggers still run); `docs/plan/commands.md` D175 |
| `DamageRequested { target, attacker, amount }` runs the same path outside a hit (a periodic effect, a reflection); `monster.kill` and `player.kill` use it | plan D90 |
| `su <caster> <target> <skill> <cooldown> <hit animation> <hit effect> 0 0 <alive> <hp %> <damage> <mode> 0 <hp> <hp max>` to the target's instance: the skill (`0` for a monster's basic attack), its cooldown in tenths, the shown damage (the pipeline's `damage`), the mode (0 hit, 1 miss, 3 crit; 5, 4, 6 in an area; which a target gets: [`skills.md`](skills.md) §5), the HP after the hit and the maximum | reference server: skill hit packet and generator |
| The audience is the instance (`Audience::Instance`), never a linked map: the packets name monsters by their client IDs, which are the instance's | ours: client IDs are per instance |

## 3. The heal path

`HealRequested { target, hp, mp, healer }` (and `player.heal`): HP and MP given to a living player or monster, at
most up to its maxima; a player is told its `stat`. Nothing for the dead: a revival is not a heal. *Plan D90;
reference server: a battle entity's heal (clamped, not on the dead).*

`player.hp <hp>` (`$sethp`) and `player.mp <mp>` (`$setmp`) set a living player's HP (1 to its maximum: 0 is a death,
`player.kill`'s) or MP (0 to its maximum), its regeneration armed, `stat`. *Reference server: its `sethp` (0 refused)
and `setmp` (the value, `stat`); it takes any number and has a `mates` flag: the range is ours, the companions' pools
are `mate.level`'s and the heal path's.*

## 4. Monster attacks

`MonsterAttacks { monster, target, skill }` (the AI's choice and reach: [`../monsters/ai.md`](../monsters/ai.md) §4)
is answered at once, through the same pipeline; a skill is cast as a player's is.

| Rule | Source |
|---|---|
| The target must be a living player on the monster's instance, not an invisible game master, or a living companion there whose owner is not one (task 6.6: `Direction::MonsterToMate`, the monster → player stages); the monster must live and not be casting a skill already. A skill's area takes the players and companions around (`PLAYERS` and `MATES`) | reference server: monster target checks; monster fight (it thinks again only after its cast) |
| The skill the AI drew is used when the monster's skill cooldown is over and it has the skill's MP: it pays them and its skills cool down `cooldown × 100` ms from the cast's end | reference server: monster fight (the last skill's time: the cast's end plus its cooldown) |
| A skill used: `ct` to the instance, aimed at the target or, for a skill aimed at its user or that buffs allies, at the monster itself; it lands at once, or `cast_time × 100` ms later on the combat system's tick (the cast is on the monster's row, `world::MonsterCast`, recorded); meanwhile the monster stands (its next think waits for the cast's end) and attacks nothing else | reference server: monster fight (the cast packet, the cast's end, the next think after it), the skill's execution |
| When it lands, by the kind it affects: **enemies** take its damage as a player's skill gives it ([`skills.md`](skills.md) §5): the target alone (`target_only`), the target then the players within its area (`special_area`, a miss on the target stopping the others), or the players within its area of the monster itself, or, aimed at a player, that player (in a single hit's modes) then the others within its area of it (`enemies_in_area`, as a player's area skill takes its target in); an area around the monster shows on it first (`su` mode -2, [`skills.md`](skills.md) §5); a **debuff for enemies** shows on the target without damage (`su` mode -1), or on the monster itself first when aimed at it (mode -2), and on the players around in an area (mode 5), and its effects aimed at the target run on each (`buffs.md` §6); a **buff for allies** runs its effects on the monster itself (no monster allies yet). A skill on the monster that touched no one shows on it (`su` mode -1; an area around it, mode -2). Its per-cast effects on itself run once. A monster that died or that a state keeps from attacking (`cannot_attack`) casts nothing; a target gone, dead or invisible is skipped | reference server: the skill's execution (damage, debuff for enemies, buff for allies), the debuff path's `su` (it sends mode -2 before -1 to the main target: one `su` here, question 6) |
| Else the basic attack, in the same attack (`ai.md` question 4, settled), when the target stands within its range (`attack.range`, the reference distance): the AI draws only among skills usable now (`ai.md` §4), so this is a guard for a skill that turned unusable since; out of the basic attack's reach the monster does not attack, and its AI, reading the cooldown, walks closer at its next think | reference server: monster fight (`replacedBasic`, chosen before the range check; out of range it approaches) |
| The basic attack's `su`: skill 0, cooldown 0, hit animation 11, hit effect its `ai` row `attack_effect` | reference server: a monster's basic skill (`HitAnimation = 11`, `HitEffect = AttackEffect`) |
| The AI never targets a dead player: a death ends the chase ([`death.md`](death.md) §2) | reference server: target checks (alive) |
| **MP regeneration**: a monster whose kind regenerates MP (`ai.behaviour` bit 1024) and is below its maximum gets 1 % of it back (truncated) every 3 s: a deadline on its row (`mp_regen`, recorded) that the combat system's map tick runs while its instance is active | reference server: a monster's mana regeneration (`RegeneratesMp`, every 3 s, 1 % of the maximum) |

## 5. The attacker damage record (what task 5.8 reads)

Each monster's attackers live in its instance's pool (`world::Attackers`, eight at most, no allocation: the ninth
takes the place of the one seen longest ago). Each `Attacker` holds the entity, when it was last seen fighting and
**the damage it dealt while listed** (`damage`, added by `Ctx::note_damage` on every hit a player lands; a newcomer
starts from its hit). The record goes with the attention: an attacker whose attention runs out leaves the list with
its damage.

What rewards (task 5.8) read, during the subscribers of a monster's `Died`, while the monster still stands with 0 HP
(its `DespawnMonster` runs after them):

- `Died { entity, killer, first_damager }`: `first_damager` is the first of its attackers to deal damage (the list
  keeps its damagers first, in the order of their first damage: council P5B) (`Attackers::first_damager`): the drop owner;
- `ctx.attackers(monster)`: each attacker's damage, for shares of experience and the reference server's drop rule
  (a player receives a drop only if it dealt at least 5 % of the monster's maximum HP: its `ShouldReceiveDrop`).

*Source: reference server, a monster's damage per player (added per hit, forgotten with the target) and its drop
owner (the first of its damagers); council P5A (the bounded list).*

## 6. Regeneration

| Rule | Source |
|---|---|
| A living player below its HP or MP maximum regenerates every `interval_ms` standing, every `sitting_interval_ms` sitting | reference server: every 2 s, 1.5 s sitting; the numbers are `progression.toml` `[regeneration]` |
| None within `after_damage_ms` of damage taken or `after_skill_ms` of a skill used: the regeneration due waits for the next interval | reference server: 4 s after defending, 2 s after a skill |
| Sitting: the class's amounts (`[[regeneration.class]]`) plus the sheet's resting recovery (`hp.regen.rest`, `mp.regen.rest`); standing: the class's amounts times the level band's percent (`standing`); then the flat recovery added (`hp.regen.flat`) and the percent applied (`hp.regen.pct`); MP alike. At most to the maximum | reference server: class base amounts sitting, a level-band share standing, recovery effects; ours: the order (question 4) |
| A regeneration due is set only while a maximum is not reached: at a map join, after damage, after a skill's MP paid, after a revival, after a change of what makes the maxima (`Equipped`, `TakenOff`, `ItemChanged`, `LevelChanged`, `SkillsChanged`); `stat` after each that changed something | ours: no work for the full |

## 7. The target window

`ncif <type> <id>` is answered with `st <type> <id> <level> <hero level> <hp %> <mp %> <hp> <mp> <hp max> <mp max> 0`
for a living player (not the player itself, nor an invisible game master: no one sees it, [`../world/visibility.md`](../world/visibility.md)
§4) or monster on the player's instance; nothing otherwise. Its running buffs follow as `<card>.<caster level>`, in
the order they landed (task 5.7, [`buffs.md`](buffs.md) §4). *Reference server: target information handler, status
generator; the invisible game master is ours (the reference server answers for it, revealing what its view hides).*

## 8. Open questions

1. **HP and MP above the maxima.** A player's stored MP can exceed its sheet's maximum at entry (the lobby's
   starting values; `../stats/api.md` question 1): the damage and regeneration paths keep the value and `stat`
   shows it until the stats system cuts it.
2. **A monster's effects.** Its buffs' overlay is `layers[0]` (task 5.7, D88). Its definition's own effects
   (`basic_effects`, `card_effects`) are not a layer of the hit yet: the shared sheet copies none of them.
3. **A monster's skill cooldown** is one time shared by its skills (`Monster::skills_ready`: the monster's row has
   room for 16 bytes, D102); the reference server keeps one per skill. To settle if a monster with several skills
   needs it.
4. **The standing regeneration.** The reference server multiplies the class base by the level band and a factor of
   its passive-regeneration effect (0 without); ours uses the band's percent from the content alone, and the order
   of the flat and percent recovery is ours.
5. **Bosses.** The content has no "big monster" flag; `Fighter::boss` is false, so conditions on big monsters never
   hold.
6. **A monster's debuff `su`.** The reference server sends the debuff's main target two `su` without damage, mode
   -2 ("no damage, failed") then -1; one (-1) is sent here. To check in the real client whether the first matters.
   A monster's basic attack sends no `ct` here (its skills do); the reference server sends one for both.
7. **God mode's skill costs.** The reference server's god mode also skips a skill's MP and HP costs (and Buddha's
   Words' upkeep); here it only stops damage (D175 names the damage path only). Whether a game master testing needs
   the costs skipped too is the owner's call.
