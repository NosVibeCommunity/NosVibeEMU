-- Phase 8, task 8.6 (docs/plan/phase-8.md, D165; docs/spec/mail/notes.md, docs/spec/mail/parcels.md): the players'
-- notes and the system's parcels.

-- A note between two players: one row both sides read. Each side deletes it for itself, stored at once, so a delete
-- never comes back after a restart; the row goes when both sides deleted it. Names are read from `characters` at use
-- (a rename shows at once).
CREATE TABLE mail_notes (
    id                   bigserial   PRIMARY KEY,
    sender_id            bigint      NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    receiver_id          bigint      NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    -- Cut by the game to 30 and 200 characters; the columns leave room.
    title                text        NOT NULL CHECK (char_length(title) <= 255),
    message              text        NOT NULL CHECK (char_length(message) <= 1000),
    -- The sender's look when it wrote the note, for `post 5`: class, gender, hair style and colour, equipment list.
    sender_look          jsonb       NOT NULL CHECK (jsonb_typeof(sender_look) = 'object'),
    is_opened            boolean     NOT NULL DEFAULT FALSE,
    deleted_by_sender    boolean     NOT NULL DEFAULT FALSE,
    deleted_by_receiver  boolean     NOT NULL DEFAULT FALSE,
    sent_at              timestamptz NOT NULL,
    CHECK (sender_id <> receiver_id),
    -- A row both sides deleted is removed, never kept.
    CHECK (NOT (deleted_by_sender AND deleted_by_receiver))
);

-- A character's inbox and outbox, by date: the lists at login and the limits' counts.
CREATE INDEX mail_notes_inbox ON mail_notes (receiver_id, deleted_by_receiver, sent_at);
CREATE INDEX mail_notes_outbox ON mail_notes (sender_id, deleted_by_sender, sent_at);

-- A parcel: one item the system sent a character, held in escrow until claimed or deleted. The item is whole (its
-- number, values, lines with their version) and is in no `items` row meanwhile (`audit.realm` checks it). Written only
-- with a character's save (D156): created with the save that logs its `created` and `sent`, claimed with the save that
-- stores the item and logs its `received`, deleted with the save that logs its `received` and `destroyed`. The number
-- is given by the game (the transfer's number, from the item sequence); the default is never used by the game.
CREATE TABLE mail_parcels (
    id             bigserial   PRIMARY KEY,
    receiver_id    bigint      NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    sender_name    text        NOT NULL CHECK (char_length(sender_name) BETWEEN 1 AND 255),
    -- The client's gift type: 4 normal, 1 the item shop.
    gift_type      smallint    NOT NULL DEFAULT 4 CHECK (gift_type BETWEEN 0 AND 255),
    item_id        bigint      NOT NULL CHECK (item_id > 0),
    item_snapshot  jsonb       NOT NULL CHECK (jsonb_typeof(item_snapshot) = 'object'),
    created_at     timestamptz NOT NULL,
    claimed_at     timestamptz,
    deleted_at     timestamptz,
    CHECK (claimed_at IS NULL OR deleted_at IS NULL)
);

-- One active parcel per item: an item is in escrow once at a time. A claimed or deleted row keeps its item's number
-- for the history, and the item may be sent again later.
CREATE UNIQUE INDEX mail_parcels_item_active ON mail_parcels (item_id) WHERE claimed_at IS NULL AND deleted_at IS NULL;

-- A character's parcels at login.
CREATE INDEX mail_parcels_receiver ON mail_parcels (receiver_id) WHERE claimed_at IS NULL AND deleted_at IS NULL;
