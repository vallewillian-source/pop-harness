ALTER TABLE conversations ADD COLUMN personal_owner_id TEXT;
ALTER TABLE conversations ADD COLUMN last_outbound_at INTEGER;
ALTER TABLE conversations ADD COLUMN assistant_after_first_message INTEGER NOT NULL DEFAULT 0 CHECK (assistant_after_first_message IN (0, 1));

CREATE INDEX ix_conversations_integration_peer_status
    ON conversations (org_id, integration_id, external_peer, status);
CREATE INDEX ix_conversations_personal_owner
    ON conversations (org_id, personal_owner_id);

UPDATE conversations
   SET personal_owner_id = (
       SELECT i.owner_actor_id
         FROM integrations i
        WHERE i.org_id = conversations.org_id
          AND i.id = conversations.integration_id
   )
 WHERE personal_owner_id IS NULL
   AND integration_id IS NOT NULL;

WITH latest_outbound AS (
    SELECT org_id, conversation_id, MAX(stamp) AS stamp
      FROM (
          SELECT org_id, conversation_id, COALESCE(sent_at, created_at) AS stamp
            FROM outbox
           WHERE state IN ('sent', 'sending')
             AND kind IN ('text', 'file')
          UNION ALL
          SELECT org_id, conversation_id, created_at AS stamp
            FROM messages
           WHERE direction = 'out'
             AND origin = 'device'
      )
     GROUP BY org_id, conversation_id
)
UPDATE conversations
   SET last_outbound_at = (
       SELECT stamp
         FROM latest_outbound
        WHERE latest_outbound.org_id = conversations.org_id
          AND latest_outbound.conversation_id = conversations.id
   )
 WHERE last_outbound_at IS NULL;
