use poph_flows::ProducedEffect;
use poph_flows::engine::{State as StateEngine, TransitionOutcome as ResultEngine};
use poph_store::{ExecutionState, FlowTransition, TransitionEffect, TransitionEvent};

pub fn state_for_database(state: &StateEngine) -> ExecutionState {
    ExecutionState {
        status: state.status,
        current_node: state.current_node.id().to_owned(),
        data_json: serde_json::Value::Object(state.data.clone()).to_string(),
        acting_actors: state.actors_who_acted.clone(),
        result: state.result.clone(),
        reason: state.reason.clone(),
    }
}

pub fn transition_engine(result: &ResultEngine) -> FlowTransition {
    FlowTransition {
        new_state: state_for_database(&result.new_state),
        events: result.events.iter().map(event_for_database).collect(),
        effects: result.effects.iter().map(effect_of_transition).collect(),
        closes_service: result.ends_service,
        repeated: result.repeated,
        rule_error: result.rule_error,
    }
}

fn event_for_database(event: &poph_flows::engine::Event) -> TransitionEvent {
    TransitionEvent {
        kind: event.kind,
        actor_kind: event.actor,
        payload_json: event.payload.to_string(),
    }
}

pub fn effect_of_transition(produced: &ProducedEffect) -> TransitionEffect {
    let payload = match &produced.effect {
        poph_flows::ir::Effect::MessageToCustomer { text } => {
            serde_json::json!({ "text": text }).to_string()
        }
        poph_flows::ir::Effect::NotifyWhatsApp { to, message } => {
            serde_json::json!({ "to": to, "message": message }).to_string()
        }
        poph_flows::ir::Effect::Forward { department } => {
            serde_json::json!({ "department": department }).to_string()
        }
        poph_flows::ir::Effect::SyncCalendar {
            operation,
            start,
            end,
            title,
            location,
            executor,
        } => serde_json::json!({
            "operation": operation,
            "start": start,
            "end": end,
            "title": title,
            "location": location,
            "executor": executor,
        })
        .to_string(),
        poph_flows::ir::Effect::SendDocument {
            component,
            document,
            message,
            values,
        } => poph_flows::ir::send_document_payload_json(
            component,
            document,
            message.as_deref(),
            values,
        ),
    };
    TransitionEffect {
        key: produced.key.clone(),
        kind: produced.kind().to_owned(),
        payload_json: payload,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_of_each_kind_of_effect() {
        let produced = |effect: poph_flows::ir::Effect| ProducedEffect {
            key: "etapa:collect/0".to_owned(),
            no: "etapa:collect".to_owned(),
            index: 0,
            effect,
        };
        let message_effect =
            effect_of_transition(&produced(poph_flows::ir::Effect::MessageToCustomer {
                text: "I will check.".to_owned(),
            }));
        assert_eq!(message_effect.kind, "message_to_customer");
        assert_eq!(message_effect.key, "etapa:collect/0");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&message_effect.payload_json).expect("JSON"),
            serde_json::json!({ "text": "I will check." })
        );

        let notification =
            effect_of_transition(&produced(poph_flows::ir::Effect::NotifyWhatsApp {
                to: "5511999990000".to_owned(),
                message: "Cliente pediu visita.".to_owned(),
            }));
        assert_eq!(notification.kind, "notify_whatsapp");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&notification.payload_json).expect("JSON"),
            serde_json::json!({ "to": "5511999990000", "message": "Cliente pediu visita." })
        );

        let forward = effect_of_transition(&produced(poph_flows::ir::Effect::Forward {
            department: "Comercial".to_owned(),
        }));
        assert_eq!(forward.kind, "forward");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&forward.payload_json).expect("JSON"),
            serde_json::json!({ "department": "Comercial" })
        );
    }

    #[test]
    fn send_document_payload_matches_the_frozen_contract() {
        use std::collections::BTreeMap;

        use poph_flows::ir::DocumentFieldValue;

        let values = BTreeMap::from([
            (
                "accepted".to_owned(),
                DocumentFieldValue::Mark { value: true },
            ),
            (
                "amount".to_owned(),
                DocumentFieldValue::Number {
                    value: "12.5".to_owned(),
                },
            ),
            ("blank".to_owned(), DocumentFieldValue::Blank),
            (
                "date".to_owned(),
                DocumentFieldValue::Date {
                    value: "2026-12-28".to_owned(),
                },
            ),
            (
                "name".to_owned(),
                DocumentFieldValue::Text {
                    value: "Ana".to_owned(),
                },
            ),
            (
                "yes_no".to_owned(),
                DocumentFieldValue::YesNo { value: true },
            ),
        ]);
        let produced = ProducedEffect {
            key: "component:send:0123456789abcdef".to_owned(),
            no: "component:send".to_owned(),
            index: 0,
            effect: poph_flows::ir::Effect::SendDocument {
                component: "send".to_owned(),
                document: "file_1".to_owned(),
                message: Some("Here it is.".to_owned()),
                values,
            },
        };
        let transition = effect_of_transition(&produced);
        assert_eq!(transition.kind, "send_document");
        assert_eq!(transition.key, "component:send:0123456789abcdef");
        assert_eq!(
            transition.payload_json,
            "{\"component\":\"send\",\"document\":\"file_1\",\"message\":\"Here it is.\",\"values\":{\"accepted\":{\"kind\":\"mark\",\"value\":true},\"amount\":{\"kind\":\"number\",\"value\":\"12.5\"},\"blank\":{\"kind\":\"blank\"},\"date\":{\"kind\":\"date\",\"value\":\"2026-12-28\"},\"name\":{\"kind\":\"text\",\"value\":\"Ana\"},\"yes_no\":{\"kind\":\"yes_no\",\"value\":true}}}"
        );

        let without_message = ProducedEffect {
            key: "component:other:fedcba9876543210".to_owned(),
            no: "component:other".to_owned(),
            index: 0,
            effect: poph_flows::ir::Effect::SendDocument {
                component: "other".to_owned(),
                document: "file_2".to_owned(),
                message: None,
                values: BTreeMap::new(),
            },
        };
        let payload = effect_of_transition(&without_message);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&payload.payload_json).expect("JSON"),
            serde_json::json!({
                "component": "other",
                "document": "file_2",
                "message": null,
                "values": {},
            })
        );
        assert_eq!(
            payload.payload_json,
            "{\"component\":\"other\",\"document\":\"file_2\",\"message\":null,\"values\":{}}"
        );
    }
}
