

CREATE TABLE flows (
    id             TEXT    PRIMARY KEY NOT NULL,
    org_id         TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    slug           TEXT    NOT NULL,
    name           TEXT    NOT NULL,
    description      TEXT    NOT NULL DEFAULT '',
    status         TEXT    NOT NULL DEFAULT 'active'
                   CHECK (status IN ('active', 'inactive')),
    draft_source TEXT    NOT NULL DEFAULT '',
    current_revision  INTEGER CHECK (current_revision IS NULL OR current_revision >= 1),
    version        INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1)
) STRICT;

CREATE UNIQUE INDEX ux_flows_slug ON flows (org_id, slug);
CREATE UNIQUE INDEX ux_flows_org_id ON flows (org_id, id);
CREATE INDEX ix_flows_org_status ON flows (org_id, status);


CREATE TABLE flow_revisions (
    id              TEXT    PRIMARY KEY NOT NULL,
    org_id          TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    flow_id        TEXT    NOT NULL,
    number          INTEGER NOT NULL CHECK (number >= 1),
    source           TEXT    NOT NULL,
    source_sha256    TEXT    NOT NULL,
    definition_json  TEXT    NOT NULL,
    schema_version   INTEGER NOT NULL DEFAULT 1 CHECK (schema_version >= 1),
    published_at    INTEGER NOT NULL,
    published_by   TEXT    NOT NULL,
    resolutions_json TEXT    NOT NULL DEFAULT '{}',
    FOREIGN KEY (org_id, flow_id) REFERENCES flows (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX ux_flow_revisions_number ON flow_revisions (org_id, flow_id, number);

CREATE TRIGGER tr_flow_revisions_without_update
BEFORE UPDATE ON flow_revisions
BEGIN
    SELECT RAISE(ABORT,
        'a published revision is immutable: publish a new revision instead of changing this one');
END;

CREATE TRIGGER tr_flow_revisions_without_delete
BEFORE DELETE ON flow_revisions
WHEN EXISTS (SELECT 1 FROM flows WHERE id = OLD.flow_id)
 AND EXISTS (SELECT 1 FROM orgs WHERE id = OLD.org_id)
BEGIN
    SELECT RAISE(ABORT,
        'a published revision is immutable: delete the flow (with force) instead of the revision');
END;


CREATE TABLE agent_flows (
    org_id      TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    agent_id    TEXT    NOT NULL,
    flow_id    TEXT    NOT NULL,
    released_at INTEGER NOT NULL,
    PRIMARY KEY (org_id, agent_id, flow_id),
    FOREIGN KEY (org_id, agent_id) REFERENCES agents (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, flow_id) REFERENCES flows (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX ix_agent_flows_flow ON agent_flows (org_id, flow_id);


CREATE TABLE flow_executions (
    id            TEXT    PRIMARY KEY NOT NULL,
    org_id        TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    case_id      TEXT    NOT NULL,
    flow_id      TEXT    NOT NULL,
    revision_id    TEXT    NOT NULL,
    status        TEXT    NOT NULL DEFAULT 'ativa'
                  CHECK (status IN ('ativa', 'concluida', 'abandonada', 'falha')),
    current_node      TEXT    NOT NULL,
    data_json    TEXT    NOT NULL DEFAULT '{}',
    result     TEXT,
    end_reason    TEXT,
    started_at   INTEGER NOT NULL,
    completed_at INTEGER,
    version       INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    CHECK ((status = 'ativa') = (completed_at IS NULL)),
    FOREIGN KEY (org_id, case_id) REFERENCES cases (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX ux_flow_executions_active ON flow_executions (case_id)
    WHERE status = 'ativa';
CREATE UNIQUE INDEX ux_flow_executions_org_id ON flow_executions (org_id, id);
CREATE INDEX ix_flow_executions_case ON flow_executions (org_id, case_id, started_at);
CREATE INDEX ix_flow_executions_revision ON flow_executions (org_id, revision_id, status);


CREATE TABLE flow_execution_steps (
    id                     TEXT    PRIMARY KEY NOT NULL,
    org_id                 TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    execution_id            TEXT    NOT NULL,
    node_id                  TEXT    NOT NULL,
    [order]                  INTEGER NOT NULL CHECK ([order] >= 1),
    status                 TEXT    NOT NULL DEFAULT 'pendente'
                           CHECK (status IN ('pendente', 'parcial', 'concluida')),
    data_json             TEXT    NOT NULL DEFAULT '{}',
    actors_that_acted_json TEXT    NOT NULL DEFAULT '[]',
    entered_at              INTEGER NOT NULL,
    finished_at            INTEGER,
    CHECK ((status = 'concluida') = (finished_at IS NOT NULL)),
    FOREIGN KEY (org_id, execution_id) REFERENCES flow_executions (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX ux_flow_execution_steps_order
    ON flow_execution_steps (org_id, execution_id, [order]);


CREATE TABLE flow_effects (
    id                TEXT    PRIMARY KEY NOT NULL,
    org_id            TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    case_id          TEXT    NOT NULL,
    execution_id       TEXT    NOT NULL,
    key             TEXT    NOT NULL,
    kind              TEXT    NOT NULL
                      CHECK (kind IN ('mensagem_ao_cliente', 'notificar_whatsapp',
                                      'encaminhar')),
    payload_json      TEXT    NOT NULL DEFAULT '{}',
    state            TEXT    NOT NULL DEFAULT 'pendente'
                      CHECK (state IN ('pendente', 'enviando', 'enviado', 'falhou')),
    attempts        INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_error       TEXT,
    next_attempt_at INTEGER,
    sent_at        INTEGER,
    created_at        INTEGER NOT NULL,
    CHECK ((state = 'enviado') = (sent_at IS NOT NULL)),
    FOREIGN KEY (org_id, case_id) REFERENCES cases (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, execution_id) REFERENCES flow_executions (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX ux_flow_effects_key ON flow_effects (org_id, execution_id, key);
CREATE INDEX ix_flow_effects_queue ON flow_effects (state, next_attempt_at, created_at);
CREATE INDEX ix_flow_effects_org ON flow_effects (org_id, state, sent_at);


CREATE INDEX ix_cases_org_agent ON cases (org_id, agent_id, opened_at);
