use poph_flows::ProducedEffect;
use poph_flows::engine::{Estado as StateEngine, Resultado as ResultEngine};
use poph_store::{ExecutionState, FlowTransition, TransitionEffect, TransitionEvent};

pub fn state_for_database(estado: &StateEngine) -> ExecutionState {
    ExecutionState {
        status: estado.status,
        no_atual: estado.no_atual.id().to_owned(),
        dados_json: serde_json::Value::Object(estado.data.clone()).to_string(),
        acting_actors: estado.actors_who_acted.clone(),
        result: estado.result.clone(),
        reason: estado.motivo.clone(),
    }
}

pub fn transition_engine(resultado: &ResultEngine) -> FlowTransition {
    FlowTransition {
        new_state: state_for_database(&resultado.new_state),
        events: resultado.events.iter().map(event_for_database).collect(),
        effects: resultado.effects.iter().map(effect_of_transition).collect(),
        closes_service: resultado.ends_service,
        repeated: resultado.repeated,
        rule_error: resultado.rule_error,
    }
}

fn event_for_database(evento: &poph_flows::engine::Evento) -> TransitionEvent {
    TransitionEvent {
        tipo: evento.kind,
        ator_tipo: evento.actor,
        payload_json: evento.payload.to_string(),
    }
}

fn database_kind(kind: &str) -> &'static str {
    match kind {
        "message_to_customer" => "mensagem_ao_cliente",
        "notify_whatsapp" => "notificar_whatsapp",
        "forward" => "encaminhar",
        "sync_calendar" => "sincronizar_agenda",
        _ => "mensagem_ao_cliente",
    }
}

pub fn effect_of_transition(produced: &ProducedEffect) -> TransitionEffect {
    let payload = match &produced.effect {
        poph_flows::ir::Effect::MessageToCustomer { text } => {
            serde_json::json!({ "texto": text })
        }
        poph_flows::ir::Effect::NotifyWhatsApp { to, message } => {
            serde_json::json!({ "para": to, "mensagem": message })
        }
        poph_flows::ir::Effect::Forward { department } => {
            serde_json::json!({ "departamento": department })
        }
        poph_flows::ir::Effect::SyncCalendar {
            operation,
            start,
            end,
            title,
            location,
            executor,
        } => serde_json::json!({
            "operacao": operation,
            "inicio": start,
            "fim": end,
            "titulo": title,
            "local": location,
            "executor": executor,
        }),
    };
    TransitionEffect {
        key: produced.key.clone(),
        tipo: database_kind(produced.kind()).to_owned(),
        payload_json: payload.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_of_each_kind_of_effect() {
        let produced = |effect: poph_flows::ir::Effect| ProducedEffect {
            key: "etapa:coleta/0".to_owned(),
            no: "etapa:coleta".to_owned(),
            index: 0,
            effect,
        };
        let message_effect =
            effect_of_transition(&produced(poph_flows::ir::Effect::MessageToCustomer {
                text: "Já vou verificar.".to_owned(),
            }));
        assert_eq!(message_effect.tipo, "mensagem_ao_cliente");
        assert_eq!(message_effect.key, "etapa:coleta/0");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&message_effect.payload_json).expect("JSON"),
            serde_json::json!({ "texto": "Já vou verificar." })
        );

        let notification =
            effect_of_transition(&produced(poph_flows::ir::Effect::NotifyWhatsApp {
                to: "5511999990000".to_owned(),
                message: "Cliente pediu visita.".to_owned(),
            }));
        assert_eq!(notification.tipo, "notificar_whatsapp");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&notification.payload_json).expect("JSON"),
            serde_json::json!({ "para": "5511999990000", "mensagem": "Cliente pediu visita." })
        );

        let forward = effect_of_transition(&produced(poph_flows::ir::Effect::Forward {
            department: "Comercial".to_owned(),
        }));
        assert_eq!(forward.tipo, "encaminhar");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&forward.payload_json).expect("JSON"),
            serde_json::json!({ "departamento": "Comercial" })
        );
    }
}
