use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use poph_rag::{
    Embedder, FakeEmbedder, Index, IndexConfig, ModelConfig, OrtEmbedder, ProductRag, SearchConfig,
};
use poph_types::{AgentId, OrgId, ProductId};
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
            std::env::temp_dir().join(format!("poph-products-{nome}-{}-{now}", std::process::id()));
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
    nome: String,
    aliases: Vec<String>,
    descricao: String,
    tags: Vec<String>,
}

fn fixture() -> (Vec<Labeled>, Vec<(String, Vec<String>)>) {
    let raw: Value = serde_json::from_str(include_str!("fixtures/products_labeled.json"))
        .expect("the fixture is valid JSON");
    let products = raw["products"]
        .as_array()
        .expect("products")
        .iter()
        .map(|product| Labeled {
            id: product["id"].as_str().expect("id").to_owned(),
            nome: product["name"].as_str().expect("name").to_owned(),
            aliases: string_list(&product["aliases"]),
            descricao: product["description"]
                .as_str()
                .expect("description")
                .to_owned(),
            tags: string_list(&product["tags"]),
        })
        .collect();
    let queries = raw["queries"]
        .as_array()
        .expect("queries")
        .iter()
        .map(|query| {
            (
                query["query"].as_str().expect("query").to_owned(),
                string_list(&query["expected"]),
            )
        })
        .collect();
    (products, queries)
}

fn string_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("list")
        .iter()
        .map(|item| item.as_str().expect("text").to_owned())
        .collect()
}

fn product_text(product: &Labeled) -> String {
    let mut texto = product.nome.clone();
    if !product.aliases.is_empty() {
        texto.push_str(&format!("\nAlso known as: {}", product.aliases.join(", ")));
    }
    if !product.descricao.trim().is_empty() {
        texto.push_str(&format!("\nDescription: {}", product.descricao.trim()));
    }
    if !product.tags.is_empty() {
        texto.push_str(&format!("\nTags: {}", product.tags.join(", ")));
    }
    texto
}

#[tokio::test]
async fn product_hybrid_matches_or_beats_vector_only_in_top_three() {
    let Some(model_folder) = available_model("produtos_hibrida") else {
        return;
    };
    let (products, queries) = fixture();
    assert_eq!(products.len(), 12, "the fixture has 12 products");
    assert_eq!(queries.len(), 20, "the fixture has 20 queries");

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

    let mut item_ids: Vec<(String, ProductId)> = Vec::new();
    let mut for_index = Vec::new();
    for product in &products {
        let id = ProductId::generate();
        item_ids.push((product.id.clone(), id));
        for_index.push(ProductRag {
            id,
            nome: product.nome.clone(),
            texto: product_text(product),
            versao: 1,
        });
    }
    index
        .index_products(org, agente, &for_index)
        .await
        .expect("index the fixture");

    let config = SearchConfig {
        top_k: 3,
        cutoff: 0.0,
        depth: 20,
    };
    let mut vector_hits = 0;
    let mut hybrid_hits = 0;
    let mut vector_misses = Vec::new();
    let mut hybrid_misses = Vec::new();
    for (query, expected_labels) in &queries {
        let expected: Vec<ProductId> = item_ids
            .iter()
            .filter(|(label, _)| expected_labels.contains(label))
            .map(|(_, id)| *id)
            .collect();

        let vector = index
            .search_products_vector(org, agente, query, 3)
            .await
            .expect("vector search");
        if vector.iter().any(|hit| expected.contains(&hit.product)) {
            vector_hits += 1;
        } else {
            vector_misses.push(query.clone());
        }

        let hybrid = index
            .search_products(org, agente, query, &config)
            .await
            .expect("hybrid search");
        if hybrid.iter().any(|hit| expected.contains(&hit.product)) {
            hybrid_hits += 1;
        } else {
            hybrid_misses.push(query.clone());
        }
    }

    let total = queries.len();
    eprintln!(
        "top-3 accuracy (products): vector only {vector_hits}/{total} ({:.1}%); hybrid \
         {hybrid_hits}/{total} ({:.1}%)",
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
        "the product hybrid search must hit at least as much as the vector one \
         (hybrid {hybrid_hits}, vector {vector_hits})"
    );
}

#[tokio::test]
async fn changing_price_keeps_index_hash() {
    let folder = TempFolder::new("price");
    let embedder: Arc<dyn Embedder> = Arc::new(FakeEmbedder::new());
    let (index, _) =
        Index::open(&folder.rag_db(), embedder, IndexConfig::default()).expect("open the index");
    let org = OrgId::generate();
    let agente = AgentId::generate();
    let product = ProductRag {
        id: ProductId::generate(),
        nome: "Cockroach pest control".to_owned(),
        texto: "Cockroach pest control\nAlso known as: cockroaches, cockroach".to_owned(),
        versao: 1,
    };
    index
        .index_products(org, agente, std::slice::from_ref(&product))
        .await
        .expect("indexa");
    let before = index
        .indexed_products(org, agente)
        .expect("read the hashes");

    let after = index
        .index_products(org, agente, std::slice::from_ref(&product))
        .await
        .expect("reindex");
    assert_eq!(after.changed_items, 0);
    assert_eq!(after.generated_embeddings, 0, "nothing was re-embedded");
    assert_eq!(before, index.indexed_products(org, agente).expect("hashes"));
}

#[tokio::test]
async fn product_removed_from_list_disappears_from_index() {
    let folder = TempFolder::new("leaves");
    let embedder: Arc<dyn Embedder> = Arc::new(FakeEmbedder::new());
    let (index, _) =
        Index::open(&folder.rag_db(), embedder, IndexConfig::default()).expect("open the index");
    let org = OrgId::generate();
    let agente = AgentId::generate();
    let roaches = ProductRag {
        id: ProductId::generate(),
        nome: "Cockroach pest control".to_owned(),
        texto: "Cockroach pest control\nAlso known as: cockroaches".to_owned(),
        versao: 1,
    };
    let termites = ProductRag {
        id: ProductId::generate(),
        nome: "Termite pest control".to_owned(),
        texto: "Termite pest control\nAlso known as: termites".to_owned(),
        versao: 1,
    };
    index
        .index_products(org, agente, &[roaches.clone(), termites.clone()])
        .await
        .expect("indexa");
    let config = SearchConfig {
        top_k: 5,
        cutoff: 0.0,
        depth: 20,
    };
    let hits = index
        .search_products(org, agente, "termites", &config)
        .await
        .expect("search");
    assert!(hits.iter().any(|hit| hit.product == termites.id));

    let report = index
        .index_products(org, agente, std::slice::from_ref(&roaches))
        .await
        .expect("reindex");
    assert_eq!(report.removed_items, 1);
    let hits = index
        .search_products(org, agente, "termites", &config)
        .await
        .expect("search");
    assert!(
        hits.iter().all(|hit| hit.product != termites.id),
        "a product outside the list does not come back from the search"
    );
}
