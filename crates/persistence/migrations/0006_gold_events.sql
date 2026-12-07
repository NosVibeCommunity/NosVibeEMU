-- The gold log (docs/spec/economy/audit.md; docs/plan/phase-7.md, D140): every change of a character's gold, written
-- in the character's versioned save exactly as its item events (carried by every snapshot until the newest is stored,
-- stored once by its key). Append-only: nothing updates or deletes a row.

CREATE TABLE gold_events (
    id            bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    character_id  bigint      NOT NULL REFERENCES characters (id),
    at            timestamptz NOT NULL,
    -- The change; never 0 (a change of nothing is not logged).
    delta         bigint      NOT NULL CHECK (delta <> 0),
    -- The gold after it: the audit chains each balance to the previous one plus the delta, the last to the stored gold.
    balance       bigint      NOT NULL CHECK (balance >= 0),
    -- What did it: `pickup`, `command player.gold by <character>`, `npc shop <vnum> buy`, ...; an action's item events
    -- carry the same source and save version, so an audit joins them.
    source        text        NOT NULL,
    detail        jsonb       CHECK (detail IS NULL OR jsonb_typeof(detail) = 'object'),
    -- The event's key: the save version of the first snapshot that carried it and its order among the gold events
    -- there. A later snapshot may carry it again until one is stored; it is stored once.
    save_version  bigint      NOT NULL CHECK (save_version >= 0),
    seq           bigint      NOT NULL CHECK (seq >= 0),
    -- Its index also serves "the gold log of a character, in order".
    CONSTRAINT gold_events_key UNIQUE (character_id, save_version, seq)
);
