-- The project was renamed from Rustpal to drust. Sites that still have the
-- default name from 0011_site.sql get the new one; renamed sites are left alone.
UPDATE config SET data = jsonb_set(data, '{name}', '"drust"')
WHERE name = 'site' AND data->>'name' = 'Rustpal';
