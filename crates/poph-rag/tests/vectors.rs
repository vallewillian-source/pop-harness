mod support;

use poph_rag::{Embedder, ModelConfig, OrtEmbedder};

use support::{MIN_COSINE, available_model, cosine, reference_vectors};

#[tokio::test]
async fn vectors_match_spike_reference() {
    let Some(folder) = available_model("vectors_match_the_spike_reference") else {
        return;
    };
    let modelo = OrtEmbedder::open_model(
        &ModelConfig {
            directory: folder,
            threads: 4,
        },
        None,
    )
    .expect("open the installed model");
    let (texts, reference_vectors) = reference_vectors();

    let actual_vectors = modelo
        .embed_batch(&texts)
        .await
        .expect("generate the vectors");

    assert_eq!(actual_vectors.len(), reference_vectors.len());
    let mut worst = 1.0f32;
    for (expected, actual) in reference_vectors.iter().zip(&actual_vectors) {
        assert_eq!(actual.len(), 384, "vector dimension");
        worst = worst.min(cosine(expected, actual));
    }
    println!("vectors: worst cosine against the reference = {worst:.7} (minimum {MIN_COSINE})");
    assert!(
        worst >= MIN_COSINE,
        "vector different from the spike reference: cosine {worst}"
    );
}

#[tokio::test]
async fn batch_and_single_text_return_same_vector() {
    let Some(folder) = available_model("batch_and_single_text_give_the_same_vector") else {
        return;
    };
    let modelo = OrtEmbedder::open_model(
        &ModelConfig {
            directory: folder,
            threads: 4,
        },
        None,
    )
    .expect("open the model");
    let (texts, _) = reference_vectors();

    let batched = modelo.embed_batch(&texts).await.expect("batch");
    let mut worst = 1.0f32;
    for (index, texto) in texts.iter().enumerate() {
        let single = modelo
            .embed_batch(std::slice::from_ref(texto))
            .await
            .expect("single text");
        worst = worst.min(cosine(&batched[index], &single[0]));
    }
    println!("batch x single text: worst cosine = {worst:.7}");
    assert!(
        worst >= MIN_COSINE,
        "the batch padding changes the vector: cosine {worst}"
    );
}

#[tokio::test]
async fn repeated_text_returns_same_vector() {
    let Some(folder) = available_model("same_text_same_vector_twice") else {
        return;
    };
    let modelo = OrtEmbedder::open_model(
        &ModelConfig {
            directory: folder,
            threads: 4,
        },
        None,
    )
    .expect("open the model");
    let (texts, _) = reference_vectors();

    let first = modelo.embed_batch(&texts).await.expect("first");
    let second = modelo.embed_batch(&texts).await.expect("second");
    assert_eq!(
        first, second,
        "the same input must give the same vector, bit by bit"
    );
}
