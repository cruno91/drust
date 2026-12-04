INSERT INTO config (name, data) VALUES (
    'blocks',
    '[{
        "title": "",
        "region": "header",
        "block_type": "menu",
        "settings": {"menu": "main"},
        "show": {"paths": [], "content_types": [], "roles": []}
    }]'
) ON CONFLICT DO NOTHING;
