-- 0011: sign-up, email verification, password reset, sessions, two-factor, audit (docs/18 section 8.1).
-- Additive. Accounts that exist today were created by the owner with tools/create-user.ts, so they count as verified.

ALTER TABLE users ADD COLUMN email_verified_at timestamptz;
UPDATE users SET email_verified_at = created_at WHERE email_verified_at IS NULL;
ALTER TABLE users ADD COLUMN password_changed_at timestamptz;
ALTER TABLE users ADD COLUMN last_login_at timestamptz;
-- Two-factor (TOTP, RFC 6238). The secret is AES-256-GCM sealed by the API (key: APP_ENCRYPTION_KEY); recovery codes
-- are stored only as SHA-256 hashes and each works once. mfa_last_step stops the same 30-second code being used twice.
ALTER TABLE users ADD COLUMN mfa_secret_enc text;
ALTER TABLE users ADD COLUMN mfa_enabled_at timestamptz;
ALTER TABLE users ADD COLUMN mfa_recovery_hashes text[] NOT NULL DEFAULT '{}';
ALTER TABLE users ADD COLUMN mfa_last_step bigint;

-- Where a session came from, for "your devices" and for revoking. Only a truncated network prefix is kept (privacy).
ALTER TABLE sessions ADD COLUMN last_used_at timestamptz;
ALTER TABLE sessions ADD COLUMN ip_prefix text;

-- One-time links: verify an email address, reset a password. Only the SHA-256 of the token is stored.
CREATE TABLE auth_tokens (
  id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id     uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  kind        text NOT NULL CHECK (kind IN ('verify_email', 'reset_password')),
  token_hash  text NOT NULL UNIQUE,
  expires_at  timestamptz NOT NULL,
  used_at     timestamptz,
  created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX auth_tokens_user_idx ON auth_tokens (user_id, kind);

-- Every email the API sends (also the audit trail; with EMAIL_PROVIDER=log it is the only "sending").
CREATE TABLE email_outbox (
  id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  to_email      text NOT NULL,
  kind          text NOT NULL,
  subject       text NOT NULL,
  body          text NOT NULL,
  created_at    timestamptz NOT NULL DEFAULT now(),
  sent_at       timestamptz,
  provider_ref  text,
  error         text
);
CREATE INDEX email_outbox_to_idx ON email_outbox (lower(to_email), created_at DESC);

-- Security-relevant events, per user and per team (the Business plan's audit log reads this).
CREATE TABLE audit_log (
  id          bigserial PRIMARY KEY,
  team_id     uuid,
  user_id     uuid,
  action      text NOT NULL,
  detail      jsonb NOT NULL DEFAULT '{}',
  ip_prefix   text,
  created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX audit_log_user_idx ON audit_log (user_id, created_at DESC);
CREATE INDEX audit_log_team_idx ON audit_log (team_id, created_at DESC);
