mod support;

use poph_rag::vector::{cosine, dot_product, norm, quantize};
use poph_rag::{Embedder, ModelConfig, OrtEmbedder};
use serde_json::Value;

use support::{available_model, cosine as cosine_f32};

const CORPUS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../spike/hr02/fixtures/corpus350.json"
);
const QUERIES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../spike/hr02/fixtures/queries350.json"
);

fn quantize_fixed_scale(v: &[f32]) -> Vec<i8> {
    v.iter()
        .map(|x| (x * 127.0).round().clamp(-127.0, 127.0) as i8)
        .collect()
}

fn rank_scores(scores: &[f32], k: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by(|a, b| {
        scores[*b]
            .partial_cmp(&scores[*a])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(b))
    });
    order.truncate(k);
    order
}

fn ranking_int8(query: &[i8], corpus: &[Vec<i8>], norms: &[f32], k: usize) -> Vec<usize> {
    let nq = norm(query);
    let scores: Vec<f32> = corpus
        .iter()
        .zip(norms)
        .map(|(c, nc)| cosine(dot_product(query, c), nq, *nc))
        .collect();
    rank_scores(&scores, k)
}

#[tokio::test]
async fn int8_quantization_preserves_search_on_spike_corpus() {
    let Some(folder) = available_model("quantizacao_int8_mantem_a_busca_do_corpus_do_spike") else {
        return;
    };
    let Ok(raw_corpus) = std::fs::read_to_string(CORPUS) else {
        eprintln!("SKIPPED: spike corpus not found at {CORPUS}");
        return;
    };
    let Ok(raw_queries) = std::fs::read_to_string(QUERIES) else {
        eprintln!("SKIPPED: spike queries not found at {QUERIES}");
        return;
    };
    let corpus: Vec<String> = serde_json::from_str::<Value>(&raw_corpus)
        .expect("the corpus is JSON")
        .as_array()
        .expect("list of passages")
        .iter()
        .map(|t| t["text"].as_str().expect("passage text").to_owned())
        .collect();
    let queries: Vec<(String, usize)> = serde_json::from_str::<Value>(&raw_queries)
        .expect("the queries are JSON")
        .as_array()
        .expect("list of queries")
        .iter()
        .map(|c| {
            (
                c["q"].as_str().expect("query text").to_owned(),
                c["gold"].as_u64().expect("gold label") as usize,
            )
        })
        .collect();

    let model = OrtEmbedder::open_model(
        &ModelConfig {
            directory: folder,
            threads: 4,
        },
        None,
    )
    .expect("open the installed model");
    let corpus_vectors = model.embed_batch(&corpus).await.expect("corpus vectors");
    let query_texts: Vec<String> = queries.iter().map(|(q, _)| q.clone()).collect();
    let query_vectors = model
        .embed_batch(&query_texts)
        .await
        .expect("query vectors");

    let fixed: Vec<Vec<i8>> = corpus_vectors
        .iter()
        .map(|v| quantize_fixed_scale(v))
        .collect();
    let fixed_norms: Vec<f32> = fixed.iter().map(|q| norm(q)).collect();
    let greater: Vec<Vec<i8>> = corpus_vectors.iter().map(|v| quantize(v)).collect();
    let scaled_norms: Vec<f32> = greater.iter().map(|q| norm(q)).collect();

    let mean_cosine = |quantized: &[Vec<i8>]| -> f32 {
        corpus_vectors
            .iter()
            .zip(quantized)
            .map(|(v, q)| {
                let as_float: Vec<f32> = q.iter().map(|x| f32::from(*x)).collect();
                cosine_f32(v, &as_float)
            })
            .sum::<f32>()
            / corpus_vectors.len() as f32
    };

    let (mut float_hits, mut fixed_hits, mut scaled_hits) = (0usize, 0usize, 0usize);
    let (mut fixed_top_three, mut scaled_top_three) = (0usize, 0usize);
    let mut same_top_three_order = 0usize;
    for (i, (_, gold)) in queries.iter().enumerate() {
        let query = &query_vectors[i];
        let scores_f32: Vec<f32> = corpus_vectors
            .iter()
            .map(|c| cosine_f32(query, c))
            .collect();
        let float_rank = rank_scores(&scores_f32, 3);

        let fixed_rank = ranking_int8(&quantize_fixed_scale(query), &fixed, &fixed_norms, 3);
        let scaled_rank = ranking_int8(&quantize(query), &greater, &scaled_norms, 3);

        float_hits += usize::from(float_rank[0] == *gold);
        fixed_hits += usize::from(fixed_rank[0] == *gold);
        scaled_hits += usize::from(scaled_rank[0] == *gold);
        fixed_top_three += usize::from(fixed_rank.contains(gold));
        scaled_top_three += usize::from(scaled_rank.contains(gold));
        same_top_three_order += usize::from(scaled_rank == float_rank);
    }
    let agreement = same_top_three_order as f32 / queries.len() as f32;

    println!(
        "corpus passages: {}, queries with a gold label: {}",
        corpus.len(),
        queries.len()
    );
    println!(
        "mean cosine float × int8, fixed scale (old): {:.5}",
        mean_cosine(&fixed)
    );
    println!(
        "mean cosine float × int8, by the largest component (current): {:.5}",
        mean_cosine(&greater)
    );
    println!("first-place hits, float: {float_hits}/{}", queries.len());
    println!(
        "first-place hits, int8 fixed scale: {fixed_hits}/{}",
        queries.len()
    );
    println!(
        "first-place hits, int8 by the largest component: {scaled_hits}/{}",
        queries.len()
    );
    println!(
        "gold label inside the top-3, int8 fixed scale: {fixed_top_three}/{}",
        queries.len()
    );
    println!(
        "gold label inside the top-3, int8 by the largest component: {scaled_top_three}/{}",
        queries.len()
    );
    println!("top-3 with the same order as float (current int8): {agreement:.3}");

    assert!(
        mean_cosine(&greater) > 0.9999,
        "the current quantization distorts the vectors beyond what is expected"
    );
}
