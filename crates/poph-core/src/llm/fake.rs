use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use futures::StreamExt;
use futures::future::BoxFuture;
use futures::stream;

use super::error::LlmError;
use super::provider::{LlmProvider, LlmStream, validate_request};
use super::types::{LlmEvent, Request};
use super::vision::VisionSupport;

#[derive(Debug, Clone)]
pub enum Script {
    Events(Vec<LlmEvent>),
    Failure(LlmError),
    Pending {
        events: Vec<LlmEvent>,
        after: Duration,
        error: LlmError,
    },
}

#[derive(Debug, Default)]
pub struct FakeProvider {
    scripts: Mutex<VecDeque<Script>>,
    received: Mutex<Vec<Request>>,
    vision: VisionSupport,
}

impl FakeProvider {
    pub fn with_scripts(scripts: Vec<Script>) -> Self {
        Self {
            scripts: Mutex::new(scripts.into()),
            received: Mutex::new(Vec::new()),
            vision: VisionSupport::Unknown,
        }
    }

    pub fn with_vision_support(mut self, vision: VisionSupport) -> Self {
        self.vision = vision;
        self
    }

    pub fn received(&self) -> Vec<Request> {
        match self.received.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn next_script(&self) -> Option<Script> {
        match self.scripts.lock() {
            Ok(mut guard) => guard.pop_front(),
            Err(poisoned) => poisoned.into_inner().pop_front(),
        }
    }
}

impl LlmProvider for FakeProvider {
    fn vision_support<'a>(&'a self, _model: &'a str) -> BoxFuture<'a, VisionSupport> {
        let vision = self.vision;
        Box::pin(async move { vision })
    }

    fn stream<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(async move {
            validate_request(&request, true)?;
            let cancellation = request.cancellation.clone();
            match self.received.lock() {
                Ok(mut guard) => guard.push(request),
                Err(poisoned) => poisoned.into_inner().push(request),
            }
            let script = self.next_script().ok_or_else(|| {
                LlmError::Configuration("fake provider without a script for this call".to_owned())
            })?;
            match script {
                Script::Failure(error) => Err(error),
                Script::Events(events) => {
                    let events = stream::iter(events.into_iter().map(Ok));
                    Ok(Box::pin(events) as LlmStream)
                }
                Script::Pending {
                    events,
                    after,
                    error,
                } => {
                    let wait = async move {
                        tokio::select! {
                            biased;
                            _ = cancellation.wait() => Err(LlmError::Cancelled),
                            _ = tokio::time::sleep(after) => Err(error),
                        }
                    };
                    let events = stream::iter(events.into_iter().map(Ok)).chain(stream::once(wait));
                    Ok(Box::pin(events) as LlmStream)
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use poph_types::OrgId;

    use super::*;
    use crate::llm::types::{FinishReason, Message, Part};

    #[tokio::test]
    async fn delivers_script_and_records_request() {
        let fake = FakeProvider::with_scripts(vec![Script::Events(vec![
            LlmEvent::Text("hi".into()),
            LlmEvent::End(FinishReason::Completed),
        ])]);
        let request = Request::new(
            OrgId::generate(),
            vec![Message::User(vec![Part::Text("hello".into())])],
        );
        let mut events = fake.stream(request).await.expect("opens");
        let received: Vec<_> = events.by_ref().collect().await;
        assert_eq!(received.len(), 2);
        assert_eq!(fake.received().len(), 1);
    }

    #[tokio::test]
    async fn script_failure_is_open_error() {
        let fake = FakeProvider::with_scripts(vec![Script::Failure(LlmError::Unavailable {
            attempts: 3,
            last_error: "HTTP 503".into(),
        })]);
        let request = Request::new(
            OrgId::generate(),
            vec![Message::User(vec![Part::Text("x".into())])],
        );
        assert!(matches!(
            fake.stream(request).await,
            Err(LlmError::Unavailable { .. })
        ));
    }

    #[tokio::test]
    async fn pending_respects_cancellation() {
        let fake = FakeProvider::with_scripts(vec![Script::Pending {
            events: vec![LlmEvent::Text("partial".into())],
            after: Duration::from_secs(30),
            error: LlmError::TimedOut { seconds: 30 },
        }]);
        let request = Request::new(
            OrgId::generate(),
            vec![Message::User(vec![Part::Text("x".into())])],
        );
        let cancellation = request.cancellation.clone();
        let mut events = fake.stream(request).await.expect("opens");
        assert!(matches!(events.next().await, Some(Ok(LlmEvent::Text(_)))));
        cancellation.cancel();
        assert_eq!(events.next().await, Some(Err(LlmError::Cancelled)));
    }
}
