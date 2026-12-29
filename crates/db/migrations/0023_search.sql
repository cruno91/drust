-- Text that visitors can search. Only the live version of published content
-- has a row, so drafts and unpublished content can never be found.
CREATE TABLE search_index (
    entity_id bigint NOT NULL REFERENCES entity ON DELETE CASCADE,
    langcode text NOT NULL,
    bundle text NOT NULL,
    -- The version that was indexed. A row only counts while it is still the
    -- live one.
    revision_id bigint NOT NULL,
    document tsvector NOT NULL,
    -- Plain text for the snippets, at most 20,000 characters.
    body text NOT NULL,
    PRIMARY KEY (entity_id, langcode)
);

CREATE INDEX search_index_document ON search_index USING gin (document);

-- Content from before the index existed is indexed in the background: the
-- task "queue the search index" notices that the index is incomplete.
