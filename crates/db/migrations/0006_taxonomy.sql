-- Which current content refers to which terms. Built from the content's fields.
CREATE TABLE entity_ref (
    entity_id bigint NOT NULL REFERENCES entity ON DELETE CASCADE,
    field text NOT NULL,
    target_id bigint NOT NULL REFERENCES entity ON DELETE CASCADE,
    PRIMARY KEY (entity_id, field, target_id)
);

CREATE INDEX entity_ref_target ON entity_ref (target_id);
