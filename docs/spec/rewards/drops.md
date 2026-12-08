# Drops, gold and the ground

The rewards system (`crates/systems/rewards`, task 5.8; plan D100). The lists are content (`drops/`: the monster's
from the client's monster file, the map's hand-written in `drops/maps.toml`; owner question 2), the rules' numbers
`progression.toml`'s (`[gold]`, `[drops]`, `[rates]`, `[ground]`), read at use. Picking up is the inventory's
([`../items/inventory.md`](../items/inventory.md) §6).

## 1. When

On `Died` of a monster killed by a player, after its experience ([`experience.md`](experience.md) §1): gold, then the
items, each for the kill's **owner** (the first damager standing on the instance, else the killer). *Reference
server: the kill bonus (experience, gold, drops in this order; the drop owner).*

## 2. Rolls

| Rule | Source |
|---|---|
| **Gold**, for the owner: none from the races of `no_gold_races` ("other" 7, "fixed" 8), nor for an owner penalised on the monster (below); on a map that is not a base map none when `base_maps_only`; else `rand(min_per_level × level, max_per_level × level)` (6–12 per level) × `[rates] gold`, then a draw below `chance_percent` (50) out of 100; laid on the monster's own cell as the gold item (`[gold] item`, 1046) with the amount | reference server: the kill bonus's gold (its amount drawn first, then its chance: `rand(100) < 50 × GoldDropChance`) |
| **The penalty**: a player more than `penalty_level_gap` (10) levels above a monster below `penalty_below_monster_level` (70) is penalised: each item's chance × `penalty_percent` (10) / 100, and no gold. Items look at the killer's level, gold at the owner's | reference server: the kill bonus's level penalty (items: the main killer's; gold: the first attacker's) |
| **Items**: each drop of the monster's list (`drops(vnum)`), then each of its map's (`map_drops(map)`), on its own: it falls when a draw out of its file's `chance_in` (100,000 for a monster's, 10,000 for a map's) is below `chance × [rates] drop × percent / 100` | reference server: the kill bonus's drops (each rolled on its own, the units 100,000 and 10,000) |
| The map's drops are not rolled for the races of `no_gold_races` (the same "other" and "fixed") | reference server: the kill bonus (no generic drops for those races) |
| An item lands on a cell drawn within one of the monster's on each axis (−1, 0, +1), or the monster's own when that cell is not walkable; with the drop's amount; owned by the owner | reference server: the kill bonus (its cell drawn in −1..1, the monster's cell when blocked) |
| Every draw comes from the shard's seeded generator: the same seed and messages give the same drops | plan §6 (determinism) |

The reference server doubles each chance at a rate of 1 (`(chance + chance) × MobDropChance`, `chance + chance ×
GenericDropChance`); here a rate of 1 is the content's chance (question 1).

## 3. The ground

| Rule | Source |
|---|---|
| An item lies in its instance's ground table (5.2's: vnum, amount, cell, owner, when dropped, client ID, and the monster that dropped it) | plan D81, D100 |
| `drop <vnum> <id> <x> <y> <amount> 0 <owner character>` to the instance when it falls (`-1` for no owner) | reference server: the drop packet and its generator |
| At a map join, after the monsters: `in 9 <vnum> <id> <x> <y> <amount> 0 0 -1` for each item of the instance (`MapJoinSlot::GroundItems`) | reference server: map join (portals, monsters, drops, NPCs), the dropped item's `in` |
| At most `[ground] per_instance` (200) items: one more and the oldest goes (`out 9 <id>` to the instance) | reference server: the map's drop system (`MAX_DROPS`, the oldest by its creation) |
| An item goes `lifetime_ms` (180 s) after it was dropped (`out 9`): checked on every map tick of an active instance. A warm instance's items wait for its next tick and go with it when it winds down. A `get` of an item past its lifetime is refused, even before the tick took it off (council P5B) | reference server: the map's drop system (180 s); plan D82's rule for warm maps |
| Only the owner may pick it up for `owner_ms` (30 s) after it was dropped; then anyone | reference server: the pickup handler (30 s) |
| When the item's owner is in a group: its time is `[group] drop_owner_lock_ms` (`social.toml`, 30 s); while the group shares with everyone, any member of it may pick the item up at once (§4a) | reference server: the pickup handler (group branch); D161 |
| The deadlines are data (`dropped_at`) read by the map tick and the pickup, not timers: a recording replays them ([`../toolkit/recorder.md`](../toolkit/recorder.md), format 10) | brief (deadlines as data, like task 5.6's) |

## 4a. Groups (task 8.4, D161)

Each item and each gold drop of a kill whose owner (§1) is in a group gets its own owner by the group's share mode
(`rewards::shared::drop_owner`, after the roll that let it fall):

| Mode | Owner of the drop | Line to every member (yellow, `say 1 <member> 10`) | Source |
|---|---|---|---|
| `ByOrder` | the next member in turn among those standing on the kill's instance (the turn passes to the one after it; members elsewhere are skipped; nobody there: the kill's owner, the turn kept) | `(Group) [<n>x <item>] for: <owner>` | ref: `GetNextOrderedCharacterId`, `GROUP_CHATMESSAGE_DROP_ORDERED`; the instance filter is ours (the reference's turn reaches members on other maps: research §6 item 10) |
| `Everyone` | the kill's owner (a member: the first damager, or the killer when it is the owner) | `(Group) [<n>x <item>] for everyone` | ref: `GROUP_CHATMESSAGE_DROP_SHARED`; ours: the owner, not the killer (the reference's killer may be an outsider who landed the last blow on the group's monster: the group would be told "for everyone" and refused the pickup; review R1-5) |

The rolls (the penalty by the killer's level, gold's by the owner's) are unchanged; a kill without a group is
exactly §1–§3. The item's name is its client text (`^` for spaces), empty when unknown. The pickup's group rule is
the inventory's (§3). Scenario `scenarios/groups/sharing`.

## 4. Allocation

A kill's rolls and the ground's tick allocate nothing: the lists are read in place, the ground is walked by key
(`World::next_ground_item`), packets go through the engine's buffers. A pickup's item event allocates (its strings).

## 5. Gold

The gold a character carries is `Earned::gold` on its progress, saved in the `gold` column; `gold <gold> 0` at the
world entry (`WorldEntrySlot::Gold`; no bank yet) and after each pickup of gold. *Reference server: the gold packet
(`gold <gold> <bank gold / 100>`).*

## 5a. Game master commands

| Rule | Source |
|---|---|
| `item.drop <vnum> [amount] [player]` (`$drop`): an item laid at the player's feet, owner-free (anyone picks it up at once), as a kill's drop (§3: `drop` to the instance, the ground's cap); `amount` default 1, at most the item's stack (1 for wearables); the configured gold number (`progression`'s gold item) any amount whether or not an item defines it, as monster gold and pickups take it, named by its item text if any, else `gold` (`scenarios/rewards/ground.luau`); refused for an unknown item or a player on no map | reference server: `drop <vnum> <amount>` (the drop event at the caller's cell, nothing checked; a game administrator's): the target, default and stack check are ours, the role a game master's (D174) |
| `ground.clear [radius] [player]` (`$cleardrops`): every item on the player's instance's ground, or within `radius` cells of it on each axis (1 to 30), taken off with its `out 9`; answer `removed` | reference server: `cleardrops [range]` (range 0, the default, the whole map; `out` each) |

## 6. Tests

`crates/systems/rewards/tests/rules.rs`: the penalty. `play.rs`: a drop owned by its killer, refused to another
("This item is not yours!") until the owner-only time is over, then picked up (`get`, `icon`, the item event
`drop 1`); gold picked up (`gold`); `in 9` at a join and `out 9` after the lifetime; out of reach or another picker:
nothing. Scenario `scenarios/rewards/drops` (both modes): an item and gold dropped, the owner's gold, another's
refusal, a full pocket, `in 9` at a join, anyone's after the owner-only time, a relog keeps the gold. The probe kills
monsters until an item drops and picks it up (the readers of `Drops`, `Monsters`, `MapAttributes`, `MapGrid`,
`Progression`, `Texts`).

## 7. Open questions

1. **Doubled chances.** At a rate of 1 the reference server rolls each drop at twice its chance. Whether that is its
   own rate or the official game's is not known: here the content's chance as written.
2. **Rarity of dropped equipment**: [`../items/inventory.md`](../items/inventory.md) question 6.
3. **The 5 % rule.** The reference server gives a drop that goes straight into the inventory only to damagers who
   dealt at least 5 % of the monster's maximum HP (`ShouldReceiveDrop`); it applies to act 4, drop-to-inventory maps
   and monsters, none of which exist in Phase 5. It joins with them (Phase 11), reading the attacker record
   ([`../combat/hits.md`](../combat/hits.md) §5).
4. **Quest drops, double and no-loot effects, the "pick me up" chatter** of an item about to go: later phases (quests,
   the buff effects that change drops).
5. **Gold on maps that are not base maps.** The reference server gives gold in time-spaces too; Phase 10.
6. **The share turn across membership changes** ([`../social/groups.md`](../social/groups.md) Q6), and whether gold
   goes by order too (here it does, as the reference's kill bonus gives each gold drop its owner).
