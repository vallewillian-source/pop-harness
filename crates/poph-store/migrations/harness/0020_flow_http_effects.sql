
CREATE TABLE flow_effects_new (
    id                TEXT    PRIMARY KEY NOT NULL,
    org_id            TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    case_id          TEXT    NOT NULL,
    execution_id       TEXT    NOT NULL,
    key             TEXT    NOT NULL,
    kind              TEXT    NOT NULL
                      CHECK (kind IN ('mensagem_ao_cliente', 'notificar_whatsapp',
                                      'encaminhar', 'sincronizar_agenda',
                                      'agendar_transicao')),
    payload_json      TEXT    NOT NULL DEFAULT '{}',
    state            TEXT    NOT NULL DEFAULT 'pendente'
                      CHECK (state IN ('pendente', 'enviando', 'enviado', 'falhou')),
    attempts        INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_error       TEXT,
    next_attempt_at INTEGER,
    sent_at        INTEGER,
    created_at        INTEGER NOT NULL,
    CHECK ((state = 'enviado') = (sent_at IS NOT NULL)),
    FOREIGN KEY (org_id, case_id) REFERENCES cases (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, execution_id) REFERENCES flow_executions (org_id, id) ON DELETE CASCADE
) STRICT;

INSERT INTO flow_effects_new
    (id, org_id, case_id, execution_id, key, kind, payload_json, state, attempts,
     last_error, next_attempt_at, sent_at, created_at)
SELECT id, org_id, case_id, execution_id, key, kind, payload_json, state, attempts,
       last_error, next_attempt_at, sent_at, created_at
  FROM flow_effects;

DROP TABLE flow_effects;
ALTER TABLE flow_effects_new RENAME TO flow_effects;

CREATE UNIQUE INDEX ux_flow_effects_key ON flow_effects (org_id, execution_id, key);
CREATE INDEX ix_flow_effects_queue ON flow_effects (state, next_attempt_at, created_at);
CREATE INDEX ix_flow_effects_org ON flow_effects (org_id, state, sent_at);
