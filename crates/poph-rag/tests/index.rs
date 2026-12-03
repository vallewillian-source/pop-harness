use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_rag::{
    BatchFuture, Embedder, FakeEmbedder, Index, IndexConfig, ItemRag, ModelIdentity, RagError,
};
use poph_types::{AgentId, KnowledgeItemId, OrgId};

struct CountingEmbedder {
    fake: FakeEmbedder,
    model_identity: ModelIdentity,
    texts: AtomicUsize,
}

impl CountingEmbedder {
    fn new() -> Arc<Self> {
        let fake = FakeEmbedder::new();
        let model_identity = fake.identity().clone();
        Arc::new(Self {
            fake,
            model_identity,
            texts: AtomicUsize::new(0),
        })
    }

    fn with_other_model() -> Arc<Self> {
        let mut counted = Arc::try_unwrap(Self::new()).ok().expect("single owner");
        counted.model_identity.model_sha256 = "other-model".to_owned();
        Arc::new(counted)
    }

    fn texts(&self) -> usize {
        self.texts.load(Ordering::SeqCst)
    }
}

impl Embedder for CountingEmbedder {
    fn identity(&self) -> &ModelIdentity {
        &self.model_identity
    }

    fn embed_batch<'a>(&'a self, texts: &'a [String]) -> BatchFuture<'a> {
        self.texts.fetch_add(texts.len(), Ordering::SeqCst);
        self.fake.embed_batch(texts)
    }
}

struct TempFolder(PathBuf);

impl TempFolder {
    fn new(nome: &str) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "poph-rag-index-{nome}-{}-{now}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create the temporary folder");
        Self(path)
    }

    fn rag_db(&self) -> PathBuf {
        self.0.join("rag.db")
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn delete_rag_db(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let file = PathBuf::from(format!("{}{suffix}", path.display()));
        let _ = fs::remove_file(file);
    }
}

fn open_index(path: &Path, embedder: Arc<dyn Embedder>, budget: usize) -> Index {
    let (index, _) = Index::open(
        path,
        embedder,
        IndexConfig {
            memory_budget_bytes: budget,
        },
    )
    .expect("open the rag.db");
    index
}

fn item(title: &str, texto: &str) -> ItemRag {
    ItemRag {
        id: KnowledgeItemId::generate(),
        title: title.to_owned(),
        texto: texto.to_owned(),
        versao: 1,
    }
}

fn long_text(topic: &str) -> String {
    (1..=25)
        .map(|n| format!("Part {n} about {topic}, with details and a specific condition."))
        .collect::<Vec<_>>()
        .join(" ")
}

#[tokio::test]
async fn editing_one_item_reindexes_only_that_item() {
    let folder = TempFolder::new("edit");
    let counted = CountingEmbedder::new();
    let index = open_index(&folder.rag_db(), counted.clone(), 64 * 1024 * 1024);
    let (org, agente) = (OrgId::generate(), AgentId::generate());

    let mut items = vec![
        item("Delivery", "We deliver within three business days."),
        item("Warranty", "The warranty is twelve months."),
        item("Payment", "We accept pix and card."),
    ];
    let first = index.index_agent(org, agente, &items).await.expect("index");
    assert_eq!(first.new_items, 3);
    assert_eq!(first.generated_embeddings, 3);
    assert_eq!(counted.texts(), 3);

    items[1].texto = "The warranty is now twenty-four months.".to_owned();
    items[1].versao = 2;
    let before = counted.texts();
    let edited = index
        .index_agent(org, agente, &items)
        .await
        .expect("reindex");
    assert_eq!(edited.changed_items, 1);
    assert_eq!(edited.unchanged_items, 2);
    assert_eq!(edited.new_items, 0);
    assert_eq!(
        edited.generated_embeddings, 1,
        "only the edited item goes to the model"
    );
    assert_eq!(counted.texts() - before, 1);

    let before = counted.texts();
    let unchanged = index
        .index_agent(org, agente, &items)
        .await
        .expect("reindex");
    assert_eq!(unchanged.unchanged_items, 3);
    assert_eq!(unchanged.generated_embeddings, 0);
    assert_eq!(unchanged.stored_chunks, 0);
    assert_eq!(counted.texts(), before);

    let hits = index
        .search_words(org, agente, "twenty four", 3)
        .expect("search");
    assert_eq!(hits.first().map(|a| a.chunk.item), Some(items[1].id));
}

#[tokio::test]
async fn item_removed_from_list_disappears_from_index() {
    let folder = TempFolder::new("removed");
    let index = open_index(&folder.rag_db(), CountingEmbedder::new(), 64 * 1024 * 1024);
    let (org, agente) = (OrgId::generate(), AgentId::generate());

    let mut items = vec![
        item("Hours", "We serve Monday to Friday."),
        item("Shipping", "Free shipping above one hundred reais."),
    ];
    index.index_agent(org, agente, &items).await.expect("index");
    let removed = items.remove(1);

    let report = index
        .index_agent(org, agente, &items)
        .await
        .expect("reindex");
    assert_eq!(report.removed_items, 1);
    let chunks = index.list_chunks(org, agente).expect("list");
    assert!(chunks.iter().all(|t| t.item != removed.id));
    assert!(
        index
            .search_words(org, agente, "shipping", 3)
            .expect("search")
            .is_empty(),
        "a removed item cannot appear in the text"
    );
}

#[tokio::test]
async fn rebuilding_rag_db_reproduces_chunks_and_search_results() {
    let folder = TempFolder::new("rebuild");
    let (org, agente) = (OrgId::generate(), AgentId::generate());
    let items = vec![
        item("Catalog", &long_text("wooden chairs")),
        item(
            "Deadline",
            "Delivery deadline of five days for the capital.",
        ),
        item("Policy", &long_text("exchange and return")),
    ];

    let index = open_index(&folder.rag_db(), CountingEmbedder::new(), 64 * 1024 * 1024);
    index.index_agent(org, agente, &items).await.expect("index");
    let chunks_before = index.list_chunks(org, agente).expect("list");
    let vector_before = index
        .search_vector(org, agente, "product return", 3)
        .await
        .expect("vector search");
    let words_before = index
        .search_words(org, agente, "delivery deadline", 5)
        .expect("word search");
    assert!(chunks_before.len() > 3, "long items have several chunks");
    drop(index);

    delete_rag_db(&folder.rag_db());
    let rebuilt = open_index(&folder.rag_db(), CountingEmbedder::new(), 64 * 1024 * 1024);
    let report = rebuilt
        .index_agent(org, agente, &items)
        .await
        .expect("reindex");
    assert_eq!(report.new_items, 3);

    assert_eq!(
        rebuilt.list_chunks(org, agente).expect("list"),
        chunks_before
    );
    assert_eq!(
        rebuilt
            .search_vector(org, agente, "product return", 3)
            .await
            .expect("vector search"),
        vector_before
    );
    assert_eq!(
        rebuilt
            .search_words(org, agente, "delivery deadline", 5)
            .expect("word search"),
        words_before
    );
}

#[tokio::test]
async fn idle_agent_is_evicted_at_budget_and_returns_correct_results() {
    let folder = TempFolder::new("lru");
    let counted = CountingEmbedder::new();
    let index = open_index(&folder.rag_db(), counted, 1700);
    let org = OrgId::generate();
    let agents = [
        AgentId::generate(),
        AgentId::generate(),
        AgentId::generate(),
    ];
    for (n, agente) in agents.iter().enumerate() {
        let items = vec![
            item("A", &format!("Subject {n} first item.")),
            item("B", &format!("Subject {n} second item.")),
        ];
        index
            .index_agent(org, *agente, &items)
            .await
            .expect("index");
    }

    let mut first_hits = Vec::new();
    for agente in &agents {
        first_hits.push(
            index
                .search_vector(org, *agente, "first item", 2)
                .await
                .expect("search"),
        );
        assert!(index.bytes_in_memory() <= index.memory_budget_bytes());
    }
    assert_eq!(index.agents_in_memory(), 2, "the third evicted the oldest");

    let again = index
        .search_vector(org, agents[0], "first item", 2)
        .await
        .expect("search");
    assert_eq!(again, first_hits[0]);
    assert_eq!(index.agents_in_memory(), 2);
    assert!(index.bytes_in_memory() <= index.memory_budget_bytes());
}

#[tokio::test]
async fn org_a_cannot_reach_org_b_chunks_even_with_forged_id() {
    let folder = TempFolder::new("isolation");
    let index = open_index(&folder.rag_db(), CountingEmbedder::new(), 64 * 1024 * 1024);
    let (org_a, org_b) = (OrgId::generate(), OrgId::generate());
    let agent_a = AgentId::generate();
    let agent_b = AgentId::generate();

    index
        .index_agent(org_a, agent_a, &[item("Secret", "Internal code of org A.")])
        .await
        .expect("index A");
    index
        .index_agent(org_b, agent_b, &[item("Public", "Hours of org B.")])
        .await
        .expect("indexa B");

    assert!(
        index
            .search_vector(org_b, agent_a, "internal code", 3)
            .await
            .expect("search")
            .is_empty()
    );
    assert!(
        index
            .search_words(org_b, agent_a, "internal code", 3)
            .expect("search")
            .is_empty()
    );
    assert!(index.list_chunks(org_b, agent_a).expect("list").is_empty());

    let hits = index
        .search_vector(org_a, agent_a, "internal code", 3)
        .await
        .expect("search");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].chunk.texto.contains("org A"));
}

#[tokio::test]
async fn same_item_id_in_distinct_orgs_stays_isolated() {
    let folder = TempFolder::new("same-id");
    let index = open_index(&folder.rag_db(), CountingEmbedder::new(), 64 * 1024 * 1024);
    let (org_a, org_b) = (OrgId::generate(), OrgId::generate());
    let agent_a = AgentId::generate();
    let agent_b = AgentId::generate();
    let shared = KnowledgeItemId::generate();
    let of = |texto: &str| ItemRag {
        id: shared,
        title: "Same".to_owned(),
        texto: texto.to_owned(),
        versao: 1,
    };

    index
        .index_agent(org_a, agent_a, &[of("text of org A")])
        .await
        .expect("A");
    let report_b = index
        .index_agent(org_b, agent_b, &[of("text of org B")])
        .await
        .expect("B");
    assert_eq!(
        report_b.new_items, 1,
        "org B does not reuse the item from A"
    );

    index
        .index_agent(org_a, agent_a, &[of("text of org A revised")])
        .await
        .expect("A revised");
    let from_b = index.list_chunks(org_b, agent_b).expect("list B");
    assert_eq!(from_b.len(), 1);
    assert_eq!(from_b[0].texto, "text of org B");
}

#[tokio::test]
async fn changing_model_clears_rag_db_only_once() {
    let folder = TempFolder::new("model");
    let (org, agente) = (OrgId::generate(), AgentId::generate());
    {
        let index = open_index(&folder.rag_db(), CountingEmbedder::new(), 64 * 1024 * 1024);
        index
            .index_agent(org, agente, &[item("X", "Some text.")])
            .await
            .expect("index");
    }

    let (switched, report) = Index::open(
        &folder.rag_db(),
        CountingEmbedder::with_other_model(),
        IndexConfig::default(),
    )
    .expect("open with another model");
    assert!(report.cleaned_by_divergence);
    assert!(switched.list_chunks(org, agente).expect("list").is_empty());

    let (_, again) = Index::open(
        &folder.rag_db(),
        CountingEmbedder::with_other_model(),
        IndexConfig::default(),
    )
    .expect("open again");
    assert!(
        !again.cleaned_by_divergence,
        "the identity was already recorded"
    );
}

#[tokio::test]
async fn word_search_ignores_accents_and_case() {
    let folder = TempFolder::new("words");
    let index = open_index(&folder.rag_db(), CountingEmbedder::new(), 64 * 1024 * 1024);
    let (org, agente) = (OrgId::generate(), AgentId::generate());
    index
        .index_agent(
            org,
            agente,
            &[
                item("Price", "The CAF\u{E9} price is fixed."),
                item("Other", "No relation at all."),
            ],
        )
        .await
        .expect("index");

    let hits = index.search_words(org, agente, "cafe", 3).expect("search");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].score > 0.0, "positive relevance for a hit");
    assert!(
        index
            .search_words(org, agente, "\"price\" OR (\"", 3)
            .expect("search with symbols")
            .len()
            == 1
    );
    assert!(
        index
            .search_words(org, agente, "   !!!  ", 3)
            .expect("only symbols")
            .is_empty()
    );
}

#[tokio::test]
async fn invalid_inputs_return_clear_errors() {
    let folder = TempFolder::new("invalid");
    let index = open_index(&folder.rag_db(), CountingEmbedder::new(), 64 * 1024 * 1024);
    let (org, agente) = (OrgId::generate(), AgentId::generate());

    let duplicate = KnowledgeItemId::generate();
    let two = vec![
        ItemRag {
            id: duplicate,
            title: "a".to_owned(),
            texto: "x".to_owned(),
            versao: 1,
        },
        ItemRag {
            id: duplicate,
            title: "b".to_owned(),
            texto: "y".to_owned(),
            versao: 1,
        },
    ];
    match index.index_agent(org, agente, &two).await {
        Err(RagError::Item(mensagem)) => assert!(mensagem.contains("repeated")),
        other => panic!("expected a repeated item error, got {other:?}"),
    }

    assert!(matches!(
        index.search_vector(org, agente, "something", 0).await,
        Err(RagError::Configuration(_))
    ));
    assert!(matches!(
        index.search_words(org, agente, "something", 0),
        Err(RagError::Configuration(_))
    ));
    assert!(
        index
            .search_vector(org, agente, "   ", 3)
            .await
            .expect("empty query")
            .is_empty()
    );
}
