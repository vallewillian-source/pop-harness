use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use poph_store::{NewAgent, NewOrg, Store};
use poph_types::{HarnessConfig, IntegrationId, OrgId};
use serde_json::json;

const SECRET_VAR: &str = "POPH_TEST_SECRET_HR26F";
const SECRET: &str = "segredo-webhook-hr26f-certo";
const WRONG_SECRET: &str = "segredo-webhook-hr26f-errado";
const EVOLUTION_KEY: &str = "evolution-key-hr26f-cannot-leak";
const INSTANCE_TOKEN: &str = "instance-token-hr26f-cannot-leak";
const PHONE: &str = "5511987650000";
const JID: &str = "5511987650000@s.whatsapp.net";

struct Setup {
    dir: PathBuf,
    org: OrgId,
    port: u16,
}

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("porta livre");
    listener.local_addr().expect("address").port()
}

fn prepare(label: &str) -> Setup {
    let dir = std::env::temp_dir().join(format!("poph-hr26f-log-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("dados")).expect("pasta de dados");

    let mut config = HarnessConfig::default();
    config.data.directory = dir.join("dados");
    let store = Store::open(&config).expect("cria o banco");
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Loja HR-26f".to_owned(),
            slug: format!("loja-hr26f-{label}"),
            config_json: String::new(),
        })
        .expect("cria a org")
        .id;
    let agente = store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Atendente HR-26f".to_owned(),
                slug: format!("atendente-hr26f-{label}"),
                ..NewAgent::default()
            },
        )
        .expect("cria o agente")
        .id;
    let integracao: IntegrationId = store
        .create_integration(org, agente, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    drop(store);

    let port = free_port();
    let texto = format!(
        "[data]\ndirectory = \"{dados}\"\n\n\
         [server]\nport = {port}\n\n\
         [log]\nlevel = \"info\"\n\n\
         [evolution]\nurl_base = \"http://127.0.0.1:18081\"\n\n\
         [[evolution.instances]]\norg_id = \"{org}\"\ninstance = \"loja\"\n\
         integration_id = \"{integracao}\"\nsecret_env = \"{SECRET_VAR}\"\n",
        dados = dir.join("dados").display(),
    );
    fs::write(dir.join("poph.toml"), texto).expect("writes the configuration");
    Setup { dir, org, port }
}

struct Servidor {
    child: Child,
    error: Arc<Mutex<Vec<u8>>>,
    reader: Option<thread::JoinHandle<()>>,
}

fn start(setup: &Setup) -> Servidor {
    let mut child = Command::new(env!("CARGO_BIN_EXE_poph"))
        .args(["serve", "--config", "poph.toml"])
        .current_dir(&setup.dir)
        .env_clear()
        .env(SECRET_VAR, SECRET)
        .env("EVOLUTION_API_KEY", EVOLUTION_KEY)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sobe o poph serve");

    let error = Arc::new(Mutex::new(Vec::new()));
    let mut saida = child.stderr.take().expect("default process error");
    let stored = Arc::clone(&error);
    let reader = thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        loop {
            match saida.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => stored
                    .lock()
                    .expect("without poison")
                    .extend_from_slice(&buffer[..n]),
            }
        }
    });
    Servidor {
        child,
        error,
        reader: Some(reader),
    }
}

impl Servidor {
    fn log(&self) -> String {
        String::from_utf8_lossy(&self.error.lock().expect("without poison")).into_owned()
    }

    fn stop(mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        self.log()
    }
}

impl Drop for Servidor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, String) {
    let mut connection =
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connects to the server");
    connection
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("tempo limite de leitura");
    let mut request =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    for (nome, value) in headers {
        request.push_str(&format!("{nome}: {value}\r\n"));
    }
    request.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    ));
    connection
        .write_all(request.as_bytes())
        .expect("envia o pedido");
    let mut response = String::new();
    connection
        .read_to_string(&mut response)
        .expect("reads the response");
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|texto| texto.parse::<u16>().ok())
        .expect("status da resposta");
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, c)| c.to_owned())
        .unwrap_or_default();
    (status, format!("{response}\n{body}"))
}

fn wait_until_up(port: u16) {
    for _ in 0..200 {
        if let Ok(connection) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) {
            drop(connection);
            let (status, _) = http(port, "GET", "/healthz", &[], "");
            if status == 200 {
                return;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("the server did not start on port {port}");
}

fn text_event() -> String {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "apikey": INSTANCE_TOKEN,
        "destination": "http://harness.test/webhook/evolution/x/store",
        "data": {
            "key": {"id": "MSG-HR26F-1", "remoteJid": JID, "fromMe": false},
            "pushName": "Cliente de Teste",
            "messageType": "conversation",
            "message": {"conversation": "hi, I want a quote"},
            "messageTimestamp": 1795177000
        }
    })
    .to_string()
}

#[test]
fn server_logs_webhook_operation_without_sensitive_data() {
    let setup = prepare("ok");
    let servidor = start(&setup);
    wait_until_up(setup.port);

    let path = format!("/webhook/evolution/{}/loja", setup.org);
    let body = text_event();
    let (ok, ok_response) = http(
        setup.port,
        "POST",
        &path,
        &[("X-Evolution-Webhook-Secret", SECRET)],
        &body,
    );
    assert_eq!(ok, 200, "delivery with the right secret: {ok_response}");

    let (wrong, wrong_response) = http(
        setup.port,
        "POST",
        &path,
        &[("X-Evolution-Webhook-Secret", WRONG_SECRET)],
        &body,
    );
    assert_eq!(
        wrong, 401,
        "delivery with the wrong secret: {wrong_response}"
    );

    let registration = servidor.stop();
    let _ = fs::remove_dir_all(&setup.dir);

    assert!(
        registration.contains("server is up"),
        "the startup line did not appear: the log is not being captured\n{registration}"
    );
    assert!(
        registration.contains("WhatsApp message recorded"),
        "the webhook entry left no trace\n{registration}"
    );
    let row = registration
        .lines()
        .find(|row| row.contains("WhatsApp message recorded"))
        .unwrap_or_default();
    assert!(
        row.contains("new"),
        "the trace does not say the message entered as new: {row}"
    );

    let forbidden = [
        PHONE,
        JID,
        "@s.whatsapp.net",
        EVOLUTION_KEY,
        INSTANCE_TOKEN,
        SECRET,
        WRONG_SECRET,
        "hi, I want a quote",
    ];
    for forbidden_item in forbidden {
        assert!(
            !registration.contains(forbidden_item),
            "o log vazou `{forbidden_item}`:\n{registration}"
        );
        assert!(
            !ok_response.contains(forbidden_item) && !wrong_response.contains(forbidden_item),
            "a response returned `{forbidden_item}`"
        );
    }
}

fn state_event() -> String {
    json!({
        "event": "connection.update",
        "instance": "loja",
        "apikey": INSTANCE_TOKEN,
        "destination": "http://harness.test/webhook/evolution/x/store",
        "data": {"state": "open"}
    })
    .to_string()
}

#[test]
fn server_logs_connection_state_without_sensitive_data() {
    let setup = prepare("state");
    let servidor = start(&setup);
    wait_until_up(setup.port);

    let path = format!("/webhook/evolution/{}/loja", setup.org);
    let (status, response) = http(
        setup.port,
        "POST",
        &path,
        &[("X-Evolution-Webhook-Secret", SECRET)],
        &state_event(),
    );
    assert_eq!(
        status, 200,
        "state delivery with the right secret: {response}"
    );

    let registration = servidor.stop();
    let _ = fs::remove_dir_all(&setup.dir);

    assert!(
        registration.contains("server is up"),
        "the startup line did not appear: the log is not being captured\n{registration}"
    );
    let row = registration
        .lines()
        .find(|row| row.contains("WhatsApp connection state updated"))
        .unwrap_or_default();
    assert!(
        !row.is_empty(),
        "the state update left no trace\n{registration}"
    );
    assert!(
        row.contains("connected"),
        "the row does not say the new state: {row}"
    );
    assert!(
        row.contains("loja"),
        "the row does not say the instance: {row}"
    );

    for forbidden_item in [SECRET, EVOLUTION_KEY, INSTANCE_TOKEN] {
        assert!(
            !registration.contains(forbidden_item),
            "o log vazou `{forbidden_item}`:\n{registration}"
        );
    }
}
