-- Phase 8, task 8.2 (docs/plan/phase-8.md, D155, D157; docs/spec/economy/audit.md): items move between characters
-- with their IDs, and characters relate to each other.

-- An item that left a character whole (`sent`: detail `{"to": <character id> | "bazaar" | "mail" | "family",
-- "ref": <id>}`) or arrived whole (`received`: detail `{"from": ..., "ref": <id>, "rarity": r, "upgrade": u}`). The
-- realm audit pairs every `sent` with its `received` (same item, same `ref`) or with an escrow row.
ALTER TABLE item_events DROP CONSTRAINT item_events_kind_check;
ALTER TABLE item_events ADD CONSTRAINT item_events_kind_check
    CHECK (kind IN ('created', 'destroyed', 'changed', 'tattoo', 'sent', 'received'));

-- The realm audit reads every transfer: the item events of these two kinds, by item.
CREATE INDEX item_events_transfers ON item_events (item_id, kind) WHERE kind IN ('sent', 'received');

-- How a character relates to another (friends, blacklist, spouse; docs/spec/realm/coordinator.md). One row per
-- direction: a friendship is two rows, written in one transaction. Names are read from `characters` at use, never
-- copied here (a rename shows at once).
CREATE TABLE character_relations (
    character_id          bigint   NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    related_character_id  bigint   NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    -- The relation's code (the client's `CharacterRelationType`: 1 friend, 2 hidden spouse, 5 spouse, -1 blacklisted).
    relation_type         smallint NOT NULL,
    PRIMARY KEY (character_id, related_character_id),
    CHECK (character_id <> related_character_id)
);

-- Who relates to a character: its friends' online status and the rows a deletion clears.
CREATE INDEX character_relations_related ON character_relations (related_character_id);
