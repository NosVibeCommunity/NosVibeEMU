-- Phase 8, task 8.5 (docs/plan/phase-8.md, D163, D164; docs/spec/families/families.md, docs/spec/families/warehouse.md):
-- families, their members, upgrades, histories and the family warehouse. The realm coordinator holds every family in
-- memory and decides every change; these rows are what it loads at its start. Founding, an upgrade bought and every
-- warehouse action are written with the acting character's save in one transaction (`save_character_with`), the
-- family's `version` checked and raised; the rest is written behind.

-- A family. Numbered by the realm (deterministically, from the highest number stored + 1 at its start), never reused.
-- A disbanded family keeps its row (`deleted_at` set), so its history and numbers stay for audits; its name is free
-- again.
CREATE TABLE families (
    id                  bigint      PRIMARY KEY CHECK (id > 0),
    name                text        NOT NULL,
    level               smallint    NOT NULL DEFAULT 1 CHECK (level >= 1),
    experience          bigint      NOT NULL DEFAULT 0 CHECK (experience >= 0),
    -- 1 angel, 2 demon (0 none).
    faction             smallint    NOT NULL,
    -- The gender the head shows in the family window (`%Gender`).
    head_gender         smallint    NOT NULL DEFAULT 0,
    notice              text        NOT NULL DEFAULT '',
    -- What keepers and members may do (`fauth`): the warehouse rights are 0 none, 1 put, 2 put and withdraw.
    keeper_can_invite   boolean     NOT NULL DEFAULT true,
    keeper_can_notice   boolean     NOT NULL DEFAULT true,
    keeper_can_shout    boolean     NOT NULL DEFAULT true,
    keeper_can_history  boolean     NOT NULL DEFAULT true,
    keeper_warehouse    smallint    NOT NULL DEFAULT 1 CHECK (keeper_warehouse BETWEEN 0 AND 2),
    member_can_history  boolean     NOT NULL DEFAULT true,
    member_warehouse    smallint    NOT NULL DEFAULT 0 CHECK (member_warehouse BETWEEN 0 AND 2),
    -- The version of the economic rows (upgrades, warehouse): each durable operation expects it and raises it.
    version             bigint      NOT NULL DEFAULT 1,
    deleted_at          timestamptz
);

-- A name is taken without case among the families that are not disbanded (two concurrent foundings of one name: one
-- fails, whatever the realm decided).
CREATE UNIQUE INDEX families_name_lower_uniq ON families (LOWER(name)) WHERE deleted_at IS NULL;

-- A family's member. The character is the key: a character is never in two families, whatever races happen.
CREATE TABLE family_members (
    character_id        bigint      PRIMARY KEY REFERENCES characters (id) ON DELETE CASCADE,
    family_id           bigint      NOT NULL REFERENCES families (id) ON DELETE CASCADE,
    -- The client's `FamilyAuthority`: 0 head, 1 deputy, 2 keeper, 3 member.
    authority           smallint    NOT NULL CHECK (authority BETWEEN 0 AND 3),
    -- The client's `FamilyTitle`, 0 to 23.
    title               smallint    NOT NULL DEFAULT 0 CHECK (title BETWEEN 0 AND 23),
    daily_message       text        NOT NULL DEFAULT '',
    -- The UTC day (days since the Unix epoch) of the last quote of the day.
    daily_message_day   integer     NOT NULL DEFAULT 0,
    experience          bigint      NOT NULL DEFAULT 0 CHECK (experience >= 0),
    joined_at           timestamptz NOT NULL,
    last_online_at      timestamptz NOT NULL
);

CREATE INDEX family_members_family ON family_members (family_id);

-- One head per family, whatever happens between two rows of a hand-over (the realm writes both in one transaction, the
-- old head's first).
CREATE UNIQUE INDEX family_members_head_uniq ON family_members (family_id) WHERE authority = 0;

-- The upgrades a family bought from Salim, by item.
CREATE TABLE family_upgrades (
    family_id           bigint      NOT NULL REFERENCES families (id) ON DELETE CASCADE,
    vnum                integer     NOT NULL,
    PRIMARY KEY (family_id, vnum)
);

-- The family history (`ghis`): append-only, the oldest beyond the newest kept (`families.toml`, 200) deleted.
CREATE TABLE family_logs (
    id                  bigserial   PRIMARY KEY,
    family_id           bigint      NOT NULL REFERENCES families (id) ON DELETE CASCADE,
    -- The client's `FamilyLogType`.
    kind                smallint    NOT NULL,
    actor               text        NOT NULL,
    arg1                text        NOT NULL DEFAULT '',
    arg2                text        NOT NULL DEFAULT '',
    arg3                text        NOT NULL DEFAULT '',
    at                  timestamptz NOT NULL
);

CREATE INDEX family_logs_family ON family_logs (family_id, id DESC);

-- The family warehouse (D164): escrowed items, each with its original number (`item_id`, never in `items` at the same
-- time: the realm audit checks it) and the whole item (`item_snapshot`: its values, `lines` of version 3, whether it
-- stacks and the reference of the `sent` event that put it there).
CREATE TABLE family_warehouse_items (
    family_id           bigint      NOT NULL REFERENCES families (id) ON DELETE CASCADE,
    slot                smallint    NOT NULL CHECK (slot >= 0),
    item_id             bigint      NOT NULL UNIQUE,
    item_snapshot       jsonb       NOT NULL,
    PRIMARY KEY (family_id, slot)
);

-- The warehouse history (`fslog_stc`): 0 put, 1 withdrawn; the oldest beyond the newest kept deleted.
CREATE TABLE family_warehouse_logs (
    id                  bigserial   PRIMARY KEY,
    family_id           bigint      NOT NULL REFERENCES families (id) ON DELETE CASCADE,
    kind                smallint    NOT NULL CHECK (kind IN (0, 1)),
    actor               text        NOT NULL,
    vnum                integer     NOT NULL,
    amount              integer     NOT NULL,
    at                  timestamptz NOT NULL
);

CREATE INDEX family_warehouse_logs_family ON family_warehouse_logs (family_id, id DESC);
