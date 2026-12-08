-- Phase 8, task 8.8 (docs/plan/phase-8.md, D155, D156, D167; docs/spec/bazaar/bazaar.md): NosBazaar's listings. A
-- listing holds its item (with its number) and the gold paid for it until its seller claims it: every change is
-- written in the same transaction as the acting character's save (`save_character_with`), with an optimistic
-- version the realm coordinator decided.

CREATE TABLE bazaar_listings (
    -- The listing's number: given by the seller's shard from the item numbers (never twice), so the explicit value
    -- is written; the sequence is not used.
    id                bigserial   PRIMARY KEY,
    seller_id         bigint      NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    -- The item listed, with the number it had in the seller's inventory (D155): never in `items` at the same time.
    item_id           bigint      NOT NULL UNIQUE CHECK (item_id > 0),
    -- The item's values (vnum, amount, rarity, upgrade, binding, expiry, the lines of version 3: shells, runes,
    -- cellons, card progress), as the realm restores it.
    item_snapshot     jsonb       NOT NULL CHECK (jsonb_typeof(item_snapshot) = 'object'),
    amount            smallint    NOT NULL CHECK (amount > 0),
    sold_amount       smallint    NOT NULL DEFAULT 0 CHECK (sold_amount >= 0 AND sold_amount <= amount),
    price_per_item    bigint      NOT NULL CHECK (price_per_item > 0),
    is_package        boolean     NOT NULL DEFAULT FALSE,
    used_medal        boolean     NOT NULL DEFAULT FALSE,
    duration_days     smallint    NOT NULL CHECK (duration_days > 0),
    listed_at         timestamptz NOT NULL,
    expires_at        timestamptz NOT NULL,
    -- The gold buyers paid, held until the seller claims it: always `price_per_item × sold_amount` (`audit.realm`).
    gold_held         bigint      NOT NULL DEFAULT 0 CHECK (gold_held >= 0),
    -- The sale fee taken at claim, in percent of `gold_held` (5 without a medal, 0 with one: `bazaar.toml`).
    sale_fee_percent  smallint    NOT NULL DEFAULT 0 CHECK (sale_fee_percent >= 0 AND sale_fee_percent <= 100),
    -- Raised by every change; each change names the version it read.
    version           bigint      NOT NULL DEFAULT 1
);

-- A seller's listings (`c_slist`, the listing limit) and the ones a character deletion takes with it.
CREATE INDEX bazaar_listings_seller ON bazaar_listings (seller_id);

-- Expiry (the storage period after a listing ends, when one is set: `bazaar.toml` `expired_storage_days`).
CREATE INDEX bazaar_listings_expires ON bazaar_listings (expires_at);
