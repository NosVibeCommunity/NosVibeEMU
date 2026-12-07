# Character options (`gop`)

Task 8.3 (`docs/plan/phase-8.md`, D158): the option window's settings have one owner, presence. Code:
`crates/systems/presence/src/options.rs` (the table and `gop`), `crates/world/src/progress.rs` (`Social`: the stored
bits, `stat_bits`), `crates/systems/presence/src/look.rs` (the hidden hat). Scenario: `scenarios/chat/options.luau`.

Sources: **reference** (the reference servers' character option handler and `stat` generator), **plan**, **ours**.

## 1. Storage and polarity

`gop <id> <0|1>`. Stored in `world::Social::options` (bit `id - 1`), saved in `characters.extra` v5, except the two
automatic revivals, which are the world's `AutoRevive` (the companions system reads them; no cross-system call).

| Id | Option | Stored as | Message (stored set / clear) | Source |
|---:|---|---|---|---|
| 1 | Exchange blocked | `!on` | Trade requests disabled / enabled | reference |
| 2 | Friend requests blocked | `!on` | Friend requests disabled / enabled | reference |
| 3 | Family requests blocked | `!on` | Family requests disabled / enabled | reference |
| 4 | Whispers blocked | `!on` | Whispers disabled / enabled | reference |
| 5 | Group requests blocked | `!on` | Group requests disabled / enabled | reference |
| 6 | Pet auto-revive | `on` (`AutoRevive::pets`) | revived by Seeds of Power / returns to Miniland | reference |
| 7 | Partner auto-revive | `on` (`AutoRevive::partners`) | the same for a partner | reference |
| 8 | Group sharing | not stored here: `Event::GroupSharingRequested { by_order: on }` (the groups system) | the groups system's | reference, plan D158 |
| 9 | Mouse aim lock | `on` | Mouse lock enabled / disabled | reference |
| 10 | Speakers and hero chat blocked | `on` | Speakers disabled / enabled | reference |
| 11 | Quick get up | `on` | Quick get up enabled / disabled | reference |
| 12 | Emotes blocked | `on` | Emotes disabled / enabled | reference |
| 13 | HP blocked | `on` | HP Regeneration info disabled / enabled | reference |
| 14 | Buffs blocked | `on` | Blinking buffs disabled / enabled | reference |
| 15 | Miniland invites blocked | `on` | Miniland invites disabled / enabled | reference |
| 16 | Hide hat | `!on` | Hat is now hidden / visible | reference |
| 17 | Interface blocked | `!on` | UI disabled / enabled | reference |
| 18, 19 | One reference's "hide cooldowns", "hide HP/MP" | `!on` | none (no English text) | reference (one); plan D158 (accepted harmlessly) |

Any other id is ignored. The polarity is the client's check boxes: kept as the table says, never "fixed".

## 2. What a change does

| Rule | Source |
|---|---|
| Stored, then `Event::OptionChanged` (the shard reports the player's presence to the realm: whispers, speakers and invitations are routed on the copy there), `msg 0` with the message, then `stat` | reference (every branch, then refresh stat), plan D158 |
| 16 also draws the player's `eq` again to its map: the hat and the costume hat `0` while hidden (in `in` too) | reference (broadcast eq; the equipment list) |
| 8: the event, then `stat` | reference |

## 3. `stat`'s options field

`stat <hp> <hp_max> <mp> <mp_max> <transformed> <options>`, sent at every map join, after every option change, and by
the stats and combat systems: `Social::stat_bits`:

- options 1 to 5 and 10 to 17 as stored, at `2^(id-1)`;
- `64` when the pets' revival is off, `128` when the partners' is (open question 1);
- `256` when the mouse aim lock is **off** (inverted);
- 18 at `2^19`, 19 at `2^20`;
- `2^17` (cannot attack) and `2^18` (cannot move) are not set here: `cond` carries them (open question 2).

A new character (quick get up, the interface flag, both revivals on, the mouse aim lock off): `66816`.
*Source: reference (`stat` generator, the sum).*

## 4. Open questions

1. **O1**: the revival bits sit at 64 and 128 (the code) where `2^(id-1)` would give 32 and 64. The play test should
   check the two boxes of the client's option window.
2. The references add "cannot attack" and "cannot move" to `stat`; ours leaves them to `cond`. The play test should
   check the client does not read them from `stat`.
3. **O2**: emotes, HP and buffs blocked (12–14) are stored and echoed only; whether the server should filter what
   others see is open.
4. **O3**: whether our client sends 18 and 19 at all.
