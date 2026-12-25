use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use poph_agent::turn::{Outcome, TurnEvent, TurnInput, TurnObserver};
use poph_store::{AdapterTurnKey, AdapterTurnOutcome, AdapterTurnProgress, Store};
use poph_types::TurnId;

use crate::ServerState;

#[derive(Default)]
pub(crate) struct AdapterWorkers {
    active: Mutex<HashMap<TurnId, TurnInput>>,
    tasks: Mutex<HashMap<TurnId, tokio::task::JoinHandle<()>>>,
}

impl AdapterWorkers {
    pub fn cancel(&self, key: AdapterTurnKey) {
        if let Some(entry) = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&key.turn)
        {
            entry.cancellation.cancel();
        }
    }

    fn insert(&self, key: AdapterTurnKey, input: TurnInput) {
        self.active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(key.turn, input);
    }

    fn remove(&self, turn: TurnId) {
        self.active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&turn);
    }

    fn track(&self, turn: TurnId, handle: tokio::task::JoinHandle<()>) {
        let mut tasks = self.tasks.lock().unwrap_or_else(|error| error.into_inner());
        tasks.retain(|_, task| !task.is_finished());
        tasks.insert(turn, handle);
    }
}

pub(crate) fn recover_keys(
    state: &ServerState,
) -> Result<Vec<AdapterTurnKey>, poph_store::StoreError> {
    state.store.adapter_chat().recover_turns()
}

pub(crate) fn launch_recovered(state: &ServerState, keys: Vec<AdapterTurnKey>) {
    for key in keys {
        launch(state.clone(), key);
    }
}

pub(crate) fn launch(state: ServerState, key: AdapterTurnKey) {
    let worker_state = state.clone();
    let handle = tokio::spawn(async move {
        run(worker_state, key).await;
    });
    state.adapter_workers.track(key.turn, handle);
}

async fn run(state: ServerState, key: AdapterTurnKey) {
    {
        let input = match state.store.adapter_chat().claim_turn(key) {
            Ok(Some(claim)) => TurnInput::new(key.org, key.conversation, claim.message)
                .without_outbox()
                .for_adapter_turn(key.turn),
            Ok(None) => return,
            Err(error) => {
                tracing::error!(%error, turn_id = %key.turn, "adapter turn could not start");
                finish(&state, key, AdapterTurnOutcome::Failed("turn_failed"));
                return;
            }
        };
        state.adapter_workers.insert(key, input.clone());
        let result = match &state.engine {
            Some(engine) => {
                let mut observer = AdapterObserver {
                    key,
                    store: &state.store,
                };
                engine.run(input, &mut observer).await
            }
            None => {
                finish(&state, key, AdapterTurnOutcome::Failed("model_unavailable"));
                state.adapter_workers.remove(key.turn);
                return;
            }
        };
        let outcome = match result {
            Ok(summary) if summary.replied() => AdapterTurnOutcome::Success {
                engine_turn: summary.turn,
                input_tokens: summary.input_tokens,
                output_tokens: summary.output_tokens,
            },
            Ok(summary) => {
                if let Some(error) = summary.error.as_deref() {
                    tracing::warn!(turn_id = %key.turn, reason = %error, "adapter turn finished without a reply");
                }
                AdapterTurnOutcome::Failed("turn_failed")
            }
            Err(error) => {
                tracing::warn!(%error, turn_id = %key.turn, "adapter turn failed");
                AdapterTurnOutcome::Failed("turn_failed")
            }
        };
        finish(&state, key, outcome);
        state.adapter_workers.remove(key.turn);
    }
}

pub(crate) async fn shutdown(state: &ServerState, limit: Duration) -> bool {
    let handles = {
        let mut tasks = state
            .adapter_workers
            .tasks
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        tasks.drain().map(|(_, handle)| handle).collect::<Vec<_>>()
    };
    crate::drain_tasks(handles, limit).await
}

struct AdapterObserver<'a> {
    key: AdapterTurnKey,
    store: &'a Store,
}

impl TurnObserver for AdapterObserver<'_> {
    fn event(&mut self, event: TurnEvent) {
        let chat = self.store.adapter_chat();
        let result = match event {
            TurnEvent::Started { turn, .. } => chat.record_engine_turn(self.key, turn),
            TurnEvent::Text(text) => {
                chat.record_progress(self.key, AdapterTurnProgress::TextDelta(text))
            }
            TurnEvent::Tool { name, .. } => {
                chat.record_progress(self.key, AdapterTurnProgress::ToolCall(name))
            }
            _ => return,
        };
        self.log_persistence_error(result);
    }

    fn tool_result(&mut self, name: &str, outcome: Outcome) {
        let refusal = match outcome {
            Outcome::Executed => None,
            Outcome::Refused(code) => Some(code),
        };
        self.log_persistence_error(self.store.adapter_chat().record_progress(
            self.key,
            AdapterTurnProgress::ToolResult {
                name: name.to_owned(),
                refusal,
            },
        ));
    }
}

impl AdapterObserver<'_> {
    fn log_persistence_error(&self, result: Result<(), poph_store::StoreError>) {
        if let Err(error) = result {
            tracing::warn!(%error, turn_id = %self.key.turn, "could not write the adapter turn progress");
        }
    }
}

fn finish(state: &ServerState, key: AdapterTurnKey, outcome: AdapterTurnOutcome) {
    if let Err(error) = state.store.adapter_chat().finish_turn(key, outcome) {
        tracing::error!(%error, turn_id = %key.turn, "adapter turn could not be finalised");
    }
}
