ALTER TABLE agents ADD COLUMN avatar_sha256 TEXT;
ALTER TABLE agents ADD COLUMN avatar_mime TEXT
    CHECK (avatar_mime IS NULL OR avatar_mime IN ('image/png', 'image/jpeg', 'image/webp'));
ALTER TABLE agents ADD COLUMN avatar_size_bytes INTEGER
    CHECK (avatar_size_bytes IS NULL OR avatar_size_bytes > 0);
ALTER TABLE agents ADD COLUMN avatar_version TEXT;
ALTER TABLE agents ADD COLUMN avatar_border_color TEXT
    CHECK (avatar_border_color IS NULL OR avatar_border_color IN (
        'blue', 'cyan', 'teal', 'emerald', 'amber', 'orange', 'rose', 'indigo'
    ));

CREATE INDEX ix_agents_avatar_sha256
    ON agents (org_id, avatar_sha256)
    WHERE avatar_sha256 IS NOT NULL;
