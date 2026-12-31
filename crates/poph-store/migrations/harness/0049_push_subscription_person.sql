ALTER TABLE push_subscriptions
    ADD COLUMN person_eligible INTEGER NOT NULL DEFAULT 1
        CHECK (person_eligible IN (0, 1));
