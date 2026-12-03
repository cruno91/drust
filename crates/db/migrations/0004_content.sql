-- Site configuration, such as content types.
CREATE TABLE config (
    name text PRIMARY KEY,
    data jsonb NOT NULL
);

CREATE TABLE entity (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    uuid uuid NOT NULL UNIQUE DEFAULT gen_random_uuid(),
    entity_type text NOT NULL,
    bundle text NOT NULL,
    owner_id bigint REFERENCES users ON DELETE SET NULL,
    current_revision bigint,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX entity_recent ON entity (entity_type, created_at DESC);
CREATE INDEX entity_owner ON entity (owner_id);

CREATE TABLE revision (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    entity_id bigint NOT NULL REFERENCES entity ON DELETE CASCADE,
    author_id bigint REFERENCES users ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (entity_id, id)
);

CREATE INDEX revision_author ON revision (author_id);

-- An entity can only point at one of its own revisions.
ALTER TABLE entity ADD FOREIGN KEY (id, current_revision) REFERENCES revision (entity_id, id);

CREATE TABLE revision_translation (
    revision_id bigint NOT NULL REFERENCES revision ON DELETE CASCADE,
    langcode text NOT NULL,
    title text NOT NULL,
    published boolean NOT NULL,
    fields jsonb NOT NULL,
    PRIMARY KEY (revision_id, langcode)
);

CREATE TABLE path_alias (
    alias text PRIMARY KEY,
    entity_id bigint NOT NULL UNIQUE REFERENCES entity ON DELETE CASCADE
);
