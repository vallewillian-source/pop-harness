CREATE TABLE pop_flow_publications (
    id              TEXT    PRIMARY KEY NOT NULL,
    org_id          TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    actor_key       TEXT    NOT NULL,
    actor_kind      TEXT    NOT NULL,
    actor_id        TEXT,
    operation_id    TEXT    NOT NULL,
    flow_id         TEXT    NOT NULL,
    revision_id     TEXT    NOT NULL,
    revision_number INTEGER NOT NULL CHECK (revision_number >= 1),
    source_sha256   TEXT    NOT NULL,
    request_digest  TEXT    NOT NULL,
    outcome         TEXT    NOT NULL CHECK (outcome IN ('created', 'updated')),
    receipt_json    TEXT    NOT NULL,
    created_at      INTEGER NOT NULL,
    FOREIGN KEY (org_id, flow_id) REFERENCES flows (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX ux_pop_flow_publications_key
    ON pop_flow_publications (org_id, actor_key, operation_id);

CREATE INDEX ix_pop_flow_publications_flow
    ON pop_flow_publications (org_id, flow_id);
