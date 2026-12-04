-- Where each version is on its way to being published. Whether it is published
-- follows from that.
ALTER TABLE revision_translation ADD COLUMN state text;
UPDATE revision_translation SET state = CASE WHEN published THEN 'published' ELSE 'draft' END;
ALTER TABLE revision_translation
    ALTER COLUMN state SET NOT NULL,
    ADD CHECK (state IN ('draft', 'review', 'published', 'archived')),
    DROP COLUMN published;
ALTER TABLE revision_translation
    ADD COLUMN published boolean NOT NULL GENERATED ALWAYS AS (state = 'published') STORED,
    -- The path this version has when it is live.
    ADD COLUMN alias text;
UPDATE revision_translation SET alias = path_alias.alias
FROM path_alias JOIN entity ON entity.id = entity_id
WHERE revision_id = current_revision;

-- Why a version was saved.
ALTER TABLE revision ADD COLUMN note text NOT NULL DEFAULT '';

-- Differs from the current revision while a draft is waiting.
ALTER TABLE entity ADD COLUMN latest_revision bigint;
UPDATE entity SET latest_revision = current_revision;
ALTER TABLE entity ADD FOREIGN KEY (id, latest_revision) REFERENCES revision (entity_id, id);
CREATE INDEX entity_waiting ON entity (latest_revision) WHERE latest_revision <> current_revision;
