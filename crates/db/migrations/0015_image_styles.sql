-- Where the important part of an image is, as fractions of its width and
-- height. Crops keep it in view.
ALTER TABLE media_file
    ADD COLUMN focal_x real NOT NULL DEFAULT 0.5 CHECK (focal_x BETWEEN 0 AND 1),
    ADD COLUMN focal_y real NOT NULL DEFAULT 0.5 CHECK (focal_y BETWEEN 0 AND 1);

INSERT INTO config (name, data) VALUES
    ('image_style.thumbnail', '{"id": "thumbnail", "label": "Thumbnail", "width": 150, "height": 150, "crop": true}'),
    ('image_style.medium', '{"id": "medium", "label": "Medium", "width": 400, "height": null, "crop": false}'),
    ('image_style.large', '{"id": "large", "label": "Large", "width": 800, "height": null, "crop": false}'),
    ('image_style.wide', '{"id": "wide", "label": "Wide", "width": 1600, "height": null, "crop": false}')
ON CONFLICT DO NOTHING;
