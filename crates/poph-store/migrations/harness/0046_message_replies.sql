CREATE TABLE message_replies (
    org_id              TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    message_id          TEXT    NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    conversation_id     TEXT    NOT NULL,
    quoted_message_id   TEXT    REFERENCES messages (id) ON DELETE SET NULL,
    integration_id      TEXT,
    chat_key            TEXT,
    quoted_external_id  TEXT,
    scope               TEXT    NOT NULL
                        CHECK (scope IN ('conversation', 'chat', 'elsewhere')),
    author_kind         TEXT    NOT NULL
                        CHECK (author_kind IN ('contact', 'agent', 'member', 'account', 'participant', 'unknown')),
    author_id           TEXT,
    author_name         TEXT,
    kind                TEXT    NOT NULL
                        CHECK (kind IN ('text', 'image', 'video', 'gif', 'sticker', 'voice', 'audio',
                                        'document', 'location', 'contact', 'poll', 'other')),
    text                TEXT    NOT NULL DEFAULT '',
    duration_ms         INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    file_name           TEXT,
    mime                TEXT,
    protected           INTEGER NOT NULL DEFAULT 0 CHECK (protected IN (0, 1)),
    thumb_mime          TEXT,
    thumb_data          TEXT,
    delivery            TEXT    CHECK (delivery IS NULL OR delivery IN ('pending', 'sent', 'skipped')),
    created_at          INTEGER NOT NULL,
    PRIMARY KEY (org_id, message_id),
    FOREIGN KEY (org_id, conversation_id) REFERENCES conversations (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX ix_message_replies_quoted ON message_replies (org_id, quoted_message_id);
CREATE INDEX ix_message_replies_pending
    ON message_replies (org_id, integration_id, chat_key, quoted_external_id);
