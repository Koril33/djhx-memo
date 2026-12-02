-- Legacy tokens retain the original text-only grant. Only a successful new
-- issue/rotation opts the issued token into the current-note image boundary.
ALTER TABLE note_share_states ADD COLUMN image_grant INTEGER NOT NULL DEFAULT 0 CHECK(image_grant IN(0,1));
