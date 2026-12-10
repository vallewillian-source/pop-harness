CREATE INDEX ix_flow_executions_flow_started
    ON flow_executions (org_id, flow_id, started_at DESC, id DESC);

CREATE INDEX ix_flow_executions_flow_status_started
    ON flow_executions (org_id, flow_id, status, started_at DESC, id DESC);

CREATE INDEX ix_flow_executions_flow_revision_started
    ON flow_executions (org_id, flow_id, revision_id, started_at DESC, id DESC);

CREATE INDEX ix_case_events_execution
    ON case_events (org_id, execution_id, seq);
