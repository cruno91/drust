INSERT INTO config (name, data) VALUES (
    'menu.main',
    '{
        "id": "main",
        "label": "Main menu",
        "links": [{"label": "Home", "target": {"kind": "url", "value": "/"}, "children": []}]
    }'
) ON CONFLICT DO NOTHING;
