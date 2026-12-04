CREATE INDEX ix_cases_org_status_closed_at ON cases (org_id, status, closed_at);

CREATE INDEX ix_flow_executions_org_status_current_node
    ON flow_executions (org_id, status, current_node);
