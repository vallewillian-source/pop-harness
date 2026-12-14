CREATE TABLE contact_avatars (
    org_id            TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    integration_id    TEXT    NOT NULL REFERENCES integrations (id) ON DELETE CASCADE,
    kind              TEXT    NOT NULL CHECK (kind IN ('contact', 'account')),
    identity_key      TEXT    NOT NULL,
    state             TEXT    NOT NULL CHECK (state IN ('ready', 'absent', 'failed')),
    sha256            TEXT,
    mime              TEXT,
    size_bytes        INTEGER,
    width             INTEGER,
    height            INTEGER,
    version           TEXT,
    source            TEXT    CHECK (source IN ('stored', 'live')),
    fetched_at        INTEGER,
    valid_until       INTEGER,
    refresh_after     INTEGER,
    next_attempt_at   INTEGER,
    failures          INTEGER NOT NULL DEFAULT 0 CHECK (failures >= 0),
    last_error        TEXT,
    lease_until       INTEGER,
    requested_at      INTEGER NOT NULL,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    PRIMARY KEY (org_id, integration_id, kind, identity_key)
) STRICT;

CREATE INDEX ix_contact_avatars_requested ON contact_avatars (org_id, requested_at);
CREATE INDEX ix_contact_avatars_valid_until ON contact_avatars (valid_until);
