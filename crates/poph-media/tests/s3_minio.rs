use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use poph_media::{MediaError, MediaStore, S3Client, agent_avatar_key, object_key};
use poph_types::config::{MediaBackend, MediaConfig, MediaS3Config};
use poph_types::{OrgId, Secret};
use sha2::{Digest, Sha256};

struct TestEnv {
    endpoint: String,
    region: String,
    bucket: String,
    access_key: String,
    secret_key: String,
}

fn load_env() -> Option<TestEnv> {
    let endpoint = std::env::var("POPH_TEST_S3_ENDPOINT").ok();
    let region = std::env::var("POPH_TEST_S3_REGION").ok();
    let bucket = std::env::var("POPH_TEST_S3_BUCKET").ok();
    let access_key = std::env::var("POPH_TEST_S3_ACCESS_KEY").ok();
    let secret_key = std::env::var("POPH_TEST_S3_SECRET_KEY").ok();
    let complete = [
        endpoint.as_deref(),
        region.as_deref(),
        bucket.as_deref(),
        access_key.as_deref(),
        secret_key.as_deref(),
    ]
    .iter()
    .all(|value| value.is_some_and(|text| !text.trim().is_empty()));
    if !complete {
        eprintln!("SKIPPED: MinIO test bucket environment POPH_TEST_S3_* is not set");
        return None;
    }
    Some(TestEnv {
        endpoint: endpoint.expect("endpoint"),
        region: region.expect("region"),
        bucket: bucket.expect("bucket"),
        access_key: access_key.expect("access key"),
        secret_key: secret_key.expect("secret key"),
    })
}

fn s3_config(env: &TestEnv, prefix: &str) -> MediaS3Config {
    MediaS3Config {
        endpoint: env.endpoint.clone(),
        region: env.region.clone(),
        bucket: env.bucket.clone(),
        prefix: prefix.to_owned(),
        path_style: true,
        access_key_env: "POPH_TEST_S3_ACCESS_KEY".to_owned(),
        secret_key_env: "POPH_TEST_S3_SECRET_KEY".to_owned(),
    }
}

fn client(env: &TestEnv) -> S3Client {
    S3Client::new(
        &s3_config(env, ""),
        env.access_key.clone(),
        Secret::new(env.secret_key.clone()),
    )
    .expect("S3 client")
}

fn store(env: &TestEnv, prefix: &str) -> MediaStore {
    let config = MediaConfig {
        backend: MediaBackend::S3,
        s3: Some(s3_config(env, prefix)),
        ..MediaConfig::default()
    };
    MediaStore::from_config(
        &config,
        std::env::temp_dir().join("poph-media-test-blobs"),
        |name| match name {
            "POPH_TEST_S3_ACCESS_KEY" => Some(env.access_key.clone()),
            "POPH_TEST_S3_SECRET_KEY" => Some(env.secret_key.clone()),
            _ => None,
        },
        None,
    )
    .expect("media store")
}

fn fresh_prefix(tag: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let index = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("it-{}-{tag}-{nanos}-{index}/", std::process::id())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn generated_bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|index| seed.wrapping_add((index % 251) as u8))
        .collect()
}

async fn cleanup(client: &S3Client, prefix: &str) {
    let mut continuation = None;
    let mut keys = Vec::new();
    loop {
        let Ok(page) = client.list_objects(prefix, continuation.as_deref()).await else {
            return;
        };
        keys.extend(page.objects.into_iter().map(|object| object.key));
        match page.next_continuation {
            Some(token) if !token.is_empty() => continuation = Some(token),
            _ => break,
        }
    }
    futures::stream::iter(keys)
        .for_each_concurrent(16, |key| async move {
            let _ = client.delete_object(&key).await;
        })
        .await;
}

#[tokio::test]
async fn put_get_round_trip_and_sha256() {
    let Some(env) = load_env() else {
        return;
    };
    let client = client(&env);
    client.head_bucket().await.expect("bucket is reachable");
    let prefix = fresh_prefix("round-trip");
    let key = format!("{prefix}object.bin");
    let bytes = generated_bytes(131_072, 17);
    let digest = sha256_hex(&bytes);
    client
        .put_object(&key, &bytes, "application/octet-stream")
        .await
        .expect("put object");
    let info = client.head_object(&key).await.expect("head object");
    assert_eq!(info.size, bytes.len() as u64);
    assert_eq!(
        info.content_type.as_deref(),
        Some("application/octet-stream")
    );
    let loaded = client
        .get_object(&key, 1_048_576)
        .await
        .expect("get object");
    assert_eq!(loaded.len(), bytes.len());
    assert_eq!(sha256_hex(&loaded), digest);
    assert_eq!(loaded, bytes);
    cleanup(&client, &prefix).await;
}

#[tokio::test]
async fn dedupe_overwrite_keeps_one_object_with_the_latest_bytes() {
    let Some(env) = load_env() else {
        return;
    };
    let client = client(&env);
    let prefix = fresh_prefix("overwrite");
    let key = format!("{prefix}same-key.bin");
    let first = generated_bytes(2_048, 3);
    let second = generated_bytes(2_048, 9);
    client
        .put_object(&key, &first, "application/octet-stream")
        .await
        .expect("first put");
    client
        .put_object(&key, &first, "application/octet-stream")
        .await
        .expect("repeat put");
    client
        .put_object(&key, &second, "application/octet-stream")
        .await
        .expect("overwrite put");
    let page = client.list_objects(&prefix, None).await.expect("list");
    assert_eq!(page.objects.len(), 1);
    assert_eq!(page.objects[0].key, key);
    let loaded = client.get_object(&key, 1_048_576).await.expect("get");
    assert_eq!(loaded, second);
    assert_ne!(loaded, first);

    let store = store(&env, &format!("{prefix}store/"));
    let org = OrgId::generate();
    let digest = sha256_hex(&second);
    store
        .put(org, &digest, "image/png", &second)
        .await
        .expect("store put");
    store
        .put(org, &digest, "image/png", &second)
        .await
        .expect("store dedupe put");
    let listed = store.list(org).await.expect("store list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].hash, digest);
    assert_eq!(
        listed[0].key,
        object_key(&format!("{prefix}store/"), org, &digest)
    );
    cleanup(&client, &prefix).await;
}

#[tokio::test]
async fn get_with_limit_aborts_before_returning_the_object() {
    let Some(env) = load_env() else {
        return;
    };
    let client = client(&env);
    let prefix = fresh_prefix("limit");
    let key = format!("{prefix}large.bin");
    let bytes = generated_bytes(65_536, 5);
    client
        .put_object(&key, &bytes, "application/octet-stream")
        .await
        .expect("put");
    let error = client
        .get_object(&key, bytes.len() as u64 - 1)
        .await
        .expect_err("limit below size");
    assert!(matches!(error, MediaError::TooLarge), "{error:?}");
    let loaded = client
        .get_object(&key, bytes.len() as u64)
        .await
        .expect("exact limit");
    assert_eq!(loaded, bytes);

    let store = store(&env, &format!("{prefix}store/"));
    let org = OrgId::generate();
    let digest = sha256_hex(&bytes);
    store
        .put(org, &digest, "application/pdf", &bytes)
        .await
        .expect("store put");
    let error = store
        .get(org, &digest, 1_024)
        .await
        .expect_err("store limit");
    assert!(matches!(error, MediaError::TooLarge), "{error:?}");
    cleanup(&client, &prefix).await;
}

#[tokio::test]
async fn head_missing_object_is_not_found() {
    let Some(env) = load_env() else {
        return;
    };
    let client = client(&env);
    let prefix = fresh_prefix("missing");
    let key = format!("{prefix}absent.bin");
    let error = client.head_object(&key).await.expect_err("missing head");
    assert!(matches!(error, MediaError::NotFound), "{error:?}");
    let error = client
        .get_object(&key, 1_024)
        .await
        .expect_err("missing get");
    assert!(matches!(error, MediaError::NotFound), "{error:?}");

    let store = store(&env, &prefix);
    let org = OrgId::generate();
    let digest = sha256_hex(b"absent");
    assert!(!store.exists(org, &digest).await.expect("exists"));
    let error = store
        .get(org, &digest, 1_024)
        .await
        .expect_err("store missing");
    assert!(matches!(error, MediaError::NotFound), "{error:?}");
}

#[tokio::test]
async fn list_objects_follows_continuation_tokens() {
    let Some(env) = load_env() else {
        return;
    };
    let client = client(&env);
    let prefix = fresh_prefix("list");
    let total = 1_001u32;
    futures::stream::iter(0..total)
        .for_each_concurrent(16, |index| {
            let key = format!("{prefix}item-{index:05}");
            let client = &client;
            async move {
                client
                    .put_object(&key, b"x", "application/octet-stream")
                    .await
                    .expect("put listed object");
            }
        })
        .await;
    let first = client
        .list_objects(&prefix, None)
        .await
        .expect("first page");
    assert!(!first.objects.is_empty());
    assert!(first.objects.len() <= 1_000, "{}", first.objects.len());
    let token = first
        .next_continuation
        .clone()
        .expect("first page is truncated");
    let second = client
        .list_objects(&prefix, Some(&token))
        .await
        .expect("second page");
    let mut keys: Vec<String> = first
        .objects
        .into_iter()
        .chain(second.objects)
        .map(|object| object.key)
        .collect();
    assert_eq!(keys.len() as u32, total);
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len() as u32, total);
    cleanup(&client, &prefix).await;
}

#[tokio::test]
async fn delete_removes_the_object_and_is_idempotent_through_the_store() {
    let Some(env) = load_env() else {
        return;
    };
    let client = client(&env);
    let prefix = fresh_prefix("delete");
    let key = format!("{prefix}removed.bin");
    client
        .put_object(&key, b"to-delete", "application/octet-stream")
        .await
        .expect("put");
    client.delete_object(&key).await.expect("delete");
    let error = client.head_object(&key).await.expect_err("deleted head");
    assert!(matches!(error, MediaError::NotFound), "{error:?}");

    let store = store(&env, &format!("{prefix}store/"));
    let org = OrgId::generate();
    let bytes = b"store-delete";
    let digest = sha256_hex(bytes);
    store
        .put(org, &digest, "image/jpeg", bytes)
        .await
        .expect("store put");
    assert!(store.exists(org, &digest).await.expect("exists"));
    store.delete(org, &digest).await.expect("store delete");
    assert!(!store.exists(org, &digest).await.expect("exists after"));
    store
        .delete(org, &digest)
        .await
        .expect("delete is idempotent");
    cleanup(&client, &prefix).await;
}

#[tokio::test]
async fn wrong_secret_is_an_auth_error_without_the_secret_in_the_message() {
    let Some(env) = load_env() else {
        return;
    };
    let wrong_secret = format!("invalid-{}", env.secret_key);
    let client = S3Client::new(
        &s3_config(&env, ""),
        env.access_key.clone(),
        Secret::new(wrong_secret.clone()),
    )
    .expect("client");
    let prefix = fresh_prefix("auth");
    let key = format!("{prefix}forbidden.bin");
    let error = client
        .put_object(&key, b"denied", "application/octet-stream")
        .await
        .expect_err("wrong secret must fail");
    let message = error.to_string();
    assert!(
        matches!(error, MediaError::Remote { status: 403, .. }),
        "{error:?}"
    );
    assert!(!message.contains(&env.secret_key), "{message}");
    assert!(!message.contains(&wrong_secret), "{message}");
    assert!(!message.contains(&env.access_key), "{message}");

    let config = MediaConfig {
        backend: MediaBackend::S3,
        s3: Some(s3_config(&env, &prefix)),
        ..MediaConfig::default()
    };
    let broken = MediaStore::from_config(
        &config,
        std::env::temp_dir().join("poph-media-test-blobs"),
        |name| match name {
            "POPH_TEST_S3_ACCESS_KEY" => Some(env.access_key.clone()),
            "POPH_TEST_S3_SECRET_KEY" => Some(wrong_secret.clone()),
            _ => None,
        },
        None,
    )
    .expect("store");
    let error = broken
        .refresh_availability()
        .await
        .expect_err("head bucket with wrong secret");
    let message = error.to_string();
    assert!(
        matches!(error, MediaError::Remote { status: 403, .. }),
        "{error:?}"
    );
    assert!(!message.contains(&env.secret_key), "{message}");
    assert!(!message.contains(&env.access_key), "{message}");
    assert!(!broken.available());
}

#[tokio::test]
async fn endpoint_down_is_unavailable_within_the_timeout() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    drop(listener);
    let endpoint = format!("http://127.0.0.1:{port}");
    let config = MediaS3Config {
        endpoint: endpoint.clone(),
        region: "us-east-1".to_owned(),
        bucket: "pop-harness-media-test".to_owned(),
        prefix: "down-test/".to_owned(),
        path_style: true,
        access_key_env: "POPH_TEST_S3_ACCESS_KEY".to_owned(),
        secret_key_env: "POPH_TEST_S3_SECRET_KEY".to_owned(),
    };
    let client = S3Client::new(
        &config,
        "local-access",
        Secret::new("local-secret-value".to_owned()),
    )
    .expect("client");
    let started = Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(10), client.head_bucket()).await;
    let elapsed = started.elapsed();
    let error = result
        .expect("the request returns before the timeout")
        .expect_err("endpoint is down");
    assert!(matches!(error, MediaError::Unavailable { .. }), "{error:?}");
    assert!(elapsed < Duration::from_secs(10), "took {elapsed:?}");
    let message = error.to_string();
    assert!(!message.contains("local-secret-value"), "{message}");
    assert!(!message.contains("local-access"), "{message}");

    let media_config = MediaConfig {
        backend: MediaBackend::S3,
        s3: Some(config),
        ..MediaConfig::default()
    };
    let store = MediaStore::from_config(
        &media_config,
        std::env::temp_dir().join("poph-media-test-blobs"),
        |name| match name {
            "POPH_TEST_S3_ACCESS_KEY" => Some("local-access".to_owned()),
            "POPH_TEST_S3_SECRET_KEY" => Some("local-secret-value".to_owned()),
            _ => None,
        },
        None,
    )
    .expect("store");
    let result = tokio::time::timeout(Duration::from_secs(10), store.refresh_availability()).await;
    assert!(
        matches!(result, Ok(Err(MediaError::Unavailable { .. }))),
        "{result:?}"
    );
    assert!(!store.available());
}

#[tokio::test]
async fn agent_avatar_round_trip_stays_under_the_org_agent_prefix() {
    let Some(env) = load_env() else {
        return;
    };
    let client = client(&env);
    let prefix = fresh_prefix("avatar-store");
    let org = OrgId::generate();
    let bytes = generated_bytes(4096, 41);
    let digest = sha256_hex(&bytes);
    let store = store(&env, &prefix);
    store
        .put_agent_avatar(org, &digest, "image/webp", &bytes)
        .await
        .expect("put agent avatar");
    let key = agent_avatar_key(&prefix, org, &digest);
    let info = client.head_object(&key).await.expect("head agent avatar");
    assert_eq!(info.size, bytes.len() as u64);
    assert_eq!(info.content_type.as_deref(), Some("image/webp"));
    assert_eq!(
        client
            .get_object(&key, 1_048_576)
            .await
            .expect("raw get agent avatar"),
        bytes
    );
    assert_eq!(
        store
            .get_agent_avatar(org, &digest, 1_048_576)
            .await
            .expect("store get agent avatar"),
        bytes
    );
    assert!(
        store
            .exists_agent_avatar(org, &digest)
            .await
            .expect("agent avatar exists")
    );
    store
        .put(org, &digest, "image/gif", &bytes)
        .await
        .expect("put attachment with the same hash");
    let avatars = store
        .list_agent_avatars(org)
        .await
        .expect("list agent avatars");
    assert_eq!(avatars.len(), 1);
    assert_eq!(avatars[0].key, key);
    assert_eq!(avatars[0].hash, digest);
    assert!(avatars[0].key.contains("/agent-avatars/"));
    let attachments = store.list(org).await.expect("list attachments");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].key, object_key(&prefix, org, &digest));
    assert!(attachments[0].key.contains("/attachments/"));
    store
        .delete_agent_avatar(org, &digest)
        .await
        .expect("delete agent avatar");
    assert!(
        !store
            .exists_agent_avatar(org, &digest)
            .await
            .expect("agent avatar gone")
    );
    assert!(matches!(
        client.head_object(&key).await,
        Err(MediaError::NotFound)
    ));
    assert!(
        store
            .exists(org, &digest)
            .await
            .expect("attachment with the same hash survives")
    );
    cleanup(&client, &prefix).await;
}

#[tokio::test]
async fn agent_avatar_invalid_hash_never_reaches_the_endpoint() {
    let config = MediaS3Config {
        endpoint: "http://127.0.0.1:1".to_owned(),
        prefix: "down/".to_owned(),
        path_style: true,
        ..MediaS3Config::default()
    };
    let store = MediaStore::s3(
        &config,
        "local-access",
        Secret::new("local-secret-value".to_owned()),
        None,
    )
    .expect("store");
    let org = OrgId::generate();
    for sha in ["../escape", "not-a-hash", ""] {
        assert!(matches!(
            store.put_agent_avatar(org, sha, "image/png", b"x").await,
            Err(MediaError::InvalidKey)
        ));
        assert!(matches!(
            store.get_agent_avatar(org, sha, 10).await,
            Err(MediaError::InvalidKey)
        ));
        assert!(matches!(
            store.exists_agent_avatar(org, sha).await,
            Err(MediaError::InvalidKey)
        ));
        assert!(matches!(
            store.delete_agent_avatar(org, sha).await,
            Err(MediaError::InvalidKey)
        ));
    }
}
