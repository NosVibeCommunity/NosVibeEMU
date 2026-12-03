-- Accounts and their bans (docs/spec/characters/data.md, "Account").
-- The CHECK constraints repeat the invariants of the Rust types, so a hand-edited row cannot break them unnoticed.

CREATE TABLE accounts (
    id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- LoginName: 1 to 32 printable ASCII characters, no spaces, no `^` (a word separator in the channel handshake).
    login      text        NOT NULL CHECK (login ~ '^[!-~]{1,32}$' AND strpos(login, '^') = 0),
    -- An argon2id hash of the client's SHA-512 password digest, in the PHC string format.
    credential text        NOT NULL CHECK (credential LIKE '$argon2id$%'),
    -- Role: 0 player, 10 moderator, 20 trial game master, 30 game master, 40 administrator.
    role       smallint    NOT NULL CHECK (role IN (0, 10, 20, 30, 40)),
    -- AccountStatus: 0 active, 1 unconfirmed, 2 closed.
    status     smallint    NOT NULL CHECK (status IN (0, 1, 2)),
    created_at timestamptz NOT NULL DEFAULT now()
);

-- Login names are unique without ASCII case; a login matches the exact spelling. `COLLATE "C"` makes `lower` fold
-- ASCII only, whatever the database's locale (under a Turkish one `lower('I')` is a dotless `ı`), as the memory backend
-- does. The lookup uses `lower(login COLLATE "C") = lower($1 COLLATE "C") AND login = $1`, so it reads this index.
CREATE UNIQUE INDEX accounts_login_unique ON accounts (lower(login COLLATE "C"));

CREATE TABLE account_bans (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id  bigint      NOT NULL REFERENCES accounts (id),
    reason      text        NOT NULL,
    issued_by   text        NOT NULL,
    starts_at   timestamptz NOT NULL,
    -- NULL: permanent. The end is exclusive.
    ends_at     timestamptz,
    -- Set together when a staff member lifts the ban early; the row stays as history.
    lifted_at   timestamptz,
    lift_reason text,
    CHECK ((lifted_at IS NULL) = (lift_reason IS NULL))
);

-- Login asks for the bans of one account that are not lifted.
CREATE INDEX account_bans_account ON account_bans (account_id) WHERE lifted_at IS NULL;
