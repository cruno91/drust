-- Work that runs in the background, tasks that repeat, and the site log.
CREATE TABLE jobs (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind text NOT NULL,
    payload jsonb NOT NULL,
    run_at timestamptz NOT NULL DEFAULT now(),
    attempts integer NOT NULL DEFAULT 0,
    max_attempts integer NOT NULL DEFAULT 5,
    locked_until timestamptz,
    last_error text,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX jobs_due ON jobs (run_at) WHERE attempts < max_attempts;

CREATE TABLE scheduled_tasks (
    name text PRIMARY KEY,
    last_run_at timestamptz,
    last_error text
);

CREATE TABLE log_entries (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at timestamptz NOT NULL DEFAULT now(),
    level text NOT NULL,
    target text NOT NULL,
    message text NOT NULL,
    fields jsonb NOT NULL DEFAULT '{}'
);

CREATE INDEX log_entries_at ON log_entries (at DESC);
