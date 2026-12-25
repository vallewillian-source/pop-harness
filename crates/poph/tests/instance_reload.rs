use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use poph_evolution::webhook::SECRET_HEADER;
use poph_store::{NewAgent, NewConversation, NewOrg, Store};
use poph_types::{ConversationId, IntegrationId, OrgId};
use reqwest::Client;
use serde_json::{Value, json};

const PHONE: &str = "5511999990001";
const JID: &str = "5511999990001@s.whatsapp.net";
const INSTANCE: &str = "loja";
const CIPHER_KEY: &str = "reload-test-cipher-key-6b41";
const EVOLUTION_KEY: &str = "reload-evolution-key-82d0";
const WEBHOOK_SECRET: &str = "reload-webhook-secret-91ce";

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds an ephemeral port");
    listener.local_addr().expect("reads the port").port()
}

fn temp_root(label: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let index = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "poph-reload-{label}-{}-{index}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("creates the test folder");
    root
}

#[derive(Clone, Copy)]
struct Seeded {
    org: OrgId,
    integration: IntegrationId,
    conversation: ConversationId,
}

fn seed_database(root: &Path, label: &str) -> Seeded {
    let data = root.join("data");
    fs::create_dir_all(&data).expect("creates the data folder");
    let store =
        Store::open_at(&data.join("harness.db"), &data.join("rag.db")).expect("opens the database");
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Reload Store".to_owned(),
            slug: format!("reload-{label}"),
            config_json: String::new(),
        })
        .expect("creates the org")
        .id;
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Assistant".to_owned(),
                slug: "assistant".to_owned(),
                model: "test-model".to_owned(),
                ..Default::default()
            },
        )
        .expect("creates the agent")
        .id;
    store
        .instructions()
        .save(
            org,
            agent,
            0,
            "{}",
            "# Assistant\n\nYou serve the store.",
            true,
        )
        .expect("writes the instructions");
    let integration: IntegrationId = store
        .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    let conversation = store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(PHONE.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
        .id;
    drop(store);
    Seeded {
        org,
        integration,
        conversation,
    }
}

fn write_config(root: &Path, port: u16, seeded: &Seeded, evolution_url: Option<&str>) -> PathBuf {
    let mut text = format!(
        "[data]\ndirectory = \"{}\"\n\n[server]\nport = {port}\n\n[log]\nlevel = \"info\"\n",
        root.join("data").display()
    );
    if let Some(url) = evolution_url {
        text.push_str(&format!(
            "\n[evolution]\nurl_base = \"{url}\"\nwebhook_base_url = \"http://127.0.0.1:{port}\"\n\n\
             [[evolution.instances]]\norg_id = \"{}\"\ninstance = \"{INSTANCE}\"\nintegration_id = \"{}\"\n\
             secret_env = \"WA_WEBHOOK_SECRET\"\n",
            seeded.org, seeded.integration
        ));
    }
    let path = root.join("poph.toml");
    fs::write(&path, text).expect("writes the configuration");
    path
}

struct SendGate {
    entered: AtomicBool,
    entered_wake: tokio::sync::Notify,
    done: AtomicBool,
    done_wake: tokio::sync::Notify,
    first_only: bool,
}

impl SendGate {
    fn new(first_only: bool) -> Arc<Self> {
        Arc::new(Self {
            entered: AtomicBool::new(false),
            entered_wake: tokio::sync::Notify::new(),
            done: AtomicBool::new(false),
            done_wake: tokio::sync::Notify::new(),
            first_only,
        })
    }

    fn holds(&self, index: usize) -> bool {
        !self.first_only || index == 0
    }

    fn mark_entered(&self) {
        self.entered.store(true, Ordering::Release);
        self.entered_wake.notify_waiters();
    }

    async fn wait_entered(&self) {
        loop {
            let notified = self.entered_wake.notified();
            if self.entered.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }

    async fn wait(&self) {
        loop {
            let notified = self.done_wake.notified();
            if self.done.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }

    fn release(&self) {
        self.done.store(true, Ordering::Release);
        self.done_wake.notify_waiters();
    }
}

#[derive(Clone)]
struct FakeLlm {
    reply: String,
    calls: Arc<AtomicUsize>,
    gate: Option<Arc<SendGate>>,
}

impl FakeLlm {
    async fn start(reply: &str, gate: Option<Arc<SendGate>>) -> (String, FakeLlm) {
        let llm = FakeLlm {
            reply: reply.to_owned(),
            calls: Arc::new(AtomicUsize::new(0)),
            gate,
        };
        let router = Router::new()
            .route("/v1/chat/completions", post(chat_handler))
            .route("/v1/models", get(models_response))
            .with_state(llm.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binds the fake LLM");
        let address = listener.local_addr().expect("fake LLM address");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (format!("http://{address}/v1"), llm)
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

async fn models_response() -> axum::Json<Value> {
    axum::Json(json!({"data": []}))
}

async fn chat_handler(State(llm): State<FakeLlm>, body: String) -> Response {
    let index = llm.calls.fetch_add(1, Ordering::SeqCst);
    let _ = body;
    if let Some(gate) = &llm.gate
        && gate.holds(index)
    {
        gate.mark_entered();
        gate.wait().await;
    }
    let content = json!({
        "choices": [{
            "index": 0,
            "delta": {"role": "assistant", "content": llm.reply},
            "finish_reason": null
        }]
    });
    let end = json!({
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "stop"
        }],
        "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
    });
    let stream = format!("data: {content}\n\ndata: {end}\n\ndata: [DONE]\n\n");
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/event-stream")
        .body(Body::from(stream))
        .expect("builds the fake LLM response")
}

#[derive(Clone)]
struct FakeEvolution {
    sends: Arc<Mutex<Vec<Value>>>,
    registrations: Arc<Mutex<Vec<Value>>>,
    counter: Arc<AtomicUsize>,
    gate: Option<Arc<SendGate>>,
}

impl FakeEvolution {
    async fn start(gate: Option<Arc<SendGate>>) -> (String, FakeEvolution) {
        let evo = FakeEvolution {
            sends: Arc::new(Mutex::new(Vec::new())),
            registrations: Arc::new(Mutex::new(Vec::new())),
            counter: Arc::new(AtomicUsize::new(0)),
            gate,
        };
        let router = Router::new()
            .route("/message/sendText/{instance}", post(evolution_send))
            .route("/webhook/set/{instance}", post(evolution_set_webhook))
            .route(
                "/instance/connectionState/{instance}",
                get(evolution_connection),
            )
            .with_state(evo.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binds the fake Evolution");
        let address = listener.local_addr().expect("fake Evolution address");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (format!("http://{address}"), evo)
    }

    fn sends(&self) -> Vec<Value> {
        self.sends
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn registrations(&self) -> Vec<Value> {
        self.registrations
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
}

async fn evolution_send(
    State(evo): State<FakeEvolution>,
    AxumPath(_instance): AxumPath<String>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let index = evo.counter.fetch_add(1, Ordering::SeqCst);
    let mut record = body.clone();
    if let Some(call) = record.as_object_mut() {
        call.insert(
            "apikey".to_owned(),
            Value::String(
                headers
                    .get("apikey")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default()
                    .to_owned(),
            ),
        );
    }
    evo.sends
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push(record);
    if let Some(gate) = &evo.gate
        && gate.holds(index)
    {
        gate.mark_entered();
        gate.wait().await;
    }
    (
        StatusCode::OK,
        axum::Json(json!({"key": {"id": format!("EVO-OUT-{index}")}})),
    )
        .into_response()
}

async fn evolution_set_webhook(
    State(evo): State<FakeEvolution>,
    AxumPath(_instance): AxumPath<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    evo.registrations
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push(body);
    (
        StatusCode::OK,
        axum::Json(json!({"webhook": {"enabled": true}})),
    )
        .into_response()
}

async fn evolution_connection(AxumPath(_instance): AxumPath<String>) -> Response {
    (
        StatusCode::OK,
        axum::Json(json!({"instance": {"state": "close"}})),
    )
        .into_response()
}

struct TestServer {
    root: PathBuf,
    port: u16,
    child: Child,
    logs: Arc<Mutex<Vec<u8>>>,
    reader: Option<thread::JoinHandle<()>>,
    control: PathBuf,
    client: Client,
}

impl TestServer {
    fn spawn(root: &Path, port: u16, extra_env: &[(&str, &str)]) -> Self {
        let control = root.join("control.json");
        let mut command = Command::new(env!("CARGO_BIN_EXE_poph"));
        command
            .args([
                "serve",
                "--config",
                "poph.toml",
                "--managed",
                "--stop-on-stdin-eof",
            ])
            .current_dir(root)
            .env_clear()
            .env("POPH_CIPHER_KEY", CIPHER_KEY)
            .env("EVOLUTION_API_KEY", EVOLUTION_KEY)
            .env("WA_WEBHOOK_SECRET", WEBHOOK_SECRET)
            .env("POPH_INSTANCE_CONTROL_FILE", &control)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        for (name, value) in extra_env {
            command.env(name, value);
        }
        let mut child = command.spawn().expect("spawns poph serve");
        let logs = Arc::new(Mutex::new(Vec::new()));
        let mut stderr = child.stderr.take().expect("stderr is piped");
        let stored = Arc::clone(&logs);
        let reader = thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            loop {
                match stderr.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => stored
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .extend_from_slice(&buffer[..count]),
                }
            }
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .expect("builds the test HTTP client");
        TestServer {
            root: root.to_path_buf(),
            port,
            child,
            logs,
            reader: Some(reader),
            control,
            client,
        }
    }

    fn log_text(&self) -> String {
        String::from_utf8_lossy(
            &self
                .logs
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        )
        .into_owned()
    }

    fn try_status(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().expect("checks the child")
    }

    async fn healthy(&self) -> bool {
        matches!(
            self.client
                .get(format!("http://127.0.0.1:{}/healthz", self.port))
                .timeout(Duration::from_millis(500))
                .send()
                .await,
            Ok(response) if response.status().is_success()
        )
    }

    async fn wait_healthy(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Some(status) = self.try_status() {
                panic!(
                    "the server exited early with {status}; log:\n{}",
                    self.log_text()
                );
            }
            if self.healthy().await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!(
            "the server did not become healthy on port {}; log:\n{}",
            self.port,
            self.log_text()
        );
    }

    async fn wait_down(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Some(status) = self.try_status() {
                panic!(
                    "the server exited early with {status}; log:\n{}",
                    self.log_text()
                );
            }
            if !self.healthy().await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!(
            "the server never stopped accepting requests; log:\n{}",
            self.log_text()
        );
    }

    async fn wait_log_line(&mut self, parts: &[&str], timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            let text = self.log_text();
            if text
                .lines()
                .any(|line| parts.iter().all(|part| line.contains(part)))
            {
                return;
            }
            if let Some(status) = self.try_status() {
                panic!(
                    "the server exited early with {status} while waiting for {parts:?}; log:\n{text}"
                );
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for {parts:?}; log:\n{text}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn save(&self, url_base: &str, model: &str, api_key: Option<&str>, seq: u32) {
        let payload = json!({
            "seq": seq,
            "url_base": url_base,
            "model": model,
            "api_key": api_key,
        });
        let temp = self.root.join(format!("control.tmp-{seq}"));
        fs::write(
            &temp,
            serde_json::to_string(&payload).expect("encodes control"),
        )
        .expect("writes control file");
        fs::rename(&temp, &self.control).expect("replaces control file");
    }

    async fn wait_applied(&mut self, generation: u64) {
        let generation = format!("generation={generation}");
        self.wait_log_line(
            &[
                "instance settings applied; server restarted",
                generation.as_str(),
            ],
            Duration::from_secs(30),
        )
        .await;
    }

    async fn wait_rollback(&mut self, generation: u64) {
        let generation = format!("generation={generation}");
        self.wait_log_line(
            &[
                "instance settings rejected; previous settings restored",
                generation.as_str(),
            ],
            Duration::from_secs(30),
        )
        .await;
    }

    fn managed_json(&self) -> Value {
        let text = fs::read_to_string(self.root.join("data").join("managed.json"))
            .expect("reads managed.json");
        serde_json::from_str(&text).expect("valid managed.json")
    }

    fn managed_raw(&self) -> String {
        fs::read_to_string(self.root.join("data").join("managed.json")).expect("reads managed.json")
    }

    async fn deliver(
        &self,
        org: OrgId,
        body: &Value,
    ) -> Result<(StatusCode, String), reqwest::Error> {
        let url = format!(
            "http://127.0.0.1:{}/webhook/evolution/{org}/{INSTANCE}",
            self.port
        );
        let response = self
            .client
            .post(url)
            .header(SECRET_HEADER, WEBHOOK_SECRET)
            .json(body)
            .send()
            .await?;
        let status = response.status();
        let text = response.text().await?;
        Ok((status, text))
    }

    async fn deliver_until_accepted(&self, org: OrgId, body: &Value) -> (StatusCode, String) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match self.deliver(org, body).await {
                Ok((status, text)) if status.is_success() => return (status, text),
                Ok((status, text)) if status.is_server_error() => {
                    if Instant::now() >= deadline {
                        panic!("webhook kept answering {status}: {text}");
                    }
                }
                Ok((status, text)) => panic!("webhook answered {status}: {text}"),
                Err(error) => {
                    if Instant::now() >= deadline {
                        panic!("webhook was never accepted: {error}");
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn wait_exit(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.try_status() {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                panic!(
                    "the process did not exit within {} s; log:\n{}",
                    timeout.as_secs(),
                    self.log_text()
                );
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn stop(mut self) -> String {
        drop(self.child.stdin.take());
        let status = self.wait_exit(Duration::from_secs(20));
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let logs = self.log_text();
        assert!(
            status.success(),
            "server stop status {status}; log:\n{logs}"
        );
        logs
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

fn text_event(id: &str, text: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": INSTANCE,
        "apikey": EVOLUTION_KEY,
        "destination": "http://harness.test/webhook/evolution/x/store",
        "data": {
            "key": {"id": id, "remoteJid": JID, "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "conversation",
            "message": {"conversation": text},
            "messageTimestamp": 1795177000
        }
    })
}

async fn wait_until<F>(label: &str, timeout: Duration, mut check: F)
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {label}");
}

fn read_status_field(pid: u32, field: &str) -> u64 {
    let text = fs::read_to_string(format!("/proc/{pid}/status")).expect("reads proc status");
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(field) {
            let digits: String = rest.chars().filter(char::is_ascii_digit).collect();
            return digits.parse().unwrap_or(0);
        }
    }
    0
}

fn status_rss_kb(pid: u32) -> u64 {
    read_status_field(pid, "VmRSS:")
}

fn status_threads(pid: u32) -> u64 {
    read_status_field(pid, "Threads:")
}

fn sends_text(evo: &FakeEvolution) -> Vec<String> {
    evo.sends()
        .iter()
        .filter_map(|body| body.get("text").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reload_with_response_in_flight_concludes_the_reply() {
    let root = temp_root("in-flight");
    let port = free_port();
    let seeded = seed_database(&root, "in-flight");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let gate = SendGate::new(true);
    let (llm1_url, llm1) = FakeLlm::start("first reply", Some(Arc::clone(&gate))).await;
    let (llm2_url, llm2) = FakeLlm::start("second reply", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    server.save(&llm1_url, "model-a", Some("key-a"), 1);
    server.wait_applied(1).await;
    server.wait_healthy().await;

    let (status, _) = server
        .deliver_until_accepted(seeded.org, &text_event("MSG-IN-FLIGHT-1", "question"))
        .await;
    assert!(status.is_success());
    tokio::time::timeout(Duration::from_secs(20), gate.wait_entered())
        .await
        .expect("the model request started");
    assert_eq!(llm1.calls(), 1);

    server.save(&llm2_url, "model-b", Some("key-b"), 2);
    server.wait_down().await;
    gate.release();

    server.wait_applied(2).await;
    server.wait_healthy().await;
    wait_until(
        "the in-flight reply reaches Evolution",
        Duration::from_secs(20),
        || {
            sends_text(&evo)
                .iter()
                .any(|text| text.contains("first reply"))
        },
    )
    .await;
    assert_eq!(
        llm1.calls(),
        1,
        "the in-flight turn concluded without a repeat"
    );
    let sends = sends_text(&evo);
    assert_eq!(
        sends.len(),
        1,
        "one reply for the in-flight message: {sends:?}"
    );

    server
        .deliver_until_accepted(seeded.org, &text_event("MSG-AFTER-2", "second question"))
        .await;
    wait_until(
        "the reply after the reload uses the new model",
        Duration::from_secs(20),
        || {
            sends_text(&evo)
                .iter()
                .any(|text| text.contains("second reply"))
        },
    )
    .await;
    assert_eq!(llm1.calls(), 1, "the old model was not called again");
    assert_eq!(llm2.calls(), 1, "the new model answered the next message");
    let logs = server.stop();
    assert!(!logs.contains("key-a") && !logs.contains("key-b"), "{logs}");
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn message_arriving_during_reload_is_processed_once() {
    let root = temp_root("arriving");
    let port = free_port();
    let seeded = seed_database(&root, "arriving");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let gate = SendGate::new(true);
    let (llm_url, llm) = FakeLlm::start("answer", Some(Arc::clone(&gate))).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    server.save(&llm_url, "model-a", Some("key-a"), 1);
    server.wait_applied(1).await;
    server.wait_healthy().await;

    server
        .deliver_until_accepted(seeded.org, &text_event("MSG-ANCHOR-1", "anchor question"))
        .await;
    tokio::time::timeout(Duration::from_secs(20), gate.wait_entered())
        .await
        .expect("the anchor turn started");
    server.save(&llm_url, "model-b", Some("key-a"), 2);
    server.wait_down().await;

    let arriving = text_event("MSG-DURING-2", "message during reload");
    let delivery = tokio::spawn({
        let client = server.client.clone();
        let url = format!(
            "http://127.0.0.1:{port}/webhook/evolution/{}/{INSTANCE}",
            seeded.org
        );
        let body = arriving.clone();
        async move {
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                match client
                    .post(&url)
                    .header(SECRET_HEADER, WEBHOOK_SECRET)
                    .json(&body)
                    .send()
                    .await
                {
                    Ok(response) if response.status().is_success() => return response.status(),
                    Ok(response) if response.status().is_server_error() => {
                        assert!(Instant::now() < deadline, "webhook kept failing");
                    }
                    Ok(response) => panic!("webhook answered {}", response.status()),
                    Err(error) => assert!(Instant::now() < deadline, "webhook refused: {error}"),
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    });
    gate.release();
    server.wait_applied(2).await;
    server.wait_healthy().await;
    let status = tokio::time::timeout(Duration::from_secs(20), delivery)
        .await
        .expect("the delivery task finished")
        .expect("the delivery task succeeded");
    assert_eq!(status.as_u16(), 200);
    server.deliver_until_accepted(seeded.org, &arriving).await;

    wait_until(
        "both messages were answered",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 2,
    )
    .await;
    assert_eq!(
        llm.calls(),
        2,
        "one model call per message, no duplicate turn"
    );
    let sends = sends_text(&evo);
    assert_eq!(sends.len(), 2, "one reply per message: {sends:?}");
    server.stop();
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_outbox_queue_survives_reload_without_duplicates() {
    let root = temp_root("outbox");
    let port = free_port();
    let seeded = seed_database(&root, "outbox");
    let gate = SendGate::new(true);
    let (evo_url, evo) = FakeEvolution::start(Some(Arc::clone(&gate))).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let store = Store::open_at(&root.join("data/harness.db"), &root.join("data/rag.db"))
        .expect("opens the seeded database");
    let expected: Vec<String> = (0..8)
        .map(|index| format!("queued reply {index}"))
        .collect();
    for (index, text) in expected.iter().enumerate() {
        store
            .outbox()
            .enqueue(
                seeded.org,
                poph_store::NewOutboxItem {
                    conversation_id: seeded.conversation,
                    turn_id: poph_types::TurnId::generate(),
                    seq: index as u32,
                    kind: "text".to_owned(),
                    content_json: json!({"text": text}).to_string(),
                },
            )
            .expect("enqueues an outbox item");
    }
    drop(store);

    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    tokio::time::timeout(Duration::from_secs(20), gate.wait_entered())
        .await
        .expect("the first outbox send started");
    server.save("", "", None, 1);
    server.wait_down().await;
    gate.release();
    server.wait_applied(1).await;
    server.wait_healthy().await;
    wait_until(
        "all queued messages were sent",
        Duration::from_secs(30),
        || sends_text(&evo).len() == expected.len(),
    )
    .await;
    let sends = sends_text(&evo);
    for text in &expected {
        assert_eq!(
            sends.iter().filter(|sent| *sent == text).count(),
            1,
            "message `{text}` must be sent once: {sends:?}"
        );
    }
    let logs = server.stop();
    let store = Store::open_at(&root.join("data/harness.db"), &root.join("data/rag.db"))
        .expect("reopens the database");
    assert_eq!(
        store
            .outbox()
            .count_by_state(seeded.org, poph_store::OutboxState::Sent)
            .expect("counts sent"),
        expected.len() as u64
    );
    assert_eq!(
        store
            .outbox()
            .count_by_state(seeded.org, poph_store::OutboxState::Pending)
            .expect("counts pending"),
        0
    );
    assert_eq!(
        store
            .outbox()
            .count_by_state(seeded.org, poph_store::OutboxState::Sending)
            .expect("counts sending"),
        0
    );
    let _ = logs;
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn evolution_integration_and_webhook_registration_survive_reload() {
    let root = temp_root("evolution");
    let port = free_port();
    let seeded = seed_database(&root, "evolution");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let (llm_url, llm) = FakeLlm::start("reply from model", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    server.save(&llm_url, "model-a", Some("key-a"), 1);
    server.wait_applied(1).await;
    server.wait_healthy().await;
    wait_until(
        "the initial webhook registration",
        Duration::from_secs(20),
        || !evo.registrations().is_empty(),
    )
    .await;
    let first_registration = evo.registrations().remove(0);
    server
        .deliver_until_accepted(seeded.org, &text_event("MSG-EVO-1", "before reload"))
        .await;
    wait_until(
        "the reply before the reload",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 1,
    )
    .await;

    server.save(&llm_url, "model-b", Some("key-a"), 2);
    server.wait_applied(2).await;
    server.wait_healthy().await;
    wait_until(
        "the webhook registration after the reload",
        Duration::from_secs(20),
        || !evo.registrations().is_empty(),
    )
    .await;
    let second_registration = evo.registrations().remove(0);
    assert_eq!(
        first_registration, second_registration,
        "the webhook registration keeps the address and secret across reloads"
    );
    let expected_url = format!(
        "http://127.0.0.1:{port}/webhook/evolution/{}/{INSTANCE}",
        seeded.org
    );
    let registration_text = second_registration.to_string();
    assert!(
        registration_text.contains(&expected_url),
        "registration lost the callback address: {registration_text}"
    );
    assert!(
        registration_text.contains(WEBHOOK_SECRET) || second_registration.get("webhook").is_some(),
        "registration payload: {registration_text}"
    );

    server
        .deliver_until_accepted(seeded.org, &text_event("MSG-EVO-2", "after reload"))
        .await;
    wait_until(
        "the reply after the reload",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 2,
    )
    .await;
    let sends = evo.sends();
    assert_eq!(sends.len(), 2);
    for send in &sends {
        assert_eq!(
            send.get("apikey").and_then(Value::as_str),
            Some(EVOLUTION_KEY)
        );
    }
    assert_eq!(llm.calls(), 2);
    server.stop();
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ten_consecutive_reloads_keep_one_lock_and_stable_resources() {
    let root = temp_root("ten-reloads");
    let port = free_port();
    let seeded = seed_database(&root, "ten-reloads");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let (llm_url, llm) = FakeLlm::start("answer after reloads", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    let mut baseline_rss = 0u64;
    let mut baseline_threads = 0u64;
    for index in 0..10u32 {
        server.save(
            &llm_url,
            &format!("model-{index}"),
            Some("key-stable"),
            index + 1,
        );
        server.wait_applied(u64::from(index) + 1).await;
        server.wait_healthy().await;
        if index == 1 {
            baseline_rss = status_rss_kb(server.child.id());
            baseline_threads = status_threads(server.child.id());
        }
    }
    let final_rss = status_rss_kb(server.child.id());
    let final_threads = status_threads(server.child.id());
    println!(
        "reload footprint: baseline rss={baseline_rss} kB threads={baseline_threads}; final rss={final_rss} kB threads={final_threads}"
    );
    assert!(baseline_rss > 0 && baseline_threads > 0);
    assert!(
        final_threads <= baseline_threads + 1,
        "threads grew across reloads: baseline {baseline_threads}, final {final_threads}"
    );
    assert!(
        final_rss <= baseline_rss + 64 * 1024,
        "memory grew across reloads: baseline {baseline_rss} kB, final {final_rss} kB"
    );

    let lock_probe = Command::new(env!("CARGO_BIN_EXE_poph"))
        .args(["serve", "--config", "poph.toml", "--managed"])
        .current_dir(&root)
        .env_clear()
        .env("POPH_CIPHER_KEY", CIPHER_KEY)
        .env("EVOLUTION_API_KEY", EVOLUTION_KEY)
        .env("WA_WEBHOOK_SECRET", WEBHOOK_SECRET)
        .output()
        .expect("runs the lock probe");
    assert_eq!(lock_probe.status.code(), Some(1));
    let probe_log = String::from_utf8_lossy(&lock_probe.stderr).into_owned();
    assert!(
        probe_log.contains("another poph serve is already running"),
        "the managed lock did not survive the reloads: {probe_log}"
    );

    server
        .deliver_until_accepted(seeded.org, &text_event("MSG-TEN-1", "one message"))
        .await;
    wait_until(
        "the reply after ten reloads",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 1,
    )
    .await;
    assert_eq!(llm.calls(), 1);
    let managed = server.managed_json();
    assert_eq!(
        managed["model"]["model"].as_str(),
        Some("model-9"),
        "the last saved model is persisted"
    );
    let logs = server.stop();
    let applied_lines = logs
        .lines()
        .filter(|line| line.contains("instance settings applied; server restarted"))
        .count();
    assert_eq!(applied_lines, 10, "ten reloads were applied: {logs}");
    assert!(
        !fs::read_dir(root.join("data"))
            .expect("lists data")
            .any(|entry| {
                entry
                    .ok()
                    .is_some_and(|entry| entry.file_name() == "backups")
            })
    );

    let store = Store::open_at(&root.join("data/harness.db"), &root.join("data/rag.db"))
        .expect("reopens the database");
    assert_eq!(
        store
            .inbox()
            .count_pending(seeded.org)
            .expect("counts pending entries"),
        0
    );
    let connection = rusqlite::Connection::open(root.join("data/harness.db")).expect("opens db");
    let turns: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM turns WHERE org_id = ?1",
            rusqlite::params![seeded.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts turns");
    assert_eq!(
        turns, 1,
        "one message must produce one turn across ten reloads"
    );
    let messages: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1 AND direction = 'in'",
            rusqlite::params![seeded.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts inbound messages");
    assert_eq!(messages, 1, "the inbound message must be stored once");
    drop(connection);
    drop(store);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_configuration_rolls_back_and_records_the_reason() {
    let root = temp_root("rollback");
    let port = free_port();
    let seeded = seed_database(&root, "rollback");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let (llm_url, llm) = FakeLlm::start("good reply", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    server.save(&llm_url, "good-model", Some("good-key"), 1);
    server.wait_applied(1).await;
    server.wait_healthy().await;
    let good_raw = server.managed_raw();
    let good_managed = server.managed_json();
    let good_ciphertext = good_managed["model"]["encrypted_key"]
        .as_str()
        .expect("ciphertext")
        .to_owned();

    let bad_key = "bad-key-must-not-leak-44c1";
    server.save("ftp://bad.example/v1", "bad-model", Some(bad_key), 2);
    server.wait_rollback(2).await;
    server.wait_healthy().await;
    server.save("http://127.0.0.1:9/v1", "", Some(bad_key), 3);
    server.wait_rollback(3).await;
    server.wait_healthy().await;
    assert_eq!(
        server.managed_raw(),
        good_raw,
        "the managed file returns to the previous saved settings"
    );
    assert_eq!(
        server.managed_json()["model"]["encrypted_key"].as_str(),
        Some(good_ciphertext.as_str())
    );
    let logs = server.log_text();
    assert!(logs.contains("llm.url_base"), "{logs}");
    assert!(logs.contains("llm.model"), "{logs}");
    assert!(!logs.contains(bad_key), "the rejected key leaked: {logs}");
    assert!(!logs.contains("good-key"), "{logs}");

    server
        .deliver_until_accepted(seeded.org, &text_event("MSG-ROLLBACK-1", "after rollback"))
        .await;
    wait_until(
        "the previous model still answers after rollback",
        Duration::from_secs(20),
        || {
            sends_text(&evo)
                .iter()
                .any(|text| text.contains("good reply"))
        },
    )
    .await;
    assert_eq!(llm.calls(), 1, "only the previous model answered");
    assert!(!server.managed_raw().contains(bad_key));
    let logs = server.stop();
    assert!(!logs.contains(bad_key), "{logs}");
    assert!(!logs.contains("good-key"), "{logs}");
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn key_never_appears_in_logs_files_or_responses() {
    let root = temp_root("key");
    let port = free_port();
    let seeded = seed_database(&root, "key");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let (llm_url, _llm) = FakeLlm::start("ok", None).await;
    let mut server = TestServer::spawn(&root, port, &[("POPH_LOG_LEVEL", "trace")]);
    server.wait_healthy().await;
    let token = fs::read_to_string(root.join("data/first-admin-token"))
        .expect("reads the token")
        .trim()
        .to_owned();
    let sentinel = "model-key-sentinel-7e0b2c";
    server.save(&llm_url, "model-a", Some(sentinel), 1);
    server.wait_applied(1).await;
    server.wait_healthy().await;
    wait_until("the webhook registration", Duration::from_secs(20), || {
        !evo.registrations().is_empty()
    })
    .await;

    let raw = server.managed_raw();
    assert!(
        !raw.contains(sentinel),
        "plaintext key in managed.json: {raw}"
    );
    assert!(raw.contains("encrypted_key"), "{raw}");
    let managed_bytes = fs::read(root.join("data/managed.json")).expect("reads managed.json");
    assert!(
        !String::from_utf8_lossy(&managed_bytes).contains(sentinel),
        "the raw file carries the plaintext key"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(root.join("data/managed.json"))
            .expect("stat")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    let response = server
        .client
        .get(format!("http://127.0.0.1:{port}/admin/v1/orgs"))
        .bearer_auth(&token)
        .send()
        .await
        .expect("calls the admin API");
    assert!(response.status().is_success());
    let body = response.text().await.expect("reads the body");
    assert!(
        !body.contains(sentinel),
        "the key leaked in the API: {body}"
    );
    let (status, webhook_body) = server
        .deliver_until_accepted(seeded.org, &text_event("MSG-KEY-1", "question"))
        .await;
    assert!(status.is_success());
    assert!(!webhook_body.contains(sentinel), "{webhook_body}");

    let rejected = "rejected-key-sentinel-b39d";
    server.save("ftp://bad.example/v1", "bad", Some(rejected), 2);
    server.wait_rollback(2).await;
    server.wait_healthy().await;
    let logs = server.log_text();
    assert!(
        !logs.contains(sentinel),
        "the key leaked in the log: {logs}"
    );
    assert!(
        !logs.contains(rejected),
        "the rejected key leaked in the log: {logs}"
    );
    assert!(!server.managed_raw().contains(rejected));
    let logs = server.stop();
    assert!(!logs.contains(sentinel), "the key leaked on stop: {logs}");
    assert!(
        !logs.contains(rejected),
        "the rejected key leaked on stop: {logs}"
    );
    let _ = fs::remove_dir_all(&root);
}
