-- Characters (docs/spec/characters/data.md, "Character"): core columns for what is queried or listed, versioned
-- jsonb for the rest (plan §9). Child tables (inventory, skills, quick list, ...) arrive with their systems.
-- The CHECK constraints repeat the invariants of the Rust types (unsigned ranges, enum codes).

CREATE TABLE characters (
    id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id    bigint      NOT NULL REFERENCES accounts (id),
    slot          smallint    NOT NULL CHECK (slot BETWEEN 0 AND 3),
    -- CharacterName: the reference server's pattern, at most 30 characters (its column size).
    name          text        NOT NULL CHECK (name ~ '^[A-Za-z0-9_*-]{1,30}$'),
    -- Class: 0 adventurer, 1 swordsman, 2 archer, 3 mage, 4 martial artist (the game's codes).
    class         smallint    NOT NULL CHECK (class BETWEEN 0 AND 4),
    -- Gender: 0 male, 1 female (the game's codes).
    gender        smallint    NOT NULL CHECK (gender IN (0, 1)),
    hair_style    smallint    NOT NULL CHECK (hair_style BETWEEN 0 AND 255),
    hair_color    smallint    NOT NULL CHECK (hair_color BETWEEN 0 AND 255),
    level         smallint    NOT NULL CHECK (level BETWEEN 0 AND 255),
    level_xp      bigint      NOT NULL CHECK (level_xp >= 0),
    job_level     smallint    NOT NULL CHECK (job_level BETWEEN 0 AND 255),
    job_level_xp  bigint      NOT NULL CHECK (job_level_xp >= 0),
    hero_level    smallint    NOT NULL CHECK (hero_level BETWEEN 0 AND 255),
    hero_xp       bigint      NOT NULL CHECK (hero_xp >= 0),
    hp            bigint      NOT NULL CHECK (hp BETWEEN 0 AND 4294967295),
    mp            bigint      NOT NULL CHECK (mp BETWEEN 0 AND 4294967295),
    gold          bigint      NOT NULL CHECK (gold >= 0),
    reputation    bigint      NOT NULL,
    map_id        integer     NOT NULL CHECK (map_id BETWEEN 0 AND 65535),
    map_x         integer     NOT NULL CHECK (map_x BETWEEN 0 AND 65535),
    map_y         integer     NOT NULL CHECK (map_y BETWEEN 0 AND 65535),
    -- CharacterExtra, never queried; extra_version says how to read it.
    extra         jsonb       NOT NULL,
    extra_version smallint    NOT NULL,
    -- Raised by every save; a save with an older version is refused (plan §9).
    save_version  bigint      NOT NULL DEFAULT 0 CHECK (save_version >= 0),
    created_at    timestamptz NOT NULL DEFAULT now(),
    -- Soft deletion, as in the reference server: the row stays for audits, every query skips it.
    deleted_at    timestamptz
);

-- One live character per slot of an account; also serves "the characters of an account".
CREATE UNIQUE INDEX characters_slot_unique ON characters (account_id, slot) WHERE deleted_at IS NULL;
-- Live character names are unique without ASCII case (`COLLATE "C"`: whatever the database's locale, as the memory
-- backend); a deleted character's name is free again.
CREATE UNIQUE INDEX characters_name_unique ON characters (lower(name COLLATE "C")) WHERE deleted_at IS NULL;
