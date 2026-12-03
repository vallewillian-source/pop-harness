use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use poph_rag::{
    Embedder, FakeEmbedder, Index, IndexConfig, ItemRag, ModelConfig, OrtEmbedder, SearchConfig,
};
use poph_types::{AgentId, KnowledgeItemId, OrgId};
use serde_json::Value;

fn model_folder() -> PathBuf {
    match std::env::var_os("POPH_TEST_MODELS") {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/modelos")),
    }
}

fn available_model(nome: &str) -> Option<PathBuf> {
    let folder = model_folder();
    if folder.join("model_int8.onnx").is_file() && folder.join("tokenizer.json").is_file() {
        return Some(folder);
    }
    eprintln!("SKIPPED ({nome}): model not installed; run `poph model install` first");
    None
}

struct TempFolder(PathBuf);

impl TempFolder {
    fn new(nome: &str) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path =
            std::env::temp_dir().join(format!("poph-hybrid-{nome}-{}-{now}", std::process::id()));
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

struct Labeled {
    id: String,
    title: String,
    texto: String,
}

fn fixture() -> (Vec<Labeled>, Vec<(String, Vec<String>)>) {
    let raw: Value = serde_json::from_str(include_str!("fixtures/questions_labeled.json"))
        .expect("the fixture is valid JSON");
    let items = raw["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| Labeled {
            id: item["id"].as_str().expect("id").to_owned(),
            title: item["title"].as_str().expect("title").to_owned(),
            texto: item["text"].as_str().expect("text").to_owned(),
        })
        .collect();
    let questions = raw["questions"]
        .as_array()
        .expect("questions")
        .iter()
        .map(|question| {
            (
                question["question"].as_str().expect("question").to_owned(),
                question["expected"]
                    .as_array()
                    .expect("expected")
                    .iter()
                    .map(|id| id.as_str().expect("expected id").to_owned())
                    .collect(),
            )
        })
        .collect();
    (items, questions)
}

fn item_id(_text: &str) -> KnowledgeItemId {
    KnowledgeItemId::generate()
}

#[tokio::test]
async fn hybrid_matches_or_beats_vector_only_in_top_three() {
    let Some(model_folder) = available_model("hibrida_acerta_top3") else {
        return;
    };
    let (items, questions) = fixture();
    assert_eq!(items.len(), 24);
    assert_eq!(questions.len(), 30);

    let folder = TempFolder::new("top3");
    let embedder: Arc<dyn Embedder> = Arc::new(
        OrtEmbedder::open_model(
            &ModelConfig {
                directory: model_folder,
                ..ModelConfig::default()
            },
            None,
        )
        .expect("open the model"),
    );
    let (index, _) =
        Index::open(&folder.rag_db(), embedder, IndexConfig::default()).expect("open the index");
    let org = OrgId::generate();
    let agente = AgentId::generate();

    let mut item_ids = Vec::new();
    let mut for_index = Vec::new();
    for item in &items {
        let id = item_id(&item.id);
        item_ids.push((item.id.clone(), id));
        for_index.push(ItemRag {
            id,
            title: item.title.clone(),
            texto: item.texto.clone(),
            versao: 1,
        });
    }
    index
        .index_agent(org, agente, &for_index)
        .await
        .expect("index the fixture");

    let mut vector_hits = 0;
    let mut hybrid_hits = 0;
    let mut vector_misses = Vec::new();
    let mut hybrid_misses = Vec::new();
    for (question, expected_labels) in &questions {
        let expected: Vec<KnowledgeItemId> = item_ids
            .iter()
            .filter(|(label, _)| expected_labels.contains(label))
            .map(|(_, id)| *id)
            .collect();

        let vector = index
            .search_vector(org, agente, question, 3)
            .await
            .expect("vector search");
        let vector_matched = vector.iter().any(|hit| expected.contains(&hit.chunk.item));
        if vector_matched {
            vector_hits += 1;
        } else {
            vector_misses.push(question.clone());
        }

        let hybrid = index
            .search_hybrid(
                org,
                agente,
                question,
                &SearchConfig {
                    top_k: 3,
                    cutoff: 0.0,
                    depth: 20,
                },
            )
            .await
            .expect("hybrid search");
        let hybrid_matched = hybrid.iter().any(|hit| expected.contains(&hit.chunk.item));
        if hybrid_matched {
            hybrid_hits += 1;
        } else {
            hybrid_misses.push(question.clone());
        }
    }

    let total = questions.len();
    eprintln!(
        "top-3 accuracy: vector only {vector_hits}/{total} ({:.1}%); hybrid {hybrid_hits}/{total} ({:.1}%)",
        vector_hits as f64 * 100.0 / total as f64,
        hybrid_hits as f64 * 100.0 / total as f64,
    );
    if !vector_misses.is_empty() {
        eprintln!("vector misses: {vector_misses:?}");
    }
    if !hybrid_misses.is_empty() {
        eprintln!("hybrid misses: {hybrid_misses:?}");
    }
    assert!(
        hybrid_hits >= vector_hits,
        "the hybrid search must hit at least as much as the vector one \
         (hybrid {hybrid_hits}, vector {vector_hits})"
    );
}

#[tokio::test]
async fn relevance_cutoff_excludes_unrelated_chunk() {
    let folder = TempFolder::new("corte");
    let embedder: Arc<dyn Embedder> = Arc::new(FakeEmbedder::new());
    let (index, _) =
        Index::open(&folder.rag_db(), embedder, IndexConfig::default()).expect("open the index");
    let org = OrgId::generate();
    let agente = AgentId::generate();
    let item = item_id("prazo");
    index
        .index_agent(
            org,
            agente,
            &[ItemRag {
                id: item,
                title: "Scheduling deadline".to_owned(),
                texto:
                    "The deadline to schedule a pest control service is up to 48 business hours."
                        .to_owned(),
                versao: 1,
            }],
        )
        .await
        .expect("index");

    let without_cutoff = index
        .search_hybrid(
            org,
            agente,
            "what is the price of the leather shoe",
            &SearchConfig {
                top_k: 3,
                cutoff: 0.0,
                depth: 20,
            },
        )
        .await
        .expect("search without the cutoff");
    assert!(
        !without_cutoff.is_empty(),
        "without the cutoff, the top-3 comes back"
    );

    let with_cutoff = index
        .search_hybrid(
            org,
            agente,
            "what is the price of the leather shoe",
            &SearchConfig {
                top_k: 3,
                cutoff: 0.6,
                depth: 20,
            },
        )
        .await
        .expect("search with the cutoff");
    assert!(
        with_cutoff.is_empty(),
        "with a cutoff of 0.6 the unrelated chunk cannot come back: {with_cutoff:?}"
    );
}

#[tokio::test]
async fn hybrid_keeps_orgs_isolated() {
    let folder = TempFolder::new("orgs");
    let embedder: Arc<dyn Embedder> = Arc::new(FakeEmbedder::new());
    let (index, _) =
        Index::open(&folder.rag_db(), embedder, IndexConfig::default()).expect("open the index");
    let org_a = OrgId::generate();
    let org_b = OrgId::generate();
    let agente = AgentId::generate();
    let item = item_id("segredo");
    index
        .index_agent(
            org_a,
            agente,
            &[ItemRag {
                id: item,
                title: "Internal code".to_owned(),
                texto: "The customer internal code is turquoise blue.".to_owned(),
                versao: 1,
            }],
        )
        .await
        .expect("index");
    let in_other_org = index
        .search_hybrid(
            org_b,
            agente,
            "internal code turquoise blue",
            &SearchConfig::default(),
        )
        .await
        .expect("search in the other org");
    assert!(
        in_other_org.is_empty(),
        "a chunk from another org cannot come back"
    );
}
