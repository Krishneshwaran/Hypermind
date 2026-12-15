-- 0012: plans, subscriptions, usage metering (docs/18-saas-plan.md section 8.3, 8.5).
-- Entitlements belong to a space (teams row: a team or a personal space). A space without a subscription row is on
-- the free plan. Prices and limits are placeholders until the owner decides them (D46); change them with UPDATE plans.
-- Additive only.

CREATE TABLE plans (
  id                  text PRIMARY KEY,
  name                text NOT NULL,
  description         text NOT NULL DEFAULT '',
  monthly_price_cents integer,                  -- NULL = not sold online (contact us)
  currency            text NOT NULL DEFAULT 'usd',
  limits              jsonb NOT NULL,           -- per-month quotas; -1 = unlimited
  features            jsonb NOT NULL DEFAULT '[]',
  stripe_price_id     text,                     -- set from STRIPE_PRICE_<PLAN> at startup
  sort                integer NOT NULL DEFAULT 0,
  public              boolean NOT NULL DEFAULT true
);

INSERT INTO plans (id, name, description, monthly_price_cents, limits, features, sort) VALUES
 ('free', 'Free', 'Try it on your own: a private space and a few friends.', 0,
  '{"items_per_month":50,"storage_mb":500,"ask_per_month":20,"video_minutes_per_month":10,"members":3,"mcp_calls_per_month":200}',
  '["Private space","Search, recall and time travel","Browser extension"]', 0),
 ('pro', 'Pro', 'For one person who wants to remember everything.', 900,
  '{"items_per_month":2000,"storage_mb":10240,"ask_per_month":500,"video_minutes_per_month":300,"members":3,"mcp_calls_per_month":5000}',
  '["Everything in Free","Reels, video and audio understanding","Ask with every AI provider","Export and import"]', 1),
 ('team', 'Team', 'A shared memory for a small team and its AI coding tools.', 2900,
  '{"items_per_month":10000,"storage_mb":51200,"ask_per_month":3000,"video_minutes_per_month":1200,"members":15,"mcp_calls_per_month":50000}',
  '["Everything in Pro","Shared spaces for up to 15 people","MCP tokens for AI coding tools","Priority processing"]', 2),
 ('business', 'Business', 'Single sign-on, audit log, longer retention, support with a response time.', NULL,
  '{"items_per_month":-1,"storage_mb":-1,"ask_per_month":-1,"video_minutes_per_month":-1,"members":-1,"mcp_calls_per_month":-1}',
  '["Everything in Team","Audit log","Single sign-on (coming)","Data residency options"]', 3);

CREATE TABLE subscriptions (
  team_id                 uuid PRIMARY KEY REFERENCES teams(id) ON DELETE CASCADE,
  plan_id                 text NOT NULL REFERENCES plans(id),
  status                  text NOT NULL CHECK (status IN ('active', 'trialing', 'past_due', 'canceled', 'incomplete')),
  stripe_customer_id      text,
  stripe_subscription_id  text UNIQUE,
  current_period_start    timestamptz,
  current_period_end      timestamptz,
  cancel_at_period_end    boolean NOT NULL DEFAULT false,
  trial_ends_at           timestamptz,
  past_due_since          timestamptz,
  updated_at              timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX subscriptions_customer_idx ON subscriptions (stripe_customer_id);

-- One row per metered thing that happened. Quotas are sums over the billing period; the table is also the cost
-- ledger (item_id and meta say what it was spent on).
CREATE TABLE usage_events (
  id           bigserial PRIMARY KEY,
  team_id      uuid NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  user_id      text,
  kind         text NOT NULL CHECK (kind IN ('item_saved', 'ask_question', 'mcp_call', 'video_minutes', 'vision_call')),
  quantity     numeric NOT NULL DEFAULT 1 CHECK (quantity >= 0),
  item_id      uuid,
  meta         jsonb NOT NULL DEFAULT '{}',
  occurred_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX usage_events_team_kind_idx ON usage_events (team_id, kind, occurred_at DESC);

-- Webhook deliveries already handled (providers retry; handling must be idempotent).
CREATE TABLE billing_events (
  id           text PRIMARY KEY,
  type         text NOT NULL,
  received_at  timestamptz NOT NULL DEFAULT now(),
  payload      jsonb NOT NULL
);
