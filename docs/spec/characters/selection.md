# Character selection

The character screen: after the channel handshake ([`../connection/sessions.md`](../connection/sessions.md) §3) the
client sees its characters, creates, deletes and selects one, and `game_start` hands it to the world. Code:
`crates/lobby/src/channel.rs`, rules in `crates/lobby/src/rules.rs`, texts in `crates/lobby/src/texts.rs`; packets in
[`../connection/packets.md`](../connection/packets.md) §3; stored data in [`data.md`](data.md).

Sources: "reference server" (its entry-point, create, create-martial-artist, delete and select handlers and its
character list generator), "ours" (a choice with its reason).

Three kinds of answer, as in the reference server: the **list** again (`clist_start`, `clist`…, `clist_end`), an
**`info` dialog** with a text, or **nothing**. A few refusals close the connection. A packet that does not decode (a
missing field, a letter where a number goes, gender `2`) is ignored, as is any packet the screen does not know.

## 1. Character list

Sent after the handshake, after each creation and after each deletion (reference server: entry point and both handlers
resend the list).

```text
clist_start 0
clist <slot> <name> 0 <gender> <hair style> <hair colour> 0 <class> <level> <hero level> <equipment> <job level> 1 1 <mates> <hat design> <can rename>
…one per live character, by slot…
clist_end
```

| Field | Value now | Source |
|---|---|---|
| equipment | the worn items' definitions (task 4.4): hat, armour, weapon (the weapon skin when one is worn, else the main weapon), secondary weapon, mask, fairy, costume suit, costume hat; `-1` for an empty slot; a character that hides its hat shows `0` for the hat and the costume hat. A new adventurer lists `-1.12.1.8.-1.-1.-1.-1` | reference server: list generator (hidden hat as `0`, weapon skin over the weapon); [`../items/instances.md`](../items/instances.md) §7 |
| mates | 26 × `-1` (no mates before Phase 2) | same |
| hat design | `0` | same (no dyeable hat worn); the item's design is not stored yet ([`../items/instances.md`](../items/instances.md), open question 1) |
| can rename | `0` | owner, 2026-12-04: no character renaming for now; `Char_REN` is not handled, so it is never offered |

A storage failure while reading the list closes the connection (ours: nothing better to answer).

**Deadline.** The session is claimed before the first list is read, so no storage call of the screen may hold it
indefinitely: each one (the first list and the lists after a creation or deletion, the creation's insert, the deletion's
account lookup, password check and update, the selection's lookup) waits at most the idle timeout (`timeouts.idle`, 60 s)
from its start, while the connection is still read. A client that leaves meanwhile, the shutdown, or the deadline ends the
connection at once, dropping the call, and the session ends with it: the account signs in again at once instead of
getting `failc 4`. What the client sends while it waits is kept and handled afterwards, in order. A creation or deletion
whose call was dropped may still have been applied by the database; the next list shows it. *Ours: the reference server
has no such bound* ([`sessions.md`](../connection/sessions.md) §4; tests: `testkit` `failures::a_stalled_screen_query_*`).
The creation's insert is the exception to the dropping: it runs in a task of its own to its end (committed or rolled
back), holding the world's hold on the starting items until then, and only its answer is dropped (PR #12, Q2:
[`../content/reload.md`](../content/reload.md) §2, "Removed items"; tests: `testkit`
`failures::the_hold_on_the_starting_items_outlasts_a_client_that_leaves_mid_store`).

## 2. Creating an adventurer: `Char_NEW <name> <slot> <gender> <hair style> <hair colour>`

In this order (reference server: create handler):

| # | Check | Answer |
|---|---|---|
| 1 | The slot is free | nothing |
| 2 | The slot exists (`0..=3`) | nothing |
| 3 | The name has 3 to 14 characters; trial game masters and above may use any length | `info` invalid name |
| 4 | Hair colour `0..=9` and hair style A (`0`) or B (`1`) | nothing |
| 5 | The name matches `^[a-zA-Z0-9_\-\*]*$` (and, for game masters, at most 30 characters: the column) | `info` invalid name |
| 6 | The account's creation cooldown is over | `info` cooldown, with the minutes left rounded up |
| 7 | The lower-cased name contains no forbidden word (accounts up to trial game master) | `info` forbidden name, with the word |
| 8 | No live character of any account has the name, without case; stored atomically (one of two creations of one name at the same moment wins) | `info` name taken |

Then the account's cooldown starts (§3.1), the character is stored with the adventurer's starting values
([`data.md`](data.md), "Starting values"), and the list is sent again. If storing fails for another reason the answer is
the name-taken dialog (reference server: create handler), and if another creation took the slot in the meantime,
nothing.

## 3. Creating a martial artist: `Char_NEW_JOB <name> <slot> <gender> <hair style> <hair colour> <button>`

In this order (reference server: create-martial-artist handler):

| # | Check | Answer |
|---|---|---|
| 1 | The slot is free | nothing |
| 2 | The account has at least one character | nothing |
| 3 | It has no martial artist yet | nothing |
| 4 | One of its characters has level 80 or more | nothing |
| 5 | The slot exists | nothing |
| 6 | The creation cooldown is over | `info` cooldown |
| 7 | Name length (as §2) | `info` invalid name |
| 8 | Hair colour and style (as §2) | nothing |
| 9 | Name pattern (as §2) | `info` invalid name |
| 10 | No forbidden word | `info` forbidden name |
| 11 | Name not taken | `info` name taken |

Then the cooldown starts (§3.1), it is stored with the martial artist's starting values (level 81, job level 55:
[`data.md`](data.md)), and the list is sent again. `<button>` is the index (1 to 4) of the class button the player pressed
([`packets.md`](../connection/packets.md), `Char_NEW_JOB`); every index creates a martial artist (open question 8).

### 3.1 Cooldown, names and texts

| Rule | Value | Source |
|---|---|---|
| Cooldown between two creations of one account | 20 minutes (`characters.creation_cooldown_seconds`), kept in memory | reference server: both create handlers (a lock in its shared cache) |
| Forbidden words | `characters.forbidden_names` (empty by default), matched as substrings of the lower-cased name | reference server: create handlers (a list from its configuration) |
| The cooldown starts before the insert and is dropped only when the insert certainly stored nothing (name or slot taken); it stays when the insert succeeded, failed otherwise, or its answer was lost (the client left, the deadline passed), since the character may have been stored | *ours*: the reference server starts it after a successful insert and has no deadline on the insert; tests: `testkit` `failures::a_creation_stored_without_a_reply_still_starts_the_cooldown` |
| Texts | `lobby::Texts`, English defaults | reference server: translation keys per client language (`CHARACTER_CREATION_INFO_*`, `ACCOUNT_INFO_BAD_ID`, `CHARACTER_DELETION_INFO_*`) |

## 4. Deleting: `Char_DEL <slot> <password>`

In this order (reference server: delete handler):

| # | Check | Answer |
|---|---|---|
| 1 | The address may try one more password | close (ours: rate limit, [`sessions.md`](../connection/sessions.md) §6) |
| 2 | The password is the account's (argon2id over its SHA-512) | `info` wrong password |
| 3 | A live character is in the slot (a slot above 3 has none) | `info` no character |
| 4 | The world holds no unsettled save of it (`WorldGate::is_unsettled`: held in the world, a save waiting or being written, a joint save or a save with realm rows not stored) | `info` deletion failed (ours: review R1-16; a deletion never races a save that would then fail forever) |
| 5 | It heads no family (`WorldGate::is_family_head`, asked of the realm) | `info` the head of a family cannot be deleted (ours: R1-2; the family would be left without a head) |
| 6 | It has no bazaar listing, for sale or waiting to be claimed, nor one being listed (`WorldGate::has_bazaar_listings`, asked of the realm, which holds every listing) | `info` a character with listings cannot be deleted (ours: review R1-5; [`../bazaar/bazaar.md`](../bazaar/bazaar.md) §3) |
| 7 | Deleting succeeds | `info` deletion failed |

Then the character is soft-deleted (its slot and name free at once: [`data.md`](data.md)) and the list is sent again;
the realm is told, so it leaves its family. The reference server removes the character's family membership and bazaar
items itself; ours refuses while it heads a family or has listings instead, so no listing stays buyable for a deleted
seller and no sale's gold is stranded.

## 5. Selecting: `select <slot>`

| # | Check | Answer | Source |
|---|---|---|---|
| 1 | No character was selected yet on this connection | close | reference server: select handler (the session must still be on the character screen) |
| 2 | No maintenance, or trial game master and above | close | reference server: select handler |
| 2a | No ban in force on the account (a failed lookup closes too) | close | ours (council R1-1): a ban written while the account sits on the screen keeps it out of the world; the ban also ends the connection ([`../connection/sessions.md`](../connection/sessions.md) §7a) |
| 3 | A live character is in the slot | close | reference server: select handler |

Then the server answers `OK` and waits for `game_start`. After `OK`, creation, deletion and other screen packets are
ignored (ours: the reference server's session has left the screen state).

## 6. `game_start`: the hand-over

`game_start` after `OK` moves the session to `InWorld` (refused, closing the connection, when a ban ended the session
meanwhile: [`../connection/sessions.md`](../connection/sessions.md) §7a) and hands the character to the world: a
`lobby::WorldEntry` (account, role, character as stored at selection, channel, region, the client's output queue)
through the server's `WorldGate` (reference server: `game_start` raises its character-load event; ours: a typed
message, plan §3). `game_start` before `OK` is ignored.

- If the world refuses the entry, the connection is closed and the session ends.
- After the hand-over, the client's packets are for the world; until Phase 2 they are read (keep-alives keep the
  connection open) and dropped. The stub world in `server` logs the entry and sends nothing.
- When the connection ends, the world gets a `WorldExit` and the session ends.

## 7. Open questions

1. **Gender 2.** The reference server's gender type has a third value used by items; the creation screen offers two.
   `Char_NEW` with gender `2` does not decode and is ignored (packets open question 1). Confirm with the real client.
2. **Hair colour.** The reference server allows colours `0..=9` at creation; the client's creation screen may offer
   fewer or more. Check against the pinned build's screen.
3. *Settled:* **Starting position.** The reference server adds a random offset around the start point; it needs map
   data (walkable cells). The world places a character it never saved around the start point of the content
   ([`../world/entry.md`](../world/entry.md) §1); the position stored at creation is not used.
4. **Starting equipment and skills.** The reference server gives items and skills on creation; items and skills are
   not stored before Phase 2, and which ones are content data.
5. **Texts and forbidden words as content.** Both are content data (per language for texts); defaults are in code and
   the configuration until the content pipeline exists.
6. **Cooldown persistence.** The cooldown is in memory: a restart clears it. The reference server keeps it in a cache
   that survives its channel restarts. Store it if it matters.
7. **"Character online" check.** The reference server closes the connection when a character of the account is
   already in the world on another channel. One session per account makes that impossible here; revisit if sessions
   ever span processes.
8. *Later (owner, 2026-12-04: creating the other classes is a task for much later; [`../../later.md`](../../later.md)):*
   **Class buttons.** `Char_NEW_JOB` carries the index of one of four class buttons; which class each stands for is
   unknown (packets open question 9). Every index creates a martial artist until a source settles it.
