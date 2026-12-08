# Friends and the blacklist

Task 8.3 (`docs/plan/phase-8.md`, D162): the realm holds every relation and decides; the shard keeps what is local.
Code: `crates/realm/src/friends.rs` (the relations and the decisions), `crates/systems/friends` (the packets, the
invitation, the blacklist cache), `crates/packets/src/friends.rs`, `crates/persistence` (`named_relations`, the
relations written in one transaction), `crates/runtime/src/realm_host.rs` (the load through the write-behind).
Scenarios: `scenarios/friends/`.

Sources: **reference** (the reference servers, cross-checked), **plan**, **ours**.

## 1. Packets

| Dir | Line | Source |
|---|---|---|
| C→S | `fins <1 invite \| 2 accept \| 0 refuse> <id>`, `fdel <id>`, `blins <id>`, `bldel <id>`, `btk <id> <text>` | reference |
| S→C | `finit[ <id>\|<0 friend, 2 hidden spouse, 5 spouse>\|<online>\|<name>]…`, `blinit[ <id>\|<name>]…`, `finfo <id>.<online>.<name>`, `talk <sender> <text>`, `dlg #fins^2^<id> #fins^0^<id> Do you want to become friends with <name>?`, `info <text>` | reference |

Stored codes (`character_relations.relation_type`, migration 0007): `-1` blacklisted, `1` friend, `2` hidden spouse, `5`
spouse; `finit` writes a friend as `0` (the client's code).

## 2. Loading and the lists

| Rule | Source |
|---|---|
| A character's relations are read at its first entry since the realm started (`RealmOutbound::Load` → the realm's write-behind worker, **after every write queued before it** → `RealmInbound::Loaded`), with each related character's name **as stored now** (a join on `characters`; deleted characters left out: never a stale copy). From then on the realm's copy is the truth and every change is written behind it | plan D162; reference (a copied name went stale after a rename: a defect) |
| While a load is in flight the character's relations are **loading**: a change made to them meanwhile (a friend deleting it, a friendship made final) is applied and kept, and **replayed on the rows read** when `Loaded` comes (the read may predate the change's write), so it is never undone. A takeover while loading asks nothing more | ours (review R1-3) |
| Until its load arrives, what its blacklist filters **fails closed**: a whisper to it is refused as offline (`User is not connected.`; a game master's passes), a speaker or item speaker skips it, a friend invitation to or from it is dropped | ours (review R1-17); plan D162 |
| At **every** entry, `finit` and `blinit` are sent, **empty too**; the player's blacklist goes into its shard's social cache (what the other systems check without asking) | plan D162; reference (nothing sent without relations: a defect) |
| A friend's first entry (not a takeover) and its leaving: `finfo <id>.<1\|0>.<name>` and `<name> has logged in.` / `has logged out.` (yellow chat) to its online friends **on every channel** | reference (consumers on every channel) |

## 3. Invitations

| Rule | Source |
|---|---|
| `fins 1 <id>`: to oneself dropped; the realm checks, in order: the inviter's list full (`max_friends` 50) → `Your friend list is full!`; the inviter blacklists the other → `This player is on your blacklist.`; already friends → `Player <name> is already your friend!`; the other blocks friend requests (`gop 2`) → `The player is blocking friend requests.`; the other's list full → the full-list text; the other blacklists the inviter → `You have been blocked.` The other must be online (any channel) | reference (these checks, this order; the references required the same channel) |
| Passed: the invited player's shard keeps the invitation (`World`'s invitations, until `social.toml` `[group] invite_timeout_ms`, 60 s) and asks with `dlg`; one already pending is not asked again | reference; plan D161/D162 (an expiry, the references had none) |
| The realm keeps each invitation it let through until it is answered or **either side leaves the world** (`Left`): an acceptance needs it still kept and the inviter online, so accepting after the inviter logged out (even if it came back) makes no friendship | ours (review R1-8) |
| `fins 2 <id>` / `fins 0 <id>`: only with the invitation pending (taken); a refusal tells the inviter `Friend request refused.` and is never stopped by a full list; an acceptance runs the checks again (the answerer's side) but the inviter's own friend request block (`gop 2` blocks requests it receives, not the answers to its own), then **both rows in one write** (`RealmWrite::Relations`, one transaction), `Friend request accepted!` and fresh `finit` to both | reference (a refusal with a full list was dropped; the two rows were written apart: defects), plan D162 |

## 4. Deleting a friend

`fdel <id>`: only a friend (a spouse is not deleted here: the seam; anything else is no friend, dropped); both rows
deleted in one write, the friend offline too; `Friend deleted!` and `finit` to the player, `finit` to the friend if
online. *Reference; plan D162.*

## 5. The blacklist

| Rule | Source |
|---|---|
| `blins <id>`: oneself dropped; **online, on another channel or offline**, as long as the realm knows the character's name (it was online since the realm started, or is in a loaded relation); a friend or spouse, or a member of the same family, is not blacklisted (dropped); full (`max_blacklist` 50) → `Your blacklist is full!`; else one row, `blinit`, `Player <name> added to blacklist!` | reference (online on the same channel only, no limit: defects), plan D162 |
| `bldel <id>`: only when blacklisted; the row deleted, `blinit`, `Removed the player from blacklist!` | reference |
| Where it blocks (task 8.3): whispers, speakers, friend invitations both ways. Group invitations, families, trade and notes read the same cache in their tasks | reference; plan D162, owner question 7 |

## 5a. A player's commands

`friend.add <name>` (`$fl`) and `friend.block <name>` (`$bl`), a player's: the character of that name on the caller's
channel (never another channel, also one on the same shard: council R1-8), then the same path as `fins 1` (§3) or `blins` (§5); nobody of that name: `msg 0 User not found!`. In game
only (an operator's call finds no player). The chat answer has no text: the friend system's own lines answer.
*Reference server: `fl` and `bl` (a player's; the session of that name on the channel, else "User not found"; then
the relation event the packet raises).*

## 6. Friend chat (`btk`)

`btk <id> <text>`: to oneself or empty dropped; cut to 60 and trimmed; the mute (`docs/spec/chat/chat.md` §1); not a
friend or spouse → `msg 0 You are not friends!`; offline → `msg 0 User is not connected.` (never kept for later);
else `talk <sender> <text>` to the friend on any channel; no echo. *Reference; plan D160, D162.*

## 7. Open questions

1. **F1**: the official list sizes (50 and 50 assumed).
2. A character never online since the realm started cannot be blacklisted by ID (no name to show): the client offers
   the blacklist on characters it saw, which the realm has seen too.
3. **Write-behind failures**: a relation write retried five times and then dropped is logged; the realm's copy keeps
   it until a restart.
4. **Cross-channel invitations** are allowed (the references were channel-local); the play test should confirm the
   client shows the `dlg` from another channel's inviter.
