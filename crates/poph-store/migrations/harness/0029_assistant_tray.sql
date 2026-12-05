ALTER TABLE audit_log ADD COLUMN via TEXT;

CREATE TABLE assistant_tray_items (
    id             TEXT    PRIMARY KEY NOT NULL,
    org_id         TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    thread_id      TEXT    NOT NULL REFERENCES assistant_threads (id) ON DELETE CASCADE,
    turn_id        TEXT    NOT NULL,
    kind           TEXT    NOT NULL CHECK (kind IN ('ui', 'server')),
    affordance_id  TEXT,
    summary        TEXT    NOT NULL,
    diff           TEXT    NOT NULL DEFAULT '',
    risk           TEXT    NOT NULL CHECK (risk IN ('R1', 'R2', 'R3')),
    destructive    INTEGER NOT NULL DEFAULT 0 CHECK (destructive IN (0, 1)),
    state          TEXT    NOT NULL DEFAULT 'pending'
                   CHECK (state IN ('pending', 'applied', 'stale', 'failed')),
    payload        TEXT    NOT NULL DEFAULT '{}',
    error          TEXT,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    applied_at     INTEGER,
    version        INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1)
) STRICT;

CREATE INDEX ix_assistant_tray_items_thread
    ON assistant_tray_items (org_id, thread_id, state, created_at);

CREATE INDEX ix_assistant_tray_items_owner
    ON assistant_tray_items (org_id, thread_id, id);
