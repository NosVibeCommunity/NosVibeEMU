# Companions: partner cards and companion skills

A partner's specialist card and the skill orders of companions (task 6.5; plan D123, D124, D126). Code:
`crates/systems/companions/src/cards.rs` (`psl`, `ps_op`, `u_ps`), `skills.rs` (`u_pet`, a pet's skill and owner
buffs, the hit's seam), `look.rs` (the card's form); the card's wearing is the inventory's (`../items/equipment.md`
§8). Tests: `crates/systems/companions/tests/cards.rs`; scenario `scenarios/companions/gear.luau`.

"Ref" is the reference server; "ours" marks a rule no source settles, decided here.

## 1. State

| Rule | Source |
|---|---|
| The transformation is the record's live state (`Companion::live: CompanionLive`): transformed, the running bar (`Transform { ready_at }` or `Learn { slot, ready_at }`), the card's cooldown end, the three skill cooldown ends. **Never saved**; kept across map changes; a recording carries it (`live=` of the companion line, recorder format 12) | ours (as the specialists' bar, timers are data) |
| The card's progress (agility, three learned skills with their ranks) is the card's (`ItemInstance::partner`, D106), saved with it | plan D106, D123 |
| A partner that leaves the team transformed (sent back, removed, fallen to the kennel) turns back (its owner's buff ends, `dpski 0`, `psd`, the cooldown) without being drawn again: the leave sends its single `out 2`, the windows and the party list; a kennel partner is never transformed. A map change keeps the transformation | ref: the mate leave team event (the mate off the map, then its card taken off); council P6B |
| A partner card is an item with `specialist.partner = true`; its item attribute `morph` is its **look** and the key of its `[[partner_card]]` row (owner buff, the transformed basic attack's effect); its `specialist.morph` is its skills' `upgrade_type` | ref: the card's morph; content (`companions.toml`) |

## 2. `psl`: transforming

| Rule | Source |
|---|---|
| `psl 0` with the partner untransformed starts the bar: `pdelay <bar_ms> 3 #psl^1` to the owner, `guri 2 2 <mate>` (the partner dances) to the map; `bar_ms` is content (`[partner_cards]`) | ref: the `psl` handler |
| Refused, in order: no partner in the team (nothing); no card ("Your partner is not wearing a Specialist Card." in the middle); dead (nothing); the card's cooldown ("Partner Specialist Card is in cooldown - n sec.") | ref: the `psl` handler |
| `psl 1` once the bar is over transforms it: its skill cooldowns reset, its sheet rebuilt with the card, `cond`, `c_mode 2 <mate> <look> 0 0` to the map, `pski` with the learned skills, its window, `out 2` and `in 2` again in the card's form, the party list; its owner gets the card's buff. `psl 1` without a bar that is over does nothing | ref: the mate specialist transform event (that order) |
| **The owner buff**: the `[[partner_card]]` row's card at `card + average rank − 1`, the average of the three slots' ranks (an empty slot counts 0) at least 1, at the owner's level; it lasts while the partner stays transformed (no end, never saved; ended when it turns back, leaves the team or falls) | ref: the transform event (`BuffFlag.PARTNER`: no duration); council P6B |
| `psl 0` while transformed **turns it back**: the owner buff ends (`CardEndRequested`), the cooldown starts (`psd <s>`, `cooldown_ms` content), "Partner Specialist transformation in cooldown: n sec." in red in the chat, `cond`, `c_mode 2 <mate> -1 0 0`, `dpski 0`, its window, `out 2`/`in 2`, the party list | ref: the untransform event |
| A reload that makes the worn card no longer a partner card (`specialist.partner` false, or the item gone) turns a transformed partner back as `psl 0` does (its owner buff ends, `dpski 0`, the cooldown); `u_ps` checks the worn card is still a partner card, not only the transformation | ref: the partner card taken off (the partner turned back); D67; PR #17 |
| `in 2` of a transformed partner uses its card form: the look, the card's name, its learned skills with their rank markers | ref: the mate's `in` while using its card |

## 3. `ps_op`: learning a card skill

| Rule | Source |
|---|---|
| `ps_op <partner> <slot> 0` starts the learning bar (`pdelay <learn_bar_ms> 8 #ps_op^<partner>^<slot>^1`); `ps_op … 1` after it learns the slot's skill: the partner skill whose `upgrade_type` is the card's `specialist.morph` and whose cast ID is the slot | ref: the partner specialist skill event and handler |
| Refused (a message box, `modal 1`), in order: not in the team ("You don't have a partner with you."); dead or a slot above 2 (nothing); no card ("Your partner is not wearing a Specialist Card."); transformed ("Your partner is already wearing a Specialist Card!"); below `learn_level` ("Your partner level is too low!"); agility below `max_agility`, except for a game master ("Your partner needs more agility points!"); the slot learned already (nothing) | ref: the handler (the game master skip too) |
| **The rank** is rolled with the shard's seeded generator over the `ranks` chances (`rank_of_roll`: the first rank whose running sum is above the roll); the card's agility goes back to 0; `dpski`, the window, "Your partner has learned a new skill!" | ref: the rank roll (a weighted bag); D123 (seeded) |
| Agility grows as the partner fights (`agility` bands, task 6.6); `sp.set what=agility value=<n> [mate=<partner slot>]` (default: the team partner) sets it (at most `max_agility`), then the window again | plan D127; ours (the command) |

## 4. `u_ps` and `u_pet`: skill orders (D116)

| Rule | Source |
|---|---|
| `u_ps <mate> <kind> <target> <slot> <x> <y>`: the player's own partner on its map, alive, transformed; the slot holds a learned skill whose definition the content has; its cooldown over; the partner has the skill's MP; else nothing | ref: the `u_ps` handler |
| `u_pet <mate> <kind> <target> 0`: the player's own pet, alive, with loyalty above 0 (a pet without loyalty does not attack); its skill (its monster's first partner-type skill); cooldown, MP as above | ref: the `u_pet` handler; plan D124 |
| The aim: a skill on its user; a dash, a walkable cell within range + 2; else a living monster (kind 3) of the instance within range + 3 cells | ref: the skill handler's range slack |
| Accepted: the cooldown starts (`cooldown × 100` ms) and the hit goes through **one seam**, `skills::cast(Cast { mate, skill, aim, rank, scale })`, which task 6.6 fills (MP, damage, effects); `scale` is the rank's (`ranks`), 1 for a pet | plan D123 (ranked effects resolved at the hit) |
| A ranked buff card (from `ranked_buffs_from` on) at rank `r` is `card + r − 1` (`ranked_card`) | ref: a partner skill's buff |
| When a cooldown is over the tick sends `psr <slot>` (partner) or `petsr 0` (pet) | ref: the reset packets |

## 5. A pet's skill and owner buffs

| Rule | Source |
|---|---|
| On the owner's join, when a pet joins the team and when a fallen team pet comes back (a revival), a team pet's skill: `petski <skill> -1 -1` (`petski -2` without one), then `pet_cool2  <tenths> 0 0` with its cooldown left; a pet leaving the team (sent back, removed, fallen to the kennel): `petski -2`, `pet_cool2  0 0 0` | ref: the pet skill packets, the mate join and leave team events |
| A living pet in the team gives its owner its `[[pet_buffs]]` cards at the owner's level, for as long as it stays (no end, kept on the owner's death and specialist change, never saved; granted again when it is placed); they end when it leaves the team or falls; a reload of the companion tables swaps them | ref: the mate's owner buffs (`BuffFlag.PET`: no duration); council P6B |

## 6. Open questions

1. **`eff` and `guri 6`** after the transformation: the reference sends a transformation effect; ours sends none
   until an effect number is known for partners.
2. **The party list's tail** (`pinit`) of a transformed partner: the reference writes the card's look; ours the
   partner's own form.
3. **Turning back clears the partner's own skills** in the reference (its skill list emptied); ours keeps them.
4. **The reach's cell size**: the reference adds the target's cell size to the range; that is the hit's (task 6.6).
5. **Learning while the bar of `psl` runs** is not refused by the reference; ours lets a later `psl 1` find no
   transform bar (the learn bar replaced it).
