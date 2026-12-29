-- Old paths that lead to the current one, made by a path change or by hand.
CREATE TABLE redirect (
    -- Starts with /, has no query string and no trailing /.
    source text PRIMARY KEY,
    target_entity bigint REFERENCES entity ON DELETE CASCADE,
    -- A path of this site, or an absolute https address an administrator chose.
    target_path text,
    status smallint NOT NULL DEFAULT 301 CHECK (status IN (301, 302, 307, 308)),
    automatic boolean NOT NULL DEFAULT false,
    created_by bigint REFERENCES users ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((target_entity IS NULL) <> (target_path IS NULL))
);
CREATE INDEX redirect_target_entity ON redirect (target_entity);
CREATE INDEX redirect_target_path ON redirect (target_path);
