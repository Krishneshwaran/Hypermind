-- 0008: knowledge pipeline upgrade (docs/16-reel-understanding-plan.md, docs/17-roadmap.md).
-- Additive only. Every query on the new tables MUST filter by team_id (12-security.md).
-- ADD VALUE is allowed in a transaction (PG 12+) as long as the new values are not used in it.

-- New item types: audio recordings, typed notes, code snippets (16 sections 6-7, D35).
ALTER TYPE item_type ADD VALUE IF NOT EXISTS 'audio';
ALTER TYPE item_type ADD VALUE IF NOT EXISTS 'note';
ALTER TYPE item_type ADD VALUE IF NOT EXISTS 'snippet';

-- Timeline segments and per-item summary passages (16 section 8).
ALTER TYPE chunk_kind ADD VALUE IF NOT EXISTS 'segment';
ALTER TYPE chunk_kind ADD VALUE IF NOT EXISTS 'summary';

-- Reel / audio details in one document (D26: jsonb, so new fields need no migration):
-- {creator_handle, hashtags[], mentions[], music{track,artist}, location, stats{views,likes,comments,read_at},
--  language, has_music, speakers[], transcript_provider, video_provider, raw_key}
ALTER TABLE items ADD COLUMN source_meta jsonb NOT NULL DEFAULT '{}';
ALTER TABLE items ADD COLUMN original_key text;        -- uploaded file / audio original in object storage
ALTER TABLE items ADD COLUMN first_opened_at timestamptz; -- "saved but never opened" (17 section 5.2)
ALTER TABLE items ADD COLUMN edited_at timestamptz;
CREATE INDEX items_team_published_idx ON items(team_id, published_at DESC);
CREATE INDEX items_source_meta_idx ON items USING gin(source_meta jsonb_path_ops);

-- Speaker label on timeline segments ("Speaker 1"); renames live in items.source_meta.speakers.
ALTER TABLE chunks ADD COLUMN speaker text;

-- Note / snippet edit history (D36: keep old versions).
CREATE TABLE item_edits (
  id          bigserial PRIMARY KEY,
  item_id     uuid NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  team_id     uuid NOT NULL,
  edited_by   text NOT NULL,
  edited_at   timestamptz NOT NULL DEFAULT now(),
  old_text    text NOT NULL
);
CREATE INDEX item_edits_item_idx ON item_edits(team_id, item_id, edited_at DESC);

-- Personal spaces (17 section 7.1, D42): a personal space is a team of one with kind 'personal'.
ALTER TABLE teams ADD COLUMN kind text NOT NULL DEFAULT 'team' CHECK (kind IN ('team','personal'));

-- Provider choices per team (16 sections 4-5, D29/D30). Keys stay in the worker env.
ALTER TABLE team_settings ADD COLUMN audio_provider text NOT NULL DEFAULT 'auto'
  CHECK (audio_provider IN ('auto','elevenlabs','local'));
ALTER TABLE team_settings ADD COLUMN video_provider text NOT NULL DEFAULT 'auto'
  CHECK (video_provider IN ('auto','gemini','local','frames','off'));
ALTER TABLE team_settings ADD COLUMN summaries boolean NOT NULL DEFAULT true;
ALTER TABLE team_settings ADD COLUMN keep_video boolean NOT NULL DEFAULT false; -- D24 default: delete

-- AI topic pages (17 section 4.5), one per map cluster.
CREATE TABLE topic_pages (
  id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  team_id     uuid NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  cluster_id  uuid REFERENCES clusters(id) ON DELETE SET NULL,
  title       text NOT NULL,
  body        text NOT NULL,
  sources     jsonb NOT NULL DEFAULT '[]',   -- [{n, item_id}]
  item_count  int NOT NULL DEFAULT 0,
  updated_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX topic_pages_team_idx ON topic_pages(team_id, updated_at DESC);

-- Daily / weekly recaps (17 section 5.1).
CREATE TABLE recaps (
  id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  team_id       uuid NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  period        text NOT NULL CHECK (period IN ('day','week')),
  period_start  timestamptz NOT NULL,
  period_end    timestamptz NOT NULL,
  body          text NOT NULL,
  sources       jsonb NOT NULL DEFAULT '[]',
  created_at    timestamptz NOT NULL DEFAULT now(),
  UNIQUE (team_id, period, period_start)
);

-- Spaced review cards (17 section 5.3, D40: SM-2).
CREATE TABLE review_cards (
  id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  team_id        uuid NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  user_id        text NOT NULL,
  item_id        uuid NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  question       text NOT NULL,
  answer         text NOT NULL,
  due_at         timestamptz NOT NULL DEFAULT now(),
  interval_days  real NOT NULL DEFAULT 0,
  ease           real NOT NULL DEFAULT 2.5,
  reps           int NOT NULL DEFAULT 0,
  created_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX review_cards_due_idx ON review_cards(team_id, user_id, due_at);

-- Forward-to address (17 section 3.5, D39): mail to save+<token>@<domain> becomes an item.
CREATE TABLE inbound_addresses (
  token       text PRIMARY KEY CHECK (char_length(token) >= 24),
  team_id     uuid NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  user_id     text NOT NULL,
  created_at  timestamptz NOT NULL DEFAULT now(),
  UNIQUE (team_id, user_id)
);
