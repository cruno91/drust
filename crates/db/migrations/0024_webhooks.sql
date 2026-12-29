-- Webhooks are a table and not configuration, so that their secrets never
-- appear in export files.
CREATE TABLE webhook (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    label text NOT NULL CHECK (label <> ''),
    url text NOT NULL,
    -- Names such as 'content.published'.
    events text[] NOT NULL,
    -- Empty means every content type.
    content_types text[] NOT NULL DEFAULT '{}',
    -- Signs requests. Encrypted with SECRET_KEY: the nonce, then the ciphertext.
    secret bytea NOT NULL,
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE webhook_delivery (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    webhook_id bigint NOT NULL REFERENCES webhook ON DELETE CASCADE,
    -- What was sent.
    event jsonb NOT NULL,
    -- NULL when there was no response.
    status integer,
    error text,
    duration_ms integer,
    at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX webhook_delivery_recent ON webhook_delivery (webhook_id, at DESC);
