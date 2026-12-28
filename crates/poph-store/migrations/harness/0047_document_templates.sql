CREATE UNIQUE INDEX ux_file_library_org_id ON file_library (org_id, id);
CREATE UNIQUE INDEX ux_flow_revisions_org_id ON flow_revisions (org_id, id);
CREATE UNIQUE INDEX ux_attachments_org_id ON attachments (org_id, id);

CREATE TABLE flow_effects_new (
    id                TEXT    PRIMARY KEY NOT NULL,
    org_id            TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    case_id           TEXT    NOT NULL,
    execution_id      TEXT    NOT NULL,
    key               TEXT    NOT NULL,
    kind              TEXT    NOT NULL
                      CHECK (kind IN ('message_to_customer', 'notify_whatsapp', 'forward',
                                      'sync_calendar', 'schedule_transition', 'send_document')),
    payload_json      TEXT    NOT NULL DEFAULT '{}',
    state             TEXT    NOT NULL DEFAULT 'pending'
                      CHECK (state IN ('pending', 'sending', 'sent', 'failed')),
    attempts          INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_error        TEXT,
    next_attempt_at   INTEGER,
    sent_at           INTEGER,
    created_at        INTEGER NOT NULL,
    CHECK ((state = 'sent') = (sent_at IS NOT NULL)),
    FOREIGN KEY (org_id, case_id) REFERENCES cases (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, execution_id) REFERENCES flow_executions (org_id, id) ON DELETE CASCADE
) STRICT;

INSERT INTO flow_effects_new
    (id, org_id, case_id, execution_id, key, kind, payload_json, state, attempts,
     last_error, next_attempt_at, sent_at, created_at)
SELECT id, org_id, case_id, execution_id, key, kind, payload_json, state, attempts,
       last_error, next_attempt_at, sent_at, created_at
  FROM flow_effects;

DROP TABLE flow_effects;
ALTER TABLE flow_effects_new RENAME TO flow_effects;

CREATE UNIQUE INDEX ux_flow_effects_key ON flow_effects (org_id, execution_id, key);
CREATE INDEX ix_flow_effects_queue ON flow_effects (state, next_attempt_at, created_at);
CREATE INDEX ix_flow_effects_org ON flow_effects (org_id, state, sent_at);

CREATE TABLE document_templates (
    org_id      TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    file_id     TEXT    NOT NULL,
    version     INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    status      TEXT    NOT NULL DEFAULT 'ready'
                CHECK (status IN ('ready', 'unsupported')),
    reason      TEXT
                CHECK (reason IS NULL OR reason IN ('encrypted', 'damaged', 'not_pdf',
                                                    'too_many_pages')),
    signed      INTEGER NOT NULL DEFAULT 0 CHECK (signed IN (0, 1)),
    pages_json  TEXT    NOT NULL DEFAULT '[]',
    fields_json TEXT    NOT NULL DEFAULT '[]',
    updated_by  TEXT    NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    CHECK ((status = 'unsupported') = (reason IS NOT NULL)),
    PRIMARY KEY (org_id, file_id),
    FOREIGN KEY (org_id, file_id) REFERENCES file_library (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE flow_revision_documents (
    org_id       TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    revision_id  TEXT    NOT NULL,
    component_id TEXT    NOT NULL,
    file_id      TEXT    NOT NULL,
    sha256       TEXT    NOT NULL,
    name         TEXT    NOT NULL,
    fields_json  TEXT    NOT NULL DEFAULT '[]',
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (org_id, revision_id, component_id),
    FOREIGN KEY (org_id, revision_id) REFERENCES flow_revisions (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX ix_flow_revision_documents_file
    ON flow_revision_documents (org_id, file_id);

CREATE TABLE document_links (
    org_id        TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    code_hash     TEXT    NOT NULL,
    attachment_id TEXT    NOT NULL,
    created_at    INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL,
    CHECK (expires_at > created_at),
    PRIMARY KEY (org_id, code_hash),
    FOREIGN KEY (org_id, attachment_id) REFERENCES attachments (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX ux_document_links_code_hash ON document_links (code_hash);
CREATE INDEX ix_document_links_expires ON document_links (expires_at);
