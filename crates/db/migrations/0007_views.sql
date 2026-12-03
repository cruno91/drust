-- A path leads to either content or a view.
ALTER TABLE path_alias ALTER COLUMN entity_id DROP NOT NULL;
ALTER TABLE path_alias ADD COLUMN view text UNIQUE;
ALTER TABLE path_alias ADD CHECK (num_nonnulls(entity_id, view) = 1);
