-- Team settings for LLM features (decision D1: the team picks the provider in the web app).
-- API keys are NOT stored here; they stay in the worker's environment (.env).
-- Every query on this table MUST filter by team_id (docs/architecture/12-security.md).
CREATE TABLE team_settings (
  team_id             uuid PRIMARY KEY REFERENCES teams(id) ON DELETE CASCADE,
  llm_provider        text CHECK (llm_provider IN ('openai','anthropic','gemini','ollama')),
  llm_model           text CHECK (char_length(llm_model) BETWEEN 1 AND 200),
  -- Reels: describe sampled frames with the vision model (one extra LLM call per frame).
  frame_descriptions  boolean NOT NULL DEFAULT false,
  updated_by          text,
  updated_at          timestamptz NOT NULL DEFAULT now(),
  CHECK ((llm_provider IS NULL) = (llm_model IS NULL))
);

-- Chunks written from frame descriptions. ADD VALUE is allowed inside a transaction (PG 12+)
-- as long as the new value is not used in the same transaction.
ALTER TYPE chunk_kind ADD VALUE IF NOT EXISTS 'visual';
