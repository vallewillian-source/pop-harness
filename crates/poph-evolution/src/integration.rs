use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use poph_types::{
    Capabilities, ChannelLimits, CommandFuture, Health, HealthFuture, InboundEvent, Integration,
    IntegrationError, IntegrationId, IntegrationState, JsonSchema, Manifest, OutboundCommand,
    PROTOCOL_VERSION, Presence, Secret, SendFile, SendText, SetPresence, TEXT_LIMIT,
};

use crate::client::{ATTACHMENT_CAP, EvolutionClient};
use crate::error::{EvolutionError, TransferError};
use crate::transfer::DownloadedMediaFile;
use crate::webhook::{Decision, Policy, SECRET_HEADER, WebhookError, check_secret, interpret};

#[derive(Clone, Debug)]
pub struct ChannelConfig {
    pub integration: IntegrationId,
    pub webhook_url: Option<String>,
    pub webhook_secret: Secret,
    pub accept_from_me: bool,
    pub attachment_cap: u64,
}

impl ChannelConfig {
    pub fn new(integration: IntegrationId, webhook_secret: Secret) -> Result<Self, EvolutionError> {
        if webhook_secret.expose().trim().is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "the WhatsApp integration needs the webhook secret".to_owned(),
            ));
        }
        Ok(Self {
            integration,
            webhook_url: None,
            webhook_secret,
            accept_from_me: false,
            attachment_cap: ATTACHMENT_CAP,
        })
    }

    pub fn with_webhook(mut self, url: impl Into<String>) -> Self {
        let url = url.into().trim().to_owned();
        self.webhook_url = if url.is_empty() { None } else { Some(url) };
        self
    }

    pub fn with_attachment_cap(mut self, cap: u64) -> Self {
        self.attachment_cap = cap;
        self
    }
}

pub type ReceiptFuture =
    Pin<Box<dyn Future<Output = Result<Option<String>, IntegrationError>> + Send + 'static>>;

pub trait AttachmentSource: Send + Sync + 'static {
    fn read(&self, blob_ref: &str) -> Result<Vec<u8>, EvolutionError>;

    fn resolve(&self, blob_ref: &str) -> Result<PathBuf, EvolutionError> {
        Err(EvolutionError::BlobUnreadable {
            blob: blob_ref.to_owned(),
            reason: "the attachment source does not expose a file path".to_owned(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct DiskBlobs {
    root: PathBuf,
}

impl DiskBlobs {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn path_for(&self, blob_ref: &str) -> Result<PathBuf, EvolutionError> {
        let relative = Path::new(blob_ref);
        let safe = !relative.is_absolute()
            && relative
                .components()
                .all(|componente| matches!(componente, Component::Normal(_)));
        if !safe {
            return Err(EvolutionError::BlobUnreadable {
                blob: blob_ref.to_owned(),
                reason: "blob reference outside the root".to_owned(),
            });
        }
        Ok(self.root.join(relative))
    }
}

impl AttachmentSource for DiskBlobs {
    fn read(&self, blob_ref: &str) -> Result<Vec<u8>, EvolutionError> {
        let path = self.path_for(blob_ref)?;
        std::fs::read(&path).map_err(|error| EvolutionError::BlobUnreadable {
            blob: blob_ref.to_owned(),
            reason: error.to_string(),
        })
    }

    fn resolve(&self, blob_ref: &str) -> Result<PathBuf, EvolutionError> {
        self.path_for(blob_ref)
    }
}

#[derive(Clone)]
pub struct WhatsAppEvolution {
    client: EvolutionClient,
    config: ChannelConfig,
    source: Arc<dyn AttachmentSource>,
    manifest: Arc<Manifest>,
    state: Arc<Mutex<IntegrationState>>,
}

impl WhatsAppEvolution {
    pub fn new(
        client: EvolutionClient,
        config: ChannelConfig,
        source: Arc<dyn AttachmentSource>,
    ) -> Self {
        let manifest = Arc::new(manifest(config.attachment_cap));
        Self {
            client,
            config,
            source,
            manifest,
            state: Arc::new(Mutex::new(IntegrationState::Starting)),
        }
    }

    pub fn for_output(
        client: EvolutionClient,
        integration: IntegrationId,
        source: Arc<dyn AttachmentSource>,
        attachment_cap: u64,
    ) -> Self {
        let config = ChannelConfig {
            integration,
            webhook_url: None,
            webhook_secret: Secret::new(String::new()),
            accept_from_me: false,
            attachment_cap,
        };
        Self::new(client, config, source)
    }

    pub async fn start(&self) -> Result<String, EvolutionError> {
        let state = self.client.connection_state().await?;
        {
            let mut guard = self.state.lock().expect("channel state");
            *guard = if state == "open" {
                IntegrationState::Ready
            } else {
                IntegrationState::Starting
            };
        }
        if let Some(url) = self.config.webhook_url.as_deref() {
            self.client
                .set_webhook(
                    url,
                    &["MESSAGES_UPSERT", "CONNECTION_UPDATE", "QRCODE_UPDATED"],
                    &[(
                        SECRET_HEADER.to_owned(),
                        self.config.webhook_secret.expose().clone(),
                    )],
                )
                .await?;
        }
        Ok(state)
    }

    pub fn apply_state(&self, state: &poph_types::StateEvent) {
        let mut guard = self.state.lock().expect("channel state");
        *guard = match state {
            poph_types::StateEvent::Connected { .. } => IntegrationState::Ready,
            poph_types::StateEvent::Disconnected { .. } => IntegrationState::Starting,
            poph_types::StateEvent::Qr { .. } => IntegrationState::Starting,
            poph_types::StateEvent::Error { .. } => IntegrationState::Starting,
        };
    }

    pub fn receive_webhook(
        &self,
        received_secret: Option<&str>,
        body: &serde_json::Value,
    ) -> Result<Decision, WebhookError> {
        check_secret(&self.config.webhook_secret, received_secret)?;
        let policy = Policy {
            accept_from_me: self.config.accept_from_me,
        };
        let decision = interpret(self.config.integration, body, &policy);
        match &decision {
            Decision::State(state) => self.apply_state(state),
            Decision::Inbound(_) => {
                let mut guard = self.state.lock().expect("channel state");
                *guard = IntegrationState::Ready;
            }
            Decision::Reaction(_) => {}
            Decision::Ignored(_) => {}
        }
        Ok(decision)
    }

    pub async fn download_attachment(
        &self,
        attachment: &crate::webhook::AttachmentToDownload,
    ) -> Result<crate::client::DownloadedAttachment, EvolutionError> {
        if let Some(declared) = attachment.declared_size
            && declared > self.config.attachment_cap
        {
            return Err(EvolutionError::AttachmentTooLarge {
                bytes: declared,
                cap: self.config.attachment_cap,
            });
        }
        self.client
            .download_attachment(
                &attachment.message_id,
                &attachment.data,
                self.config.attachment_cap,
            )
            .await
    }

    pub async fn download_attachment_file(
        &self,
        attachment: &crate::webhook::AttachmentToDownload,
    ) -> Result<DownloadedMediaFile, TransferError> {
        if let Some(declared) = attachment.declared_size
            && declared > self.config.attachment_cap
        {
            return Err(EvolutionError::AttachmentTooLarge {
                bytes: declared,
                cap: self.config.attachment_cap,
            }
            .into());
        }
        self.client
            .download_attachment_file(attachment, self.config.attachment_cap)
            .await
    }

    pub async fn send_file_multipart(
        &self,
        command: SendFile,
    ) -> Result<Option<String>, TransferError> {
        if command.size_bytes > self.config.attachment_cap {
            return Err(EvolutionError::AttachmentTooLarge {
                bytes: command.size_bytes,
                cap: self.config.attachment_cap,
            }
            .into());
        }
        let path = self.source.resolve(&command.blob_ref)?;
        self.client
            .send_media_file_with_quote(
                &command.peer,
                &path,
                &command.mime,
                &command.name,
                command.caption.as_deref(),
                self.config.attachment_cap,
                command.reply.as_ref(),
            )
            .await
    }

    pub async fn receive_and_deliver(
        &self,
        decision: Decision,
        receiver: &dyn poph_types::EventSink,
    ) {
        match decision {
            Decision::State(state) => receiver.receive(poph_types::IntegrationEvent::State(state)),
            Decision::Inbound(inbound) => {
                let mut attachments = Vec::new();
                let mut history = Vec::new();
                for attachment in &inbound.attachments {
                    match self.download_attachment(attachment).await {
                        Ok(downloaded) => attachments.push(crate::webhook::embedded_attachment(
                            &attachment.name,
                            &downloaded.mime,
                            &downloaded.bytes,
                        )),
                        Err(error) => {
                            history.push(download_failure_kind(&error));
                            tracing::warn!(
                                target: "poph_evolution",
                                message_id = %attachment.message_id,
                                outcome = download_failure_code(&error),
                                "WhatsApp media not downloaded; the event proceeds without the attachment"
                            );
                        }
                    }
                }
                let mut event: InboundEvent = inbound.with_attachments(attachments);
                append_history(&mut event.text, &history);
                receiver.receive(poph_types::IntegrationEvent::Inbound(event))
            }
            Decision::Reaction(_) => {}
            Decision::Ignored(reason) => tracing::debug!(
                target: "poph_evolution",
                reason = ?reason,
                "WhatsApp delivery ignored"
            ),
        }
    }

    pub fn send_with_receipt(&self, command: OutboundCommand) -> ReceiptFuture {
        let this = self.clone();
        Box::pin(async move {
            match command {
                OutboundCommand::Text(c) => this.send_text_receipt(c).await,
                OutboundCommand::File(c) => this.send_file_receipt(c).await,
                OutboundCommand::Presence(c) => {
                    this.send_presence_without_error(c).await.map(|()| None)
                }
            }
        })
    }

    pub async fn send_text_receipt(
        &self,
        command: SendText,
    ) -> Result<Option<String>, IntegrationError> {
        self.client
            .send_text_with_reply(&command.peer, &command.text, command.reply.as_ref())
            .await
            .map_err(|error| error.to_integration("enviar_texto"))
    }

    pub async fn send_file_receipt(
        &self,
        command: SendFile,
    ) -> Result<Option<String>, IntegrationError> {
        if command.size_bytes > self.config.attachment_cap {
            return Err(IntegrationError::MessageTooLarge {
                bytes: usize::try_from(command.size_bytes).unwrap_or(usize::MAX),
                cap: usize::try_from(self.config.attachment_cap).unwrap_or(usize::MAX),
            });
        }
        let bytes = self
            .source
            .read(&command.blob_ref)
            .map_err(|error| error.to_integration("enviar_arquivo"))?;
        self.client
            .send_attachment_with_reply(
                &command.peer,
                &bytes,
                &command.mime,
                &command.name,
                command.caption.as_deref(),
                self.config.attachment_cap,
                command.reply.as_ref(),
            )
            .await
            .map_err(|error| error.to_integration("enviar_arquivo"))
    }

    async fn send_presence_without_error(
        &self,
        command: SetPresence,
    ) -> Result<(), IntegrationError> {
        let typing = matches!(command.state, Presence::Typing);
        match self.client.send_presence(&command.peer, typing).await {
            Ok(()) => Ok(()),
            Err(error) => {
                tracing::debug!(
                    target: "poph_evolution",
                    reason = %error,
                    "presence not accepted by Evolution"
                );
                Ok(())
            }
        }
    }
}

impl Integration for WhatsAppEvolution {
    fn manifest(&self) -> Option<Manifest> {
        Some((*self.manifest).clone())
    }

    fn state(&self) -> IntegrationState {
        self.state.lock().expect("channel state").clone()
    }

    fn send_text(&self, command: SendText) -> CommandFuture {
        let this = self.clone();
        Box::pin(async move { this.send_text_receipt(command).await.map(|_| ()) })
    }

    fn send_file(&self, command: SendFile) -> CommandFuture {
        let this = self.clone();
        Box::pin(async move { this.send_file_receipt(command).await.map(|_| ()) })
    }

    fn set_presence(&self, command: SetPresence) -> CommandFuture {
        let this = self.clone();
        Box::pin(async move { this.send_presence_without_error(command).await })
    }

    fn health(&self) -> HealthFuture {
        let this = self.clone();
        Box::pin(async move {
            match this.client.connection_state().await {
                Ok(state) if state == "open" => Ok(Health::ok(format!(
                    "Evolution: {state} (instance {})",
                    this.client.instance()
                ))),
                Ok(state) => Ok(Health {
                    ok: false,
                    detail: Some(format!("Evolution: {state}")),
                }),
                Err(error) => Err(error.to_integration("saude")),
            }
        })
    }
}

fn download_failure_kind(error: &EvolutionError) -> poph_types::UnsupportedContent {
    match error {
        EvolutionError::AttachmentTooLarge { .. } => poph_types::UnsupportedContent::FileTooLarge,
        _ => poph_types::UnsupportedContent::FileUnavailable,
    }
}

fn download_failure_code(error: &EvolutionError) -> &'static str {
    match error {
        EvolutionError::AttachmentExpired(_) => "expired",
        EvolutionError::AttachmentTooLarge { .. } => "too_large",
        EvolutionError::Network(_) => "network",
        EvolutionError::Response { .. } => "response",
        EvolutionError::InvalidResponse(_) => "invalid_response",
        EvolutionError::ResponseTooLarge { .. } => "response_too_large",
        EvolutionError::InvalidConfiguration(_) => "configuration",
        EvolutionError::BlobUnreadable { .. } => "blob_unreadable",
    }
}

fn append_history(text: &mut String, history: &[poph_types::UnsupportedContent]) {
    for kind in history {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(kind.history_text());
    }
}

fn manifest(attachment_cap: u64) -> Manifest {
    Manifest {
        name: "WhatsApp (Evolution)".to_owned(),
        kind: "whatsapp".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol: PROTOCOL_VERSION,
        capabilities: Capabilities {
            text: true,
            image_in: true,
            file_in: true,
            file_out: true,
            typing: true,
            read_receipt: false,
            contacts: true,
            start_conversation: true,
            reply: false,
        },
        limits: ChannelLimits {
            max_attachment_bytes: attachment_cap,
            max_text_bytes: TEXT_LIMIT as u64,
            accepted_types: vec![
                "image/*".to_owned(),
                "application/pdf".to_owned(),
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                    .to_owned(),
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_owned(),
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
                    .to_owned(),
            ],
        },
        configuration: JsonSchema(serde_json::json!({
            "type": "object",
            "required": ["instancia"],
            "properties": {
                "instancia": {
                    "type": "string",
                    "description": "Instance name in EvolutionAPI (the same one that appears in its panel)."
                },
                "url_base": {
                    "type": "string",
                    "format": "uri",
                    "description": "EvolutionAPI address (http:// on the local network, https:// when exposed)."
                },
                "webhook_url": {
                    "type": "string",
                    "format": "uri",
                    "description": "Address where Evolution delivers the messages. Empty = leave the already configured webhook untouched."
                }
            }
        })),
        secrets: JsonSchema(serde_json::json!({
            "type": "object",
            "required": ["apikey", "webhook_secret"],
            "properties": {
                "apikey": {
                    "type": "string",
                    "format": "password",
                    "x-secret": true,
                    "description": "EvolutionAPI key (`apikey` header)."
                },
                "webhook_secret": {
                    "type": "string",
                    "format": "password",
                    "x-secret": true,
                    "description": "Secret checked in the `X-Evolution-Webhook-Secret` header of every delivery."
                }
            }
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_declares_what_the_channel_does() {
        let manifest = manifest(ATTACHMENT_CAP);
        assert_eq!(manifest.kind, "whatsapp");
        assert_eq!(manifest.protocol, PROTOCOL_VERSION);
        assert!(manifest.capabilities.text);
        assert!(manifest.capabilities.file_in);
        assert!(manifest.capabilities.file_out);
        assert!(!manifest.capabilities.reply);
        assert_eq!(manifest.limits.max_attachment_bytes, ATTACHMENT_CAP);
        assert_eq!(manifest.validate(), Ok(()));
    }

    #[test]
    fn configured_attachment_cap_reaches_the_manifest() {
        let manifest = manifest(4_096);
        assert_eq!(manifest.limits.max_attachment_bytes, 4_096);
        let config = ChannelConfig::new(
            IntegrationId::generate(),
            Secret::new("webhook-secret".to_owned()),
        )
        .expect("channel configuration")
        .with_attachment_cap(4_096);
        assert_eq!(config.attachment_cap, 4_096);
    }

    #[test]
    fn webhook_secret_is_required() {
        let error = ChannelConfig::new(IntegrationId::generate(), Secret::new(String::new()))
            .expect_err("without a secret it must fail");
        assert!(matches!(error, EvolutionError::InvalidConfiguration(_)));
    }

    #[test]
    fn blob_outside_the_root_is_refused() {
        let source = DiskBlobs::new("/tmp/blobs");
        assert!(source.read("../etc/passwd").is_err());
        assert!(source.read("/etc/passwd").is_err());
    }
}
