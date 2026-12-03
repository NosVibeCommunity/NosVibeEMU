-- Launcher sign-in tokens (docs/spec/connection/login.md, "Launcher login"): a code the launcher hands to the client,
-- which sends it back in NoS0577 instead of a password. Whatever issues the codes (a launcher backend, the dev command)
-- writes a row; the login reads it. Only a SHA-256 of the code is stored, so a copy of the table signs nobody in.

CREATE TABLE launcher_tokens (
    code_sha256    bytea       PRIMARY KEY CHECK (length(code_sha256) = 32),
    account_id     bigint      NOT NULL REFERENCES accounts (id),
    issued_at      timestamptz NOT NULL,
    -- A token never used signs in only before this (exclusive).
    expires_at     timestamptz NOT NULL,
    -- Set by the first sign-in: the same code signs in again until then (the client sends it again when it comes
    -- back to the server list), and each such sign-in moves it later.
    accepted_until timestamptz
);

-- Issuing a token removes the account's tokens that can no longer sign in.
CREATE INDEX launcher_tokens_account ON launcher_tokens (account_id);
