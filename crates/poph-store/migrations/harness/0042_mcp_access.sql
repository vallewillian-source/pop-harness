ALTER TABLE admin_tokens ADD COLUMN access_level TEXT CHECK (access_level IS NULL OR access_level IN ('read','write','admin'));
ALTER TABLE admin_tokens ADD COLUMN audience TEXT NOT NULL DEFAULT 'api' CHECK (audience IN ('api','mcp'));

CREATE TABLE org_mcp_settings (org_id TEXT PRIMARY KEY NOT NULL REFERENCES orgs(id) ON DELETE CASCADE, enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0,1)), toolsets_json TEXT NOT NULL DEFAULT '[]', external_actions TEXT NOT NULL DEFAULT 'confirm_when_supported' CHECK (external_actions IN ('confirm_when_supported','always_confirm','off')), version INTEGER NOT NULL DEFAULT 1, updated_at INTEGER NOT NULL) STRICT;
