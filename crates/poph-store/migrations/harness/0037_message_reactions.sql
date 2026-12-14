
ALTER TABLE outbox ADD COLUMN message_id TEXT REFERENCES messages (id) ON DELETE SET NULL;
ALTER TABLE messages ADD COLUMN reactions_revision INTEGER NOT NULL DEFAULT 0
    CHECK (reactions_revision >= 0);

CREATE TABLE message_channel_refs (
    org_id          TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    integration_id  TEXT    NOT NULL,
    chat_key        TEXT    NOT NULL,
    chat_alias      TEXT,
    external_id     TEXT    NOT NULL,
    conversation_id TEXT    NOT NULL,
    message_id      TEXT    NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    remote_jid      TEXT,
    from_me         INTEGER NOT NULL DEFAULT 0 CHECK (from_me IN (0, 1)),
    participant     TEXT,
    part_seq        INTEGER NOT NULL DEFAULT 0 CHECK (part_seq >= 0),
    created_at      INTEGER NOT NULL,
    PRIMARY KEY (org_id, integration_id, chat_key, external_id),
    FOREIGN KEY (org_id, conversation_id) REFERENCES conversations (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE INDEX ix_message_channel_refs_message ON message_channel_refs (org_id, message_id);
CREATE INDEX ix_message_channel_refs_conversation ON message_channel_refs (org_id, conversation_id);
CREATE INDEX ix_message_channel_refs_chat ON message_channel_refs (org_id, integration_id, chat_key);

CREATE TABLE message_reactions (
    org_id             TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    integration_id     TEXT    NOT NULL,
    chat_key           TEXT    NOT NULL,
    target_external_id TEXT    NOT NULL,
    reactor_key        TEXT    NOT NULL,
    message_id         TEXT    REFERENCES messages (id) ON DELETE CASCADE,
    reactor_kind       TEXT    NOT NULL CHECK (reactor_kind IN ('account', 'contact', 'participant')),
    reactor_alias      TEXT,
    reactor_name       TEXT,
    emoji              TEXT    NOT NULL DEFAULT '',
    source_ts_ms       INTEGER NOT NULL CHECK (source_ts_ms >= 0),
    ts_precision       TEXT    NOT NULL CHECK (ts_precision IN ('s', 'ms')),
    source_event_id    TEXT,
    operator_actor_id  TEXT,
    operator_name      TEXT,
    updated_at         INTEGER NOT NULL,
    PRIMARY KEY (org_id, integration_id, chat_key, target_external_id, reactor_key)
) STRICT;

CREATE INDEX ix_message_reactions_message ON message_reactions (org_id, message_id);
CREATE INDEX ix_message_reactions_updated ON message_reactions (org_id, updated_at);

CREATE TABLE message_reaction_events (
    org_id             TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    integration_id     TEXT    NOT NULL,
    chat_key           TEXT    NOT NULL,
    source_event_id    TEXT    NOT NULL,
    reactor_key        TEXT    NOT NULL,
    target_external_id TEXT    NOT NULL,
    emoji              TEXT    NOT NULL,
    source_ts_ms       INTEGER NOT NULL CHECK (source_ts_ms >= 0),
    ts_precision       TEXT    NOT NULL CHECK (ts_precision IN ('s', 'ms')),
    created_at         INTEGER NOT NULL,
    PRIMARY KEY (org_id, integration_id, chat_key, source_event_id, reactor_key)
) STRICT;

CREATE INDEX ix_message_reaction_events_created ON message_reaction_events (org_id, created_at);

CREATE TABLE message_reaction_pending (
    org_id             TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    integration_id     TEXT    NOT NULL,
    chat_key           TEXT    NOT NULL,
    chat_alias         TEXT,
    target_external_id TEXT    NOT NULL,
    reactor_key        TEXT    NOT NULL,
    reactor_kind       TEXT    NOT NULL CHECK (reactor_kind IN ('account', 'contact', 'participant')),
    reactor_alias      TEXT,
    reactor_name       TEXT,
    emoji              TEXT    NOT NULL DEFAULT '',
    source_ts_ms       INTEGER NOT NULL CHECK (source_ts_ms >= 0),
    ts_precision       TEXT    NOT NULL CHECK (ts_precision IN ('s', 'ms')),
    source_event_id    TEXT    NOT NULL,
    operator_actor_id  TEXT,
    operator_name      TEXT,
    created_at         INTEGER NOT NULL,
    expires_at         INTEGER NOT NULL,
    PRIMARY KEY (org_id, integration_id, chat_key, target_external_id, reactor_key)
) STRICT;

CREATE INDEX ix_message_reaction_pending_expiry ON message_reaction_pending (org_id, expires_at);
CREATE INDEX ix_message_reaction_pending_target
    ON message_reaction_pending (org_id, integration_id, chat_key, target_external_id);

CREATE TABLE message_reaction_dirty_chats (
    org_id         TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    integration_id TEXT    NOT NULL,
    chat_key       TEXT    NOT NULL,
    marked_at      INTEGER NOT NULL,
    PRIMARY KEY (org_id, integration_id, chat_key)
) STRICT;

CREATE INDEX ix_message_reaction_dirty_chats_marked
    ON message_reaction_dirty_chats (org_id, marked_at);

INSERT OR IGNORE INTO message_channel_refs
    (org_id, integration_id, chat_key, chat_alias, external_id, conversation_id, message_id,
     remote_jid, from_me, participant, part_seq, created_at)
SELECT m.org_id,
       c.integration_id,
       c.external_peer,
       CASE WHEN c.external_peer LIKE '%@lid' THEN c.external_peer END,
       m.external_id,
       m.conversation_id,
       m.id,
       NULL,
       CASE
           WHEN m.origin = 'device' THEN 1
           WHEN m.direction = 'in' THEN COALESCE((
               SELECT CASE
                          WHEN json_valid(i.payload_json)
                               AND json_type(i.payload_json,
                                             '$.channel.metadata.from_me') IN ('true', 'false')
                          THEN json_extract(i.payload_json, '$.channel.metadata.from_me')
                          ELSE 0
                      END
                 FROM inbox i
                WHERE i.org_id = m.org_id
                  AND i.integration_id = c.integration_id
                  AND i.external_message_id = m.external_id
                LIMIT 1), 0)
           ELSE 0
       END,
       NULL,
       0,
       m.created_at
  FROM messages m
  JOIN conversations c ON c.org_id = m.org_id AND c.id = m.conversation_id
 WHERE c.channel = 'whatsapp'
   AND c.integration_id IS NOT NULL
   AND c.external_peer IS NOT NULL
   AND m.external_id IS NOT NULL
   AND m.external_id <> ''
   AND ((m.direction = 'in' AND m.origin <> 'human')
        OR (m.direction = 'out' AND m.origin = 'device'))
 ORDER BY m.created_at, m.id;

INSERT OR IGNORE INTO message_channel_refs
    (org_id, integration_id, chat_key, chat_alias, external_id, conversation_id, message_id,
     remote_jid, from_me, participant, part_seq, created_at)
SELECT m.org_id,
       c.integration_id,
       c.external_peer,
       CASE WHEN c.external_peer LIKE '%@lid' THEN c.external_peer END,
       o.external_message_id,
       m.conversation_id,
       m.id,
       NULL,
       1,
       NULL,
       o.seq,
       m.created_at
  FROM messages m
  JOIN conversations c ON c.org_id = m.org_id AND c.id = m.conversation_id
  JOIN outbox o ON o.org_id = m.org_id AND o.conversation_id = m.conversation_id
               AND o.turn_id = m.turn_id
               AND o.external_message_id IS NOT NULL
               AND o.external_message_id <> ''
 WHERE c.channel = 'whatsapp'
   AND c.integration_id IS NOT NULL
   AND c.external_peer IS NOT NULL
   AND m.direction = 'out'
   AND m.origin IN ('agent', 'human')
   AND (SELECT count(*) FROM outbox o2
         WHERE o2.org_id = m.org_id AND o2.turn_id = m.turn_id
           AND o2.external_message_id IS NOT NULL) = 1
   AND (SELECT count(*) FROM messages m2
         WHERE m2.org_id = m.org_id AND m2.turn_id = m.turn_id) = 1
 ORDER BY m.created_at, m.id;

UPDATE outbox
   SET message_id = (
       SELECT m.id
         FROM messages m
        WHERE m.org_id = outbox.org_id
          AND m.turn_id = outbox.turn_id
          AND m.conversation_id = outbox.conversation_id
          AND m.direction = 'out'
          AND m.origin IN ('agent', 'human'))
 WHERE message_id IS NULL
   AND turn_id IS NOT NULL
   AND (SELECT count(*)
          FROM messages m2
         WHERE m2.org_id = outbox.org_id
           AND m2.turn_id = outbox.turn_id) = 1
   AND (SELECT count(*)
          FROM outbox o2
         WHERE o2.org_id = outbox.org_id
           AND o2.turn_id = outbox.turn_id) = 1;
