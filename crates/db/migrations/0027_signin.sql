-- Two-factor login and single sign-on. Everything here points at users with
-- ON DELETE CASCADE, because accounts are removed with a plain DELETE.

-- The secret is sealed with SECRET_KEY: it has to be readable to check codes.
CREATE TABLE user_totp (
    user_id bigint PRIMARY KEY REFERENCES users ON DELETE CASCADE,
    secret bytea NOT NULL,
    confirmed_at timestamptz,
    -- The last time step that was used, so a code cannot be used twice.
    last_step bigint NOT NULL DEFAULT 0
);

CREATE TABLE recovery_code (
    user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    code_hash bytea NOT NULL,
    used_at timestamptz,
    PRIMARY KEY (user_id, code_hash)
);

-- A correct password that still needs a code. Stored by hash, like sessions.
CREATE TABLE login_challenge (
    token_hash bytea PRIMARY KEY,
    user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    expires_at timestamptz NOT NULL,
    attempts integer NOT NULL DEFAULT 0
);

-- Wrong codes for an account, from any address. Too many in a short time
-- refuse the code step for that account, however many addresses are used.
CREATE TABLE code_failure (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    failed_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX code_failure_user ON code_failure (user_id, failed_at);

-- Sessions from single sign-on do not need the local second step.
ALTER TABLE sessions ADD COLUMN via_sso boolean NOT NULL DEFAULT false;

-- Single sign-on with OpenID Connect. Providers are set up by administrators.
-- They are not part of an export, because of the secret.
CREATE TABLE oidc_provider (
    id text PRIMARY KEY,
    label text NOT NULL,
    issuer text NOT NULL,
    client_id text NOT NULL,
    -- Sealed with SECRET_KEY. Missing for a client without a secret.
    client_secret bytea,
    enabled boolean NOT NULL DEFAULT true,
    -- Whether someone the provider says owns an email address may sign in to
    -- the local account with that address. Off unless an administrator trusts
    -- the provider to verify addresses.
    link_by_email boolean NOT NULL DEFAULT false
);

-- One row for each sign-in in progress, found by the hash of its state. The
-- nonce and the PKCE verifier have to be read again, so they are sealed.
CREATE TABLE oidc_login (
    state_hash bytea PRIMARY KEY,
    provider text NOT NULL REFERENCES oidc_provider ON DELETE CASCADE,
    secret bytea NOT NULL,
    -- Set when a person who is logged in links the account to the provider.
    link_user_id bigint REFERENCES users ON DELETE CASCADE,
    -- Where it was started, so that one network cannot fill the table.
    network text NOT NULL,
    expires_at timestamptz NOT NULL
);
CREATE INDEX oidc_login_network ON oidc_login (network, expires_at);

-- Which account belongs to whom at which provider.
CREATE TABLE user_identity (
    provider text NOT NULL REFERENCES oidc_provider ON DELETE CASCADE,
    subject text NOT NULL,
    user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    PRIMARY KEY (provider, subject)
);
-- An account has one identity at each provider, also when two links race.
CREATE UNIQUE INDEX user_identity_user ON user_identity (provider, user_id);
