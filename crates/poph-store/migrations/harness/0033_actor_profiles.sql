CREATE TABLE actor_profiles (
    org_id       TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    actor_id     TEXT    NOT NULL,
    display_name TEXT    NOT NULL,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (org_id, actor_id)
) STRICT;
