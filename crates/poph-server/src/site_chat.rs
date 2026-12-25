use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use poph_agent::turn::{SiteRun, SiteTurnError, TurnEvent, TurnInput, TurnObserver};
use poph_store::{SiteOutcome, SiteTurnKey, Store};
use poph_types::{ConversationId, OrgId, TurnId};
use tokio::sync::broadcast;

use crate::ServerState;

pub(crate) struct SiteWorkers {
    active: Mutex<HashMap<TurnId, TurnInput>>,
    tasks: Mutex<HashMap<TurnId, tokio::task::JoinHandle<()>>>,
    pub changes: broadcast::Sender<(OrgId, ConversationId)>,
}

impl Default for SiteWorkers {
    fn default() -> Self {
        Self {
            active: Mutex::default(),
            tasks: Mutex::default(),
            changes: broadcast::channel(256).0,
        }
    }
}

impl SiteWorkers {
    pub fn signal(&self, key: SiteTurnKey) {
        let _ = self.changes.send((key.org, key.conversation));
    }

    pub fn cancel(&self, key: SiteTurnKey) {
        if let Some(entry) = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&key.turn)
        {
            entry.cancellation.cancel();
        }
        self.signal(key);
    }

    fn track(&self, turn: TurnId, handle: tokio::task::JoinHandle<()>) {
        let mut tasks = self.tasks.lock().unwrap_or_else(|error| error.into_inner());
        tasks.retain(|_, task| !task.is_finished());
        tasks.insert(turn, handle);
    }
}

pub(crate) fn recover_keys(
    state: &ServerState,
) -> Result<Vec<SiteTurnKey>, poph_store::StoreError> {
    state.store.site_chat().recover()
}

pub(crate) fn launch_recovered(state: &ServerState, keys: Vec<SiteTurnKey>) {
    for key in keys {
        launch(state.clone(), key);
    }
}

pub(crate) fn launch(state: ServerState, key: SiteTurnKey) {
    state.site_workers.signal(key);
    let worker_state = state.clone();
    let handle = tokio::spawn(async move {
        run(worker_state, key).await;
    });
    state.site_workers.track(key.turn, handle);
}

async fn run(state: ServerState, key: SiteTurnKey) {
    {
        let (job, entry) = {
            let mut active = state
                .site_workers
                .active
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            match state.store.site_chat().claim(key) {
                Ok(Some((agent, message))) => {
                    let entry = TurnInput::new(key.org, key.conversation, message);
                    active.insert(key.turn, entry.clone());
                    (
                        SiteRun {
                            key,
                            agent,
                            message,
                        },
                        entry,
                    )
                }
                Ok(None) => return,
                Err(error) => {
                    tracing::error!(%error, turn_id = %key.turn, "failed to start the site turn");
                    finish(&state, key, SiteOutcome::Failed("turn_failed"));
                    return;
                }
            }
        };
        state.site_workers.signal(key);
        let mut output = SiteObserver {
            key,
            store: &state.store,
            workers: &state.site_workers,
            entry: &entry,
            failed: false,
        };
        let result = match &state.engine {
            Some(engine) => {
                engine
                    .run_site(
                        job,
                        &state.config.site_chat,
                        &entry.cancellation,
                        &mut output,
                    )
                    .await
            }
            None => Err(SiteTurnError::ModelUnavailable),
        };
        let outcome = match result {
            _ if output.failed => SiteOutcome::Failed("turn_failed"),
            Ok(reply) => SiteOutcome::Success(reply),
            Err(SiteTurnError::Cancelled) => SiteOutcome::Cancelled,
            Err(error) => SiteOutcome::Failed(error.code()),
        };
        finish(&state, key, outcome);
        state
            .site_workers
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&key.turn);
    }
}

pub(crate) async fn shutdown(state: &ServerState, limit: Duration) -> bool {
    let handles = {
        let mut tasks = state
            .site_workers
            .tasks
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        tasks.drain().map(|(_, handle)| handle).collect::<Vec<_>>()
    };
    crate::drain_tasks(handles, limit).await
}

fn finish(state: &ServerState, key: SiteTurnKey, outcome: SiteOutcome) {
    match state.store.site_chat().finish(key, outcome) {
        Ok(_) => state.site_workers.signal(key),
        Err(error) => {
            tracing::error!(%error, turn_id = %key.turn, "failed to finish the site turn")
        }
    }
}

struct SiteObserver<'a> {
    key: SiteTurnKey,
    store: &'a Arc<Store>,
    workers: &'a SiteWorkers,
    entry: &'a TurnInput,
    failed: bool,
}

impl TurnObserver for SiteObserver<'_> {
    fn event(&mut self, event: TurnEvent) {
        if let TurnEvent::Text(text) = event {
            match self.store.site_chat().delta(self.key, text) {
                Ok(()) => self.workers.signal(self.key),
                Err(error) => {
                    self.failed = true;
                    self.entry.cancellation.cancel();
                    tracing::error!(%error, turn_id = %self.key.turn, "failed to write the site snippet");
                }
            }
        }
    }
}
