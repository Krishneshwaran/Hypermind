-- 0009: time model (docs/18-saas-plan.md section 4).
-- Two clocks: items.created_at is when the item was SAVED; occurred_at is when the person SAW / HEARD / DID it.
-- published_at (already there) stays the time the content itself was published.
-- Additive only: nothing is dropped or rewritten except the backfill of the new column.

ALTER TABLE items ADD COLUMN occurred_at timestamptz;
ALTER TABLE items ADD COLUMN occurred_precision text NOT NULL DEFAULT 'estimated'
  CHECK (occurred_precision IN ('minute', 'hour', 'day', 'month', 'year', 'estimated'));
ALTER TABLE items ADD COLUMN occurred_tz text;  -- IANA name of the person's time zone at capture, e.g. Asia/Kolkata

-- Existing items: the best available guess is the moment they were saved.
UPDATE items SET occurred_at = created_at WHERE occurred_at IS NULL;

ALTER TABLE items ALTER COLUMN occurred_at SET DEFAULT now();
ALTER TABLE items ALTER COLUMN occurred_at SET NOT NULL;

-- "What was I doing around ...": range scans and nearest-neighbour lookups on time, per team.
CREATE INDEX items_team_occurred_idx ON items (team_id, occurred_at DESC, id);
