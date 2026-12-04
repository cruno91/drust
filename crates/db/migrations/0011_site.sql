INSERT INTO config (name, data) VALUES ('site', '{"name": "Rustpal", "front_page": null}')
ON CONFLICT DO NOTHING;
