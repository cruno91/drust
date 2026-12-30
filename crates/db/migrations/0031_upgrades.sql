-- What `drust upgrade` has done: the modules a site has installed, the SQL and
-- Rust updates of modules that have run, and a history of upgrades. drust's own
-- migrations stay in _sqlx_migrations.
CREATE TABLE installed_modules (
    id text PRIMARY KEY,
    -- `installing` until the module's SQL and its install code have run, so
    -- that an upgrade that stops half-way installs it again.
    state text NOT NULL CHECK (state IN ('installing', 'installed')),
    installed_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE applied_updates (
    module text NOT NULL REFERENCES installed_modules (id) ON DELETE CASCADE,
    kind text NOT NULL CHECK (kind IN ('schema', 'update')),
    id text NOT NULL,
    -- SHA-256 of the SQL, for schema only, so that edited files are noticed.
    checksum bytea,
    applied_at timestamptz NOT NULL DEFAULT now(),
    duration_ms integer NOT NULL DEFAULT 0,
    PRIMARY KEY (module, kind, id),
    CHECK ((kind = 'schema') = (checksum IS NOT NULL))
);

CREATE TABLE upgrades (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    started_at timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    drust_version text NOT NULL,
    outcome text NOT NULL DEFAULT 'running' CHECK (outcome IN ('running', 'done', 'failed')),
    steps jsonb NOT NULL DEFAULT '[]'
);
