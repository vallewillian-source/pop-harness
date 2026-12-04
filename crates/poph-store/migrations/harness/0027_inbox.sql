ALTER TABLE conversations ADD COLUMN assignee_id TEXT;
ALTER TABLE conversations ADD COLUMN assigned_at INTEGER;
ALTER TABLE messages ADD COLUMN author_id TEXT;

CREATE TABLE conversation_reads (
    conversation_id      TEXT    NOT NULL,
    actor_id             TEXT    NOT NULL,
    last_read_message_id TEXT,
    updated_at           INTEGER NOT NULL,
    PRIMARY KEY (conversation_id, actor_id),
    FOREIGN KEY (conversation_id) REFERENCES conversations (id) ON DELETE CASCADE
) STRICT;

CREATE TABLE conversation_participants (
    conversation_id TEXT    NOT NULL,
    actor_id        TEXT    NOT NULL,
    role            TEXT    NOT NULL,
    added_at        INTEGER NOT NULL,
    PRIMARY KEY (conversation_id, actor_id),
    FOREIGN KEY (conversation_id) REFERENCES conversations (id) ON DELETE CASCADE
) STRICT;

CREATE TABLE department_memberships (
    org_id        TEXT NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    department_id TEXT NOT NULL,
    actor_id      TEXT NOT NULL,
    PRIMARY KEY (org_id, department_id, actor_id),
    FOREIGN KEY (org_id, department_id) REFERENCES departments (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE org_events (
    seq             INTEGER PRIMARY KEY AUTOINCREMENT,
    org_id          TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    conversation_id TEXT    REFERENCES conversations (id) ON DELETE SET NULL,
    kind            TEXT    NOT NULL,
    payload         TEXT    NOT NULL DEFAULT '{}',
    created_at      INTEGER NOT NULL
) STRICT;

CREATE INDEX ix_org_events_org_seq ON org_events (org_id, seq);

CREATE TABLE push_subscriptions (
    id         TEXT    PRIMARY KEY NOT NULL,
    org_id     TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    actor_id   TEXT    NOT NULL,
    endpoint   TEXT    NOT NULL,
    p256dh     TEXT    NOT NULL,
    auth       TEXT    NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX ux_push_subscriptions_endpoint ON push_subscriptions (org_id, endpoint);

CREATE TABLE audit_log_with_human (
    id          TEXT    PRIMARY KEY NOT NULL,
    org_id      TEXT    REFERENCES orgs (id) ON DELETE SET NULL,
    actor_kind  TEXT    NOT NULL
                CHECK (actor_kind IN ('admin_token', 'system', 'plugin', 'cli', 'matrix_user',
                                      'human')),
    actor_id    TEXT,
    action      TEXT    NOT NULL,
    entity      TEXT    NOT NULL,
    entity_id   TEXT,
    detail_json TEXT    NOT NULL DEFAULT '{}',
    created_at  INTEGER NOT NULL
) STRICT;

INSERT INTO audit_log_with_human
    (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json, created_at)
SELECT id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json, created_at
  FROM audit_log;

DROP TABLE audit_log;
ALTER TABLE audit_log_with_human RENAME TO audit_log;

CREATE INDEX ix_audit_log_time ON audit_log (created_at);
CREATE INDEX ix_audit_log_org ON audit_log (org_id, created_at);
