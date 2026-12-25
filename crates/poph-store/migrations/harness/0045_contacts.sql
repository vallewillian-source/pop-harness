CREATE TABLE channel_contacts (
    id                    TEXT    PRIMARY KEY NOT NULL,
    org_id                TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    integration_id        TEXT    NOT NULL REFERENCES integrations (id) ON DELETE CASCADE,
    external_key          TEXT    NOT NULL,
    line_phone            TEXT,
    line_phone_at         INTEGER,
    phone                 TEXT,
    alias                 TEXT,
    address_book_name     TEXT,
    address_book_name_at  INTEGER,
    business_name         TEXT,
    business_name_at      INTEGER,
    profile_name          TEXT,
    profile_name_at       INTEGER,
    display_name          TEXT    NOT NULL,
    letter                TEXT    NOT NULL,
    sort_key              TEXT    NOT NULL,
    details_json          TEXT    NOT NULL DEFAULT '{}',
    details_at            INTEGER,
    first_seen_at         INTEGER NOT NULL,
    last_seen_at          INTEGER NOT NULL,
    first_contact_at      INTEGER,
    last_contact_at       INTEGER,
    created_at            INTEGER NOT NULL,
    updated_at            INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX ux_channel_contacts_key ON channel_contacts (org_id, integration_id, external_key);
CREATE INDEX ix_channel_contacts_order ON channel_contacts (org_id, integration_id, letter, sort_key, id);
CREATE INDEX ix_channel_contacts_alias ON channel_contacts (org_id, integration_id, alias);
CREATE INDEX ix_channel_contacts_phone ON channel_contacts (org_id, integration_id, phone);

CREATE TABLE channel_contact_sync (
    org_id             TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    integration_id     TEXT    NOT NULL REFERENCES integrations (id) ON DELETE CASCADE,
    state              TEXT    NOT NULL DEFAULT 'never' CHECK (state IN ('never', 'syncing', 'ok', 'error')),
    paused             INTEGER NOT NULL DEFAULT 0 CHECK (paused IN (0, 1)),
    ignore_before      INTEGER,
    last_sync_at       INTEGER,
    last_completed_at  INTEGER,
    total              INTEGER NOT NULL DEFAULT 0 CHECK (total >= 0),
    hidden             INTEGER NOT NULL DEFAULT 0 CHECK (hidden >= 0),
    error_code         TEXT,
    lease_until        INTEGER,
    lease_owner        TEXT,
    requested_at       INTEGER,
    last_event_at      INTEGER,
    created_at         INTEGER NOT NULL DEFAULT 0,
    updated_at         INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (org_id, integration_id)
) STRICT;

CREATE TABLE org_contacts (
    id               TEXT    PRIMARY KEY NOT NULL,
    org_id           TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    identity         TEXT    NOT NULL,
    phone            TEXT,
    name             TEXT    NOT NULL,
    letter           TEXT    NOT NULL,
    sort_key         TEXT    NOT NULL,
    first_contact_at INTEGER NOT NULL,
    last_contact_at  INTEGER NOT NULL,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX ux_org_contacts_identity ON org_contacts (org_id, identity);
CREATE UNIQUE INDEX ux_org_contacts_org_id ON org_contacts (org_id, id);
CREATE INDEX ix_org_contacts_order ON org_contacts (org_id, letter, sort_key, id);

CREATE TABLE org_contact_origins (
    id                TEXT    PRIMARY KEY NOT NULL,
    org_id            TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    org_contact_id    TEXT    NOT NULL,
    integration_id    TEXT    REFERENCES integrations (id) ON DELETE SET NULL,
    external_key      TEXT    NOT NULL,
    label             TEXT    NOT NULL,
    kind              TEXT    NOT NULL DEFAULT '',
    first_contact_at  INTEGER NOT NULL,
    last_contact_at   INTEGER NOT NULL,
    FOREIGN KEY (org_id, org_contact_id) REFERENCES org_contacts (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX ux_org_contact_origins_live
    ON org_contact_origins (org_id, org_contact_id, integration_id, external_key)
    WHERE integration_id IS NOT NULL;
CREATE INDEX ix_org_contact_origins_channel ON org_contact_origins (org_id, integration_id, external_key);
CREATE INDEX ix_org_contact_origins_contact ON org_contact_origins (org_id, org_contact_id);
