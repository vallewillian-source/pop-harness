CREATE INDEX ix_messages_human_turn ON messages (org_id, turn_id) WHERE origin = 'human';

CREATE TABLE matrix_failure_notices (
    org_id        TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    outbox_id     TEXT    NOT NULL REFERENCES outbox (id) ON DELETE CASCADE,
    outcome      TEXT    NOT NULL CHECK (outcome IN ('avisado', 'sem_sala', 'recusado')),
    reason        TEXT    NOT NULL CHECK (length(reason) BETWEEN 1 AND 64),
    registered_at INTEGER NOT NULL,
    PRIMARY KEY (org_id, outbox_id)
) STRICT;
