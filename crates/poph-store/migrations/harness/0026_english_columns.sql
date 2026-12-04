
DROP INDEX IF EXISTS ix_agent_flows_flow;
DROP INDEX IF EXISTS ux_flow_revisions_number;
DROP TRIGGER IF EXISTS tr_flow_revisions_without_update;
DROP TRIGGER IF EXISTS tr_flow_revisions_without_delete;
DROP INDEX IF EXISTS ux_flow_execution_steps_order;
DROP INDEX IF EXISTS ux_flows_slug;
DROP INDEX IF EXISTS ux_flows_org_id;
DROP INDEX IF EXISTS ix_flows_org_status;

ALTER TABLE flows RENAME TO flows_old;

CREATE TABLE flows (
    id                TEXT    PRIMARY KEY NOT NULL,
    org_id            TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    slug              TEXT    NOT NULL,
    name              TEXT    NOT NULL,
    description       TEXT    NOT NULL DEFAULT '',
    status            TEXT    NOT NULL DEFAULT 'active'
                      CHECK (status IN ('active', 'inactive')),
    draft_source      TEXT    NOT NULL DEFAULT '',
    current_revision  INTEGER CHECK (current_revision IS NULL OR current_revision >= 1),
    version           INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1)
) STRICT;

INSERT INTO flows SELECT * FROM flows_old;

CREATE UNIQUE INDEX ux_flows_slug ON flows (org_id, slug);
CREATE UNIQUE INDEX ux_flows_org_id ON flows (org_id, id);
CREATE INDEX ix_flows_org_status ON flows (org_id, status);

ALTER TABLE agent_flows RENAME TO agent_flows_old;

CREATE TABLE agent_flows (
    org_id      TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    agent_id    TEXT    NOT NULL,
    flow_id     TEXT    NOT NULL,
    released_at INTEGER NOT NULL,
    PRIMARY KEY (org_id, agent_id, flow_id),
    FOREIGN KEY (org_id, agent_id) REFERENCES agents (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, flow_id) REFERENCES flows (org_id, id) ON DELETE CASCADE
) STRICT;

INSERT INTO agent_flows SELECT * FROM agent_flows_old;

DROP TABLE agent_flows_old;

ALTER TABLE flow_revisions RENAME TO flow_revisions_old;

CREATE TABLE flow_revisions (
    id               TEXT    PRIMARY KEY NOT NULL,
    org_id           TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    flow_id          TEXT    NOT NULL,
    number           INTEGER NOT NULL CHECK (number >= 1),
    source           TEXT    NOT NULL,
    source_sha256    TEXT    NOT NULL,
    definition_json  TEXT    NOT NULL,
    schema_version   INTEGER NOT NULL DEFAULT 1 CHECK (schema_version >= 1),
    published_at     INTEGER NOT NULL,
    published_by     TEXT    NOT NULL,
    resolutions_json TEXT    NOT NULL DEFAULT '{}',
    FOREIGN KEY (org_id, flow_id) REFERENCES flows (org_id, id) ON DELETE CASCADE
) STRICT;

INSERT INTO flow_revisions SELECT * FROM flow_revisions_old;

DROP TABLE flow_revisions_old;

ALTER TABLE flow_execution_steps RENAME TO flow_execution_steps_old;

CREATE TABLE flow_execution_steps (
    id                     TEXT    PRIMARY KEY NOT NULL,
    org_id                 TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    execution_id           TEXT    NOT NULL,
    node_id                TEXT    NOT NULL,
    [order]                INTEGER NOT NULL CHECK ([order] >= 1),
    status                 TEXT    NOT NULL DEFAULT 'pending'
                           CHECK (status IN ('pending', 'partial', 'completed')),
    data_json              TEXT    NOT NULL DEFAULT '{}',
    actors_that_acted_json TEXT    NOT NULL DEFAULT '[]',
    entered_at             INTEGER NOT NULL,
    finished_at            INTEGER,
    CHECK ((status = 'completed') = (finished_at IS NOT NULL)),
    FOREIGN KEY (org_id, execution_id) REFERENCES flow_executions (org_id, id) ON DELETE CASCADE
) STRICT;

INSERT INTO flow_execution_steps SELECT * FROM flow_execution_steps_old;

DROP TABLE flow_execution_steps_old;

DROP TABLE flows_old;

CREATE UNIQUE INDEX ux_flow_revisions_number ON flow_revisions (org_id, flow_id, number);
CREATE INDEX ix_agent_flows_flow ON agent_flows (org_id, flow_id);
CREATE UNIQUE INDEX ux_flow_execution_steps_order
    ON flow_execution_steps (org_id, execution_id, [order]);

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
