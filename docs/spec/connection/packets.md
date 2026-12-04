# Connection packets (Phase 1)

Every packet of sign-in, the channel handshake and the character screen. Code: `crates/packets` (one module per
domain); framing, ciphers and the line rules (separators, `-1`, optional and rest fields) are in
[`protocol.md`](protocol.md).

Notation: fields in wire order, separated by one space unless noted. `C→S` client to server, `S→C` server to client.
Types are the Rust field types; `ItemVnum`, `MonsterVnum`, `CharacterSlot`, `ServerId`, `ChannelId` are typed IDs
(`crates/ids`) sent as the integer in parentheses. Sources: **reference server** (file and method in prose),
**client notes** (the reverse engineering notes in the reference server's repository), **game**.

## 1. Login connection (`packets::login`)

### `NoS0575`: password login, C→S (`PasswordLogin`)

Source: reference server, login packet definitions and typed-login handler.

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `session_number` | `i32` | a number the client draws for the login |
| 2 | `name` | `&str` | account name |
| 3 | `password_hash` | `&str` | the password hashed by the client; the reference server compares it with the stored hash, ignoring case |
| 4 | `installation_id` | `&str` | the client's installation ID, or `NONE` |
| 5 | `client_data` | `Option<Rest>` | the rest, kept unparsed: `<random hex> <region> <version> 0 <client hash>`, or `<random hex>` alone (client notes, send templates); the reference server ignores it, and so does ours ([`login.md`](login.md) §4) |

### `NoS0577`: launcher login, C→S (`LauncherLogin`)

Source: reference server, login packet definitions and pipe-login handler; the launcher (it starts the client as
`<client> gf <region>` and hands it a code over its sign-in pipe).

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `token_hex` | `&str` | the launcher's code in hexadecimal: each pair of digits is one byte of an ASCII text |
| 2 | `installation_id` | `Option<&str>` | the client's installation ID |
| 3 | `random_hex` | `Option<&str>` | a random number in hexadecimal |
| 4 | `client_version` | `Option<&str>` | `<region>\v<version>` (a vertical tab, `0x0B`, between the two), or the version alone from older clients |
| 5 | `client_language` | `Option<&str>` | the region number from older clients that send the version alone |
| 6 | `client_hash` | `Option<&str>` | a hash of the client's files |

Every field after the token may be missing; the reference server then uses defaults. `region_and_version()` returns
the region (from field 4, else field 5; `None` when absent or not a region, which the reference server treats as
English) and the version text. Decoding the hex token and checking it: [`login.md`](login.md) §3.

### `NsTeST`: server list, S→C (`ServerList`)

Source: reference server, login handlers (both send it) and channel list builder; golden lines in
`crates/packets/tests/cases/server_lists.rs` come from the reference server's builder.

```
NsTeST  <region> <account> 2 <60 × "-99 0", see below> <session key> <channel> <channel> … -1:-1:-1:10000.10000.1
```

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `blank` | `Blank` | an empty field: the header is followed by two spaces |
| 2 | `region` | `Region` | English (`0`) after `NoS0575`, the client's region after `NoS0577` |
| 3 | `account` | `&str` | account name |
| 4 | `unknown` | `u8` | always `2` (`SERVER_LIST_UNKNOWN`) |
| 5 | `character_counts` | `CharacterCounts` | 60 pairs `-99 0`; after `NoS0575` the last `0` is missing (59 × `0`) |
| 6 | `session_key` | `SessionKey` | the key the client sends first on the channel; `1` to `2147483647` (the client and the reference server read it as a signed 32-bit number; `0` means no key) |
| 7 | `channels` | `ChannelList` | each channel, then the end mark `-1:-1:-1:10000.10000.1` (`CHANNEL_LIST_END`) |

A channel (`ChannelEntry`, elements separated by `:`), then its location (`ChannelLocation`, separated by `.`):

```
<address>:<port>:<load>:<server>.<channel>.<server name>
```

| Field | Type | Meaning |
|---|---|---|
| `address` | `&str` | the channel's IPv4 address |
| `port` | `u16` | the channel's port |
| `load` | `u8` | how full the channel is, `0..=20`: `sessions × 20 / limit`, rounded down; capped at 20 by us (the reference server does not cap: [`login.md`](login.md) §5) |
| `server` | `ServerId` (`u8`) | the server, counted from 1 in list order |
| `channel` | `ChannelId` (`u8`) | the channel of that server |
| `server_name` | `Rest` | the server's name, `^` for every space; the rest of the element, so it may contain `.` |

### `failc`: sign-in refused, S→C (`LoginRefused`)

Source: reference server, login handlers and the refusal enum. The client shows the message and the connection is
closed.

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `reason` | `LoginRefusal` (`u8`) | why |

| Code | `LoginRefusal` | Meaning |
|---|---|---|
| 1 | `OldClient` | the client is too old |
| 2 | `UnhandledError` | an error on the server |
| 3 | `Maintenance` | maintenance; also sent when no channel runs |
| 4 | `AlreadyConnected` | the account is already connected |
| 5 | `WrongCredentials` | wrong account name or password |
| 6 | `CantConnect` | the account cannot connect (not confirmed, closed, or the login failed on the server) |
| 7 | `Banned` | the account is banned |
| 8 | `WrongCountry` | the client's country is not allowed |
| 9 | `WrongCaps` | wrong letter case in the credentials |

## 2. Channel handshake, C→S (`packets::handshake`)

Source: reference server, channel session (first packet, then two lines of which it keeps the first word each).

Header-less lines (`Fields` only, no `Packet`); each line starts with the client's packet number, which the connection
reads first (protocol §3.3). The types are what follows it.

| Line | Type | Fields | Meaning |
|---|---|---|---|
| 1 | `SessionLine` | `key: SessionKey` | the session key from `NsTeST`; sent with the handshake cipher stage |
| 2 | `AccountLine` | `account: &str`, `extra: Option<Rest>` | the account name; the rest is ignored |
| 3 | `PasswordLine` | `password: &str`, `extra: Option<Rest>` | the password in plain text, or `thisisgfmode` (`LAUNCHER_PASSWORD`) from a client the launcher started; the rest is ignored |

### `DAC`: enter after a channel move, C→S (`CrossChannelLogin`)

Added in Phase 2. Sent after the session key line in place of the account and password lines:
`DAC <account> <slot> <region>`. Fields, sources and the client's own sender:
[`../world/packets.md`](../world/packets.md) §5; the flow and its refusals: [`sessions.md`](sessions.md) §3.1.

## 3. Character screen (`packets::character_screen`)

Source: reference server, character screen packets and handlers (entry point, create, create martial artist, delete,
select) and the character list generator.

### `clist_start`, S→C (`CharacterListStart`)

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `unknown` | `i32` | always `0` |

### `clist`, S→C, one per character (`CharacterListEntry`)

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `slot` | `CharacterSlot` (`u8`) | the character's slot |
| 2 | `name` | `&str` | the character's name |
| 3 | `unknown_2` | `i32` | always `0` |
| 4 | `gender` | `Gender` (`u8`) | `0` male, `1` female |
| 5 | `hair_style` | `HairStyle` (`u8`) | see below |
| 6 | `hair_color` | `HairColor` (`u8`) | the hair colour number |
| 7 | `unknown_6` | `i32` | always `0` |
| 8 | `class` | `Class` (`u8`) | `0` adventurer, `1` swordsman, `2` archer, `3` mage, `4` martial artist |
| 9 | `level` | `u8` | level |
| 10 | `hero_level` | `u8` | hero level |
| 11 | `equipment` | `CharacterListEquipment` | 8 elements separated by `.`, see below |
| 12 | `job_level` | `u8` | job level |
| 13 | `act_progress_1` | `i32` | always `1` (act progress, by the reference server's comment) |
| 14 | `act_progress_2` | `i32` | always `1` (same) |
| 15 | `mates` | `CharacterListMates` | 26 slots separated by `.`, see below |
| 16 | `hat_design` | `i16` | the design of a dyeable hat, `0` otherwise |
| 17 | `can_rename` | `bool` | whether the client offers to rename the character |

`equipment`: `hat.armor.weapon.secondary_weapon.mask.fairy.costume_suit.costume_hat`, each a `Nullable<ItemVnum>`
(`u32`, `-1` for an empty slot). The hat and the costume hat are `0` (not `-1`) when the character hides its hat; the
weapon is the weapon skin when one is worn over it.

`mates`: 26 slots joined by `.`; an empty slot is `-1`, a full one is `<skin>.<monster>` (`u16` skin, `0` for none,
then `MonsterVnum` as `u32`), so a full slot takes two elements.

`HairStyle`: `0` A, `1` B, `2` gel, `3` wax, `4` no hair, `10` French braid, `11` choppy bangs, `12` female special,
`13` faux hawk, `14` male special, `15` jelly rolls (reference server, hair style enum).

### `clist_end`, S→C (`CharacterListEnd`)

No fields.

### `Char_NEW`: create a character, C→S (`CreateCharacter`)

Creates an adventurer. The server answers with the whole character list (`clist_start`, `clist`…, `clist_end`) on
success, an `info` dialog for a refused name, and nothing for other refusals.

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `name` | `&str` | the new character's name |
| 2 | `slot` | `CharacterSlot` (`u8`) | the slot to create it in |
| 3 | `gender` | `Gender` | its gender |
| 4 | `hair_style` | `HairStyle` | its hair style |
| 5 | `hair_color` | `HairColor` (`u8`) | its hair colour |

### `Char_NEW_JOB`: create a martial artist, C→S (`CreateMartialArtist`)

The fields of `Char_NEW`, then:

| # | Field | Type | Meaning |
|---|---|---|---|
| 6 | `button` | `u8` | the index of the creation button pressed, 1 to 4 |

The client's creation window has five class buttons and sends the packet for the one selected: button 0 sends
`Char_NEW`, buttons 1 to 4 send `Char_NEW_JOB` with the five fields of `Char_NEW` and the button's index (game: the
client's create handler loops over the five buttons; in the build disassembled for this spec, `Localhost.exe`, it
appends `IntToStr` of the loop index at `0x77BA9D` and sends at `0x77BABE`; the client notes place the same push at
`0x7755BD` in an older build). The client never sends `0` there. The field is decoded and required; which class each
of the four buttons stands for is open (§6 question 9): the server creates a martial artist for any of them, as the
reference server does (it reads only the first five fields).

### `Char_DEL`: delete a character, C→S (`DeleteCharacter`)

The server answers with the character list on success and an `info` dialog otherwise.

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `slot` | `CharacterSlot` (`u8`) | the character's slot |
| 2 | `password` | `&str` | the account's password in plain text |

### `select`: play a character, C→S (`SelectCharacter`)

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `slot` | `CharacterSlot` (`u8`) | the character's slot |

The server answers `OK`, or closes the connection.

### `OK`: character selected, S→C (`CharacterSelected`)

No fields. The client loads and answers `game_start`.

### `game_start`, C→S (`GameStart`)

No fields. The client is ready to enter the world with the selected character (what the server sends then is Phase 2).

## 4. Shared (`packets::ui`)

### `info`: message dialog, S→C (`Info`)

Source: reference server, info packet.

| # | Field | Type | Meaning |
|---|---|---|---|
| 1 | `message` | `Rest` | the text shown, in the client's language; spaces included |

## 5. Not included

Packets of these flows that the reference server handles but Phase 1 does not need; each is a later decision:

- `Char_REN`: rename a character (the `can_rename` flag of `clist` offers it).
- `c_close` and the other packets the client sends on the character screen besides the ones above.

## 6. Open questions

1. **Gender.** The reference server's gender enum has a third value (unisex, `2`) used by items; `Gender` here only
   accepts `0` and `1`, so `Char_NEW` with `2` is a decode error. Can the client send `2`?
2. **Hair colour range.** *Settled:* `HairColor` takes any `u8`; creation allows colours 0 to 9 and styles A and B
   ([`selection.md`](../characters/selection.md) §2, from the reference server's create handlers).
3. **Unknown fields.** `NsTeST`: the blank field, the `2`, and the `-99 0` block (presumably a character count per
   server, `-99` meaning unknown); `clist`: fields 3 and 7, and `clist_start`'s `0`. Meanings unknown; sent as the
   reference server sends them.
4. **`clist_end`.** The client notes show the client reading an integer after `clist_end`; the reference server sends
   none. Kept without fields.
5. **Mate skin `-1`.** A full mate slot whose skin is `-1` would read as an empty slot followed by garbage; the
   reference server writes `0` for no skin, so it never happens. Confirm the client never needs `-1` there.
6. **Account line extras.** What does the client send after the account name on the second handshake line (platform
   or launcher data)? Ignored, as the reference server does.
7. **Channel list.** Addresses are IPv4 text; a server name must not contain `:` or a space (written as `^`). Is there
   a limit on the number of channels or the length of the line?
8. **Launcher token.** *Settled:* `NoS0577`'s token stays hex text in the packet; the login decodes and checks it,
   and reads the optional fields leniently ([`login.md`](login.md) §3 and §3.1).
9. *Later (owner, 2026-12-04; [`../../later.md`](../../later.md)):* **`Char_NEW_JOB` buttons.** The client sends the index (1 to 4) of the class button pressed. Which class does each
   button stand for, and should a button other than the martial artist's create another class or be refused? No
   source settles it; the server creates a martial artist whatever the index.
