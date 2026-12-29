-- Scheduled changes of state, and links that show a draft to people outside
-- the site.

CREATE TABLE scheduled_transition (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    entity_id bigint NOT NULL REFERENCES entity ON DELETE CASCADE,
    -- The version that was approved. A newer draft is not published by accident.
    revision_id bigint NOT NULL REFERENCES revision ON DELETE CASCADE,
    -- A transition of the workflow, or `published` and `draft` without one.
    transition text NOT NULL,
    run_at timestamptz NOT NULL,
    scheduled_by bigint REFERENCES users ON DELETE SET NULL,
    state text NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting', 'done', 'failed')),
    outcome text,
    finished_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX scheduled_transition_due ON scheduled_transition (run_at) WHERE state = 'waiting';
CREATE INDEX scheduled_transition_entity ON scheduled_transition (entity_id);

CREATE TABLE preview_link (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Only the hash of the token is stored.
    token_hash bytea NOT NULL UNIQUE,
    entity_id bigint NOT NULL REFERENCES entity ON DELETE CASCADE,
    created_by bigint REFERENCES users ON DELETE SET NULL,
    kind text NOT NULL DEFAULT 'share' CHECK (kind IN ('share', 'headless')),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX preview_link_entity ON preview_link (entity_id);
