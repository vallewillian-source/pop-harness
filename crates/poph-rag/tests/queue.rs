use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use poph_rag::fake::fake_vector;
use poph_rag::{
    BatchFuture, Embedder, EmbeddingQueue, FakeEmbedder, ModelIdentity, QueueConfig, RagError,
};
use poph_types::{OrgId, Registry};

fn queue_with(embedder: Arc<FakeEmbedder>, config: QueueConfig) -> Arc<EmbeddingQueue> {
    let dyn_embedder: Arc<dyn Embedder> = embedder;
    Arc::new(EmbeddingQueue::start(dyn_embedder, config, None).expect("queue starts"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hundred_requests_across_three_orgs_obey_limits_and_return_expected_vectors() {
    let embedder = Arc::new(FakeEmbedder::new());
    let queue = queue_with(
        Arc::clone(&embedder),
        QueueConfig {
            batch_size: 32,
            batch_window: Duration::from_millis(2),
            per_org_concurrency: 3,
            total_concurrency: 8,
        },
    );
    let orgs = [OrgId::generate(), OrgId::generate(), OrgId::generate()];

    let mut tasks = Vec::new();
    for i in 0..100usize {
        let queue = Arc::clone(&queue);
        let org = orgs[i % 3];
        tasks.push(tokio::spawn(async move {
            let texts = vec![
                format!("request {i} first passage"),
                format!("request {i} second"),
            ];
            let expected: Vec<Vec<f32>> = texts.iter().map(|t| fake_vector(t)).collect();
            let actual = queue.embed(org, texts).await.expect("embedding");
            actual == expected
        }));
    }
    for task in tasks {
        assert!(
            task.await.expect("task"),
            "vectors swapped between requests"
        );
    }

    assert!(
        queue.peak_requests() <= 8,
        "it exceeded the total limit: {}",
        queue.peak_requests()
    );
    assert!(queue.peak_requests() >= 2, "concurrency did not happen");
    for org in orgs {
        assert!(
            queue.peak_org_requests(org) <= 3,
            "the org exceeded its own limit"
        );
    }
    assert_eq!(
        queue.pending_chunks(),
        0,
        "nothing can stay stuck in the queue"
    );
    assert_eq!(queue.active_requests(), 0, "slots returned at the end");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saturated_org_does_not_delay_another_org() {
    let embedder = Arc::new(FakeEmbedder::new().with_delay(Duration::from_millis(15)));
    let queue = queue_with(
        Arc::clone(&embedder),
        QueueConfig {
            batch_size: 32,
            batch_window: Duration::from_millis(1),
            per_org_concurrency: 2,
            total_concurrency: 8,
        },
    );
    let saturada = OrgId::generate();
    let other_org = OrgId::generate();

    let saturated_completions = Arc::new(Mutex::new(0usize));
    let mut tasks = Vec::new();
    for i in 0..40usize {
        let queue = Arc::clone(&queue);
        let completions = Arc::clone(&saturated_completions);
        tasks.push(tokio::spawn(async move {
            queue
                .embed(saturada, vec![format!("saturated org {i}")])
                .await
                .expect("embedding");
            *completions.lock().expect("lock") += 1;
        }));
    }
    tokio::time::sleep(Duration::from_millis(5)).await;

    let start = Instant::now();
    let vectors = queue
        .embed(other_org, vec!["free org".to_owned()])
        .await
        .expect("the other org is served");
    let other_org_elapsed = start.elapsed();
    let completions_when_other_org_finished = *saturated_completions.lock().expect("lock");

    assert_eq!(vectors, vec![fake_vector("free org")]);
    assert!(
        other_org_elapsed < Duration::from_millis(150),
        "the other org waited {other_org_elapsed:?}, as if the saturated one blocked the queue"
    );
    assert!(
        completions_when_other_org_finished < 40,
        "the other org only finished after the entire saturated one ({completions_when_other_org_finished}/40)"
    );
    for task in tasks {
        task.await.expect("saturated task");
    }
    assert!(queue.peak_org_requests(saturada) <= 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn batch_never_exceeds_configured_size() {
    let embedder = Arc::new(FakeEmbedder::new());
    let queue = queue_with(
        Arc::clone(&embedder),
        QueueConfig {
            batch_size: 4,
            batch_window: Duration::from_millis(50),
            per_org_concurrency: 4,
            total_concurrency: 4,
        },
    );
    let texts: Vec<String> = (0..10).map(|i| format!("passage {i}")).collect();

    let vectors = queue
        .embed(OrgId::generate(), texts.clone())
        .await
        .expect("embedding");

    assert_eq!(vectors.len(), 10);
    assert!(
        embedder.largest_batch() <= 4,
        "batch of {} passages",
        embedder.largest_batch()
    );
    assert!(
        embedder.processed_batches() >= 3,
        "10 passages in batches of 4 ask for at least 3 batches"
    );
}

#[tokio::test]
async fn empty_input_returns_empty_without_calling_embedder() {
    let embedder = Arc::new(FakeEmbedder::new());
    let queue = queue_with(Arc::clone(&embedder), QueueConfig::default());

    let vectors = queue
        .embed(OrgId::generate(), Vec::new())
        .await
        .expect("empty");

    assert!(vectors.is_empty());
    assert_eq!(embedder.processed_batches(), 0);
}

#[derive(Debug)]
struct FailingEmbedder {
    model_identity: ModelIdentity,
}

impl Embedder for FailingEmbedder {
    fn identity(&self) -> &ModelIdentity {
        &self.model_identity
    }

    fn embed_batch<'a>(&'a self, _texts: &'a [String]) -> BatchFuture<'a> {
        Box::pin(async { Err(RagError::Inference("simulated failure".to_owned())) })
    }
}

#[tokio::test]
async fn model_failure_reaches_caller() {
    let embedder: Arc<dyn Embedder> = Arc::new(FailingEmbedder {
        model_identity: FakeEmbedder::new().identity().clone(),
    });
    let queue =
        EmbeddingQueue::start(embedder, QueueConfig::default(), None).expect("queue starts");

    let error = queue
        .embed(OrgId::generate(), vec!["a".to_owned(), "b".to_owned()])
        .await
        .expect_err("the failure must show up");

    assert_eq!(error, RagError::Inference("simulated failure".to_owned()));
}

#[tokio::test]
async fn metrics_count_chunks_batches_and_errors() {
    let registration = Registry::new();
    let metrics = poph_rag::RagMetrics::register(&registration).expect("register");
    let embedder: Arc<dyn Embedder> = Arc::new(FakeEmbedder::new());
    let queue = EmbeddingQueue::start(embedder, QueueConfig::default(), Some(metrics))
        .expect("queue starts");

    queue
        .embed(
            OrgId::generate(),
            vec!["one".to_owned(), "two".to_owned(), "three".to_owned()],
        )
        .await
        .expect("embedding");

    let texto = registration.render();
    assert!(
        texto.contains("poph_embedding_passages_total 3\n"),
        "{texto}"
    );
    assert!(
        texto.contains("poph_embedding_batches_total 1\n"),
        "{texto}"
    );
    assert!(texto.contains("poph_embedding_errors_total 0\n"), "{texto}");
    assert!(
        texto.contains("# TYPE poph_embedding_batch_seconds histogram"),
        "{texto}"
    );
}

#[tokio::test]
async fn zero_configuration_is_rejected() {
    let embedder: Arc<dyn Embedder> = Arc::new(FakeEmbedder::new());
    let rejected = EmbeddingQueue::start(
        embedder,
        QueueConfig {
            batch_size: 0,
            ..QueueConfig::default()
        },
        None,
    );
    assert!(matches!(rejected, Err(RagError::Configuration(_))));
}
