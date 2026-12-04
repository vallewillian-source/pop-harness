use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use poph_matrix::AssetError;
use poph_matrix::client::{ClientConfig, MatrixClient};
use poph_matrix::error::Classification;
use poph_types::Secret;

const CANARIO: &str = "CANARY-MATRIX-MX44-cannot-leak";

const USER: &str = "@ph_ag_01912345-0000-7000-8000-000000000000:matrix-dev.local";

const HUMAN: &str = "@ana:matrix-dev.local";

const NAMESPACE: &str = "@ph_";

#[derive(Clone, Debug)]
enum FakeResponse {
    Content(Vec<u8>),
    Error(u16, &'static str),
    Redirecionar(&'static str),
    WithoutSize(Vec<u8>),
}

#[derive(Clone, Debug)]
struct Record {
    path: String,
    query: HashMap<String, String>,
    authorization_present: bool,
}

#[derive(Clone, Default)]
struct Fake {
    news: Arc<Mutex<Vec<FakeResponse>>>,
    olds: Arc<Mutex<Vec<FakeResponse>>>,
    records: Arc<Mutex<Vec<Record>>>,
}

fn query_of(uri: &Uri) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(query) = uri.query() else {
        return map;
    };
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(decode(key), decode(value));
    }
    map
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(value) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            output.push(value);
            i += 3;
            continue;
        }
        output.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

async fn attend(
    State(fake): State<Fake>,
    Path((_server, _id)): Path<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
    fresh: bool,
) -> Response {
    let query = query_of(&uri);
    fake.records.lock().unwrap().push(Record {
        path: if fresh {
            "new".to_owned()
        } else {
            "old".to_owned()
        },
        query: query.clone(),
        authorization_present: headers.contains_key("authorization"),
    });
    if let Some(user) = query.get("user_id")
        && !user.starts_with(NAMESPACE)
    {
        return (
            StatusCode::FORBIDDEN,
            [(header::CONTENT_TYPE, "application/json")],
            serde_json::json!({
                "errcode": "M_FORBIDDEN",
                "error": "Application service cannot masquerade as this user"
            })
            .to_string(),
        )
            .into_response();
    }
    let queue = if fresh {
        fake.news.lock().unwrap().pop()
    } else {
        fake.olds.lock().unwrap().pop()
    };
    match queue {
        Some(FakeResponse::Content(bytes)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Some(FakeResponse::WithoutSize(bytes)) => {
            let metade = bytes.len() / 2;
            let parts: Vec<Result<axum::body::Bytes, std::io::Error>> = vec![
                Ok(axum::body::Bytes::from(bytes[..metade].to_vec())),
                Ok(axum::body::Bytes::from(bytes[metade..].to_vec())),
            ];
            Response::builder()
                .status(StatusCode::OK)
                .body(axum::body::Body::from_stream(futures::stream::iter(parts)))
                .expect("streaming response")
        }
        Some(FakeResponse::Error(status, errcode)) => (
            StatusCode::from_u16(status).expect("valid status"),
            [(header::CONTENT_TYPE, "application/json")],
            serde_json::json!({ "errcode": errcode, "error": "refused" }).to_string(),
        )
            .into_response(),
        Some(FakeResponse::Redirecionar(destination)) => Response::builder()
            .status(StatusCode::TEMPORARY_REDIRECT)
            .header(header::LOCATION, destination)
            .body(axum::body::Body::empty())
            .expect("redirect"),
        None => (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "application/json")],
            serde_json::json!({ "errcode": "M_NOT_FOUND", "error": "Not found" }).to_string(),
        )
            .into_response(),
    }
}

async fn new_attendant(
    state: State<Fake>,
    path: Path<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    attend(state, path, uri, headers, true).await
}

async fn old_attendant(
    state: State<Fake>,
    path: Path<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    attend(state, path, uri, headers, false).await
}

async fn scenario(news: Vec<FakeResponse>, olds: Vec<FakeResponse>) -> (MatrixClient, Fake) {
    let fake = Fake::default();
    *fake.news.lock().unwrap() = news.into_iter().rev().collect();
    *fake.olds.lock().unwrap() = olds.into_iter().rev().collect();
    let router = Router::new()
        .route(
            "/_matrix/client/v1/media/download/{server}/{id}",
            get(new_attendant),
        )
        .route(
            "/_matrix/media/v3/download/{server}/{id}",
            get(old_attendant),
        )
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let client = MatrixClient::new(
        ClientConfig::new(
            format!("http://{address}"),
            "matrix-dev.local".to_owned(),
            Secret::new(CANARIO.to_owned()),
        )
        .expect("client configuration")
        .with_test_timeout(),
    )
    .expect("client");
    (client, fake)
}

trait WithDeadline {
    fn with_test_timeout(self) -> ClientConfig;
}

impl WithDeadline for ClientConfig {
    fn with_test_timeout(mut self) -> ClientConfig {
        self.timeout = Duration::from_secs(5);
        self
    }
}

fn records(fake: &Fake) -> Vec<Record> {
    fake.records.lock().unwrap().clone()
}

#[tokio::test]
async fn downloads_via_new_route_masked_and_without_redirect() {
    let (client, fake) = scenario(
        vec![FakeResponse::Content(vec![0x89, b'P', b'N', b'G'])],
        vec![],
    )
    .await;

    let bytes = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect("download");
    assert_eq!(bytes, vec![0x89, b'P', b'N', b'G']);

    let records = records(&fake);
    assert_eq!(records.len(), 1, "a single call: {records:?}");
    assert_eq!(records[0].path, "new");
    assert!(records[0].authorization_present);
    assert_eq!(
        records[0].query.get("user_id").map(String::as_str),
        Some(USER),
        "user disguise in the query"
    );
    assert_eq!(
        records[0].query.get("allow_redirect").map(String::as_str),
        Some("false")
    );
}

#[tokio::test]
async fn mask_outside_application_service_namespace_is_refused() {
    let (client, fake) = scenario(vec![FakeResponse::Content(b"content".to_vec())], vec![]).await;

    let error = client
        .download_asset(HUMAN, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect_err("the human is outside the AS namespace");
    assert!(
        !error.transient(),
        "a namespace refusal is definitive: {error}"
    );
    assert!(
        error.to_string().contains("403"),
        "the error states the status: {error}"
    );
    let records = records(&fake);
    assert_eq!(
        records.len(),
        1,
        "a single attempt (it does not go back to the old route nor retry): {records:?}"
    );
    assert_eq!(
        records[0].query.get("user_id").map(String::as_str),
        Some(HUMAN)
    );

    let (client, _fake) = scenario(vec![FakeResponse::Content(b"content".to_vec())], vec![]).await;
    let bytes = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect("the agent ghost downloads");
    assert_eq!(bytes, b"content");
}

#[tokio::test]
async fn missing_new_route_falls_back_to_old_and_content_returns() {
    let (client, fake) = scenario(
        vec![FakeResponse::Error(404, "M_NOT_FOUND")],
        vec![FakeResponse::Content(b"content".to_vec())],
    )
    .await;

    let bytes = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect("download through the old route");
    assert_eq!(bytes, b"content");
    let paths: Vec<String> = records(&fake)
        .into_iter()
        .map(|record| record.path)
        .collect();
    assert_eq!(paths, vec!["new".to_owned(), "old".to_owned()]);
}

#[tokio::test]
async fn missing_attachment_keeps_main_route_response() {
    let (client, _fake) = scenario(
        vec![FakeResponse::Error(404, "M_NOT_FOUND")],
        vec![FakeResponse::Error(404, "M_NOT_FOUND")],
    )
    .await;

    let error = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect_err("it does not exist");
    assert!(
        !error.transient(),
        "deleted media does not come back: {error}"
    );
    assert_eq!(error.classification(), Classification::Definitive);
}

#[tokio::test]
async fn declared_size_above_cap_refuses_without_reading_content() {
    let large = vec![0u8; 4096];
    let (client, _fake) = scenario(vec![FakeResponse::Content(large)], vec![]).await;

    let error = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect_err("exceeds the cap");
    match error {
        AssetError::Large { bytes, cap } => {
            assert_eq!(cap, 1024);
            assert!(bytes > cap, "the declared size is the file one: {bytes}");
        }
        other => panic!("expected a size refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn without_declared_size_cap_applies_on_chunked_read() {
    let large = vec![7u8; 8192];
    let (client, _fake) = scenario(vec![FakeResponse::WithoutSize(large)], vec![]).await;

    let error = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect_err("exceeds the cap while reading");
    assert!(
        matches!(error, AssetError::Large { cap: 1024, .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn redirect_is_not_followed() {
    let (client, fake) = scenario(
        vec![FakeResponse::Redirecionar(
            "http://other-server.invalid/file",
        )],
        vec![],
    )
    .await;

    let error = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect_err("the redirect is refused");
    assert!(
        !error.transient(),
        "following it would not solve it: {error}"
    );
    assert!(
        error.to_string().contains("redirect"),
        "the error says what happened: {error}"
    );
    assert_eq!(
        records(&fake).len(),
        1,
        "the destination address is not visited"
    );
}

#[tokio::test]
async fn error_5xx_returns_next_cycle_and_4xx_does_not() {
    let (client, _fake) = scenario(vec![FakeResponse::Error(503, "M_UNKNOWN")], vec![]).await;
    let error = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect_err("Synapse down");
    assert!(error.transient(), "{error}");

    let (client, _fake) = scenario(vec![FakeResponse::Error(403, "M_FORBIDDEN")], vec![]).await;
    let error = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect_err("without permission");
    assert!(!error.transient(), "{error}");
}

#[tokio::test]
async fn empty_attachment_and_invalid_address_are_own_refusals() {
    let (client, _fake) = scenario(vec![FakeResponse::Content(Vec::new())], vec![]).await;
    assert_eq!(
        client
            .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
            .await,
        Err(AssetError::Empty)
    );

    let (client, fake) = scenario(vec![], vec![]).await;
    assert!(matches!(
        client
            .download_asset(USER, "http://example/file", 1024)
            .await,
        Err(AssetError::Address(_))
    ));
    assert!(
        records(&fake).is_empty(),
        "nothing was asked from the server"
    );
}

#[tokio::test]
async fn no_download_error_carries_token_into_message() {
    let (client, _fake) = scenario(
        vec![FakeResponse::Error(500, "M_UNKNOWN")],
        vec![FakeResponse::Error(500, "M_UNKNOWN")],
    )
    .await;
    let error = client
        .download_asset(USER, "mxc://matrix-dev.local/abc123", 1024)
        .await
        .expect_err("it failed");
    let text = format!("{error} {error:?}");
    assert!(!text.contains(CANARIO), "token in the error: {text}");
}
