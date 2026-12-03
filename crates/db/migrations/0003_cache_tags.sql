CREATE TABLE cache_tags (
    tag text PRIMARY KEY,
    -- The last transaction that changed data with this tag.
    invalidated_by xid8 NOT NULL
);
