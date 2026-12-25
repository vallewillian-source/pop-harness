use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use poph_types::{ConversationId, InboxId, MessageId, OrgId};
use tokio::sync::mpsc;

use crate::error::{AgentError, TransitionOutcome};
use crate::metrics::MetricsMemory;

pub type BoxFuture = Pin<Box<dyn Future<Output = TransitionOutcome<()>> + Send + 'static>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Task {
    pub org: OrgId,
    pub conversation: ConversationId,
    pub message: MessageId,
    pub entry: Option<InboxId>,
}

impl Task {
    pub fn new(org: OrgId, conversation: ConversationId, message: MessageId) -> Self {
        Self {
            org,
            conversation,
            message,
            entry: None,
        }
    }

    pub fn of_entry(
        org: OrgId,
        conversation: ConversationId,
        message: MessageId,
        entry: InboxId,
    ) -> Self {
        Self {
            org,
            conversation,
            message,
            entry: Some(entry),
        }
    }
}

pub trait Processor: Send + Sync + 'static {
    fn process(&self, task: Task) -> BoxFuture;

    fn wake(&self, org: OrgId, conversation: ConversationId) -> BoxFuture {
        let _ = (org, conversation);
        Box::pin(async { Ok(()) })
    }
}

#[derive(Debug, Clone)]
pub struct ActorOptions {
    pub idleness: Duration,
    pub queue_by_conversation: usize,
    pub max_actors: usize,
}

impl Default for ActorOptions {
    fn default() -> Self {
        Self {
            idleness: Duration::from_secs(90),
            queue_by_conversation: 64,
            max_actors: 4096,
        }
    }
}

type Key = (OrgId, ConversationId);

struct Entry {
    id: u64,
    tx: mpsc::Sender<Task>,
    pending: Arc<AtomicUsize>,
    handle: Option<tokio::task::JoinHandle<()>>,
}

struct Internal {
    options: ActorOptions,
    processor: Arc<dyn Processor>,
    map: Mutex<HashMap<Key, Entry>>,
    next_id: AtomicU64,
    live: AtomicI64,
    metrics: MetricsMemory,
}

#[derive(Clone)]
pub struct Actors {
    internal: Arc<Internal>,
}

impl Actors {
    pub fn new(
        processor: Arc<dyn Processor>,
        options: ActorOptions,
        metrics: MetricsMemory,
    ) -> Self {
        Self {
            internal: Arc::new(Internal {
                options,
                processor,
                map: Mutex::new(HashMap::new()),
                next_id: AtomicU64::new(1),
                live: AtomicI64::new(0),
                metrics,
            }),
        }
    }

    pub fn send(&self, task: Task) -> TransitionOutcome<()> {
        self.internal.send(task)
    }

    pub fn actors_live(&self) -> usize {
        usize::try_from(self.internal.live.load(Ordering::Relaxed).max(0)).unwrap_or(0)
    }

    pub fn metrics(&self) -> &MetricsMemory {
        &self.internal.metrics
    }

    pub async fn wait_despejo(&self, limit: Duration) -> bool {
        let beginning = std::time::Instant::now();
        while beginning.elapsed() < limit {
            if self.actors_live() == 0 {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.actors_live() == 0
    }

    pub async fn wait_queues_empty(&self, limit: Duration) -> bool {
        let beginning = std::time::Instant::now();
        while beginning.elapsed() < limit {
            if self.internal.pending_totais() == 0 {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self.internal.pending_totais() == 0
    }

    pub async fn shutdown(&self, limit: Duration) -> bool {
        let entries: Vec<Entry> = {
            let mut map = self.internal.lock();
            map.drain().map(|(_, entry)| entry).collect()
        };
        let mut handles = Vec::new();
        for entry in entries {
            drop(entry.tx);
            if let Some(handle) = entry.handle {
                handles.push(handle);
            }
        }
        let deadline = tokio::time::Instant::now() + limit;
        let mut graceful = true;
        let mut remaining = Vec::new();
        for mut handle in handles {
            let wait = deadline.saturating_duration_since(tokio::time::Instant::now());
            if wait.is_zero() || tokio::time::timeout(wait, &mut handle).await.is_err() {
                graceful = false;
                handle.abort();
                remaining.push(handle);
            }
        }
        for handle in remaining {
            let _ = handle.await;
        }
        self.internal.live.store(0, Ordering::SeqCst);
        self.internal.metrics.actors_live.set(0);
        graceful
    }
}

impl Internal {
    fn lock(&self) -> MutexGuard<'_, HashMap<Key, Entry>> {
        self.map.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn pending_totais(&self) -> usize {
        let map = self.lock();
        map.values()
            .map(|entry| entry.pending.load(Ordering::Relaxed))
            .sum()
    }

    fn send(self: &Arc<Self>, task: Task) -> TransitionOutcome<()> {
        if tokio::runtime::Handle::try_current().is_err() {
            return Err(AgentError::Internal(
                "conversation actor needs an active tokio runtime".to_owned(),
            ));
        }
        let key = (task.org, task.conversation);
        let mut map = self.lock();

        if let Some(entry) = map.get(&key) {
            entry.pending.fetch_add(1, Ordering::AcqRel);
            match entry.tx.try_send(task) {
                Ok(()) => {
                    self.metrics.events_delivered.increment(1);
                    return Ok(());
                }
                Err(mpsc::error::TrySendError::Full(_)) => {
                    entry.pending.fetch_sub(1, Ordering::AcqRel);
                    self.metrics.events_refused.increment(1);
                    return Err(AgentError::QueueFull {
                        capacity: self.options.queue_by_conversation,
                    });
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    entry.pending.fetch_sub(1, Ordering::AcqRel);
                    map.remove(&key);
                }
            }
        }

        self.create(&mut map, key, task)
    }

    fn create(
        self: &Arc<Self>,
        map: &mut HashMap<Key, Entry>,
        key: Key,
        task: Task,
    ) -> TransitionOutcome<()> {
        if self.options.max_actors > 0 && map.len() >= self.options.max_actors {
            let despejou = map
                .iter()
                .find(|(_, entry)| entry.pending.load(Ordering::Relaxed) == 0)
                .map(|(key_ociosa, _)| *key_ociosa);
            match despejou {
                Some(key_ociosa) => {
                    map.remove(&key_ociosa);
                }
                None => {
                    self.metrics.actors_above_cap.increment(1);
                }
            }
        }

        let (tx, rx) = mpsc::channel(self.options.queue_by_conversation.max(1));
        let pending = Arc::new(AtomicUsize::new(1));
        tx.try_send(task).map_err(|_| AgentError::ActorClosed)?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.metrics.events_delivered.increment(1);
        let live = self.live.fetch_add(1, Ordering::AcqRel) + 1;
        self.metrics.actors_live.set(live);
        let internal = Arc::clone(self);
        let running_pending = Arc::clone(&pending);
        let handle = tokio::spawn(async move {
            internal.run(key, id, rx, running_pending).await;
        });
        map.insert(
            key,
            Entry {
                id,
                tx,
                pending: Arc::clone(&pending),
                handle: Some(handle),
            },
        );
        Ok(())
    }

    async fn run(
        self: Arc<Self>,
        key: Key,
        id: u64,
        mut rx: mpsc::Receiver<Task>,
        pending: Arc<AtomicUsize>,
    ) {
        if let Err(error) = self.processor.wake(key.0, key.1).await {
            tracing::warn!(
                org = %key.0,
                conversation = %key.1,
                error = %error,
                "failed to reload the conversation from the database when waking the actor"
            );
        }
        let mut despejado = false;
        loop {
            match tokio::time::timeout(self.options.idleness, rx.recv()).await {
                Ok(Some(task)) => {
                    if let Err(error) = self.processor.process(task).await {
                        tracing::warn!(
                            org = %key.0,
                            conversation = %key.1,
                            error = %error,
                            "the processor returned an error for the event"
                        );
                    }
                    pending.fetch_sub(1, Ordering::AcqRel);
                }
                Ok(None) => break,
                Err(_) => {
                    let mut map = self.lock();
                    let can_exit = map.get(&key).is_some_and(|entry| {
                        entry.id == id && entry.pending.load(Ordering::Relaxed) == 0
                    });
                    if can_exit {
                        map.remove(&key);
                        despejado = true;
                        break;
                    }
                }
            }
        }
        {
            let mut map = self.lock();
            if map.get(&key).is_some_and(|entry| entry.id == id) {
                map.remove(&key);
            }
        }
        let live = self.live.fetch_sub(1, Ordering::AcqRel) - 1;
        self.metrics.actors_live.set(live.max(0));
        if despejado {
            self.metrics.actors_despejados.increment(1);
        }
        tracing::debug!(
            org = %key.0,
            conversation = %key.1,
            evicted = despejado,
            "conversation actor closed"
        );
    }
}
