ALTER TABLE users
    ADD COLUMN email text,
    ADD COLUMN fields jsonb NOT NULL DEFAULT '{}',
    -- Where a person who registered themselves is: 'unverified' until they follow
    -- the link in the email, then 'pending' while an administrator has to approve
    -- them. Empty for everyone else, so that blocking someone is not undone by an
    -- old link.
    ADD COLUMN signup text CHECK (signup IN ('unverified', 'pending'));
CREATE UNIQUE INDEX users_email ON users (lower(email));

-- Single-use links for resetting a password, confirming an email address when
-- registering, or confirming a new one. `data` is the new address for 'email'.
CREATE TABLE account_links (
    token_hash bytea PRIMARY KEY,
    user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    purpose text NOT NULL CHECK (purpose IN ('reset', 'verify', 'email')),
    data text,
    expires_at timestamptz NOT NULL
);
CREATE INDEX account_links_user ON account_links (user_id);

INSERT INTO config (name, data)
VALUES ('accounts', '{"registration": "admins_only", "fields": []}')
ON CONFLICT DO NOTHING;
