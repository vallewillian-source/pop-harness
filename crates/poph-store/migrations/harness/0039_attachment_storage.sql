ALTER TABLE attachments ADD COLUMN stored_at INTEGER;

CREATE INDEX ix_attachments_unstored ON attachments (created_at) WHERE stored_at IS NULL;
