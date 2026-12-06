-- Companions (docs/spec/companions/entities.md §6; docs/plan/phase-6.md, D117 and D118): a character's pets and
-- partners, one row each, written inside the character's versioned save like its items; and the partners' equipment
-- places in `items.place`. The CHECK constraints repeat the invariants of the Rust types.

CREATE TABLE mates (
    character_id  bigint      NOT NULL REFERENCES characters (id),
    -- MateType: 0 partner, 1 pet (the game's codes).
    kind          smallint    NOT NULL CHECK (kind IN (0, 1)),
    -- The slot among the character's companions of its kind (the client's pet slot): partners 0 to 31, pets 0 to 89.
    slot          smallint    NOT NULL CHECK ((kind = 0 AND slot BETWEEN 0 AND 31) OR (kind = 1 AND slot BETWEEN 0 AND 89)),
    -- The monster it is.
    vnum          bigint      NOT NULL CHECK (vnum BETWEEN 0 AND 4294967295),
    level         smallint    NOT NULL CHECK (level BETWEEN 1 AND 255),
    xp            bigint      NOT NULL CHECK (xp >= 0),
    loyalty       integer     NOT NULL CHECK (loyalty BETWEEN 0 AND 65535),
    hp            bigint      NOT NULL CHECK (hp BETWEEN 0 AND 4294967295),
    mp            bigint      NOT NULL CHECK (mp BETWEEN 0 AND 4294967295),
    -- The name its owner gave it; NULL: its monster's.
    name          text        CHECK (name IS NULL OR char_length(name) BETWEEN 1 AND 30),
    -- In its owner's team (at most one pet and one partner: kept by the server, which writes a swap in one save).
    in_team       boolean     NOT NULL,
    -- The look it wears instead of its own, 0 for none.
    skin          integer     NOT NULL CHECK (skin BETWEEN 0 AND 65535),
    PRIMARY KEY (character_id, kind, slot)
);

-- A partner's equipment: `place` 200 + the partner's slot × 8 + the part (0 weapon, 1 armour, 2 gloves, 3 boots,
-- 4 specialist card), `slot` 0 (0004's slot check already asks 0 of every place from 100 on).
ALTER TABLE items DROP CONSTRAINT items_place_check;
ALTER TABLE items ADD CONSTRAINT items_place_check CHECK (
    place IN (0, 1, 2, 3, 6, 7)
    OR place BETWEEN 100 AND 117
    OR (place BETWEEN 200 AND 200 + 31 * 8 + 4 AND (place - 200) % 8 <= 4)
);
