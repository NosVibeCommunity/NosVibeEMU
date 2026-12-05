-- Items (docs/spec/items/instances.md §4; docs/plan/phase-4.md, D66 and D67): the item instances characters own,
-- one row each, written inside the character's versioned save, and the append-only log of what happened to them.
-- The CHECK constraints repeat the invariants of the Rust types.

-- Item numbers. The shards take them in blocks (`ItemRepository::reserve_item_ids`), so an item has its number the
-- moment it is made; the starting items of a new character take theirs here. Never reused.
CREATE SEQUENCE item_ids AS bigint START 1;

CREATE TABLE items (
    id            bigint      PRIMARY KEY DEFAULT nextval('item_ids') CHECK (id > 0),
    character_id  bigint      NOT NULL REFERENCES characters (id),
    -- The pocket's code (0 equipment, 1 main, 2 etc, 3 miniland, 6 specialist, 7 costume), or 100 + the slot's code
    -- (0 main weapon ... 17 mini pet) for a worn item.
    place         smallint    NOT NULL CHECK (place IN (0, 1, 2, 3, 6, 7) OR place BETWEEN 100 AND 117),
    -- The pocket's slot (48 per pocket); 0 for a worn item.
    slot          smallint    NOT NULL CHECK ((place < 100 AND slot BETWEEN 0 AND 47) OR (place >= 100 AND slot = 0)),
    vnum          bigint      NOT NULL CHECK (vnum BETWEEN 0 AND 4294967295),
    amount        integer     NOT NULL CHECK (amount BETWEEN 1 AND 65535),
    rarity        smallint    NOT NULL CHECK (rarity BETWEEN -2 AND 8),
    upgrade       smallint    NOT NULL CHECK (upgrade BETWEEN 0 AND 255),
    bound_to      bigint      REFERENCES characters (id),
    expires_at    timestamptz,
    -- The values never queried (the rarity's bonus, shell, rune and cellon lines, a fairy's rate), versioned; NULL
    -- when the item has none.
    lines         jsonb,
    lines_version smallint,
    created_at    timestamptz NOT NULL DEFAULT now(),
    CHECK ((lines IS NULL) = (lines_version IS NULL)),
    -- One item per place. Deferred to the end of the save's transaction: a swap writes two rows that change places.
    -- Its index also serves "the items of a character".
    CONSTRAINT items_place_unique UNIQUE (character_id, place, slot) DEFERRABLE INITIALLY DEFERRED
);

-- The dry run of a content change counts the saved instances of each item it removes (D67).
CREATE INDEX items_vnum ON items (vnum);

CREATE TABLE item_events (
    id            bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at            timestamptz NOT NULL,
    -- No foreign key: a destroyed item's row is gone, its events stay. NULL for a tattoo change, which has no item.
    item_id       bigint      CHECK (item_id > 0),
    character_id  bigint      NOT NULL REFERENCES characters (id),
    -- `tattoo`: a tattoo slot changed (set, replaced or cleared); the slot and the tattoo before and after are in
    -- `detail`.
    kind          text        NOT NULL CHECK (kind IN ('created', 'destroyed', 'changed', 'tattoo')),
    -- What did it: `command <name> by <character>`, `client b_i`, `start`, `fixture`, ...
    source        text        NOT NULL,
    -- For a tattoo change, the tattoo design's item (after the change, else before; 0 when the content no longer has
    -- the design) and 1 when a tattoo is held after it, 0 when it was cleared.
    vnum          bigint      NOT NULL CHECK (vnum BETWEEN 0 AND 4294967295),
    amount        integer     NOT NULL CHECK (amount BETWEEN 0 AND 65535),
    detail        jsonb       CHECK (detail IS NULL OR jsonb_typeof(detail) = 'object'),
    -- The event's key: the save version of the first snapshot that carried it and its order there (0 for the events
    -- of a character's creation). A later snapshot may carry it again until one is stored; it is stored once.
    save_version  bigint      NOT NULL CHECK (save_version >= 0),
    seq           bigint      NOT NULL CHECK (seq >= 0),
    CONSTRAINT item_events_key UNIQUE (character_id, save_version, seq),
    -- An item's event names the item; a tattoo change names none.
    CHECK ((item_id IS NULL) = (kind = 'tattoo'))
);

-- An item's history.
CREATE INDEX item_events_item ON item_events (item_id);
