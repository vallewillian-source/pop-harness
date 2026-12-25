use std::fs;
use std::io::{Read, Write};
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
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700))
            .expect("protects the test folder");
    }
    root
}

#[derive(Clone, Copy)]
struct Seeded {
    org: OrgId,
    integration: IntegrationId,
    conversation: ConversationId,
    site_conversation: ConversationId,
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
    let (site_conversation, _) = store
        .site_chat()
        .create(org, agent, "site-visitor".to_owned())
        .expect("creates the site conversation");
    drop(store);
    Seeded {
        org,
        integration,
        conversation,
        site_conversation,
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
    requests: Arc<Mutex<Vec<Value>>>,
    gate: Option<Arc<SendGate>>,
}

impl FakeLlm {
    async fn start(reply: &str, gate: Option<Arc<SendGate>>) -> (String, FakeLlm) {
        let llm = FakeLlm {
            reply: reply.to_owned(),
            calls: Arc::new(AtomicUsize::new(0)),
            requests: Arc::new(Mutex::new(Vec::new())),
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

    fn requests(&self) -> Vec<Value> {
        self.requests
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn models(&self) -> Vec<String> {
        self.requests()
            .iter()
            .filter_map(|request| request["model"].as_str().map(str::to_owned))
            .collect()
    }
}

async fn models_response() -> axum::Json<Value> {
    axum::Json(json!({"data": []}))
}

async fn chat_handler(State(llm): State<FakeLlm>, body: String) -> Response {
    let index = llm.calls.fetch_add(1, Ordering::SeqCst);
    if let Ok(value) = serde_json::from_str::<Value>(&body) {
        llm.requests
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(value);
    }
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

    fn registration_count(&self) -> usize {
        self.registrations
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .len()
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
    AxumPath(instance): AxumPath<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    evo.registrations
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push(json!({"instance": instance, "body": body}));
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
    keep_root: bool,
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
            keep_root: false,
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
        let temp = self.root.join(format!(".control.tmp-{seq}"));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp).expect("creates the control file");
        file.write_all(
            serde_json::to_string(&payload)
                .expect("encodes control")
                .as_bytes(),
        )
        .expect("writes control file");
        file.sync_all().expect("syncs control file");
        fs::rename(&temp, &self.control).expect("replaces control file");
    }

    fn close_stdin(&mut self) {
        drop(self.child.stdin.take());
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
        self.close_stdin();
        let status = self.wait_exit(Duration::from_secs(20));
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let _ = fs::remove_file(&self.control);
        self.keep_root = true;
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
        if !self.keep_root {
            let _ = fs::remove_dir_all(&self.root);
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

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
fn status_rss_kb(pid: u32) -> u64 {
    read_status_field(pid, "VmRSS:")
}

#[cfg(target_os = "linux")]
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
    let (attempted_tx, attempted_rx) = tokio::sync::oneshot::channel();
    let attempted_tx = Arc::new(Mutex::new(Some(attempted_tx)));
    let delivery = tokio::spawn({
        let client = server.client.clone();
        let url = format!(
            "http://127.0.0.1:{port}/webhook/evolution/{}/{INSTANCE}",
            seeded.org
        );
        let body = arriving.clone();
        async move {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut failed_once = false;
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
                        if !failed_once {
                            failed_once = true;
                            if let Some(sender) = attempted_tx
                                .lock()
                                .unwrap_or_else(|poison| poison.into_inner())
                                .take()
                            {
                                let _ = sender.send(());
                            }
                        }
                    }
                    Ok(response) => panic!("webhook answered {}", response.status()),
                    Err(error) => {
                        assert!(Instant::now() < deadline, "webhook refused: {error}");
                        if !failed_once {
                            failed_once = true;
                            if let Some(sender) = attempted_tx
                                .lock()
                                .unwrap_or_else(|poison| poison.into_inner())
                                .take()
                            {
                                let _ = sender.send(());
                            }
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    });
    tokio::time::timeout(Duration::from_secs(20), attempted_rx)
        .await
        .expect("the delivery was attempted while the server was down")
        .expect("the delivery attempt signal arrived");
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
        || evo.registration_count() >= 1,
    )
    .await;
    let before = evo.registration_count();
    let first_registration = evo.registrations()[before - 1].clone();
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
        "a new webhook registration after the reload",
        Duration::from_secs(20),
        || evo.registration_count() > before,
    )
    .await;
    let second_registration = evo.registrations()[before].clone();
    assert_eq!(
        first_registration, second_registration,
        "the webhook registration keeps the address and secret across reloads"
    );
    let expected_url = format!(
        "http://127.0.0.1:{port}/webhook/evolution/{}/{INSTANCE}",
        seeded.org
    );
    assert_eq!(second_registration["instance"], json!(INSTANCE));
    assert_eq!(
        second_registration["body"]["webhook"]["url"],
        json!(expected_url),
        "registration lost the callback address: {second_registration}"
    );
    assert_eq!(
        second_registration["body"]["webhook"]["headers"][SECRET_HEADER],
        json!(WEBHOOK_SECRET),
        "registration header must carry the exact webhook secret: {second_registration}"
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
    #[cfg(target_os = "linux")]
    let mut baseline_rss = 0u64;
    #[cfg(target_os = "linux")]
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
        #[cfg(target_os = "linux")]
        if index == 1 {
            baseline_rss = status_rss_kb(server.child.id());
            baseline_threads = status_threads(server.child.id());
        }
    }
    #[cfg(target_os = "linux")]
    {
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
    }
    #[cfg(not(target_os = "linux"))]
    println!("reload footprint sampling skipped on this platform");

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
        let control_mode = fs::metadata(root.join("control.json"))
            .expect("stat control")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            control_mode, 0o600,
            "the synthetic key file must be private"
        );
        let root_mode = fs::metadata(&root).expect("stat root").permissions().mode() & 0o777;
        assert_eq!(root_mode, 0o700, "the test root must be private");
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

fn append_config_llm_url(root: &Path, url_base: &str) {
    let path = root.join("poph.toml");
    let mut text = fs::read_to_string(&path).expect("reads config");
    text.push_str(&format!("\n[llm]\nurl_base = \"{url_base}\"\n"));
    fs::write(&path, text).expect("writes config");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reload_completes_with_open_event_subscriptions() {
    let root = temp_root("sse");
    let port = free_port();
    let seeded = seed_database(&root, "sse");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let (llm_url, llm) = FakeLlm::start("reply after sse reload", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    server.save(&llm_url, "model-a", Some("key-a"), 1);
    server.wait_applied(1).await;
    let token = fs::read_to_string(root.join("data/first-admin-token"))
        .expect("reads the token")
        .trim()
        .to_owned();
    let org_events = server
        .client
        .get(format!(
            "http://127.0.0.1:{port}/admin/v1/orgs/{}/events?from=head",
            seeded.org
        ))
        .bearer_auth(&token)
        .send()
        .await
        .expect("opens the organization events stream");
    assert_eq!(org_events.status().as_u16(), 200);
    let site_events = server
        .client
        .get(format!(
            "http://127.0.0.1:{port}/admin/v1/orgs/{}/site-conversations/{}/events/stream?after=0",
            seeded.org, seeded.site_conversation
        ))
        .bearer_auth(&token)
        .send()
        .await
        .expect("opens the site events stream");
    assert_eq!(site_events.status().as_u16(), 200);

    server.save(&llm_url, "model-b", Some("key-a"), 2);
    tokio::time::timeout(Duration::from_secs(25), server.wait_applied(2))
        .await
        .expect("reload must finish with open subscriptions");
    server.wait_healthy().await;
    drop(org_events);
    drop(site_events);

    server
        .deliver_until_accepted(seeded.org, &text_event("MSG-SSE-1", "after sse reload"))
        .await;
    wait_until(
        "the reply after reloading with open subscriptions",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 1,
    )
    .await;
    assert_eq!(llm.calls(), 1);
    server.stop();
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_during_rejection_keeps_the_confirmed_configuration() {
    let root = temp_root("shutdown-rejection");
    let port = free_port();
    let seeded = seed_database(&root, "shutdown-rejection");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let gate = SendGate::new(true);
    let (llm_url, llm) = FakeLlm::start("reply one", Some(Arc::clone(&gate))).await;
    let (_, llm_two) = FakeLlm::start("reply two", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    server.save(&llm_url, "model-one", Some("key-one"), 1);
    server.wait_applied(1).await;
    server.wait_healthy().await;
    let good_raw = server.managed_raw();

    server
        .deliver_until_accepted(seeded.org, &text_event("MSG-SHUTDOWN-1", "held question"))
        .await;
    tokio::time::timeout(Duration::from_secs(20), gate.wait_entered())
        .await
        .expect("the model request started");
    server.save("ftp://bad.example/v1", "bad-model", Some("bad-key"), 2);
    server.wait_down().await;
    server.close_stdin();
    gate.release();
    let logs = server.stop();
    assert!(
        !logs.lines().any(|line| {
            line.contains("instance settings applied; server restarted")
                && line.contains("generation=2")
        }),
        "the unconfirmed candidate was applied: {logs}"
    );
    assert_eq!(
        server_managed_raw(&root),
        good_raw,
        "shutdown during rejection must leave the confirmed configuration on disk"
    );
    assert!(!server_managed_raw(&root).contains("bad-model"));

    let mut restarted = TestServer::spawn(&root, port, &[]);
    restarted.wait_healthy().await;
    restarted
        .deliver_until_accepted(seeded.org, &text_event("MSG-SHUTDOWN-2", "after restart"))
        .await;
    wait_until(
        "both messages answered after restart",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 2,
    )
    .await;
    assert_eq!(llm.calls(), 2, "the old model answered both messages");
    assert_eq!(llm_two.calls(), 0, "the rejected model was never called");
    let restarted_logs = restarted.stop();
    assert!(
        !restarted_logs.contains("bad-key") && !restarted_logs.contains("key-one"),
        "{restarted_logs}"
    );
    let _ = fs::remove_dir_all(&root);
}

fn server_managed_raw(root: &Path) -> String {
    fs::read_to_string(root.join("data/managed.json")).expect("reads managed.json")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn confirmation_disk_failure_rolls_back_without_applying() {
    let root = temp_root("confirm-failure");
    let port = free_port();
    let seeded = seed_database(&root, "confirm-failure");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let (llm_url, llm) = FakeLlm::start("reply one", None).await;
    let (llm_two_url, llm_two) = FakeLlm::start("reply two", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    server.save(&llm_url, "model-one", Some("key-one"), 1);
    server.wait_applied(1).await;
    server.wait_healthy().await;
    let good_raw = server.managed_raw();
    let managed = root.join("data/managed.json");
    let backup = root.join("data/managed.json.bak");
    fs::rename(&managed, &backup).expect("renames managed.json");
    fs::create_dir(&managed).expect("blocks managed.json");

    server.save(&llm_two_url, "model-two", Some("key-two"), 2);
    server.wait_rollback(2).await;
    server.wait_healthy().await;
    let logs = server.log_text();
    let rollback_line = logs
        .lines()
        .find(|line| {
            line.contains("instance settings rejected; previous settings restored")
                && line.contains("generation=2")
        })
        .expect("rollback log line");
    assert!(
        rollback_line.contains("managed.json"),
        "the disk reason is recorded: {rollback_line}"
    );
    assert!(!rollback_line.contains("key-two"), "{rollback_line}");
    assert!(
        !logs.lines().any(|line| {
            line.contains("instance settings applied; server restarted")
                && line.contains("generation=2")
        }),
        "disk failure must not announce success: {logs}"
    );
    server
        .deliver_until_accepted(
            seeded.org,
            &text_event("MSG-CONFIRM-1", "after disk failure"),
        )
        .await;
    wait_until(
        "the previous model still answers",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 1,
    )
    .await;
    assert_eq!(llm.calls(), 1);
    assert_eq!(llm_two.calls(), 0);
    fs::remove_dir(&managed).expect("removes the blocking folder");
    fs::rename(&backup, &managed).expect("restores managed.json");
    assert_eq!(server.managed_raw(), good_raw);
    let stopped = server.stop();
    assert!(!stopped.contains("key-two"), "{stopped}");
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn partial_overrides_merge_with_saved_settings() {
    let root = temp_root("partial-overrides");
    let port = free_port();
    let seeded = seed_database(&root, "partial-overrides");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let (llm_url, llm) = FakeLlm::start("reply one", None).await;
    let (llm_two_url, llm_two) = FakeLlm::start("reply two", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    server.save(&llm_url, "saved-model", Some("saved-key"), 1);
    server.wait_applied(1).await;
    server.wait_healthy().await;
    server.stop();

    let mut overridden = TestServer::spawn(&root, port, &[("POPH_LLM_MODEL", "env-model")]);
    overridden.wait_healthy().await;
    overridden
        .deliver_until_accepted(seeded.org, &text_event("MSG-OVERRIDE-1", "env model"))
        .await;
    wait_until(
        "the reply with the environment model",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 1,
    )
    .await;
    assert_eq!(
        llm.models().last().map(String::as_str),
        Some("env-model"),
        "the environment model overrides the saved model"
    );
    overridden.save(&llm_url, "ignored-model", Some("ignored-key"), 2);
    overridden.wait_applied(1).await;
    overridden.wait_healthy().await;
    overridden
        .deliver_until_accepted(seeded.org, &text_event("MSG-OVERRIDE-2", "still env model"))
        .await;
    wait_until(
        "the reply after saving with a read-only environment model",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 2,
    )
    .await;
    assert_eq!(
        llm.models().last().map(String::as_str),
        Some("env-model"),
        "the environment model stays read-only across a save"
    );
    overridden.stop();

    append_config_llm_url(&root, &llm_url);
    let mut file_url = TestServer::spawn(&root, port, &[]);
    file_url.wait_healthy().await;
    file_url
        .deliver_until_accepted(seeded.org, &text_event("MSG-OVERRIDE-3", "file url"))
        .await;
    wait_until(
        "the reply with the file url",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 3,
    )
    .await;
    assert_eq!(
        llm.models().last().map(String::as_str),
        Some("ignored-model"),
        "the saved model fills the field missing from the file"
    );
    file_url.save(&llm_two_url, "second-saved", Some("ignored-key"), 3);
    file_url.wait_applied(1).await;
    file_url.wait_healthy().await;
    file_url
        .deliver_until_accepted(
            seeded.org,
            &text_event("MSG-OVERRIDE-4", "read-only file url"),
        )
        .await;
    wait_until(
        "the reply after saving with a read-only file url",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 4,
    )
    .await;
    assert_eq!(
        llm.models().last().map(String::as_str),
        Some("second-saved"),
        "the saved model updates while the file url stays read-only"
    );
    assert_eq!(
        llm_two.calls(),
        0,
        "the saved address cannot override the file url"
    );
    file_url.stop();
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_provider_settings_roll_back_and_previous_model_answers() {
    let root = temp_root("malformed-provider");
    let port = free_port();
    let seeded = seed_database(&root, "malformed-provider");
    let (evo_url, evo) = FakeEvolution::start(None).await;
    write_config(&root, port, &seeded, Some(&evo_url));
    let (llm_url, llm) = FakeLlm::start("reply one", None).await;
    let (llm_two_url, llm_two) = FakeLlm::start("reply two", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    server.save(&llm_url, "model-one", Some("key-one"), 1);
    server.wait_applied(1).await;
    server.wait_healthy().await;
    let good_raw = server.managed_raw();

    server.save(
        "http://bad host/v1",
        "bad-model",
        Some("bad-key-sentinel"),
        2,
    );
    server.wait_rollback(2).await;
    server.wait_healthy().await;
    let logs = server.log_text();
    assert!(
        logs.lines().any(|line| {
            line.contains("instance settings rejected; previous settings restored")
                && line.contains("generation=2")
                && line.contains("not a valid URL")
        }),
        "malformed URL reason missing: {logs}"
    );
    assert_eq!(server.managed_raw(), good_raw);

    let bad_key = "newline-key-sentinel\nsecond-line";
    server.save(&llm_two_url, "bad-model", Some(bad_key), 3);
    server.wait_rollback(3).await;
    server.wait_healthy().await;
    let logs = server.log_text();
    assert!(
        logs.lines().any(|line| {
            line.contains("instance settings rejected; previous settings restored")
                && line.contains("generation=3")
                && line.contains("HTTP header value")
        }),
        "malformed header reason missing: {logs}"
    );
    assert_eq!(server.managed_raw(), good_raw);
    assert!(!logs.contains("bad-key-sentinel"), "{logs}");
    assert!(!logs.contains("newline-key-sentinel"), "{logs}");
    assert!(!server.managed_raw().contains("bad-key-sentinel"));
    assert!(!server.managed_raw().contains("newline-key-sentinel"));

    server
        .deliver_until_accepted(seeded.org, &text_event("MSG-MALFORMED-1", "still works"))
        .await;
    wait_until(
        "the previous model answers after malformed candidates",
        Duration::from_secs(20),
        || sends_text(&evo).len() == 1,
    )
    .await;
    assert_eq!(llm.calls(), 1);
    assert_eq!(llm_two.calls(), 0);
    let stopped = server.stop();
    assert!(!stopped.contains("bad-key-sentinel"));
    assert!(!stopped.contains("newline-key-sentinel"));
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_api_put_reloads_managed_server_in_process() {
    let root = temp_root("model-api");
    let port = free_port();
    let seeded = seed_database(&root, "model-api");
    write_config(&root, port, &seeded, None);
    let (llm_url, llm) = FakeLlm::start("ok reply", None).await;
    let mut server = TestServer::spawn(&root, port, &[]);
    server.wait_healthy().await;
    let token = fs::read_to_string(root.join("data/first-admin-token"))
        .expect("reads the token")
        .trim()
        .to_owned();
    let key = "api-model-key-sentinel-31aa";
    let base = format!("http://127.0.0.1:{port}");

    let put = server
        .client
        .put(format!("{base}/admin/v1/instance/model"))
        .bearer_auth(&token)
        .json(&json!({
            "url_base": llm_url,
            "model": "api-model",
            "api_key": key
        }))
        .send()
        .await
        .expect("PUT instance model");
    assert_eq!(put.status(), StatusCode::OK);
    let put_text = put.text().await.expect("PUT body");
    assert!(!put_text.contains(key), "PUT response leaked the key");
    let put_body: Value = serde_json::from_str(&put_text).expect("PUT JSON");
    assert_eq!(put_body["reload"]["state"], "applying");
    assert_eq!(put_body["reload"]["generation"], 1);
    assert_eq!(put_body["saved"]["has_key"], true);

    server.wait_applied(1).await;
    server.wait_healthy().await;

    let get = server
        .client
        .get(format!("{base}/admin/v1/instance/model"))
        .bearer_auth(&token)
        .send()
        .await
        .expect("GET instance model");
    assert_eq!(get.status(), StatusCode::OK);
    let get_text = get.text().await.expect("GET body");
    assert!(!get_text.contains(key), "GET response leaked the key");
    let get_body: Value = serde_json::from_str(&get_text).expect("GET JSON");
    assert_eq!(get_body["reload"]["state"], "applied");
    assert_eq!(get_body["reload"]["generation"], 1);
    assert_eq!(get_body["effective"]["url_base"], llm_url);
    assert_eq!(get_body["effective"]["model"], "api-model");
    assert_eq!(get_body["effective"]["has_key"], true);
    assert_eq!(get_body["effective"]["url_base_source"], "saved");
    assert_eq!(get_body["effective"]["key_source"], "saved");
    assert_eq!(get_body["saved"]["url_base"], llm_url);
    assert_eq!(get_body["saved"]["model"], "api-model");
    assert_eq!(get_body["saved"]["has_key"], true);
    let managed = server.managed_raw();
    assert!(!managed.contains(key), "managed.json leaked the key");
    assert!(managed.contains("api-model"));
    assert!(managed.contains(&llm_url));
    assert_eq!(llm.calls(), 0);

    let logs = server.stop();
    assert!(!logs.contains(key), "logs leaked the key: {logs}");
    assert!(
        logs.contains("instance model settings saved; reload requested"),
        "the API save was not logged: {logs}"
    );
    assert!(
        logs.contains("instance settings applied; server restarted"),
        "the in-process reload was not logged: {logs}"
    );
    let _ = fs::remove_dir_all(&root);
}
