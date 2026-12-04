ALTER TABLE agents ADD COLUMN kind TEXT NOT NULL DEFAULT 'customer'
    CHECK (kind IN ('customer', 'assistant'));

CREATE UNIQUE INDEX ux_agents_assistant ON agents (org_id) WHERE kind = 'assistant';

ALTER TABLE turns ADD COLUMN bucket TEXT NOT NULL DEFAULT 'conversation'
    CHECK (bucket IN ('conversation', 'assistant'));

CREATE TABLE assistant_threads (
    id              TEXT    PRIMARY KEY NOT NULL,
    org_id          TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    user_sub        TEXT    NOT NULL,
    title           TEXT    NOT NULL,
    status          TEXT    NOT NULL DEFAULT 'open'
                    CHECK (status IN ('open', 'archived')),
    conversation_id TEXT    NOT NULL UNIQUE,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    version         INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    FOREIGN KEY (org_id, conversation_id) REFERENCES conversations (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX ix_assistant_threads_owner ON assistant_threads (org_id, user_sub, id);
