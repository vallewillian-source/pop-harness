CREATE TABLE department_invites (
    id            TEXT    PRIMARY KEY NOT NULL,
    org_id        TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    department_id TEXT    NOT NULL,
    actor_id      TEXT    NOT NULL,
    invited_by    TEXT    NOT NULL,
    created_at    INTEGER NOT NULL,
    FOREIGN KEY (org_id, department_id) REFERENCES departments (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX ux_department_invites_actor
    ON department_invites (org_id, department_id, actor_id);

CREATE INDEX ix_department_invites_actor
    ON department_invites (org_id, actor_id);
