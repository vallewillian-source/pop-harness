CREATE TABLE actor_offboarding_state (
    org_id      TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    actor_id    TEXT    NOT NULL,
    cutoff_at   INTEGER NOT NULL,
    inactive_at INTEGER,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (org_id, actor_id)
) STRICT;

CREATE TABLE actor_offboarding_events (
    event_id                 TEXT    PRIMARY KEY NOT NULL,
    org_id                   TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    actor_id                 TEXT    NOT NULL,
    cutoff_at                INTEGER NOT NULL,
    memberships_removed      INTEGER NOT NULL,
    invites_expired          INTEGER NOT NULL,
    push_removed             INTEGER NOT NULL,
    conversations_unassigned INTEGER NOT NULL,
    created_at               INTEGER NOT NULL
) STRICT;

CREATE INDEX ix_actor_offboarding_events_actor
    ON actor_offboarding_events (org_id, actor_id, cutoff_at);
