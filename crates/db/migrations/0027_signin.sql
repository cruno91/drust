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

-- Sessions from single sign-on do not need the local second step.
ALTER TABLE sessions ADD COLUMN via_sso boolean NOT NULL DEFAULT false;
