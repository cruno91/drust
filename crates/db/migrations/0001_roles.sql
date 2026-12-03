CREATE TABLE roles (
    id text PRIMARY KEY CHECK (id ~ '^[a-z0-9_]+$'),
    label text NOT NULL,
    -- Administrator roles have every permission.
    is_admin boolean NOT NULL DEFAULT false,
    CHECK (NOT (is_admin AND id IN ('anonymous', 'authenticated')))
);

CREATE TABLE role_permissions (
    role_id text NOT NULL REFERENCES roles ON DELETE CASCADE,
    permission text NOT NULL,
    PRIMARY KEY (role_id, permission)
);

INSERT INTO roles (id, label) VALUES
    ('anonymous', 'Anonymous user'),
    ('authenticated', 'Authenticated user');
