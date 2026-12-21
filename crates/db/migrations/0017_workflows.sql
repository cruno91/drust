-- Custom workflows. The states of content were four fixed ones; now they are
-- the states of a workflow, which is configuration.

-- The workflow that moderated content types have used until now. Editing
-- content could always save it as a draft, in review or published, wherever it
-- was, so those transitions start from every state.
INSERT INTO config (name, data) VALUES ('workflow.editorial', $json$
{
  "id": "editorial",
  "label": "Editorial",
  "initial": "draft",
  "states": [
    { "id": "draft", "label": "Draft", "published": false, "live": false },
    { "id": "review", "label": "Needs review", "published": false, "live": false },
    { "id": "published", "label": "Published", "published": true, "live": true },
    { "id": "archived", "label": "Archived", "published": false, "live": true }
  ],
  "transitions": [
    { "id": "create_draft", "label": "Save as draft",
      "from": ["draft", "review", "published", "archived"], "to": "draft" },
    { "id": "submit", "label": "Send for review",
      "from": ["draft", "review", "published", "archived"], "to": "review" },
    { "id": "send_back", "label": "Send back to draft", "from": ["review"], "to": "draft" },
    { "id": "publish", "label": "Publish",
      "from": ["draft", "review", "published", "archived"], "to": "published" },
    { "id": "archive", "label": "Archive", "from": ["published"], "to": "archived" },
    { "id": "restore", "label": "Restore as draft", "from": ["archived"], "to": "draft" }
  ]
}
$json$::jsonb) ON CONFLICT (name) DO NOTHING;

-- Content types choose a workflow instead of being moderated or not.
UPDATE config
SET data = (data - 'moderated') || jsonb_build_object('workflow', 'editorial')
WHERE starts_with(name, 'content_type.') AND data -> 'moderated' = 'true'::jsonb;
UPDATE config SET data = data - 'moderated'
WHERE starts_with(name, 'content_type.') AND data ? 'moderated';

-- Only the workflow knows which states are published, so it is stored with
-- each version rather than worked out from the state.
ALTER TABLE revision_translation DROP COLUMN published;
ALTER TABLE revision_translation ADD COLUMN published boolean;
UPDATE revision_translation SET published = (state = 'published');
ALTER TABLE revision_translation ALTER COLUMN published SET NOT NULL;
ALTER TABLE revision_translation DROP CONSTRAINT IF EXISTS revision_translation_state_check;

-- Using a transition needs its own permission. Whoever could edit content
-- could save drafts and send content for review; publishing and archiving had
-- permissions of their own.
INSERT INTO role_permissions (role_id, permission)
SELECT DISTINCT role_id, 'use editorial transition ' || transition
FROM role_permissions,
    (VALUES ('create_draft'), ('submit'), ('send_back'), ('restore')) AS transitions (transition)
WHERE permission ~ '^(create|edit)( (any|own))? [a-z0-9_]+ content$'
ON CONFLICT DO NOTHING;
-- Whoever could publish could also send content back, without editing it.
INSERT INTO role_permissions (role_id, permission)
SELECT DISTINCT role_id, 'use editorial transition ' || transition
FROM role_permissions, (VALUES ('create_draft'), ('send_back')) AS transitions (transition)
WHERE permission = 'publish content'
ON CONFLICT DO NOTHING;
UPDATE role_permissions SET permission = 'use editorial transition publish'
WHERE permission = 'publish content'
    AND NOT EXISTS (
        SELECT FROM role_permissions AS other
        WHERE other.role_id = role_permissions.role_id
            AND other.permission = 'use editorial transition publish');
UPDATE role_permissions SET permission = 'use editorial transition archive'
WHERE permission = 'archive content'
    AND NOT EXISTS (
        SELECT FROM role_permissions AS other
        WHERE other.role_id = role_permissions.role_id
            AND other.permission = 'use editorial transition archive');
DELETE FROM role_permissions WHERE permission IN ('publish content', 'archive content');
