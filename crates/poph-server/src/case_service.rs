use poph_store::{Case, Execution, ExecutionStep, Flow, RecordEvent, Store, StoreError};
use poph_types::{AgentId, OrgId, RecordId};
use serde_json::{Value, json};

pub const CASE_EXECUTION_LIMIT: u32 = 500;

pub fn detail(store: &Store, org: OrgId, case_id: RecordId) -> Result<Value, StoreError> {
    let case = store.cases().get(org, case_id)?;
    let no_assistant_anchor = store.agents().no_assistant_anchor(org)?;
    let executions = store
        .executions()
        .from_case(org, case_id, CASE_EXECUTION_LIMIT)?;
    let mut execution_list = Vec::with_capacity(executions.len());
    for execution in &executions {
        let stages = store.executions().stages(org, execution.id)?;
        execution_list.push(execution_json(execution, &stages));
    }
    let allowed_flows: Vec<Value> = store
        .flows()
        .list_from_agent(org, case.agent_id)?
        .iter()
        .map(allowed_flow_json)
        .collect();
    let mut body = case_json(&case, no_assistant_anchor);
    body["executions"] = Value::Array(execution_list);
    body["permissions"] = json!({ "flows_released_to_agent": allowed_flows });
    Ok(body)
}

pub fn case_json(case: &Case, no_assistant_anchor: Option<AgentId>) -> Value {
    let agent_id = (no_assistant_anchor != Some(case.agent_id)).then(|| case.agent_id.to_string());
    json!({
        "id": case.id.to_string(),
        "conversation_id": case.conversation_id.as_ref().map(ToString::to_string),
        "agent_id": agent_id,
        "channel": case.channel,
        "external_peer": case.external_peer,
        "status": case.status,
        "opened_at": case.opened_at,
        "closed_at": case.closed_at,
        "closed_by": case.closed_by,
        "closed_reason": case.closed_reason,
        "version": case.version,
    })
}

pub fn execution_json(execution: &Execution, stages: &[ExecutionStep]) -> Value {
    json!({
        "id": execution.id.to_string(),
        "flow_id": execution.flow_id.to_string(),
        "revision_id": execution.revision_id.to_string(),
        "status": execution.status,
        "current_node": execution.current_node,
        "result": execution.result,
        "end_reason": execution.end_reason,
        "started_at": execution.started_at,
        "completed_at": execution.finished_at,
        "version": execution.version,
        "steps": stages.iter().map(stage_json).collect::<Vec<Value>>(),
    })
}

pub fn stage_json(stage: &ExecutionStep) -> Value {
    json!({
        "node_id": stage.node_id,
        "order": stage.order,
        "status": stage.status,
        "data": parse_stored_json(&stage.data_json),
        "actors_that_acted": stage.acting_actors,
        "entered_at": stage.entered_at,
        "finished_at": stage.completed_at,
    })
}

pub fn allowed_flow_json(flow: &Flow) -> Value {
    json!({
        "id": flow.id.to_string(),
        "slug": flow.slug,
        "name": flow.name,
        "status": flow.status.as_text(),
    })
}

pub fn event_json(event: &RecordEvent) -> Value {
    json!({
        "id": event.id.to_string(),
        "seq": event.seq,
        "kind": event.kind,
        "actor_kind": event.actor_kind,
        "actor_ref": event.actor_ref,
        "execution_id": event.execution_id.as_ref().map(ToString::to_string),
        "payload": parse_stored_json(&event.payload_json),
        "created_at": event.created_at,
    })
}

pub fn parse_stored_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}
