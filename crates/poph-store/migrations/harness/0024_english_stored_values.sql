ALTER TABLE cases RENAME TO cases_old;
ALTER TABLE flow_executions RENAME TO flow_executions_old;

CREATE TABLE cases (
    id              TEXT    PRIMARY KEY NOT NULL,
    org_id          TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    conversation_id TEXT    REFERENCES conversations (id) ON DELETE SET NULL,
    agent_id        TEXT    NOT NULL,
    channel         TEXT    NOT NULL,
    external_peer   TEXT,
    status          TEXT    NOT NULL DEFAULT 'open'
                    CHECK (status IN ('open', 'closed')),
    opened_at       INTEGER NOT NULL,
    closed_at       INTEGER,
    closed_by       TEXT
                    CHECK (closed_by IN ('customer', 'agent', 'attendant', 'admin', 'flow',
                                         'system', 'migration')),
    closed_reason   TEXT,
    version         INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    CHECK ((status = 'closed') = (closed_at IS NOT NULL)),
    CHECK ((status = 'closed') = (closed_by IS NOT NULL))
) STRICT;

INSERT INTO cases
    (id, org_id, conversation_id, agent_id, channel, external_peer, status, opened_at,
     closed_at, closed_by, closed_reason, version)
SELECT id, org_id, conversation_id, agent_id, channel, external_peer, status, opened_at,
       closed_at,
       CASE closed_by
           WHEN 'cliente' THEN 'customer'
           WHEN 'agente' THEN 'agent'
           WHEN 'atendente' THEN 'attendant'
           WHEN 'admin' THEN 'admin'
           WHEN 'fluxo' THEN 'flow'
           WHEN 'sistema' THEN 'system'
           WHEN 'migracao' THEN 'migration'
           ELSE closed_by
       END,
       closed_reason, version
  FROM cases_old;

CREATE UNIQUE INDEX ux_cases_org_id_tmp ON cases (org_id, id);

CREATE TABLE flow_executions (
    id              TEXT    PRIMARY KEY NOT NULL,
    org_id          TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    case_id         TEXT    NOT NULL,
    flow_id         TEXT    NOT NULL,
    revision_id     TEXT    NOT NULL,
    status          TEXT    NOT NULL DEFAULT 'active'
                    CHECK (status IN ('active', 'completed', 'abandoned', 'failed')),
    current_node    TEXT    NOT NULL,
    data_json       TEXT    NOT NULL DEFAULT '{}',
    result          TEXT,
    end_reason      TEXT,
    started_at      INTEGER NOT NULL,
    completed_at    INTEGER,
    version         INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    CHECK ((status = 'active') = (completed_at IS NULL)),
    FOREIGN KEY (org_id, case_id) REFERENCES cases (org_id, id) ON DELETE CASCADE
) STRICT;

INSERT INTO flow_executions
    (id, org_id, case_id, flow_id, revision_id, status, current_node, data_json, result,
     end_reason, started_at, completed_at, version)
SELECT id, org_id, case_id, flow_id, revision_id,
       CASE status
           WHEN 'ativa' THEN 'active'
           WHEN 'concluida' THEN 'completed'
           WHEN 'abandonada' THEN 'abandoned'
           WHEN 'falha' THEN 'failed'
           ELSE status
       END,
       current_node, data_json, result, end_reason, started_at, completed_at, version
  FROM flow_executions_old;

CREATE UNIQUE INDEX ux_flow_executions_org_id_tmp ON flow_executions (org_id, id);

CREATE TABLE flow_execution_steps_new (
    id                     TEXT    PRIMARY KEY NOT NULL,
    org_id                 TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    execution_id           TEXT    NOT NULL,
    node_id                  TEXT    NOT NULL,
    [order]                INTEGER NOT NULL CHECK ([order] >= 1),
    status                 TEXT    NOT NULL DEFAULT 'pending'
                           CHECK (status IN ('pending', 'partial', 'completed')),
    data_json              TEXT    NOT NULL DEFAULT '{}',
    actors_that_acted_json TEXT    NOT NULL DEFAULT '[]',
    entered_at             INTEGER NOT NULL,
    finished_at            INTEGER,
    CHECK ((status = 'completed') = (finished_at IS NOT NULL)),
    FOREIGN KEY (org_id, execution_id) REFERENCES flow_executions (org_id, id) ON DELETE CASCADE
) STRICT;

INSERT INTO flow_execution_steps_new
    (id, org_id, execution_id, node_id, [order], status, data_json, actors_that_acted_json,
     entered_at, finished_at)
SELECT id, org_id, execution_id, node_id, [order],
       CASE status
           WHEN 'pendente' THEN 'pending'
           WHEN 'parcial' THEN 'partial'
           WHEN 'concluida' THEN 'completed'
           ELSE status
       END,
       data_json, actors_that_acted_json, entered_at, finished_at
  FROM flow_execution_steps;

DROP TABLE flow_execution_steps;
ALTER TABLE flow_execution_steps_new RENAME TO flow_execution_steps;

CREATE TABLE flow_effects_new (
    id                TEXT    PRIMARY KEY NOT NULL,
    org_id            TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    case_id           TEXT    NOT NULL,
    execution_id      TEXT    NOT NULL,
    key               TEXT    NOT NULL,
    kind              TEXT    NOT NULL
                      CHECK (kind IN ('message_to_customer', 'notify_whatsapp', 'forward',
                                      'sync_calendar', 'schedule_transition')),
    payload_json      TEXT    NOT NULL DEFAULT '{}',
    state             TEXT    NOT NULL DEFAULT 'pending'
                      CHECK (state IN ('pending', 'sending', 'sent', 'failed')),
    attempts          INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_error        TEXT,
    next_attempt_at   INTEGER,
    sent_at           INTEGER,
    created_at        INTEGER NOT NULL,
    CHECK ((state = 'sent') = (sent_at IS NOT NULL)),
    FOREIGN KEY (org_id, case_id) REFERENCES cases (org_id, id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, execution_id) REFERENCES flow_executions (org_id, id) ON DELETE CASCADE
) STRICT;

INSERT INTO flow_effects_new
    (id, org_id, case_id, execution_id, key, kind, payload_json, state, attempts, last_error,
     next_attempt_at, sent_at, created_at)
SELECT id, org_id, case_id, execution_id, key,
       CASE kind
           WHEN 'mensagem_ao_cliente' THEN 'message_to_customer'
           WHEN 'notificar_whatsapp' THEN 'notify_whatsapp'
           WHEN 'encaminhar' THEN 'forward'
           WHEN 'sincronizar_agenda' THEN 'sync_calendar'
           WHEN 'agendar_transicao' THEN 'schedule_transition'
           ELSE kind
       END,
       payload_json,
       CASE state
           WHEN 'pendente' THEN 'pending'
           WHEN 'enviando' THEN 'sending'
           WHEN 'enviado' THEN 'sent'
           WHEN 'falhou' THEN 'failed'
           ELSE state
       END,
       attempts, last_error, next_attempt_at, sent_at, created_at
  FROM flow_effects;

DROP TABLE flow_effects;
ALTER TABLE flow_effects_new RENAME TO flow_effects;

CREATE TABLE case_events_new (
    id                 TEXT    PRIMARY KEY NOT NULL,
    org_id             TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    case_id            TEXT    NOT NULL,
    execution_id       TEXT,
    seq                INTEGER NOT NULL CHECK (seq >= 1),
    kind               TEXT    NOT NULL
                       CHECK (kind IN ('case_opened', 'flow_started', 'step_entered',
                                       'fields_filled', 'action_executed', 'decision_resolved',
                                       'step_completed', 'effect_created', 'effect_sent',
                                       'effect_failed', 'execution_completed',
                                       'execution_abandoned', 'execution_failed',
                                       'service_transferred', 'case_closed')),
    actor_kind         TEXT    NOT NULL
                       CHECK (actor_kind IN ('agent', 'attendant', 'system', 'jev', 'admin')),
    actor_ref          TEXT,
    payload_json       TEXT    NOT NULL DEFAULT '{}',
    idempotency_key    TEXT,
    created_at         INTEGER NOT NULL,
    FOREIGN KEY (org_id, case_id) REFERENCES cases (org_id, id) ON DELETE CASCADE
) STRICT;

INSERT INTO case_events_new
    (id, org_id, case_id, execution_id, seq, kind, actor_kind, actor_ref, payload_json,
     idempotency_key, created_at)
SELECT id, org_id, case_id, execution_id, seq,
       CASE kind
           WHEN 'ficha_aberta' THEN 'case_opened'
           WHEN 'fluxo_iniciado' THEN 'flow_started'
           WHEN 'etapa_entrou' THEN 'step_entered'
           WHEN 'campos_preenchidos' THEN 'fields_filled'
           WHEN 'acao_executada' THEN 'action_executed'
           WHEN 'decisao_resolvida' THEN 'decision_resolved'
           WHEN 'etapa_concluida' THEN 'step_completed'
           WHEN 'efeito_criado' THEN 'effect_created'
           WHEN 'efeito_enviado' THEN 'effect_sent'
           WHEN 'efeito_falhou' THEN 'effect_failed'
           WHEN 'execucao_concluida' THEN 'execution_completed'
           WHEN 'execucao_abandonada' THEN 'execution_abandoned'
           WHEN 'execucao_falhou' THEN 'execution_failed'
           WHEN 'atendimento_transferido' THEN 'service_transferred'
           WHEN 'ficha_fechada' THEN 'case_closed'
           ELSE kind
       END,
       CASE actor_kind
           WHEN 'agente' THEN 'agent'
           WHEN 'atendente' THEN 'attendant'
           WHEN 'sistema' THEN 'system'
           WHEN 'jev' THEN 'jev'
           WHEN 'admin' THEN 'admin'
           ELSE actor_kind
       END,
       actor_ref, payload_json, idempotency_key, created_at
  FROM case_events;

DROP TABLE case_events;
ALTER TABLE case_events_new RENAME TO case_events;

CREATE TABLE matrix_failure_notices_new (
    org_id        TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    outbox_id     TEXT    NOT NULL REFERENCES outbox (id) ON DELETE CASCADE,
    outcome       TEXT    NOT NULL CHECK (outcome IN ('notified', 'without_room', 'refused')),
    reason        TEXT    NOT NULL CHECK (length(reason) BETWEEN 1 AND 64),
    registered_at INTEGER NOT NULL,
    PRIMARY KEY (org_id, outbox_id)
) STRICT;

INSERT INTO matrix_failure_notices_new (org_id, outbox_id, outcome, reason, registered_at)
SELECT org_id, outbox_id,
       CASE outcome
           WHEN 'avisado' THEN 'notified'
           WHEN 'sem_sala' THEN 'without_room'
           WHEN 'recusado' THEN 'refused'
           ELSE outcome
       END,
       reason, registered_at
  FROM matrix_failure_notices;

DROP TABLE matrix_failure_notices;
ALTER TABLE matrix_failure_notices_new RENAME TO matrix_failure_notices;

DROP TABLE flow_executions_old;
DROP TABLE cases_old;

DROP INDEX ux_flow_executions_org_id_tmp;
DROP INDEX ux_cases_org_id_tmp;

CREATE UNIQUE INDEX ux_cases_conversation ON cases (conversation_id);
CREATE INDEX ix_cases_org_status ON cases (org_id, status, opened_at);
CREATE UNIQUE INDEX ux_cases_org_id ON cases (org_id, id);
CREATE INDEX ix_cases_org_agent ON cases (org_id, agent_id, opened_at);
CREATE INDEX ix_cases_org_status_closed_at ON cases (org_id, status, closed_at);

CREATE TRIGGER site_no_case BEFORE INSERT ON cases
    WHEN NEW.channel = 'site' OR EXISTS (
        SELECT 1 FROM conversations WHERE id = NEW.conversation_id AND channel = 'site'
    )
    BEGIN
        SELECT RAISE(ABORT, 'a site conversation does not allow a case');
    END;

CREATE UNIQUE INDEX ux_flow_executions_active ON flow_executions (case_id)
    WHERE status = 'active';
CREATE UNIQUE INDEX ux_flow_executions_org_id ON flow_executions (org_id, id);
CREATE INDEX ix_flow_executions_case ON flow_executions (org_id, case_id, started_at);
CREATE INDEX ix_flow_executions_revision ON flow_executions (org_id, revision_id, status);
CREATE INDEX ix_flow_executions_org_status_current_node
    ON flow_executions (org_id, status, current_node);

CREATE UNIQUE INDEX ux_flow_execution_steps_order
    ON flow_execution_steps (org_id, execution_id, [order]);

CREATE UNIQUE INDEX ux_flow_effects_key ON flow_effects (org_id, execution_id, key);
CREATE INDEX ix_flow_effects_queue ON flow_effects (state, next_attempt_at, created_at);
CREATE INDEX ix_flow_effects_org ON flow_effects (org_id, state, sent_at);

CREATE UNIQUE INDEX ux_case_events_seq ON case_events (case_id, seq);
CREATE UNIQUE INDEX ux_case_events_idem ON case_events (case_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL;
