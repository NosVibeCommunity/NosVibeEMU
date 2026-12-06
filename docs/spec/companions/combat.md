# Companions: combat

Companions in combat (task 6.6; plan D120–D122, D128): a companion's attack orders, its hits through combat's one
hit path, monsters fighting companions, the kill credit, the experience of the team, death, savers and the kennel,
regeneration. Code: `crates/systems/companions/src/fight.rs` (`suctl`, death's fate, revivals, regeneration, level
ups shown), `skills.rs` (the hit of `u_ps` and `u_pet`), `crates/systems/combat/src/mate.rs` (the hit landed, the
gauges, the death), `hit.rs` (the companion side and HP), `crates/systems/monsters/src/ai.rs` (targets),
`crates/systems/rewards/src/companions.rs` (experience and agility), `rules::combat` (`FighterKind::Mate`,
`Direction::{MateToMonster, MonsterToMate}`). Tests: `crates/systems/companions/tests/fight.rs`,
`crates/systems/rewards/tests/companions.rs`, `crates/rules/tests/combat/pipeline.rs`, `crates/systems/combat/tests/
rules.rs` (ranked amounts); scenarios `scenarios/companions/combat.luau` and `gear.luau` (a partner's `u_ps` hit).

"Ref" is the reference server; "ours" marks a rule no source settles, decided here.

## 1. Who hits whom (D120)

| Rule | Source |
|---|---|
| A player's companions hit monsters; monsters hit companions; nothing else: a companion never hits a player, an NPC or another companion, and players never hit companions | plan D120 |
| `FighterKind::Mate`; `Direction::MateToMonster` runs the player → monster stages with the companion's side (`Fighter::mate`: its sheet's main profile, its level, its record's HP; its morale is its level, as a player's); `Direction::MonsterToMate` runs the monster → player stages, the monster's level bonus included | plan D120; ref: a mate's hit takes the battle entity's path, its morale its level |
| The hidden defence on a companion's hit on a monster is behind the switch `mate_hidden_defence` (`formula.toml` `[switches]`, default on, `Assumed`: question 1) | plan D120 |
| Condition `Mates` (BCard 104.4, "on companions") holds for a companion holder only | the decode table |
| A companion's numbers are its own sheet's ([`stats.md`](stats.md) §1); never rebuilt per hit | plan D119 |

## 2. `suctl`: the attack order (D116)

`suctl <cast> <unknown> <mate> <target kind> <target id>` (`packets::companions::MateAttack`). Each failure is
ignored (no answer), in the reference's order:

| Rule | Source |
|---|---|
| The owner stands on a map, alive, not an invisible game master | ref: the `suctl` handler |
| The mate is the owner's own, on its map (`look::own_mate`), alive, not resting, not held from attacking (its sheet's `cannot_attack`: then its `cond 2`, so the client knows); a pet with loyalty 0 does not attack | ref: the `suctl` handler (loyalty, the rest, `CanAttack`); council P6B |
| The target is a living monster (kind 3) of the instance, not of the fixed race (8: objects); never a player or an NPC | ref: the `suctl` handler; plan D120 |
| A **pet** draws its monster's first skill of the monster kind by its rate (rate 0: always) and uses it when its skill is ready and its MP suffices; else (and always for a **partner**) its basic attack, when ready. A drawn skill aimed at its user (a self buff) is checked for reach against the ordered enemy and lands on the pet | ref: the `suctl` handler (the skill by its rate, pets only; the skill executed by its own target kind) |
| Reach: the attack's range (a skill of range 0: its area; the basic attack: its monster's `attack.range`) + 3 + the target's cell size, by the reference distance | ref: the `suctl` handler |
| Accepted: the skill's MP taken from the record; the cooldown starts (`fight.skill_ready` or `fight.basic_ready`, `cooldown × 100` ms; the basic attack's monster cooldown cut to 10 tenths); `eff 2 <mate> 5005` and `pst 2 …` to the owner; then `Event::MateAttacks` | ref: the `suctl` handler (the cooldown cut, the effect, the life packet) |
| A transformed partner's basic attack shows its card's attack effect (`companions.toml` `[[partner_card]] attack_effect` by the card's look, its item `morph`), carried by the event (`effect`) | ref: the `suctl` handler (the card item's morph); council P6B |

## 3. `u_ps` and `u_pet`: their hit (the seam of task 6.5)

`skills::cast(Cast { mate, skill, aim, rank, scale })` (the orders' checks and cooldowns: [`partner-cards.md`](partner-cards.md) §4):

| Rule | Source |
|---|---|
| Every check comes before anything is paid, in the reference's order (`u_ps`: a slot of three; the mate the owner's partner, transformed; `u_pet`: the owner's pet): the owner alive and visible, the mate alive, not resting, not held from attacking (then its `cond 2`); a pet's loyalty; the skill learned (its definition known), its cooldown over, its MP; the aim | ref: the `u_ps` and `u_pet` handlers (their checks, the MP paid once accepted); council P6B |
| The aim: a skill aimed at its user: the companion itself; a skill that **buffs allies** (`affects = "buff_for_allies"`) aimed at a target: the ally named (kind 1: its owner; kind 2: a living mate of its owner) within range + 3; else a living monster (kind 3) of the instance, not of the fixed race, within range + 3 + its cell size; a **dash** also names its walkable cell within range + 2, carried with the monster | ref: the `u_ps` and `u_pet` handlers (the target always named and checked; an ally for a skill that buffs a selected ally; a dash's cell); council P6B |
| Accepted: the cooldown starts, the skill's MP is taken from the record; a dash moves the companion to its cell (`mv 2` to the map at its sheet's speed); `pst` to the owner, then `Event::MateAttacks { rank, scale, dash }` | ref: a mate's skill execution (moved first, then the hit on its target); ours (one hit path, D120) |

## 4. The hit landed (`Event::MateAttacks`, combat)

| Rule | Source |
|---|---|
| Nothing for a dead or gone companion, or a target that is not what the skill affects: a living monster of its instance (enemies, debuffs), an ally (its owner or its owner's mate, buffs for allies), or itself (checked again) | ours (an event may come after a change) |
| By what the skill affects, as a monster's skill ([`../combat/buffs.md`](../combat/buffs.md)): **enemies** (and the basic attack): the hit below (an area around the companion shows on it first: `su` mode -2, [`../combat/skills.md`](../combat/skills.md) §5); a **debuff**: no damage, `su` without damage on its target (mode −1), or on the companion itself when aimed at it (mode −2) and on each enemy of its area (`enemies_in_area`, mode 5), its per-target effects on each; a **buff for allies**: `su` without damage on the ally and its per-target effects there (on itself: as a skill aimed at its user); then its per-cast effects on itself | ref: a skill's execution (damage, debuff for enemies, buff for allies); council P6B |
| A dash's `su` names its target and the cell it landed on (the two numbers after the effect) | ref: the `su` of a dash |
| `su 2 <mate> 3 <monster> <skill> <cooldown> <animation> <effect> …` to the instance; the basic attack shows skill 0, the cooldown of §2, animation 11 and its monster's `attack_effect` (or the card's) | ref: a mate's basic skill (`HitAnimation = 11`) |
| The pipeline, the damage path and the procs as any caster's ([`../combat/hits.md`](../combat/hits.md)); an area skill hits the enemies around its target (or itself); a skill aimed at itself that hits nobody shows on it without damage; its per-cast effects run once, the companion their caster | ref: the skill's execution (its area by the hit kind, the BCards on cast) |
| A partner card skill of rank above 0 (`Weapon::Ranked`): its effects' values and amounts × the rank's scale (`hit::scaled`), chances untouched, in a hit, a debuff and its per-cast effects; a buff it applies from `ranked_buffs_from` (2000) on lands as the card + rank − 1 (`Companions::ranked_card`) | plan D123; ref: a partner skill's buff BCard (its rank); council P6B |
| Its last attack's time is kept (`fight.attacked_at`: regeneration waits after it) | ref: the mate's last skill use |

## 5. Monsters and companions

| Rule | Source |
|---|---|
| Monsters target companions as players ([`../monsters/ai.md`](../monsters/ai.md) §3): a noted player brings its team members, a noted companion its owner and the other member | ref: a character's mates join the targets |
| A monster's hit on a companion (`MonsterAttacks` with a mate target) lands through the monster → companion stages; its HP are its record's; `fight.hurt_at` is set; `pst` to its owner | ref: the mate's life packet after a hit |
| A monster hit by a companion turns on it (`Damaged`'s attacker is the companion) | ref: a target refresh on attack |

## 6. The kill credit and experience (D121)

| Rule | Source |
|---|---|
| A companion's damage counts as its owner's in the monster's record: the owner is the first damager and the killer for drops and experience ([`../rewards/experience.md`](../rewards/experience.md) §6a) | plan D120 |
| The owner's experience is multiplied by its team's state (`[experience] owner`: pet alive, dead; partner alive, dead; both; one of each), `⌈xp × multiplier⌉` | ref: the experience generation |
| Each living team member gets `⌊⌊xp × share × rate⌋ × penalty⌋`: its share by its kind and whether the other kind lives (`[experience] share`: the reference's partner 0.1875, 0.2025 with a living pet; pet 0.055, 0.0675 with a living partner), the level rate (`[rates] xp`), the owner's level penalty | ref: the experience generation's mate part |
| The gain, in the reference's order: at the highest level nothing (its experience 0); above its owner's level nothing; at its owner's level with a full bar nothing; else added, and a full bar levels it up **once** (the need taken off), unless the next level would pass its owner's, where the bar stays full. Tables: the player's × `pet_factor` (0.05) or `partner_factor` (0.2) | ref: the mate's experience event (one level per gain) |
| A level up: loyalty + `level_up_loyalty` (at most the most), the sheet rebuilt, HP and MP to the new maxima, the skills' cooldowns reset, the party list, `eff 2 <mate> 6` and `198` to its map, `msg` "Your NosMate {0} has leveled up!" (or "Your Partner …") in the middle; its window (`sc_p`/`sc_n`) after every gain (`Event::CompanionProgressed`) | ref: the mate level-up event |
| A kill by the owner or its companion gives its partner's worn card agility by the owner's level against the monster's (`[partner_cards] agility`: +2 within 5 levels, +1 within 10 in the synthetic set; the reference's +2 below the monster's level + 15, +1 below + 30), at most `max_agility`; at the most "Your Partner has reached 100% agility." in the chat (yellow) and the middle | ref: the partner kill bonus |

## 7. Death, savers and the kennel (D122)

| Rule | Source |
|---|---|
| At 0 HP: `die 2 <mate> …` to the instance; the owner's `MateDeath` effects, and `AllMatesDown`'s when no team member of the owner lives; `Died`. It stays on the map, fallen, until its fate | ref: a mate's death (the BCard events on the owner) |
| With the owner's auto-revive on for its kind (extra options `pet_auto_revive`, `partner_auto_revive`; `Progress::auto_revive`, saved; set by the client's `gop 6 <0|1>` and `gop 7 <0|1>` with "After death your NosMate will be revived by Seeds of Power." / "… will return to Miniland." (or "your partner") in the middle; `stat`'s options carry 64 and 128 for each turned off: council P6B) and an **instant saver** in the main or etc pocket (`[revival] pet_savers`/`partner_savers`, `saver_amount` taken): `msg` "NosMate revived by NosMate Guardian Angel." (or "Partner …"), back after `instant_delay_ms` (1.5 s) with **full HP and MP** (`instant_percent` 100) | ref: the mate death event (the guardian angels first; full HP and MP). D122 settled: only the delayed saver revives at half |
| Else with the **delayed saver** (`delayed_saver`, `delayed_saver_amount`): "NosMate will be back in 3 minutes.", back after `delayed_delay_ms` with **half HP and MP** (`delayed_percent` 50) | ref: the mate death event |
| Else: "Not enough items - {amount}x {the delayed saver's name}.", then to the **kennel**: out of the team, off the map (`out 2`), HP and MP `kennel_hp` (1), "NosMate went back to Miniland." | ref: the mate death event (back to the Miniland with 1 HP and 1 MP) |
| A saver's use is logged (`changed`/`destroyed`, source `mate revival`) and its slot sent (`ivn`) | ours (the inventory's log) |
| The revival: its fallen body taken off, placed next to its owner (`in 2`, `ctl`, `cond`), its window and the party list, at the map tick when due (`CompanionLive::revival`, recorded) | ref: the mate revive event |
| A dead team member without a revival (after a relog while it waited) comes back at once with full HP and MP | ref: a mate loaded at 0 HP revived |
| No loyalty loss | ref (disabled there); plan D122 |
| `mate.kill <pet|partner> [player]` kills one through the damage path without a dealer (scenarios, the probe) | ours |

## 8. Regeneration

| Rule | Source |
|---|---|
| A mate's buffs tick and run out on the map tick as a player's; a change of its buffs rebuilds its sheet (`BuffsChanged`), cuts its HP and MP to the new maxima, sends `pst` (its buffs listed: `<card>.<caster level>` each) and, when what the sheet shows changed, its window and `cond 2` (its sheet's speed and its `cannot_move`/`cannot_attack` states); a card meets its sheet's element and debuff resistance, a skill's restore its record's HP and MP | ref: a mate's buffs (the battle entity's), its `pst` generator, its `cond`; council P6B |
| A team pet's owner buffs and a transformed partner's card buff last while the companion grants them (no end, kept on the owner's death and specialist change, never saved): ended when it leaves the team, falls or turns back, granted again when it is placed (an entry, a summon, a revival) or transforms, and when its owner revives (one brought back while its owner lay dead could not give them to a dead holder; a revival in place changes no map); a reload of the companion tables swaps them | ref: the pet and partner buffs (`BuffFlag.PET`, `BuffFlag.PARTNER`: no duration); council P6B; PR #17 |
| A living mate below its maxima gets `standing` HP and MP every `interval_ms` (sitting: `sitting` every `sitting_interval_ms`), at most its maxima; none within `after_damage_ms` of a hit taken or `after_skill_ms` of an attack; `pst` when something changed | ref: the mate's regeneration (`companions.toml` `[regeneration]`) |

## 9. `combat.explain mate=…`

`combat.explain attacker=<player> target=<monster> skill=<vnum|0> mate=<pet|partner>` explains the player's team
companion's hit (skill 0: its basic attack), nothing changed ([`../combat/trace.md`](../combat/trace.md) §2).

## 10. Recorder and budgets

The recorder keeps `fight=` on mates, `revival=` on companions and `auto_revive=` on players
([`../toolkit/recorder.md`](../toolkit/recorder.md)). Budgets (D128, [`../toolkit/budgets.md`](../toolkit/budgets.md)):
`mate_attack_allocations` 0 (every pull request), `mate_attack_ns` (nightly); `ai_tick_*` and `busy_map_tick_p99_ns`
are measured with a pet for each player. The swarm's bots get companions that attack the boss with `suctl`
(`--partner`, `--pet`; [`../toolkit/swarm.md`](../toolkit/swarm.md)).

## 11. Open questions

1. **Hidden defence on a companion's hit.** The reference's mate → monster hit takes the player's path, hidden
   defence included; `Assumed` until a capture compares (`mate_hidden_defence`).
2. **A companion's race in conditions.** Conditions on the holder's race read none for a companion (its monster's
   race is not on its side).
3. **Regeneration ignores recovery effects** (BCards raising HP or MP regeneration) on a companion's sheet.
4. **A companion's skill has no cast time**: it lands at the order (the reference waits the cast).
5. **A ranked partner skill's buff cards** (`ranked_card`) are not used by the hit's procs: combat does not read the
   companion tables; the card's base number applies.
6. **Loyalty never drops** (death, hunger): nothing lowers it yet (D124).
7. **The share's rate** is the level rate (`[rates] xp`); the reference has a mate experience rate of its own.
8. **The kennel's MP** is `kennel_hp` too (the reference sets both to 1).
9. **Experience in a group** is Phase 8 (D104): the owner's team only.
