ALTER TABLE integrations ADD COLUMN owner_actor_id TEXT;

CREATE INDEX ix_integrations_owner
    ON integrations (org_id, owner_actor_id)
    WHERE owner_actor_id IS NOT NULL;
