-- 0010: model-free visual features per image / video frame (docs/18-saas-plan.md section 5).
-- visual_tags: a small fixed vocabulary computed from the pixels and the OCR text (dark_screen, light_screen,
--   colour_red, timer, text_heavy, ...), so "a black screen with a countdown" is findable without any AI model.
-- visual_caption: the same facts as a short phrase, indexed with the frame's segment text (BM25 + vectors).
-- Additive: new nullable / defaulted columns only.

ALTER TABLE images ADD COLUMN visual_tags text[] NOT NULL DEFAULT '{}';
ALTER TABLE images ADD COLUMN visual_caption text;
CREATE INDEX images_visual_tags_idx ON images USING gin (visual_tags);
