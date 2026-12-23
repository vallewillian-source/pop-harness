ALTER TABLE attachments ADD COLUMN declared_size INTEGER CHECK (declared_size IS NULL OR declared_size >= 0);
