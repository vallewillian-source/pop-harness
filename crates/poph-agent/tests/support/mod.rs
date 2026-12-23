use std::path::PathBuf;
use std::sync::Arc;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{NoopObserver, TurnEngine, TurnInput, TurnOptions, TurnSummary};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, Script, Usage};
use poph_store::{
    Direction, NewAgent, NewChannelAttachment, NewConversation, NewMessage, Role, Store,
};
use poph_types::{ConversationId, MessageId, OrgId, StructuredInstructions};

pub struct Scenario {
    pub folder: PathBuf,
    pub store: Arc<Store>,
    pub org: OrgId,
    pub conversation: ConversationId,
    pub files: poph_files::FileConfig,
    pub metrics: MetricsTurn,
}

pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub without_blob: bool,
    pub size_declared: Option<u64>,
    pub text_extracted: Option<String>,
}

impl Attachment {
    pub fn image(name: &str, bytes: &[u8]) -> Self {
        Self {
            name: name.to_owned(),
            mime: "image/png".to_owned(),
            bytes: bytes.to_vec(),
            without_blob: false,
            size_declared: None,
            text_extracted: None,
        }
    }

    pub fn document(name: &str, text: &str) -> Self {
        Self {
            name: name.to_owned(),
            mime: "application/pdf".to_owned(),
            bytes: b"%PDF-1.4 de teste".to_vec(),
            without_blob: false,
            size_declared: None,
            text_extracted: Some(text.to_owned()),
        }
    }
}

impl Scenario {
    pub fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-hr23b-{label}-{}-{}",
            std::process::id(),
            fastrand()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("pasta do teste");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("abre o banco"),
        );
        let org = store
            .orgs()
            .create(poph_store::NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{}-{}", std::process::id(), fastrand()),
                config_json: "{}".to_owned(),
            })
            .expect("cria a org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Bia {label}"),
                    slug: format!("bia-{label}-{}", fastrand()),
                    ..NewAgent::default()
                },
            )
            .expect("cria o agente");
        let structured = StructuredInstructions::default();
        store
            .instructions()
            .save(
                org,
                agent.id,
                0,
                &structured.to_json(),
                "# Bia\n\nYou are the store attendant.",
                true,
            )
            .expect("writes the instructions");
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("abre a conversa")
            .id;
        let files = poph_files::FileConfig::default(folder.join("blobs"));
        Self {
            folder,
            store,
            org,
            conversation,
            files,
            metrics: MetricsTurn::own(),
        }
    }

    pub fn speak_with_files(&self, text: &str, attachments: Vec<Attachment>) -> MessageId {
        let mut lines: Vec<NewChannelAttachment> = Vec::with_capacity(attachments.len());
        for attachment in attachments {
            let sha256 = if attachment.without_blob {
                poph_files::blob::sha256_hex(&attachment.bytes)
            } else {
                poph_files::blob::write(&self.files.blob_folder, self.org, &attachment.bytes)
                    .expect("grava o blob")
                    .sha256
            };
            let status_extraction = if attachment.mime.starts_with("image/") {
                "skipped"
            } else {
                "ok"
            };
            lines.push(NewChannelAttachment {
                name: attachment.name,
                mime: attachment.mime,
                size_bytes: attachment
                    .size_declared
                    .unwrap_or(attachment.bytes.len() as u64),
                sha256,
                blob_path: format!("orgs/{}/{}", self.org, "sha-de-teste"),
                extracted_text: attachment.text_extracted,
                extraction_status: status_extraction,
                stored_at: None,
            });
        }
        self.store
            .messages()
            .write_with_attachments(
                self.org,
                NewMessage {
                    conversation_id: self.conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
                &lines,
            )
            .expect("writes the message with attachments")
            .id
    }

    pub fn engine(&self, with_files: bool) -> (TurnEngine, Arc<FakeProvider>) {
        let fake = Arc::new(FakeProvider::with_scripts(vec![script_text(
            "recebi o arquivo",
        )]));
        let config = ConfigHot::new(
            Arc::clone(&self.store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        );
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        let mut engine = TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            fake.clone(),
            TurnOptions::default(),
            self.metrics.clone(),
        )
        .with_summary(poph_agent::summary::SummaryOptions {
            active: false,
            ..poph_agent::summary::SummaryOptions::default()
        });
        if with_files {
            engine = engine.with_files(self.files.clone());
        }
        (engine, fake)
    }

    pub async fn turn(&self, engine: &TurnEngine, trigger: MessageId) -> TurnSummary {
        engine
            .run(
                TurnInput::new(self.org, self.conversation, trigger),
                &mut NoopObserver,
            )
            .await
            .expect("o turno roda")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn fastrand() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|time| time.as_nanos() as u64)
        .unwrap_or(0)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    crc ^ 0xFFFF_FFFF
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for byte in bytes {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn png_chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    output.extend_from_slice(&(data.len() as u32).to_be_bytes());
    output.extend_from_slice(kind);
    output.extend_from_slice(data);
    let mut crc_input = kind.to_vec();
    crc_input.extend_from_slice(data);
    output.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    output
}

pub fn tiny_png(seed: u8) -> Vec<u8> {
    let width = 4u32;
    let height = 4u32;
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend_from_slice(&[
                seed.wrapping_add((x * 40) as u8),
                seed.wrapping_add((y * 40) as u8),
                seed.wrapping_mul(3),
                255,
            ]);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let mut offset = 0usize;
    while offset < raw.len() {
        let take = (raw.len() - offset).min(65_535);
        let last = offset + take == raw.len();
        zlib.push(if last { 1 } else { 0 });
        let length = take as u16;
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + take]);
        offset += take;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut output = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    output.extend_from_slice(&png_chunk(b"IHDR", &header));
    output.extend_from_slice(&png_chunk(b"IDAT", &zlib));
    output.extend_from_slice(&png_chunk(b"IEND", &[]));
    output
}

fn script_text(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::Usage(Usage {
            input: 100,
            output: 10,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}
