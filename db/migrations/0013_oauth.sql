-- 0013: sign in with Google and GitHub (docs/18 section 8.1). Additive.
-- An identity is "this person at that provider"; one user can have several, a provider identity belongs to one user.
CREATE TABLE oauth_identities (
  provider       text NOT NULL CHECK (provider IN ('google', 'github')),
  subject        text NOT NULL,                      -- the provider's stable user id (never the email)
  user_id        uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  email          text,                               -- as the provider reported it when last used
  created_at     timestamptz NOT NULL DEFAULT now(),
  last_login_at  timestamptz,
  PRIMARY KEY (provider, subject)
);
CREATE INDEX oauth_identities_user_idx ON oauth_identities (user_id);

-- One row per sign-in attempt in progress: protects against forged callbacks (state) and stolen codes (PKCE verifier).
-- The state is stored hashed; the row is deleted the moment it is used or after 10 minutes.
CREATE TABLE oauth_states (
  state_hash  text PRIMARY KEY,
  provider    text NOT NULL,
  verifier    text NOT NULL,
  created_at  timestamptz NOT NULL DEFAULT now(),
  expires_at  timestamptz NOT NULL
);
