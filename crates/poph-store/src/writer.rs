use std::any::Any;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior};
use tracing::debug;

use crate::connection::open_for_write;
use crate::error::{TransitionOutcome, StoreError};

type Boxed = Box<dyn Any + Send>;
type Task = Box<dyn FnOnce(&Connection) -> TransitionOutcome<Boxed> + Send>;

const MAX_BATCH: usize = 512;
const POLL_INTERVAL: Duration = Duration::from_millis(2);

struct Command {
    task: Task,
    response: Sender<TransitionOutcome<Boxed>>,
}

enum Message {
    Command(Command),
    Shutdown(Sender<()>),
}

pub(crate) struct Writer {
    channel: Mutex<Option<Sender<Message>>>,
    tratador: Option<JoinHandle<()>>,
}

impl Writer {
    pub fn start(path: PathBuf) -> TransitionOutcome<Self> {
        let mut conn = open_for_write(&path)?;
        let (channel, receiver) = mpsc::channel();
        let tratador = thread::Builder::new()
            .name("poph-writer".to_owned())
            .spawn(move || run_loop(&mut conn, &receiver))
            .map_err(|error| {
                StoreError::Internal(format!("could not create the write thread: {error}"))
            })?;
        let writer = Self {
            channel: Mutex::new(Some(channel)),
            tratador: Some(tratador),
        };
        writer.run(|conn| {
            conn.query_row("SELECT 1", [], |l| l.get::<_, i64>(0))
                .map_err(StoreError::from)
        })?;
        Ok(writer)
    }

    pub fn run<T: Send + 'static>(
        &self,
        task: impl FnOnce(&Connection) -> TransitionOutcome<T> + Send + 'static,
    ) -> TransitionOutcome<T> {
        let (response, recebedor) = mpsc::channel();
        let delivery = {
            let channel = self.channel.lock().unwrap_or_else(|e| e.into_inner());
            channel
                .as_ref()
                .ok_or(StoreError::WriterClosed)?
                .send(Message::Command(Command {
                    task: Box::new(move |conn| task(conn).map(|value| Box::new(value) as Boxed)),
                    response,
                }))
        };
        delivery.map_err(|_| StoreError::WriterClosed)?;
        let boxed = recebedor.recv().map_err(|_| StoreError::WriterClosed)??;
        boxed
            .downcast::<T>()
            .map(|value| *value)
            .map_err(|_| StoreError::Internal("the writer returned an unexpected type".to_owned()))
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let channel = self
            .channel
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(channel) = channel {
            let (notice, wait) = mpsc::channel();
            if channel.send(Message::Shutdown(notice)).is_ok() {
                let _ = wait.recv_timeout(Duration::from_secs(5));
            }
        }
        if let Some(tratador) = self.tratador.take()
            && let Err(error) = tratador.join()
        {
            debug!("write thread ended unexpectedly: {error:?}");
        }
    }
}

fn run_loop(conn: &mut Connection, receiver: &Receiver<Message>) {
    loop {
        let first = match receiver.recv_timeout(POLL_INTERVAL) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut batch = vec![first];
        while batch.len() < MAX_BATCH {
            match receiver.try_recv() {
                Ok(message) => batch.push(message),
                Err(_) => break,
            }
        }

        let mut commands = Vec::with_capacity(batch.len());
        let mut shutdown = None;
        for message in batch {
            match message {
                Message::Command(command) => commands.push(command),
                Message::Shutdown(notice) => shutdown = Some(notice),
            }
        }

        if !commands.is_empty() {
            run_batch(conn, commands);
        }
        if let Some(notice) = shutdown {
            let _ = notice.send(());
            return;
        }
    }
}

fn run_batch(conn: &mut Connection, commands: Vec<Command>) {
    let transaction = match conn.transaction_with_behavior(TransactionBehavior::Immediate) {
        Ok(transaction) => transaction,
        Err(error) => {
            let reason = error.to_string();
            for command in commands {
                let _ = command.response.send(Err(StoreError::Internal(format!(
                    "could not open the transaction: {reason}"
                ))));
            }
            return;
        }
    };

    let mut responses = Vec::with_capacity(commands.len());
    for command in commands {
        let result = match transaction.execute_batch("SAVEPOINT poph_command") {
            Ok(()) => {
                let result = (command.task)(&transaction);
                let outcome = if result.is_ok() {
                    transaction.execute_batch("RELEASE poph_command")
                } else {
                    transaction.execute_batch("ROLLBACK TO poph_command; RELEASE poph_command")
                };
                match outcome {
                    Ok(()) => result,
                    Err(error) => Err(StoreError::Internal(format!(
                        "could not release the savepoint: {error}"
                    ))),
                }
            }
            Err(error) => Err(StoreError::Sqlite(error)),
        };
        responses.push((command.response, result));
    }

    match transaction.commit() {
        Ok(()) => {
            for (response, result) in responses {
                let _ = response.send(result);
            }
        }
        Err(error) => {
            let reason = error.to_string();
            debug!(reason, "batch commit failed");
            for (response, _) in responses {
                let _ = response.send(Err(StoreError::Internal(format!(
                    "batch commit failed; no write from this call was recorded: {reason}"
                ))));
            }
        }
    }
}
