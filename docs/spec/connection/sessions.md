# Sessions

A session is an account between its login and the end of its channel connection. This spec covers the session
registry, the channel handshake, connection limits and timeouts, shutdown, the server's configuration and the live
check. Code: `crates/lobby` (registry, handshake, flows; decision 0004), `crates/net` (listeners, connections, output
queues, rate limits, shutdown), `crates/server` (configuration, composition). The login is in [`login.md`](login.md),
the character screen in [`../characters/selection.md`](../characters/selection.md).

Sources as in [`login.md`](login.md): "reference server" (its session service, channel session and entry-point
handler), "game" (the client's behaviour, client notes), "ours" (a choice with its reason).

## 1. States

```text
  login ok           handshake ok                game_start                  connection ends
──────────► Issued ──────────────► ChoosingCharacter ──────────► InWorld ─────────────────────► (gone)
              │ expires, or a new login replaces it
              ▼
            (gone)
```

Plan §3's *authenticating* is the login and the handshake (no entry yet, or `Issued`); *leaving* is the removal, which
tells the world (`WorldExit`) when the session was in it. The registry (`lobby::Sessions`) keeps one entry per account
and one per key; every transition runs under one lock, so two logins or two handshakes at once settle on one winner
(tests: `testkit` `cases::concurrency`).

## 2. One session per account

| Rule | Source |
|---|---|
| A login starts a session in `Issued` with a new key, valid for **240 s** (`timeouts.session_key_seconds`) | reference server: session service (a session lives 4 minutes unless refreshed) |
| A login while the account's session is `Issued` replaces it: the old key stops working | reference server: session creation succeeds from the server-list state (the client went back to the server list) |
| A login while the account is on a channel (`ChoosingCharacter`, `InWorld`) is refused with `failc 4` | reference server: session creation fails in every other state |
| Each login is a new issuance (`lobby::Ticket`: the key and a number no other login gets); a handshake claims, and a connection ends, its own issuance only, so a key that came free (expired, replaced) and was issued again is never taken by a handshake that read the old session; a login that replaces a waiting session never gets that session's key | ours (the reference server's keys are never reused) |
| Keys are 31 random bits from the operating system, `1` to `2147483647` (the client reads the key as a signed 32-bit number, [`protocol.md`](protocol.md) §3.2), never two alike at once | ours: the reference server counts keys up from 2 by 2, so the next key is guessable, and the key is the first secret the handshake checks |
| The end of the channel connection ends the session; the account may sign in again at once | reference server: channel close disconnects the session |

## 3. Channel handshake

The client connects to the channel of its choice and sends three lines in one write, each starting with its packet
number ([`protocol.md`](protocol.md) §3.3–3.4). The whole handshake must finish within **30 s** of the accept
(`timeouts.handshake_seconds`), authentication included: a password check or a storage query still running at the
deadline ends the connection, and the session is claimed only before it (ours). Keep-alives before the session line are skipped; the two lines after it are the account
and password lines whatever they hold, so an account or password `0` is not taken for a keep-alive (reference server:
channel session, which queues the two lines after the session line without looking at them).

| # | Step | On failure | Source |
|---|---|---|---|
| 1 | Line 1: the session key is its first word up to a `\`; the decoder switches to the key | close | reference server: channel session |
| 2 | A session waits in `Issued` with this key and has not expired; the codepage becomes its region's | close | reference server: entry point (session looked up, state server list, key equal) |
| 3 | Line 2: its first word (up to a space or `^`) equals the session's login name exactly (the rest of the line is ignored) | close | reference server: entry point; channel session (replaces `^` by a space first) |
| 4 | Line 3: its first word is the account's password; `thisisgfmode` is accepted instead only after a launcher login | close | reference server: entry point (password as SHA-512, or the launcher's placeholder at any time); ours: the placeholder only after `NoS0577`, else anyone holding a key would skip the password |
| 4a | Checking a password counts as a login attempt of the address | close | ours (rate limit, §6) |
| 5 | No maintenance, or the account is trial game master or above | close | reference server: entry point |
| 6 | The account is active | close | ours (status could change after the login) |
| 7 | No ban in force | close | reference server: entry point |
| 8 | The channel has room (sessions < `capacity`), or the account is moderator or above; the session moves to `ChoosingCharacter` on this channel | close | reference server: entry point (account limit per channel, moderators exempt) |

A failure closes the connection without an answer; the session stays `Issued` until it expires or a new login replaces
it, so a client refused by a full channel can try another (ours; the reference server ends the session with the
connection). Then the character list is sent ([`selection.md`](../characters/selection.md) §1).

From the claim on, the session ends with the connection however it ends: its close, an error, a panic in the character
screen or in the world's entry or exit, or the shutdown cancelling it (§7). The world hears a `WorldExit` exactly when
it took the character (its `enter` returned). A panic in its `leave` is contained, also while the connection unwinds
from a panic of its own, and the session ends after it all the same (`lobby::SessionGuard`; ours: the registry must
never keep an account online that no connection holds, or every later login of it gets `failc 4`, and a second panic
during unwinding would abort the process).

The reference server also accepts a `DAC` line (cross-server authentication) in place of lines 2 and 3; not
implemented ([`packets.md`](packets.md) §5).

## 4. Packet numbers and keep-alives

| Rule | Source |
|---|---|
| Every client packet must start with a decimal `u16` number; one that does not closes the connection | reference server: channel session |
| The sequence is **not enforced**: a gap is logged at debug level | ours, settling protocol open question 6: the reference server's check never fires (it only parses the number), the cipher has no nonce, so a replayed packet is not stopped by a counter an attacker can read off the wire, and TCP already orders the stream |
| `"<n> 0"` is a keep-alive and is skipped everywhere | game: the client sends it every 10 s; reference server: channel session |
| After the handshake, **60 s** without any packet closes the connection (`timeouts.idle_seconds`) | ours: six missed keep-alives; the reference server has no idle timeout |
| On the character screen every wait for storage or a password check (the first list, a creation, a deletion, a selection) lasts at most the idle timeout from its start, keep-alives or not, and the connection is still read meanwhile: a client that leaves, the shutdown, or the deadline ends the connection at once and with it the session, so its channel place is free and the account signs in again at once (no `failc 4`). What the client sends meanwhile is kept and handled after (`net::ChannelConnection::wait_for`) | ours: the session is claimed before the first list, so a query that never answers must not hold it ([`selection.md`](../characters/selection.md) §1) |

## 5. Output and input limits

| Limit | Value | On breach | Source |
|---|---|---|---|
| One client packet | 8 KiB (`ConnectionSettings::frame_limit`) | close | game: the client's send buffer (client notes) |
| Output queued plus the batch being written, per connection | 256 KiB (`output_limit`) | close at once, also while a write waits on the socket (a slow reader); no packet is read after it, not even one already received | ours |
| One write to the socket | 10 s (`write_timeout`) | close | ours |

The output queue (`net::Outbox`) is shared with the world after `game_start`: the world pushes packets, the
connection's writer task writes them. The exact bound: the bytes queued plus the bytes of the batch the writer is
writing never exceed `output_limit`; every push states the most bytes it writes and is refused before anything is
written (or allocated) when they would not fit. Only encoders whose output is bounded write into the queue's buffer:
the public pushes take encoded bytes (`Outbox::push`) or one channel packet's text (`Outbox::push_channel_packet`), never
a callback with the raw buffer. The queue has two buffers (the one filled, the one being written), each
with a capacity of at most `output_limit`, so a connection holds at most twice `output_limit` of buffers during a
burst; once idle, each shrinks back to 4 KiB (`net::OUTPUT_KEEP`).

## 6. Rate limits

| Limit | Default | Where | Source |
|---|---|---|---|
| Connections open at once per address, login and channels together | 16 | `limits.connections_per_address` | ours |
| New connections per address | 20 in a row, then 1 per 500 ms | `limits.connection_burst`, `connection_refill_ms` | ours: replaces the reference server's spam protector (150 ms between connections, then a blacklist), which also catches players who reconnect quickly |
| Password and launcher-code attempts per address | 10 in a row, then 1 per 6 s | `limits.login_attempt_burst`, `login_attempt_refill_ms` | ours |

Addresses are counted per IPv4 address and per IPv6 `/64`; at most 65,536 addresses are tracked at once
(`net::MAX_TRACKED`), new ones are refused while the table is full of active ones. A full table is swept for
addresses whose bucket is full again when a new address comes; after a sweep that frees nothing, new addresses are
refused without a sweep for one refill period (a flood of new addresses must not walk 65,536 entries under the lock each
time).

## 7. Shutdown

On Ctrl-C or SIGTERM the server stops accepting and ends every connection (a session in the world sends its
`WorldExit`). The whole stop takes at most **10 s** (`timeouts.shutdown_seconds`), split as follows
(`server::commands::run` and the binary's `main`, `RunningLobby::stop`, `net::Shutdown::cancel`); one deadline, taken
when the stop starts, bounds every step:

| Share | What |
|---|---|
| 3/5 | connections end on their own: reads end at once, queued output is flushed |
| 1/5 | connections still running (waiting on a query, a password hash, a write) are cancelled where they wait; their clean-up ends their sessions and tells the world |
| 1/5 | the database pool closes; it is abandoned if it does not close in time |
| what is left | the runtime is torn down (`Runtime::shutdown_timeout`): work still on its blocking pool, such as a password hash of a cancelled connection, is abandoned at the deadline instead of keeping the process alive |

Source: ours.

## 8. Configuration

`server run --config <file>` (default `server.toml`) reads TOML (decision 0004, point 5).
`crates/server/dev.toml` is the development example. Unknown keys are refused.

| Key | Default | Meaning |
|---|---|---|
| `server.name` | (required) | the name in the server list; no `:`, `^` or control character (a line end would split the server list's frame); with the channels it must keep the server list within 8 KiB ([`login.md`](login.md) §5) |
| `server.log` | `info` | `error`, `warn`, `info`, `debug` or `trace`; logs go to standard error |
| `server.maintenance` | `false` | start in maintenance |
| `server.client_version` | absent (any) | the pinned client build ([`login.md`](login.md) §4) |
| `server.workers` | `4` | worker threads of the network runtime |
| `login.bind` | (required) | the login's address and port |
| `channels[].id`, `bind`, `public_address`, `capacity` | capacity `500` | each channel |
| `database.url`, `max_connections` | pool `8` | PostgreSQL; the environment variable `NOSVIBE_DATABASE_URL` overrides the URL; the pool needs at least 1 connection |
| `timeouts.*_seconds` | 30, 30, 60, 240, 10 | login, handshake, idle, session key, shutdown; each 1 to 86400 (one day) |
| `limits.*` | §6 | connection and attempt limits |
| `characters.creation_cooldown_seconds`, `forbidden_names` | 1200, none | [`selection.md`](../characters/selection.md) §2 |

At start the server applies the migrations not applied yet. Operator commands: `server account create <name>
[--role player|moderator|trial-gm|gm|admin]` (password from standard input: typed without echo on a terminal, or
piped as one line), `server token issue <name>` (prints a
launcher code). `help` is a command only as the first word (`server account create help` creates the account `help`);
options may come anywhere before `--`, and every argument after `--` is a word, so a name starting with `-` is given as
`server account create -- -name`.

What an account may be called and its password follow from the handshake, which carries both as the first word of a
channel line (§3): a login name is 1 to 32 printable ASCII characters without spaces or `^` (`persistence::LoginName`,
also a `CHECK` of `accounts.login`); a password is 1 to **128** printable ASCII characters without spaces or `^`
(`lobby::rules::password_allowed`, `MAX_PASSWORD_LEN`; outside ASCII the client's codepage bytes and our digest of
the UTF-8 text would differ). The length bound is ours: the client sends the password in clear in the handshake (its
three lines in one write into its 8 KiB send buffer) and in `Char_DEL` (one packet within the 8 KiB frame limit, §5),
and packed a character takes at most two bytes, so the longest password keeps either packet under 300 bytes. The
reference server stores only a digest and sets no limit. `server account create` refuses a longer password. Ours: the
reference server leaves account creation to its web front.

## 9. Live check

The ladder's live rung runs the real binary against PostgreSQL with the headless client:

```text
cargo nextest run -p server --run-ignored only
```

It creates a scratch database, an account (`server account create`) and a launcher code (`server token issue`),
starts `server run`, checks that an old client version is refused, signs in with the code, enters the channel with the
launcher placeholder, creates a character, selects it, sends `game_start`, checks that the stub world logged the
entry of that character (`world (stub): character entered`, on the server's standard error) and that the connection
stays open.

Against a server already running (for example with `dev.toml`):

```text
cargo run -p server -- account create alice --config crates/server/dev.toml      # type the password
cargo run -p server -- run --config crates/server/dev.toml
HEADLESS_SECRET=<password> cargo run -p testkit --bin headless -- --login 127.0.0.1:4000 --account alice --password
```

The headless client takes `--password` or `--code` (a launcher code from `server token issue`) without a value: the
secret is read from the `HEADLESS_SECRET` environment variable, or, when it is unset, from the first line of standard
input, never from the command line, where every user of the machine can read it in the process list.

What only the real client can check: that it accepts the `NsTeST` and `clist` lines as sent (field meanings marked
unknown in [`packets.md`](packets.md)), the code page of non-ASCII names and texts, the version text of the pinned
build ([`login.md`](login.md) open questions 1–2), the launcher login end to end (it needs a program that serves the
client's sign-in pipe, [`login.md`](login.md) §3.2 and §7), the region check of the server
list, and what the client does while the stub world sends nothing after `game_start`.

## 10. Open questions

1. **Session line extras.** The key is read up to the first `\`; what the client sends after it (if anything) is
   unknown and ignored (protocol open question 9).
2. **Account line extras.** Ignored, as in the reference server (packets open question 6).
3. **A failed handshake keeps the session.** Ours, so a full channel does not cost a new login. Confirm the client
   goes back to the channel list rather than to the login screen after a closed handshake.
4. **Idle timeout.** 60 s is our choice; does any client screen stop sending keep-alives (loading, minimised)?
5. **Sessions across processes.** The registry is in memory: one process holds the login and every channel (plan §1).
   Several processes would need a shared registry.
6. **Password field length.** The longest password the client's login form takes is not known; ours allows 128
   characters (§8). If the client takes fewer, the accounts with longer passwords cannot sign in and the limit should
   follow it. Only the real client shows it.
