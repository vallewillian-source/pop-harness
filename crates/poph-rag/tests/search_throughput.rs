use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use poph_rag::memory::rss_bytes;
use poph_rag::{FakeEmbedder, Index, IndexConfig, ItemRag};
use poph_types::{AgentId, KnowledgeItemId, OrgId};

const CHUNKS: usize = 100_000;
const QUERIES: usize = 300;

fn percentile(samples: &mut [f64], p: f64) -> f64 {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let position = ((samples.len() as f64 - 1.0) * p).round() as usize;
    samples[position]
}

#[tokio::test]
#[ignore = "load of 100 thousand passages: run with --release --ignored"]
async fn exact_search_over_hundred_thousand_int8_chunks() {
    let folder: PathBuf =
        std::env::temp_dir().join(format!("poph-rag-throughput-{}", std::process::id()));
    fs::create_dir_all(&folder).expect("temporary folder");
    let path = folder.join("rag.db");

    let rss_before = rss_bytes();
    let (index, _) = Index::open(
        &path,
        Arc::new(FakeEmbedder::new()),
        IndexConfig {
            memory_budget_bytes: 1 << 30,
        },
    )
    .expect("open the rag.db");
    let (org, agente) = (OrgId::generate(), AgentId::generate());

    let items: Vec<ItemRag> = (0..CHUNKS)
        .map(|n| ItemRag {
            id: KnowledgeItemId::generate(),
            title: format!("Item {n}"),
            texto: format!(
                "Text of item number {n}, with the word{} and the term group{}.",
                n % 997,
                n % 53
            ),
            versao: 1,
        })
        .collect();
    let start = Instant::now();
    let report = index
        .index_agent(org, agente, &items)
        .await
        .expect("index 100 thousand items");
    let indexing_seconds = start.elapsed().as_secs_f64();
    assert_eq!(report.stored_chunks, CHUNKS);

    let start = Instant::now();
    index
        .search_vector(org, agente, "word5 group3", 3)
        .await
        .expect("first search");
    let load_ms = start.elapsed().as_secs_f64() * 1000.0;
    let rss_after_load = rss_bytes();

    let mut timings_ms = Vec::with_capacity(QUERIES);
    let mut matches = 0usize;
    for n in 0..QUERIES {
        let target = (n * 331) % CHUNKS;
        let query = format!(
            "Item {target}\nText of item number {target}, with the word{} and the term group{}.",
            target % 997,
            target % 53
        );
        let start = Instant::now();
        let hits = index
            .search_vector(org, agente, &query, 3)
            .await
            .expect("search");
        timings_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        if hits.first().map(|a| a.chunk.title.clone()) == Some(format!("Item {target}")) {
            matches += 1;
        }
    }
    let p50 = percentile(&mut timings_ms.clone(), 0.50);
    let p95 = percentile(&mut timings_ms, 0.95);

    println!("passages in the agent: {CHUNKS}");
    println!("indexing (fake embedder, 100 thousand items): {indexing_seconds:.2} s");
    println!("first query (loads the agent from rag.db): {load_ms:.1} ms");
    println!("measured queries: {QUERIES}, p50 {p50:.2} ms, p95 {p95:.2} ms");
    println!("first-place hits of the exact item: {matches}/{QUERIES}");
    println!(
        "index memory (estimate from the vectors): {:.1} MB ({} bytes per passage)",
        index.bytes_in_memory() as f64 / 1e6,
        index.bytes_in_memory() / CHUNKS
    );
    if let (Some(before), Some(after)) = (rss_before, rss_after_load) {
        println!(
            "process RSS after the load: +{:.1} MB compared to the start of the test",
            (after.saturating_sub(before)) as f64 / 1e6
        );
    }

    assert_eq!(matches, QUERIES, "the identical text must come out first");

    let (small_org, small_agent) = (OrgId::generate(), AgentId::generate());
    let small_items: Vec<ItemRag> = (0..200)
        .map(|n| ItemRag {
            id: KnowledgeItemId::generate(),
            title: format!("Item {n}"),
            texto: format!("Text of item number {n}, with the word{}.", n % 97),
            versao: 1,
        })
        .collect();
    index
        .index_agent(small_org, small_agent, &small_items)
        .await
        .expect("index 200 items");
    index
        .search_vector(small_org, small_agent, "word3", 3)
        .await
        .expect("load the small agent");
    let mut small_timings_ms = Vec::with_capacity(QUERIES);
    for n in 0..QUERIES {
        let target = (n * 7) % 200;
        let query = format!(
            "Item {target}\nText of item number {target}, with the word{}.",
            target % 97
        );
        let start = Instant::now();
        index
            .search_vector(small_org, small_agent, &query, 3)
            .await
            .expect("small search");
        small_timings_ms.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let p50_small = percentile(&mut small_timings_ms.clone(), 0.50);
    let p95_small = percentile(&mut small_timings_ms, 0.95);
    println!(
        "agent of 200 passages: p50 {:.4} ms, p95 {:.4} ms (HR-01 measured 0.0135 ms p50 with the same size)",
        p50_small, p95_small
    );
    let _ = fs::remove_dir_all(&folder);
}
