# Chat

Task 8.3 (`docs/plan/phase-8.md`, D159, D160): what players say and where it goes. Code: `crates/systems/chat`
(`map.rs`, `whisper.rs`, `speaker.rs`, `commands.rs`, `messages.rs`), `crates/realm/src/chat.rs` (the receivers' side
of whispers and shouts), the packets in `crates/packets/src/chat.rs` (`say`, `spk`, `sayitemt`, `hero`, `msg`).
Scenarios: `scenarios/chat/`.

Sources are named per rule: **reference** (the two reference servers whose chat is official behaviour, D160; never the
third, whose chat is custom), **plan** (a decision of `docs/plan/phase-8.md`), **ours** (a choice made here, with its
reason). Texts are the references' English texts, by key, in `messages.rs`.

## 1. Lines and their text

| Rule | Source |
|---|---|
| The client glues `/`, `;`, `:`, `!`, `%` to the first word (`/Bob hi`): the dispatcher takes the one byte as the header (`game_api::header_of`), the body after it (`game_api::glued_body`) | reference (the session's chat delimiters), plan D159 |
| A player's text is read with `^` as a space, **cut to its limit in characters, then trimmed**; nothing left is no line. The limits are `social.toml` `[chat]`: map, whisper, friend, hero 60; speaker 120 (its header included) | reference (say handler: cut to 60 then trimmed); plan D160 (every channel cuts) |
| **Mute**: one rule, `world::Social::is_muted(now)` through `Ctx::is_muted`: the stored `muted_until` (wall-clock, `characters.extra` v5) after the shard's wall-clock now (`World::wall_time`: the shard's configured start plus its game time, recorded: deterministic). Checked on every player-authored line: map, whisper, speaker, hero, friend chat (`systems/friends`), and group and family chat (tasks 8.4, 8.5) | reference (map chat and speakers only: a defect), plan D160 |
| A muted player's line: its map hears `say 1 <id> 1 I was a very naughty boy/girl so I got punished!`, and it gets `Remaining punishment duration: hh:mm:ss` in red (friend chat: the time left only, the line being private) | reference (`MUTE_MESSAGE_*`, `MUTE_CHATMESSAGE_TIME_LEFT`) |

## 2. Map chat (`say`)

| Rule | Source |
|---|---|
| `say <text>`: dropped when empty, when the player is on no map, when it is an invisible game master; muted: §1 | reference (say handler, in this order) |
| `say 1 <id> 0 <text>` to the rest of the player's **map instance** (not its visibility link: a linked map hears it through the chat links only, so never twice) | reference (normal chat event) |
| For each `world.toml` `[[chat_links]]` from the player's map: `say 1 <id> <colour> <text>` to the base instance of the linked map on the same channel (NosVille 1 → Cylloan 228 in 30, back in 31, in the content repository; synthetic: 1 ↔ 5) | reference (hard-coded maps and colours), plan D168 (data) |
| No blacklist filters map chat | reference; owner question 7 |

## 3. Whispers (`/Name text`)

| Rule | Source |
|---|---|
| The body's first word is the receiver's name, the rest the text; no text: refused (dropped); to oneself (name without case): dropped; cut to 60 and trimmed; muted: §1 | reference (whisper handler; the empty whisper went out there: a defect), plan D160 |
| The realm finds the receiver by name **without case** on every channel (`Directory::by_name`) | plan D160; question C3 |
| The receiver's checks come **before any echo** (D160: the references echoed first): offline → `User is not connected.`; whispers blocked (`gop 4`, stored bit `1 << 3`) and the sender below game master → `User has blocked private messages!`; the receiver blacklists the sender (and the sender below game master) → `This player is on your blacklist.` (the references' text for this case). Each in red to the sender alone. A receiver whose relations are still loading (its blacklist unknown) is refused as offline, a game master's whisper aside | reference (receive handler: these checks, this order, these texts), plan D160; ours: the load (review R1-17) |
| Sent: the sender's echo `spk 1 <sender> 5 <sender's name> <text>`; across channels also `Sent to '<name>' on channel <n>.` in red. The receiver: `spk 1 <sender> <5, or 15 from a game master> <sender's name> <text>`, with ` <Channel: <n>>` after the text only across channels | reference (whisper and receive handlers) |
| Game master: role game master or administrator | reference (authority ≥ game master) |

## 4. Speakers

| Rule | Source |
|---|---|
| `u_i` on a magical item of use effect 15 (2173, 10028 in the content): `guri 10 3 1 <id>` opens the client's text box; nothing spent | reference (speaker item handler; refused on a mount there: no mounts yet) |
| `guri 4 3 <user> <data> <text>`: the plain speaker. `guri 4 <arg> <user> 999 <pocket> <slot> <text>`: the item speaker (data 999), its text after the pocket and the slot, read token by token (never a fixed-width cut) | reference (interaction guri handler); plan D160 (its `Remove(0,4)` and missing-brace crashes fixed) |
| Checks, in order: a speaker held (`social.toml` `speaker_items`, the limited one first); for the item speaker an item at the pocket and slot, and a text: an empty or blank one is dropped before anything is spent, as a plain speaker's (it would shift `<info>` into the text's place); the mute; `speaker_cooldown_ms` (20 s) since the player's last speaker (kept in its social cache: a new entry starts afresh) — a speaker within it is dropped silently and kept. Then **one speaker is spent** (an item event `changed`/`destroyed`, source `speaker`) and the line shouted | reference (the checks; one reference's 20 s cooldown; the other spent before validating: a defect), plan D160 |
| Scope: `social.toml` `speaker_scope` (`realm`: every channel; `channel`: the sender's) | plan, owner question 3 |
| Receivers: everyone in scope but who blocks speakers (`gop 10`, bit `1 << 9`) and who blacklists the sender (or whose relations are still loading: its blacklist is unknown, so it fails closed); the sender included | reference (speaker event broadcast filters); ours: the load (review R1-17) |
| Plain: `say 1 <receiver's own id> 13 <Speaker> [<name>]: <text>`, the whole line cut to 120 | reference (speaker event) |
| Item: `sayitemt 1 <sender> 17 1 <vnum> <name> <text> <info>`; the text with `|` for spaces and the part between the first `{` and the last `}` as `{%s}`, cut to `speaker_max_chars` but **never inside `{%s}` or a typed `%s`** (the cut goes before it; `|` at its ends trimmed); `<info>` is `IconInfo <vnum>` (open question 2) | reference (item speaker generator); ours: the cut and the empty text (review R1-6) |

## 5. Hero chat (`hero <text>`)

| Rule | Source |
|---|---|
| A game master's; anyone else is told `You are not eligible to use this.` in red (hero reputation icons come with the reputation ranks: open question 3) | reference (hero handler) |
| Trimmed, cut to 60, mute checked; `msg 5 [<name>]: <text>` to everyone in `hero_scope` but who blocks speakers (no blacklist filter) | reference; plan D160 (the mute) |

## 6. The game master's shout (`chat.shout`, `$shout`)

| Rule | Source |
|---|---|
| `msg 2 <text>` and `say 1 <receiver's own id> 10 (Administrator): <text>` to every player on every channel, once | reference (admin shout event and its cross-channel consumer) |
| No double delivery: the command runs on every shard (`Reach::Every`) and each shard shows it to its own players; nothing is published back to the shard that sent it | plan D160; ours (the command front end already reaches every shard) |

## 7. Mute commands

| Rule | Source |
|---|---|
| `chat.mute <player> <minutes> [reason]` (1 to a year): `muted_until` = now + minutes, saved (a save requested), the realm's directory told, the player told `You are muted.` in the middle; a running mute is replaced (a moderator shortens or lengthens it) | plan (GM commands table); reference text `MUTE_SHOUTMESSAGE_YOU_ARE_MUTED`; the reference refuses a muted player (`docs/plan/commands.md` mismatch 8) |
| `chat.unmute <player> [reason]`: cleared the same way | plan; reference server `unmute <target> <reason>` |
| Both are a **moderator's** (and above) | `docs/plan/commands.md` owner question 2 (the reference opens them to its controlled game masters) |
| The `reason` is repeated in the answer (`reason`), not stored (open question 7) | reference server: the reason kept with the account's penalty |
| Both find the player on its shard (`Reach::Find`); an offline player is not muted (open question 4) | ours |

## 8. Open questions

1. **C1** (research): the glued prefixes are read from the references' session; the live rung should confirm our
   client glues `/`, `;`, `:` and writes `^` inside them.
2. **The item speaker's information**: `IconInfo <vnum>` for every item; the references send the item's `e_info`
   (equipment, boxes) or `slinfo` (cards), which the inventory system builds. A seam for when `game-api` carries an
   item-information builder.
3. **Hero reputations**: hero chat is the game masters' until the reputation ranks exist.
4. **Muting an offline player**: not done; the mute is set on the player's shard.
5. **C2** (research): the `guri 4` layouts are read from the references' parser; one live capture should confirm them.
6. **C5**: rate limits per chat kind besides the speaker's are the network's only.
7. **A mute's reason** is not stored: the reference keeps it with the account's penalties; ours would join the
   account's bans (`account_bans`, C.1) if the owner wants mutes in that history.
