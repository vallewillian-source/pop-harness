

CREATE TABLE cases (
    id              TEXT    PRIMARY KEY NOT NULL,
    org_id          TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    conversation_id TEXT    REFERENCES conversations (id) ON DELETE SET NULL,
    agent_id        TEXT    NOT NULL,
    channel           TEXT    NOT NULL,
    external_peer    TEXT,
    status          TEXT    NOT NULL DEFAULT 'open'
                    CHECK (status IN ('open', 'closed')),
    opened_at       INTEGER NOT NULL,
    closed_at      INTEGER,
    closed_by     TEXT
                    CHECK (closed_by IN ('cliente', 'agente', 'atendente', 'admin', 'fluxo',
                                           'sistema', 'migracao')),
    closed_reason  TEXT,
    version         INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    CHECK ((status = 'closed') = (closed_at IS NOT NULL)),
    CHECK ((status = 'closed') = (closed_by IS NOT NULL))
) STRICT;

CREATE UNIQUE INDEX ux_cases_conversation ON cases (conversation_id);
CREATE INDEX ix_cases_org_status ON cases (org_id, status, opened_at);
CREATE UNIQUE INDEX ux_cases_org_id ON cases (org_id, id);


CREATE TABLE case_events (
    id                 TEXT    PRIMARY KEY NOT NULL,
    org_id             TEXT    NOT NULL REFERENCES orgs (id) ON DELETE CASCADE,
    case_id           TEXT    NOT NULL,
    execution_id        TEXT,
    seq                INTEGER NOT NULL CHECK (seq >= 1),
    tipo               TEXT    NOT NULL
                       CHECK (tipo IN ('ficha_aberta', 'fluxo_iniciado', 'etapa_entrou',
                                       'campos_preenchidos', 'acao_executada',
                                       'decisao_resolvida', 'etapa_concluida', 'efeito_criado',
                                       'efeito_enviado', 'efeito_falhou', 'execucao_concluida',
                                       'execucao_abandonada', 'execucao_falhou',
                                       'atendimento_transferido', 'ficha_fechada')),
    actor_kind          TEXT    NOT NULL
                       CHECK (actor_kind IN ('agente', 'atendente', 'sistema', 'jev', 'admin')),
    actor_ref           TEXT,
    payload_json       TEXT    NOT NULL DEFAULT '{}',
    idempotency_key TEXT,
    created_at         INTEGER NOT NULL,
    FOREIGN KEY (org_id, case_id) REFERENCES cases (org_id, id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX ux_case_events_seq ON case_events (case_id, seq);
CREATE UNIQUE INDEX ux_case_events_idem ON case_events (case_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL;


INSERT INTO cases
    (id, org_id, conversation_id, agent_id, channel, external_peer, status, opened_at, closed_at,
     closed_by, closed_reason, version)
SELECT
    lower(
        substr(printf('%012x', max(c.created_at, 0)), 1, 8) || '-' ||
        substr(printf('%012x', max(c.created_at, 0)), 9, 4) || '-7' ||
        substr(hex(randomblob(2)), 1, 3) || '-' ||
        substr('89ab', 1 + (random() & 3), 1) || substr(hex(randomblob(2)), 1, 3) || '-' ||
        hex(randomblob(6))
    ),
    c.org_id,
    c.id,
    c.agent_id,
    c.channel,
    c.external_peer,
    CASE WHEN c.status = 'closed' THEN 'closed' ELSE 'open' END,
    c.created_at,
    CASE WHEN c.status = 'closed' THEN c.updated_at END,
    CASE WHEN c.status = 'closed' THEN 'migracao' END,
    CASE WHEN c.status = 'closed'
         THEN 'the conversation was already closed when the case was created' END,
    1
  FROM conversations c
 WHERE NOT EXISTS (SELECT 1 FROM cases f WHERE f.conversation_id = c.id);
