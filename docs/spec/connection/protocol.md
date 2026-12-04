# Connection protocol: framing, ciphers, codepages

How bytes on the two connections a client opens become packet lines, and back. Code: `crates/proto`
(`login`, `channel`, `codepage`, `reader`, `writer`, `field`, `packet`). The packets themselves are in
[`packets.md`](packets.md).

Sources are named per rule: **reference server** (the working server the owner provides; file and method in prose),
**client notes** (the client reverse engineering notes kept in the reference server's repository), **game** (what the
real client does on the wire). Test vectors in `crates/proto/tests/cases/vectors.rs` come from the reference server's
own cipher code, run in a throwaway harness outside this repository.

## 1. Two connections

| Connection | Port (reference default) | Lifetime | Cipher | Framing |
|---|---|---|---|---|
| Login | one login port | sign in, get the server list, closed | stateless, per byte, both directions | one line per packet, ending in `\n` |
| Channel | one port per channel | the whole session | client → server: per byte, keyed after the first packet; server → client: none | packed chunks, one packet ends with `0xFF` |

A packet is one **line of codepage text**: a header word, then fields separated by spaces (section 6).

## 2. Login connection

Source: reference server, login decrypter and login encrypter; client notes (login send path).

Every byte, the line end included, is transformed on its own; no state, no key:

| Direction | Encrypt | Decrypt | Packet end on the wire |
|---|---|---|---|
| client → server | `e = (b XOR 0xC3) + 0x0F` (mod 256) | `b = (e − 0x0F) XOR 0xC3` | `0xD8` (`\n` encrypted) |
| server → client | `e = b + 0x0F` (mod 256) | `b = e − 0x0F` | `0x19` (`\n` encrypted) |

Framing: the decoder (`LoginDecoder`) decrypts bytes in place as they arrive, once, and cuts packets at every `\n`;
several packets in one read and one packet over several reads both work. The line end is not part of the packet.
A packet longer than the decoder's limit (8 KiB by default, the size of the client's send buffer) is
`FrameError::TooLong`; the connection should be closed.

The server writes each packet as its text followed by `\n`, all encrypted (`encrypt_server_packet`).

Differences from the reference server, on purpose:

- It decodes a whole TCP read as one packet (it never buffers a packet across reads, and keeps the trailing line
  end in the text). The client sends one small packet per connection, so both behave the same with the real client.
- Its encrypter throws on a text byte `≥ 0xF1` (checked add); ours wraps, which only matters for non-ASCII text the
  reference server could not send at all.

## 3. Channel connection

### 3.1 Packing (both directions)

Source: reference server, channel encrypter (literal chunks of up to 126 bytes, the end byte) and channel decrypter
(nibble table); client notes (chunk sizes, which characters the client packs).

Packet text is laid out as a sequence of **chunks**, then the end byte `0xFF`. A chunk starts with a header byte:

- **bit 7 clear: literal chunk.** `header` bytes follow, each the bitwise complement (`XOR 0xFF`) of one text byte.
- **bit 7 set: nibble chunk.** `header & 0x7F` characters follow, two per byte, high nibble first. Nibble `n` in
  `1..=14` is the character `" -.0123456789\n"[n − 1]`; nibbles `0` and `0xF` stand for nothing (an odd count is
  padded with `0`).

A chunk holds at most 126 (`0x7E`) characters.

- **Server → client:** literal chunks only, 126 text bytes each (the last one shorter), then `0xFF`. An empty packet
  is the single byte `0xFF`.
- **Client → server:** runs of the characters ` `, `-`, `.` and `0`–`9` in nibble chunks, everything else in literal
  chunks, each run cut every 126 characters, then `0xFF`. (`\n` has a nibble but the client never sends it in a
  packet.) `ClientEncoder` packs this way; the server's decoder reads any mix of chunks.

The end byte cannot be confused with a chunk header: a header is the first byte after a chunk, and `0xFF` as a header
would be a nibble chunk of 127 characters, which never occurs. The decoder (`pack::scan`) walks chunk headers to find
the end, so a `0xFF` inside a chunk's body (a literal `0x00`, or the nibble pair `0xF 0xF`) does not end the packet.

### 3.2 Client cipher

Source: reference server, channel decrypter (the four rules and the unauthenticated rule) and channel session (the
first packet carries the key); client notes (the client's send path).

After packing, every byte the client sends is transformed on its own:

| Stage | Encrypt (client) | Decrypt (server) |
|---|---|---|
| Handshake: the first packet, before the key is known | `e = b + 0x0F` | `b = e − 0x0F` |
| Keyed, rule 0 | `e = b + o` | `b = e − o` |
| Keyed, rule 1 | `e = b − o` | `b = e + o` |
| Keyed, rule 2 | `e = (b XOR 0xC3) + o` | `b = (e − o) XOR 0xC3` |
| Keyed, rule 3 | `e = (b XOR 0xC3) − o` | `b = (e + o) XOR 0xC3` |

where `o = (key & 0xFF) + 0x40` (mod 256) and the rule is `(key >> 6) & 3`, for the session key `key` the login server
handed out (`NsTeST`). A key is `1` to `2147483647` (`SessionKey::MAX`): the client and the reference server's channel
session read it as a signed 32-bit number, and `0` means no key; `SessionKey` refuses anything else, on decode too. All arithmetic is mod 256. The end byte `0xFF` is encrypted like every other byte; the
decoder decrypts byte by byte while walking chunk headers, and never past the end of the current packet, so the key can
change between two packets of the same read (the session line and the account line often arrive together).

The server's packets are not encrypted at all, only packed: one encoded server packet can be sent to every client
with the same codepage (`encode_server_packet`), which is what broadcasts need.

A packet longer than the decoder's limit (8 KiB by default) is `FrameError::TooLong`.

Session key: a non-zero `u32` (`SessionKey`); the reference server uses `0` for "no key yet" and hands out keys from a
counter (start 2, step 2). Only its low byte matters to the cipher.

**Known limitation of the client protocol: the password is not protected on the wire.** On a password login the
client sends the account's password in the channel handshake (and again in `Char_DEL`) under this cipher, which is
keyed by the session key the login server sent in clear (`NsTeST`): anyone who reads the traffic can decrypt it. This is
the client's own protocol and cannot be changed on the server. The launcher login (`NoS0577`) sends the placeholder
`thisisgfmode` instead of the password ([`sessions.md`](sessions.md) §3), so it does not expose the password this way.

### 3.3 Packet numbers and keep-alive

Source: client notes (packet counter and the keep-alive timer); reference server, channel session (reads the number
of every packet).

Every packet the client sends on the channel starts with a **packet number**, then a space: `"<number> <text>"`.

- The number is a `u16`. The client draws the first one at random. Before writing a number it turns `65535` into `0`,
  then counts on by one: `…, 65534, 0, 1, …` (`65535` is never sent).
- Every 10 seconds the client sends a keep-alive packet: its number and the text `0` (`"<number> 0"`). The server
  ignores the packet after reading its number.
- The session line (`"<number> <session key>"`) sets the first number the server expects; numbers then go up by one.

The server's packets carry no number.

`ChannelDecoder` returns the text with the number; the connection reads it first (`u16` field) and passes the rest to
the packet decoders. The sequence is not enforced ([`sessions.md`](sessions.md) §4; open question 6, settled).

### 3.4 Handshake

Source: reference server, channel session (the first packet, then it waits for two lines and keeps the first word of
each).

1. `"<n> <session key>"`, handshake stage. The server switches the decoder to the key.
2. `"<n+1> <account name> …"`, keyed.
3. `"<n+2> <password> …"`, keyed; a client started by the launcher sends `thisisgfmode` instead of the password.

Then the character screen packets follow (headers, see [`packets.md`](packets.md)).

## 4. Codepages

Source: reference server, channel encoding table (region → code page); the byte ↔ character tables are those of the
reference server's runtime (the .NET code page provider), dumped in the harness and checked byte for byte.

The client sends and expects text in the single-byte Windows code page of its region. The server works in UTF-8 and
converts at the edge (`Codepage::decode` borrows when the bytes are plain ASCII, which is the common case, and decodes
into a per-connection scratch buffer otherwise).

| Region (number) | Code page |
|---|---|
| English (0), French (2), Spanish (5) | Windows-1252 |
| German (1), Italian (3), Polish (4), Czech (6) | Windows-1250 |
| Russian (7) | Windows-1251 (not in the reference server; see open question 3) |
| Turkish (8) | Windows-1254 |

- Bytes `0x00`–`0x7F` are ASCII in all four. Every byte `0x80`–`0xFF` decodes to a character (the few undefined
  positions decode to the C1 control character of the same number, as in the reference server's runtime), so
  decoding never fails.
- Encoding writes `?` for a character the code page lacks.
- The region comes from the launcher login (`NoS0577`); a password login is English (reference server, login
  handler).

**Why not `encoding_rs`** (plan §10.1 names it): the crate graph policy (`xtask deps-check`) allows `proto` no external
crates; the tables must match the reference server's runtime exactly, including the undefined positions and the
encoder's replacement, which hand-written tables do with certainty; and four tables of 128 characters compile in no
time against a large crate. `encoding_rs` does work without `std`. Decision D15 in `docs/plan/phase-1.md`.

## 5. Buffers and allocation

- Both decoders own one receive buffer (`RecvBuffer`): bytes are read into its spare room (`read_buf` + `filled`, or
  `feed`), decrypted in place, and taken out per packet. The buffer compacts and grows up to the limit; once it has
  grown, nothing is allocated per packet.
- The channel decoder unpacks into a text buffer it keeps; the packet it returns borrows it until the next call.
- Encoders append to a caller's `Vec<u8>`; packet encoding writes into a caller's `String` (`Writer`). Callers reuse
  them.

## 6. Packet lines

Source: reference server, packet deserializer (splits on runs of non-space characters) and channel session (replaces
`^` by a space before parsing).

- A line is `<header> <field> <field> …`. Runs of spaces count as one separator and leading spaces are skipped, so a
  field is never empty (`Reader::line`). On the channel `^` separates fields too (`Reader::channel_line`): the client
  writes `^` for a space inside a field that is not the last.
- A **sub-packet** is one field whose elements are separated by one character (`.` or `:`); there, empty elements are
  real (`Reader::nested`).
- Numbers are decimal, strictly: an optional `-` (signed types only), then digits, within the type's range. Booleans are
  `0` or `1`. Enums are their number (see open question 7).
- A **nullable** value is `-1` when absent; reading also takes `-` (the reference server treats both as null).
- An **optional** field is only written when present and must come after every required one; a **rest** field takes
  the rest of the line, spaces included, and comes last (compile errors in `#[derive(Packet)]`).
- Extra fields after the last one a packet models are ignored at the top level of a line (the client sends more
  fields than some packets model, and the reference server ignores them); inside a sub-packet they are an error.
- A header prefixed with `#` is how the client answers a dialog (reference server, channel session strips it); no
  Phase 1 packet uses it.

## 7. Open questions

1. **Login text encoding.** The reference server decodes and encodes login text as UTF-8 (its runtime's default), not
   the client's code page; the account names it sees are therefore ASCII in practice. We use the code page. Same
   result for ASCII; what does the real client send for a non-ASCII account name or password on the login
   connection?
2. **Best-fit encoding.** The reference server's runtime encodes characters a code page lacks with "best fit" (for
   example `ā` → `a`); we write `?`. Matters only for text the server writes that the client's code page cannot hold
   (another region's player names in chat, later phases).
3. *Settled (owner, 2026-12-04: not worth time now; left as it is):* **Russian.** The reference server has no code page for region 7; we map it to Windows-1251. Is region 7 really
   Russian, and does the client use 1251?
4. **Italian** uses Windows-1250 in the reference server's table; Italian text fits 1252 too. Kept as the reference
   server has it; confirm with an Italian client.
5. **Literal chunk headers `0x7B`–`0x7E`.** The reference server's decrypter treats a header `≤ 0x7A` as literal and
   anything above as a nibble chunk, so it misreads a literal chunk of 123–126 bytes; we use bit 7 (client notes).
   Does the client ever send such chunks (literal runs of over 122 characters, e.g. long chat)?
6. **Packet number checks.** *Settled:* not enforced, a gap is logged ([`sessions.md`](sessions.md) §4, with the
   reasons). The reference server reads each number but its sequence check never fires (only a number that is not an
   integer closes the connection).
7. **Strict parsing.** The reference server coerces bad input (any non-`0` boolean is true, numbers parse leniently,
   an enum takes any number). We refuse malformed numbers, booleans other than `0`/`1`, and unknown enum values
   (`DecodeError`). Assumed safer; is there a client packet that relies on the lenient parse?
8. **`^` inside a rest field.** On the channel a rest field returns the raw text, `^` included (the reference
   server replaces every `^` by a space before parsing). Should rest fields of client packets (chat, later phases)
   turn `^` into spaces?
9. **Session line extras.** The reference server takes the session key up to the first `\` of its field; what does
   the client send after it, and when?
