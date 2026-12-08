# Characters and accounts: stored data

What `persistence` stores for accounts and characters (Phase 1; items from task 4.4), the rules that belong to the data, and what the
flows ([`selection.md`](selection.md), [`../connection/login.md`](../connection/login.md)) check on top. Code: `crates/persistence`; schema: `crates/persistence/migrations/`.

**Sources.** *ref* = the reference server (`AGENTS.md` §1.1), named by the part of it in prose; *ours* = a choice of
this design where the reference server's behaviour does not reach the wire; *game* = the game itself.

## Account

| Field | Type | Rule | Source |
|---|---|---|---|
| `id` | `AccountId` (`bigint` identity, ≥ 1) | assigned by the database | ours |
| `login` | `LoginName` | 1 to 32 printable ASCII characters (`!`..`~`), no spaces, no `^` | ours (the login packet separates fields by spaces; the channel handshake also by `^`, [sessions](../connection/sessions.md) §3); owner, 2026-12-04: kept, with uniqueness without case (below) |
| `credential` | `PasswordHash` | argon2id PHC string, see "Credential" | ours |
| `role` | `Role` | player, moderator, trial game master, game master, administrator; ordered | ours, mapped from ref below |
| `status` | `AccountStatus` | active, unconfirmed, closed | ref: account authority |

- **Login lookup is exact:** `Alice` does not log in as `alice`. *ref: account lookup by name (`Name == name`).*
- **Login names are unique without case** (`Alice` cannot be created next to `alice`). *ours: the reference server
  has no unique index; a case-only twin would be a confusable account.* Case folds **ASCII only**, the same on both
  backends whatever the database's locale (the indexes fold `lower(... COLLATE "C")`; under a Turkish collation a
  plain `lower('I')` is a dotless `ı`). The lookup reads the unique index and then compares the exact spelling.
- **Roles.** The reference server has one signed authority number mixing rights, donations and states. Mapping:
  `Closed (-3)` and `Unconfirmed (-1)` → `status`; `Banned (-2)` → a permanent ban; `User (0)` to `BetaGameTester (30)`
  → `Player` (VIP and donator tiers have no rights in these flows) except `Moderator (25)` → `Moderator`;
  `ControlledGameMaster (39)` → `TrialGameMaster`; `GameMaster (40)` and `SuperGameMaster (500)` → `GameMaster`;
  `CommunityManager (900)` and above → `Administrator`. Stored codes 0, 10, 20, 30, 40 leave room between them.
- **Status at login** (the login flow): `unconfirmed` and `closed` refuse with "can't connect". *ref: login handler.*

### Credential

What the client sends for a password, by packet (*ref: login handler, pipe login handler, channel entry handler,
character deletion handler*):

| Where | The client sends | The reference server compares it with the stored SHA-512 hex |
|---|---|---|
| Login, `NoS0575` field 2 | SHA-512 of the password, as 128 hex digits | without case |
| Channel handshake (entry point) | the password in clear text | after SHA-512 → lower-case hex, exact; the text `thisisgfmode` skips the check (launcher login) |
| Character deletion, `Char_DEL` field 1 | the password in clear text | after SHA-512 → lower-case hex, exact |
| Pipe login, `NoS0577` | a one-time token from the launcher, no password | — |

- Every form reduces to the **64-byte SHA-512 digest** of the password's UTF-8 bytes (`ClientPasswordDigest`:
  `from_hex` accepts either case, `from_password` hashes clear text). *ref: string extension `ToSha512` (UTF-8,
  lower-case hex).*
- **Stored: argon2id over the digest**, PHC string with its own salt and parameters (19 MiB, 2 passes, 1 lane), never
  the digest itself. *ours (decision 0003): the reference server stores the bare SHA-512 hex, which the login packet
  accepts as is.*
- Verification runs on tokio's blocking pool, at most 2 at a time; an unknown login name costs the same work
  (`verify_unknown`). *ours.*

### Ban

| Field | Rule | Source |
|---|---|---|
| `reason`, `issued_by` | free text, as written by staff | ref: account ban (reason, judge name) |
| `starts_at` | the ban is not in force before it | ours (see below) |
| `ends_at` | exclusive; none = permanent | ref: `End == null \|\| End > now` |
| `lifted_at`, `lift_reason` | lifting keeps the row as history | ref: unlock reason |

- **In force at `now`:** not lifted, `starts_at ≤ now`, and no end or `now < ends_at`. *ref: ban lookup.* The
  reference server ignores the start (its bans always start when issued); ours allows scheduling one.
- **Reported ban:** of several in force, the one that ends last, permanent first. *ours: the login refusal is the same
  ("banned") whichever it is.*
- **Lifting** lifts every ban not yet ended (in force or scheduled). *ours.*
- **Times** are whole microseconds since the Unix epoch (`persistence::Timestamp`), kept exactly by both backends over
  the whole range, also past 2^53 µs (the year 2255) where a `double` loses microseconds: PostgreSQL gets
  them as an interval of microseconds and gives them back as the `numeric` epoch of the interval since the epoch.
  The range is one both backends accept: from `Timestamp::MIN`, −210,866,803,200,000,000 µs (4714-11-24 BC 00:00
  UTC, PostgreSQL's earliest `timestamptz`, whatever the session's time zone), to `Timestamp::MAX`, `i64::MAX` µs;
  every constructor saturates at those ends, so no backend is ever given a time the other refuses.
  *ours; tests: `timestamps_beyond_double_precision_are_exact`, `the_earliest_timestamps_are_stored_by_both_backends`.*
- At login, a ban in force refuses with "banned"; the channel entry closes the connection. *ref: login handler,
  channel entry handler.*
- **History** (`AccountRepository::bans`, the game masters' `account.bans`, decision D176): every ban of the account,
  lifted ones with when and why, newest first by `starts_at`, then the later added; at most `BAN_HISTORY` (20).
  *ref: `penaltyinfo` lists an account's penalties; here: the number, a chat answer's 20 lines.*
- **The account of a character** (`AccountRepository::account_of_character`, for `account.ban`, `unban`, `bans`,
  `role`): the live character with that name without case (as `character_by_name`), its account and the account's
  role now; a deleted character names nothing. *Here: a game master names the player, not the account; the role
  lets the command refuse an account of the caller's role or higher in one query.*
- **Role** (`AccountRepository::set_role`, `account.role`): written at once, read at the account's next login (the
  session keeps the role it signed in with). An account that does not exist: `UnknownAccount`. *ref: `setrank`; D176.*
  No migration: `accounts.role` and the ban columns exist since migration 0001. *Tests: the repository suite,
  `the_ban_history_is_newest_first_with_its_lifts`, `a_role_is_set_on_an_existing_account`,
  `a_character_names_its_account`, both backends.*

## Character

Core columns, for what is queried or shown on the character list (plan §9):

| Field | Type, column | Rule | Source |
|---|---|---|---|
| `id` | `CharacterId`, `bigint` identity | never reused | ours |
| `account` | `AccountId` | must exist | ref |
| `slot` | `CharacterSlot`, 0 to 3 | one live character per slot | ref: creation refuses a slot above 3 |
| `name` | `CharacterName` | see "Name rules" | ref |
| `class` | adventurer 0, swordsman 1, archer 2, mage 3, martial artist 4 | game codes | ref, game |
| `gender` | male 0, female 1 | game codes | ref, game |
| `hair_style`, `hair_color` | any 0 to 255 stored | the creation flow allows less | ref |
| `level`, `job_level`, `hero_level` | 0 to 255 | | ref |
| `level_xp`, `job_level_xp`, `hero_xp`, `gold` | 0 to `i64::MAX` | larger values are refused (`Unstorable`). Gold changes in play only through the gold path, at most `[economy] max_gold`, each change logged in `gold_events` (migration 0006, [`../economy/audit.md`](../economy/audit.md)) | ours; plan phase 7, D140 |
| `hp`, `mp` | 0 to `u32::MAX` | | ref |
| `reputation` | signed | | ref |
| `position` | `MapId` and x, y, 0 to 65535 | | ref |
| `save_version` | 0 for a new character | raised by every save; an older save is refused | plan §9 |

**`extra`** (`jsonb`, `extra_version` = 4): dignity (a finite float: NaN and the infinities have no JSON form and are
refused as `Unstorable` by both backends), specialist points and additional points, miniland
points, most pets and partners, the options quick get-up, "UI blocked", pet and partner auto-revive, hide hat,
(version 2, task 4.4) the two **tattoos** (each null or a tattoo skill and its level, 0 to 9; *plan phase 4, D67*),
and (version 3, task 5.6) the **learned skills** (`skills`: skill numbers), the **quick bar** (`quick_bar`: the slots
that hold something, each `bar` 0–1, `slot` 0–29, `kind` 0 item or 1 skill, `group` the pocket or skill tab, `value`
the slot, cast ID or emote number: [`../combat/skills.md`](../combat/skills.md) §2) and the **saved buffs** (`buffs`:
each `card`, the `level` it was applied at and `remaining_ms`, the time it has left; the running cards marked `saved`,
kept by the buffs system: [`../combat/buffs.md`](../combat/buffs.md) §5; *plan phase 5, D89, D97*), and (version
4, task 6.2) `sp_refilled_day` (the day the daily points were last refilled, 0 never) and each quick bar slot's
`morph` (the specialist form whose bar it is, left out for 0: the bar without a card); the point pools are now kept
by the world and written by every save ([`../specialists/points.md`](../specialists/points.md); *plan phase 6, D109*).
Version 3 still reads (refilled never, every slot of form 0). The most pets and partners become the world's
`Progress::mate_limits` (task 6.4); the companions themselves are rows of `mates` (migration 0005,
[`../companions/entities.md`](../companions/entities.md) §2), read with the character and written by its save.
Every change of these fields raises the version; a row with a newer version than the server knows is refused
(`Corrupt`), never read without its new fields; an older version reads with the new fields at their defaults (a
version-1 row has no tattoos, a version-2 row no skills, quick bar or buffs). *ours.*

**HP and MP** are saved from Phase 5 (`hp`, `mp`): the world's current values, cut to the sheet's maxima
(`stats/api.md` §2), written by every save (`world/saves.md`). *Plan phase 5, "Persistence"; `stats/api.md` question
1.*

**Items** (task 4.4): a character's item instances are rows of `items`, their history rows of `item_events`
(migration 0004); the rules are [`../items/instances.md`](../items/instances.md). `character_in_slot` reads every item
of the character, `list_characters` only the worn ones (the `clist` line shows them, §4 of
[`selection.md`](selection.md)).

### Name rules

Storage (enforced by `CharacterName` and the schema), for every account:

- 1 to 30 characters from `A`-`Z`, `a`-`z`, `0`-`9`, `_`, `-`, `*`. *ref: creation handler pattern
  `^[a-zA-Z0-9_\-\*]*$`; its name column holds 30.*
- **Unique among live characters, without case**, across all accounts; a deleted character's name is free again at
  once. *ref: name lookup with `ILIKE` on characters not deleted.* The reference server does not escape `_` and `%`
  in that lookup, so `a_b` there also collides with `axb`; ours compares the names themselves, folding ASCII case
  only (as for login names).

The creation flow ([`selection.md`](selection.md) §2) checks, in this order (*ref: character creation handler*):

1. The slot is free, else nothing is answered. A slot above 3: nothing is answered.
2. Length 3 to 14 unless the account is a trial game master or above, else "invalid name"
   (`CHARACTER_CREATION_INFO_INVALID_CHARNAME`).
3. Hair colour 0 to 9 and hair style 0 or 1 (A, B), else nothing is answered.
4. The pattern above, else "invalid name".
5. The account created a character less than 20 minutes ago: "wait N minutes" (`..._CREATE_COOLDOWN_MINUTE(S)`,
   N rounded up).
6. For accounts up to trial game master: the lower-cased name contains a forbidden word (content data), else
   "banned name: <word>" (`..._BANNED_CHARNAME`).
7. The name is taken: "already taken" (`..._ALREADY_TAKEN`); the same answer when the insert fails.

`create_character` reports `SlotTaken` before `NameTaken` when both apply, and is atomic: of two concurrent calls
for one slot or one name, exactly one succeeds (partial unique indexes).

Martial artist (`Char_NEW_JOB`, the fields of `Char_NEW` and a button index): right after the free slot, the account must have no
martial artist yet and a character of level 80 or more (else nothing is answered); the cooldown (5) then comes right
after the slot range, before the length (2). *ref: martial artist creation handler.*

### Starting values

Content data (plan §7): `StartingValues` in code for now, with these defaults, loaded from the content repository
later (open question 1).

| Value | Adventurer | Martial artist | Source |
|---|---|---|---|
| class | adventurer | martial artist | ref |
| level, job level, hero level | 1, 1, 0 | 81, 55, 0 | ref: base character; martial artist handler; owner, 2026-12-04: the official values (adventurer level 1 and job level 1, martial artist level 81) |
| hp, mp | 221, 221 | 9801, 3306 | ref |
| gold, reputation | 0, 0 | 0, 60,000 | ref; owner, 2026-12-04: official (an adventurer starts at reputation 0, a martial artist at 60,000; the reference server's raise of a new adventurer to level 55, job level 20 and reputation 60,000 is its own, not the game's) |
| position | map 1, (78, 109) | same | ref: base character |
| dignity, miniland points | 100, 2000 | same | ref: creation handler |
| specialist points, additional | 10,000, 0 | same | ref: base character |
| most pets, partners | 10, 3 | same | ref: base character |
| options | quick get-up, "UI blocked", pet and partner auto-revive on; hide hat off | same | ref: creation handler |

- The reference server moves a new character to its NosVille respawn point with a random offset within the
  respawn's radius (the base position when that cell is blocked). Not done yet: it needs map data, so a new
  character starts at the base position ([`selection.md`](selection.md), open question 3).
- **Starting items** (D77) are the content's (`world.toml` `[[start.items]]`, per class; task 4.7), stored as item
  rows at creation, in the creation's transaction, each with a `created` event (`source` `start`). The lobby asks the
  world for them (`WorldGate::starting_items`); `StartingValues` holds none. *ref: base inventory content; martial
  artist creation handler, for the values the content repository holds.* Their numbers come from the `item_ids`
  sequence. A creation refused for any reason stores no item. Starting items that cannot be placed (the content's
  checks refuse such a version, so a bug) refuse the creation with the taken-name dialog and an error in the log,
  never make a character without its items (council P4B, Y10). Details: [`../items/instances.md`](../items/instances.md)
  §7.
- Starting skills (200, 201, 209 for an adventurer) and quick-list entries are not stored yet: they arrive with the
  skill system and its child table. *ref: base skill and quick list content.*

### Deletion

- **Soft**, as the reference server does (its data layer turns a delete into `DeletedAt = now`): the row stays for
  audits and the event log; every query skips it; slot and name are free at once. *ref: character data access,
  save override.*
- The flow ([`selection.md`](selection.md) §4) deletes only during character selection, after checking the account password sent with
  `Char_DEL` (clear text, see "Credential"): a wrong password answers "bad ID" (`ACCOUNT_INFO_BAD_ID`); an empty slot
  answers "unable to retrieve the character". Before deleting, the reference server removes the character's bazaar
  items and family membership (later phases). *ref: character deletion handler.*

### Saving

`CharacterRepository::save_character(snapshot, version)` is the one write of a character in play (Phase 2: the world's
write-behind saves, `docs/spec/world/saves.md`).

| Rule | Source |
|---|---|
| A snapshot (`CharacterSnapshot`) is the character's ID and every core column that changes in play (levels and their experience, HP, MP, gold, reputation, position) plus `extra`; ID, account, slot and name are not written. The class, gender, hair style and hair colour are written when the snapshot carries them (`CharacterSnapshot::looks`, `SavedLooks`; `None` leaves them): the world's saves always do, since a game master may change them (`player.class`, which resets an adventurer's hair style; `player.gender`, `player.hair_style`, `player.hair_color`). Later phases add their columns to the snapshot | plan §9; ours (renames come with their system); `player.class` (owner's play test, 2026-12-06); the gender and hair colour: `docs/plan/commands.md` "Saved changes" (task C.4) |
| Task 4.4: the snapshot also holds the character's item rows (`items`: every row, or none to leave the rows alone) and item events (`events`, each with its key). The save replaces the rows (deletes those not in the snapshot, upserts the rest) and appends the events, each key once, **in the same transaction as the core columns, after the version check**: a stale save or a save of a deleted character returns before any item write and rolls back, so it writes no row and no event. Items another character owns, or values that do not fit, refuse the whole save (`Unstorable`) | plan phase 4, D67; [`../items/instances.md`](../items/instances.md) §6 |
| The save is written only when `version` is above the stored `save_version`, which then becomes `version`, in one atomic step; versions may skip numbers | plan §9 ("a save version stops a late periodic save from overwriting a newer transactional one") |
| A save whose version is the stored one or lower writes nothing and answers `Stale` (the newer save is already stored, so the caller treats its save as done); a new character's version 0 is never above | plan §9 |
| Of saves of one character landing at the same time, the one with the highest version stays, in any order (PostgreSQL locks the row, `FOR UPDATE`, and reads its version from the newest row once a concurrent save commits) | plan §9; tests: `repositories::*::of_concurrent_saves_the_highest_version_stays` |
| A save of a character that does not exist or is deleted answers `UnknownCharacter` and writes nothing; existence, deletion and version are read from the one locked row the save decides on, so a save racing a soft delete answers `UnknownCharacter`, never `Stale` | ours: a deleted character's row is kept for audits and must not change; tests: `postgres::a_save_racing_a_soft_delete_reports_the_character_gone` |
| Values that do not fit their columns (as for a creation) and a version above `i64::MAX` answer `Unstorable`, naming the column | ours |

The reference server saves the whole character through its database service on logout, map change and a periodic
timer, without a version (*ref: save on disconnect*); the version is ours, from plan §9.

### Replacing an account's slots (fixtures)

`CharacterRepository::replace_characters(account, characters, save_version, now)` is the write of `fixture.apply`
(`docs/spec/toolkit/commands.md` §10): the account (an existing one, or a new one created in the same step), the soft
deletion of the live character of each listed slot, and the new characters, each stored with `save_version`.

| Rule | Source |
|---|---|
| All of it is written or nothing is: one transaction on PostgreSQL, one step under the lock in the memory store | ours: council G1, a fixture that fails half way left an account without its characters or an emptied slot |
| The new characters' items (a fixture lists them, `commands.md` §10) are stored in the same transaction, each with a `created` event (`source` `fixture`) | plan phase 4 ("Fixtures") |
| Refused, writing nothing: a new account's login taken (`LoginTaken`); two characters for one slot (`SlotTwice`); a name kept by a live character outside the replaced slots, of any account, or given twice, without case (`NameTaken`); an existing account that is not (`UnknownAccount`); a value that does not fit (`Unstorable`) | ours; the names' rule is `create_character`'s |
| The replaced slots' names are free for the replacements (the deletion comes first) | ours: a fixture applied twice keeps its names |

Tests: `repositories::*::a_replacement_*`, `a_refused_replacement_changes_nothing`, on both backends.

### Counting characters on maps

`CharacterRepository::count_on_maps(maps)` answers how many live characters are saved on each listed map, ascending
by map, only maps with at least one character (a map listed twice counts once; deleted characters do not count; an
empty list reads nothing). A content reload's dry run asks it for the maps the change removes: those characters enter
at the safe place next time (`docs/plan/phase-3.md`, "Removed definitions"). PostgreSQL scans the live characters
(no index on the map: the question is asked by an operator, rarely). *Here.* The shared suite holds both backends to
it.

## Open questions

1. **Where starting values live.** Defaults are in code (`StartingValues`) until the content pipeline exists; they
   should become a content kind, with the starting skills and quick list. The starting items are content since task
   4.7 (`world.toml` `start.items`, D77).
2. **"UI blocked" option.** The reference server sets it on every new character and flips it from the option packet
   inverted; what it does in the client is unknown.
3. **Hair style and colour of an existing character** are stored as any code 0 to 255; which codes the game knows is
   for the appearance systems to settle.
4. **Pipe login tokens** (`NoS0577`): *settled.* They are a table (`launcher_tokens`, migration 0003) holding
   only the SHA-256 of each code; issuing and redeeming are described in
   [`../connection/login.md`](../connection/login.md) §3.1.
