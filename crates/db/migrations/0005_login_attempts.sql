-- Failed logins, and ones still being checked.
CREATE TABLE login_attempts (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name text NOT NULL,
    network text NOT NULL,
    attempted_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX login_attempts_network ON login_attempts (network);
CREATE INDEX login_attempts_time ON login_attempts (attempted_at);
