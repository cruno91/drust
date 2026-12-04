CREATE TABLE media_file (
    entity_id bigint PRIMARY KEY REFERENCES entity ON DELETE CASCADE,
    -- Random, so that links cannot be guessed.
    key text NOT NULL UNIQUE,
    extension text NOT NULL,
    bytes bigint NOT NULL,
    -- Only for images.
    width integer,
    height integer,
    CHECK ((width IS NULL) = (height IS NULL))
);
