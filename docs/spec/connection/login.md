# Login

The login port: the client sends one packet, `NoS0575` (account name and password) or `NoS0577` (a code from the
launcher), and gets one answer, the server list (`NsTeST`) or a refusal (`failc <code>`). The server then closes the
connection. Code: `crates/lobby/src/login.rs`, rules in `crates/lobby/src/rules.rs`; packets in
[`packets.md`](packets.md) §1; framing and cipher in [`protocol.md`](protocol.md) §2. Sessions, which the login
starts, are in [`sessions.md`](sessions.md).

Sources: "reference server" is the working server for the same client the owner provides (its login handlers, session
service and refusal enum); "ours" marks a choice this server makes where the reference server has none or a weaker one,
with the reason.

## 1. The connection

- The login text is read in the English code page: the client's region is not known yet (reference server: login
  server encoding; protocol spec, open question 1).
- The whole sign-in must finish within **30 s** of the accept (`timeouts.login_seconds`): the packet, the account
  lookup, the password check (including the wait for one of the two hashing slots), the ban query and the answer. A
  sign-in still running at the deadline is dropped where it waits, no session is issued after it, and the connection
  is closed without an answer; the log records it as a refused login (ours: the reference server keeps a silent
  connection open and has no bound on the rest). Stale sign-ins thus neither hold a connection's place
  ([`sessions.md`](sessions.md) §6) nor delay the players queued behind them for a hashing slot. Writing the answer
  after that is bounded by the write timeout ([`sessions.md`](sessions.md) §5).
- A line whose header is neither `NoS0575` nor `NoS0577`, or that does not decode, is closed without an answer (ours,
  matching the reference server, which answers no unknown packet).
- After the answer the connection is closed (reference server: both login handlers disconnect after sending).
- Connections per address are limited (see [`sessions.md`](sessions.md) §6); a refused connection is closed at once.

## 2. `NoS0575`: password login

Checks in this order; the first that fails answers its code.

| # | Check | Answer | Source |
|---|---|---|---|
| 1 | The address may try one more login (`limits.login_attempt_*`, shared with handshake passwords and deletions) | `failc 6` | ours (rate limit; the reference server's spam protector only limits connections) |
| 2 | The password field is a SHA-512 digest in hexadecimal (128 digits, either case) | `failc 5` | reference server: login handler (any other text fails its comparison) |
| 3 | An account has exactly this login name | `failc 5` | reference server: login handler; a full password check runs anyway so the answer takes as long as a wrong password (ours) |
| 4 | The password matches (argon2id over the client's SHA-512 digest, on the blocking pool, two at a time) | `failc 5` | reference server: login handler (compares the stored SHA-512 without case); hashing: `docs/spec/characters/data.md` |
| 5 | The account is not on a channel | `failc 4` | reference server: login handler, session creation (fails unless the session is disconnected or on the server list) |
| 6 | The account has no ban in force | `failc 7` | reference server: login handler |
| 7 | The account is active (not unconfirmed, not closed) | `failc 6` | reference server: login handler |
| 8 | No maintenance, or the account is trial game master or above | `failc 3` | reference server: login handler |
| 9 | At least one channel is configured | `failc 3` | reference server: login handler ("no world server" reads as maintenance) |

The client version is **not** checked (§4). Then the session starts ([`sessions.md`](sessions.md) §2) and the server
sends the server list (§5) with region English (`0`) and the 59-zero counts (reference server: the password login sends
the old layout).

A storage or hashing failure answers `failc 2` (ours: the reference server answers some of them with `5` or `6`,
which tells the player the wrong thing).

## 3. `NoS0577`: launcher login

| # | Check | Answer | Source |
|---|---|---|---|
| 1 | The address may try one more login | `failc 6` | ours |
| 2 | The client version, when pinned (§4) | `failc 1` | ours |
| 3 | The code field is pairs of hex digits, at most 64 bytes, not blank text | `failc 6` | reference server: pipe login handler (hex of an ASCII text; blank signs nobody in) |
| 4 | The code redeems a launcher token (§3.1) | `failc 6` | reference server: pipe login handler |
| 5 | The token's account exists | `failc 6` | reference server: pipe login handler |
| 6 | No ban in force | `failc 7` | reference server: pipe login handler |
| 7 | The account is active | `failc 6` | reference server: pipe login handler |
| 8 | No maintenance, or trial game master and above | `failc 3` | reference server: pipe login handler |
| 9 | The account is not on a channel | `failc 4` | reference server: pipe login handler (creates the session after the maintenance check) |
| 10 | At least one channel | `failc 3` | reference server: pipe login handler |

Then the session starts and the server list goes out with the **client's region** (field 4 before its `\v`, else
field 5; English when absent or unknown: `LauncherLogin::region_and_version`) and the 60-zero counts.

### 3.1 Launcher codes

The game's launcher starts the client with a code it got from the publisher's web service; the client sends it in
`NoS0577` as hex of its text. In the reference server a separate web service puts each new code (a GUID, 36
characters) in a shared cache for two minutes; the login takes it out on first use and keeps it as accepted for 12
hours, renewed at each use, so the client can come back to the server list with the same code (reference server: pipe
login handler and the launcher service).

Ours (migration `0003_launcher_tokens`, `persistence::AccountRepository::{issue,redeem}_launcher_token`):

- A code is 16 random bytes written as a GUID (`lobby::random::launcher_code`). Only its **SHA-256** is stored, so a
  copy of the table signs nobody in. The digest is the table's key: issuing a code that any token already has (dead
  ones included) fails with `RepoError::LauncherCodeTaken` on both backends, so a redemption never has two accounts
  to choose from.
- Issued for **2 minutes** (`lobby::DEFAULT_CODE_LIFETIME`) by the operator's command `server token issue <name>`,
  until a web front issues them. Issuing removes the account's dead tokens.
- Redeeming is one atomic statement: a never-used token signs in before its expiry and is then accepted until now +
  **12 hours** (`launcher_code_acceptance`); an accepted token signs in again before the end of its window, which moves
  to now + 12 hours.

### 3.2 How the code reaches the client

The publisher's launcher does not put the code on the command line: the client asks the program that started it for
the code over a local named pipe. The reference server's tooling starts the client the same way, and its sign-in
works with the real client (reference server: the game launch of its desktop content tool and that code's tests; the
reference repository's `launcher/` project is a user-interface preview that starts no client and serves no pipe):

1. The starter serves the named pipe `\\.\pipe\GameforgeClientJSONRPC` on the client's machine, then starts the
   client executable from the game folder with the arguments `gf <region>` (the region number of
   [`protocol.md`](protocol.md) §4: `0` English, `1` German, … `8` Turkish) and two environment variables:
   `_TNT_CLIENT_APPLICATION_ID`, the game's application id (a GUID; the reference tool sends
   `d3b2a0c1-f0d0-4888-ae0b-1c5e1febdafb`), and `_TNT_SESSION_ID`, a GUID of the starter's choosing that the client
   only hands back.
2. The client opens the pipe once per request and writes one JSON-RPC 2.0 request; the starter writes one answer,
   `{"id": <the request's id>, "jsonrpc": "2.0", "result": <value>}`, and closes. The client asks four things:

   | Method | Result |
   |---|---|
   | `ClientLibrary.isClientRunning` | `true` |
   | `ClientLibrary.initSession` | the `sessionId` of its parameters, unchanged |
   | `ClientLibrary.queryAuthorizationCode` | the code, as text (here: what `server token issue` printed) |
   | `ClientLibrary.queryGameAccountName` | the account's name; the last request of a sign-in |

3. The client connects to the login address written in its executable and sends `NoS0577` with the code as hex of its
   text (§3), then enters the channel with the placeholder `thisisgfmode` instead of a password
   ([`sessions.md`](sessions.md) §3).

## 4. Client version

The server pins one client build (`server.client_version`, e.g. `0.9.3.3207`); absent, every client is accepted (for
development). Only the **launcher login** checks it: the version must equal the pin exactly, and a login without a
version is refused when a pin is set.

- `NoS0577`: the text after the `\v` of field 4 (`<region>\v<version>`), else field 4 itself (reference server: pipe
  login handler reads it this way, then ignores it). Ours: checked against the pin.
- `NoS0575`: not checked, matching the reference server, whose password login reads the name and the password only
  (its client data is never read, and the session it opens carries the version `BYPASS`). The client writes the
  version as a field of its own: `NoS0575 <number> <name> <password hash> NONE <random hex> <region> <version> 0
  <client hash>`, or the short `NoS0575 <number> <name> <password hash> NONE <random hex>` without any (client notes:
  the password login's send templates). A server that must refuse old clients should only accept launcher logins;
  open question 1.

## 5. Server list

`NsTeST` ([`packets.md`](packets.md) §1) lists every configured channel in configuration order:

| Element | Value | Source |
|---|---|---|
| address | the channel's `public_address` | reference server: channel list builder |
| port | the port the channel is bound to | same |
| load | sessions on the channel × 20 / capacity, rounded down | reference server: channel list builder |
| load cap | at most 20, the value of a full channel | ours: the reference server does not cap, so moderators admitted past capacity make it send more than 20; whether the client shows such values differently is not known |
| server | `1`: one server per process | ours (one process, plan §1) |
| channel | the channel's `id` | same |
| server name | `server.name`, spaces written as `^` (`:`, `^` and control characters refused in the configuration) | same |

The client reads the whole answer from its 8 KiB receive buffer (client notes: the network core's receive buffer of
`0x2000` bytes, which the login reader decrypts and splits in one go), and the login connection's output limit
([`sessions.md`](sessions.md) §5) is larger. The server name is repeated for every channel, so the server refuses to
start when the longest server list its configuration can produce (the longest account name and session key, full
loads, five-digit ports, the launcher login's block) is over 8 KiB (`lobby::check_server_list`; ours: otherwise every
login would end without an answer). The reference server has no such check.

## 6. Refusal codes

| Code | `LoginRefusal` | When |
|---|---|---|
| 1 | `OldClient` | the launcher login's client version is not the pinned one, or missing while one is pinned |
| 2 | `UnhandledError` | storage, hashing or the random generator failed |
| 3 | `Maintenance` | maintenance (players and moderators); no channel configured |
| 4 | `AlreadyConnected` | the account is on a channel |
| 5 | `WrongCredentials` | unknown name, wrong password, password field not a digest (`NoS0575` only) |
| 6 | `CantConnect` | account unconfirmed or closed; launcher code unknown, expired or unreadable; too many attempts |
| 7 | `Banned` | a ban is in force |
| 8, 9 | `WrongCountry`, `WrongCaps` | never sent |

## 7. Testing with the real client

The server, for a Windows client on another machine or the WSL host: copy `crates/server/dev.toml`, set `login.bind`
and every channel's `bind` to an address the client's machine reaches (`0.0.0.0:<port>`) and `public_address` to that
machine's view of the server, then:

```text
cargo run -p server -- account create alice --config my.toml     # type the password (at most 128 characters)
cargo run -p server -- run --config my.toml
```

On a terminal `account create` prompts for the password and reads it without echo; piped input (`echo secret |
server account create …`, as the live test does) is read as one line, as before.

The client connects to the login address and port written in its executable, so it must be a build whose address is
this server's `login.bind` (the reference tool reads that address from the executable: the first IPv4 address stored
as a constant string).

- **Password login (`NoS0575`).** Type the name and the password into the client's login form. Nothing else is
  needed.
- **Launcher login (`NoS0577`).** `cargo run -p server -- token issue alice --config my.toml` prints a code that
  signs in once within 2 minutes (then for 12 hours from the server list). **What is missing:** this repository has
  no program that serves the sign-in pipe of §3.2, and the reference server's tool that does cannot be pointed at this
  server: it asks its own web service for a code, which that service stores for its own login server, so a code from
  `server token issue` never reaches it. A tester needs a small Windows program that serves the pipe with the four
  answers of §3.2 (the code from `server token issue` and the account's name) and starts the client with `gf <region>`
  and the two environment variables. Until it exists, the launcher login is checked with the headless client only
  ([`sessions.md`](sessions.md) §9); open question 3.

## 8. Open questions

1. **Password login version.** The layout is settled (§4: the seventh field, `<version>`, and absent from the short
   layout), but the reference server does not check it, so neither do we. Should a pinned server check it when it is
   present (and refuse the short layout)? Decide with the owner; it needs a capture of the pinned build.
2. **Pinned version string.** Which exact text does the pinned build send (`0.9.3.3207` or with a build suffix)?
3. **A pipe server for development.** How the code reaches the client is known (§3.2), but nothing here serves the
   pipe, so the real client cannot use a code from `server token issue` yet (§7). Decide with the owner whether a dev
   tool should serve it, or whether the launcher login waits for a web front and the publisher's launcher.
4. **Code shape.** Codes from the publisher's service are GUIDs; ours are too. Does the client accept any text, or
   does it check the shape?
5. **Lockout per account.** Attempts are limited per address only. A slow distributed guess at one account is not
   limited; a per-account limit would also let anyone lock a player out. Decide with the owner.
6. **Region after `NoS0575`.** The reference server always answers English (`0`); the client checks this number
   against its own region ("Error Language Mode" in the client notes). Do clients of other regions use `NoS0575` at
   all?
