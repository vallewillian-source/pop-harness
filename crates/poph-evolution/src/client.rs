use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use poph_types::config::MEDIA_DEFAULT_MAX_FILE_BYTES;
use poph_types::{BaseMetrics, Counter, EvolutionOperationMetrics, OutboundReply, Secret};
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderValue};
use serde_json::{Value, json};

use crate::error::EvolutionError;
use crate::webhook::ReactionRecord;
use poph_types::{to_whatsapp, truncate_caption};

const RETRY_DELAY: Duration = Duration::from_millis(500);

pub const MEDIA_DOWNLOAD_RETRIES: u32 = 2;

const REACTION_TIMEOUT: Duration = Duration::from_secs(10);

const PICTURE_TIMEOUT: Duration = Duration::from_secs(8);

pub const REACTION_PAGE_SIZE: u32 = 50;

pub const MESSAGE_PAGE_SIZE: u32 = 50;

pub const ATTACHMENT_CAP: u64 = MEDIA_DEFAULT_MAX_FILE_BYTES;

pub const DEFAULT_BODY_CAP: u64 = 1024 * 1024;

pub const CONTACT_LIST_CAP: u64 = 32 * 1024 * 1024;

const CONTACT_LIST_TIMEOUT: Duration = Duration::from_secs(60);
const NUMBER_CHECK_TIMEOUT: Duration = Duration::from_secs(10);
const PROFILE_TIMEOUT: Duration = Duration::from_secs(15);

pub const MEDIA_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
pub const MEDIA_DOWNLOAD_BUDGET: Duration = Duration::from_secs(960);

pub fn attachment_body_cap(cap: u64) -> u64 {
    cap / 3 * 4 + DEFAULT_BODY_CAP
}

const PROVIDER_MESSAGE_SIZE: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RetryPolicy {
    Allowed,
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation {
    CreateInstance,
    CreateInstanceWithNumber,
    ApplyInstanceSettings,
    OwnerPhone,
    Connect,
    ConnectionState,
    ListInstances,
    Disconnect,
    DeleteInstance,
    SetWebhook,
    DisableWebhook,
    SendText,
    SendReaction,
    FindReactions,
    FindMessages,
    SendAttachment,
    SendPresence,
    DownloadAttachment,
    FindContactPicture,
    ProfilePictureUrl,
    FindContacts,
    CheckWhatsAppNumber,
    FetchProfileStatus,
    FetchBusinessProfile,
}

impl Operation {
    pub(crate) fn counter(self, metrics: &EvolutionOperationMetrics) -> &Counter {
        match self {
            Operation::CreateInstance => &metrics.create_instance,
            Operation::CreateInstanceWithNumber => &metrics.create_instance_with_number,
            Operation::ApplyInstanceSettings => &metrics.apply_instance_settings,
            Operation::OwnerPhone => &metrics.owner_phone,
            Operation::Connect => &metrics.connect,
            Operation::ConnectionState => &metrics.connection_state,
            Operation::ListInstances => &metrics.list_instances,
            Operation::Disconnect => &metrics.disconnect,
            Operation::DeleteInstance => &metrics.delete_instance,
            Operation::SetWebhook => &metrics.set_webhook,
            Operation::DisableWebhook => &metrics.disable_webhook,
            Operation::SendText => &metrics.send_text,
            Operation::SendReaction => &metrics.send_reaction,
            Operation::FindReactions => &metrics.find_reactions,
            Operation::FindMessages => &metrics.find_messages,
            Operation::SendAttachment => &metrics.send_attachment,
            Operation::SendPresence => &metrics.send_presence,
            Operation::DownloadAttachment => &metrics.download_attachment,
            Operation::FindContactPicture => &metrics.find_contact_picture,
            Operation::ProfilePictureUrl => &metrics.profile_picture_url,
            Operation::FindContacts => &metrics.find_contacts,
            Operation::CheckWhatsAppNumber => &metrics.check_whatsapp_number,
            Operation::FetchProfileStatus => &metrics.fetch_profile_status,
            Operation::FetchBusinessProfile => &metrics.fetch_business_profile,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ConfigEvolution {
    pub url_base: String,
    pub instance: String,
    pub timeout: Duration,
    pub attachment_timeout: Option<Duration>,
    pub download_timeout: Duration,
    pub download_budget: Duration,
    pub attachment_cap: u64,
    pub temp_dir: Option<PathBuf>,
    pub retries: u32,
    pub retry_delay: Duration,
    pub origin: Option<String>,
    pub metrics: Option<BaseMetrics>,
    key: Secret,
}

impl ConfigEvolution {
    pub fn new(
        url_base: impl Into<String>,
        instance: impl Into<String>,
        key: Secret,
    ) -> Result<Self, EvolutionError> {
        let url_base = url_base.into().trim().trim_end_matches('/').to_owned();
        if !(url_base.starts_with("http://") || url_base.starts_with("https://")) {
            return Err(EvolutionError::InvalidConfiguration(
                "the Evolution address must start with http:// or https://".to_owned(),
            ));
        }
        let instance = instance.into().trim().to_owned();
        if instance.is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "the WhatsApp integration needs the instance name".to_owned(),
            ));
        }
        if key.expose().trim().is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "the WhatsApp integration needs the Evolution key (`apikey`)".to_owned(),
            ));
        }
        Ok(Self {
            url_base,
            instance,
            timeout: crate::transfer::TEXT_TIMEOUT,
            attachment_timeout: None,
            download_timeout: MEDIA_DOWNLOAD_TIMEOUT,
            download_budget: MEDIA_DOWNLOAD_BUDGET,
            attachment_cap: ATTACHMENT_CAP,
            temp_dir: None,
            retries: 1,
            retry_delay: RETRY_DELAY,
            origin: None,
            metrics: None,
            key,
        })
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_attachment_timeout(mut self, timeout: Duration) -> Self {
        self.attachment_timeout = Some(timeout);
        self
    }

    pub fn with_temp_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.temp_dir = Some(dir.into());
        self
    }

    pub(crate) fn api_key(&self) -> &str {
        self.key.expose()
    }

    pub fn with_download_timeout(mut self, timeout: Duration) -> Self {
        self.download_timeout = timeout;
        self
    }

    pub fn with_attachment_cap(mut self, cap: u64) -> Self {
        self.attachment_cap = cap;
        self
    }

    pub fn with_retries(mut self, retries: u32) -> Self {
        self.retries = retries.min(1);
        self
    }

    pub fn with_retry_delay(mut self, delay: Duration) -> Self {
        self.retry_delay = delay;
        self
    }

    pub fn with_metrics(mut self, metrics: BaseMetrics) -> Self {
        self.metrics = Some(metrics);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedAttachment {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionKey {
    pub id: String,
    pub remote_jid: String,
    pub from_me: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionSent {
    pub envelope_id: Option<String>,
    pub timestamp_seconds: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReactionPage {
    pub raw: Value,
    pub records: Vec<ReactionRecord>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MessagePage {
    pub raw: Value,
    pub records: Vec<Value>,
    pub has_more: bool,
}

pub(crate) struct Inner {
    pub(crate) http: reqwest::Client,
    pub(crate) config: ConfigEvolution,
}

#[derive(Clone)]
pub struct EvolutionClient(pub(crate) Arc<Inner>);

impl EvolutionClient {
    pub fn new(config: ConfigEvolution) -> Result<Self, EvolutionError> {
        let http = reqwest::Client::builder()
            .timeout(config.timeout)
            .build()
            .map_err(|error| {
                EvolutionError::InvalidConfiguration(format!("HTTP client: {error}"))
            })?;
        Ok(Self(Arc::new(Inner { http, config })))
    }

    pub fn instance(&self) -> &str {
        &self.0.config.instance
    }

    pub fn with_metrics(self, metrics: BaseMetrics) -> Self {
        let mut config = self.0.config.clone();
        config.metrics = Some(metrics);
        Self(Arc::new(Inner {
            http: self.0.http.clone(),
            config,
        }))
    }

    pub(crate) fn base_headers(
        &self,
        content_type: HeaderValue,
    ) -> Result<HeaderMap, EvolutionError> {
        let mut headers = HeaderMap::new();
        headers.insert(
            "apikey",
            HeaderValue::from_str(self.0.config.key.expose().trim()).map_err(|_| {
                EvolutionError::InvalidConfiguration(
                    "the Evolution key has a character that does not fit in an HTTP header"
                        .to_owned(),
                )
            })?,
        );
        if let Some(origin) = self.0.config.origin.as_deref()
            && let Ok(value) = HeaderValue::from_str(origin)
        {
            headers.insert("Origin", value);
        }
        headers.insert(CONTENT_TYPE, content_type);
        Ok(headers)
    }

    pub(crate) fn count_attempt(&self, operation: Operation) {
        if let Some(metrics) = &self.0.config.metrics {
            metrics.evolution_calls.increment(1);
            operation
                .counter(&metrics.evolution_operations)
                .increment(1);
        }
    }

    pub(crate) fn count_failure(&self) {
        if let Some(metrics) = &self.0.config.metrics {
            metrics.evolution_errors.increment(1);
        }
    }

    pub(crate) fn attachment_transfer_timeout(&self, size_bytes: u64) -> Duration {
        let mut timeout = crate::transfer::attachment_timeout(size_bytes);
        if self.0.config.timeout < crate::transfer::TEXT_TIMEOUT {
            timeout = timeout.min(self.0.config.timeout);
        }
        if let Some(override_timeout) = self.0.config.attachment_timeout {
            timeout = timeout.min(override_timeout);
        }
        timeout
    }

    pub async fn create_instance(&self) -> Result<Value, EvolutionError> {
        self.create_instance_call(None, Operation::CreateInstance)
            .await
    }

    pub async fn create_instance_with_number(
        &self,
        number: Option<&str>,
    ) -> Result<Value, EvolutionError> {
        self.create_instance_call(number, Operation::CreateInstanceWithNumber)
            .await
    }

    async fn create_instance_call(
        &self,
        number: Option<&str>,
        operation: Operation,
    ) -> Result<Value, EvolutionError> {
        let mut body = json!({
            "instanceName": self.0.config.instance,
            "integration": "WHATSAPP-BAILEYS",
            "qrcode": true,
            "groupsIgnore": true,
        });
        let digits: String = number
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        if !digits.is_empty() {
            body["number"] = Value::String(digits);
        }
        self.request(
            reqwest::Method::POST,
            "/instance/create",
            Some(body),
            RetryPolicy::Never,
            DEFAULT_BODY_CAP,
            operation,
        )
        .await
    }

    pub async fn apply_instance_settings(&self) -> Result<Value, EvolutionError> {
        let path = format!("/settings/set/{}", self.0.config.instance);
        self.request(
            reqwest::Method::POST,
            &path,
            Some(json!({
                "rejectCall": false,
                "groupsIgnore": true,
                "alwaysOnline": false,
                "readMessages": false,
                "readStatus": false,
                "syncFullHistory": false,
            })),
            RetryPolicy::Allowed,
            DEFAULT_BODY_CAP,
            Operation::ApplyInstanceSettings,
        )
        .await
    }

    pub async fn owner_phone(&self) -> Option<String> {
        let body = self
            .list_instances_call(Operation::OwnerPhone, Some(&self.0.config.instance))
            .await
            .ok()?;
        owner_phone_in(&body, &self.0.config.instance)
    }

    pub async fn connect(&self, number: Option<&str>) -> Result<Pairing, EvolutionError> {
        let mut path = format!("/instance/connect/{}", self.0.config.instance);
        let digits: String = number
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        if !digits.is_empty() {
            path.push_str(&format!("?number={digits}"));
        }
        let body = self
            .request(
                reqwest::Method::GET,
                &path,
                None,
                RetryPolicy::Allowed,
                DEFAULT_BODY_CAP,
                Operation::Connect,
            )
            .await?;
        Ok(extract_pairing(&body))
    }

    pub async fn connection_state(&self) -> Result<String, EvolutionError> {
        let path = format!("/instance/connectionState/{}", self.0.config.instance);
        let body = self
            .request(
                reqwest::Method::GET,
                &path,
                None,
                RetryPolicy::Allowed,
                DEFAULT_BODY_CAP,
                Operation::ConnectionState,
            )
            .await?;
        let state = body
            .get("instance")
            .and_then(|instance| instance.get("state"))
            .or_else(|| body.get("state"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if state.is_empty() {
            return Err(EvolutionError::InvalidResponse(
                "the instance state response does not carry `state`".to_owned(),
            ));
        }
        Ok(state)
    }

    pub async fn list_instances(&self) -> Result<Value, EvolutionError> {
        self.list_instances_call(Operation::ListInstances, None)
            .await
    }

    async fn list_instances_call(
        &self,
        operation: Operation,
        instance_name: Option<&str>,
    ) -> Result<Value, EvolutionError> {
        let path = match instance_name {
            Some(instance) => format!(
                "/instance/fetchInstances?instanceName={}",
                encode_query_value(instance)
            ),
            None => "/instance/fetchInstances".to_owned(),
        };
        self.request(
            reqwest::Method::GET,
            &path,
            None,
            RetryPolicy::Allowed,
            DEFAULT_BODY_CAP,
            operation,
        )
        .await
    }

    pub async fn disconnect(&self) -> Result<Value, EvolutionError> {
        let path = format!("/instance/logout/{}", self.0.config.instance);
        self.request(
            reqwest::Method::DELETE,
            &path,
            None,
            RetryPolicy::Never,
            DEFAULT_BODY_CAP,
            Operation::Disconnect,
        )
        .await
    }

    pub async fn delete(&self) -> Result<Value, EvolutionError> {
        let path = format!("/instance/delete/{}", self.0.config.instance);
        self.request(
            reqwest::Method::DELETE,
            &path,
            None,
            RetryPolicy::Never,
            DEFAULT_BODY_CAP,
            Operation::DeleteInstance,
        )
        .await
    }

    pub async fn set_webhook(
        &self,
        url: &str,
        events: &[&str],
        headers: &[(String, String)],
    ) -> Result<Value, EvolutionError> {
        if url.trim().is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "the webhook address is empty".to_owned(),
            ));
        }
        let events: Vec<Value> = events
            .iter()
            .map(|event| Value::String((*event).to_owned()))
            .collect();
        let headers: serde_json::Map<String, Value> = headers
            .iter()
            .map(|(name, value)| (name.clone(), Value::String(value.clone())))
            .collect();
        let path = format!("/webhook/set/{}", self.0.config.instance);
        self.request(
            reqwest::Method::POST,
            &path,
            Some(json!({
                "webhook": {
                    "enabled": true,
                    "url": url.trim(),
                    "byEvents": false,
                    "base64": false,
                    "headers": Value::Object(headers),
                    "events": events,
                }
            })),
            RetryPolicy::Allowed,
            DEFAULT_BODY_CAP,
            Operation::SetWebhook,
        )
        .await
    }

    pub async fn disable_webhook(&self) -> Result<Value, EvolutionError> {
        let path = format!("/webhook/set/{}", self.0.config.instance);
        self.request(
            reqwest::Method::POST,
            &path,
            Some(json!({
                "webhook": {
                    "enabled": false,
                    "url": "",
                    "events": [],
                }
            })),
            RetryPolicy::Allowed,
            DEFAULT_BODY_CAP,
            Operation::DisableWebhook,
        )
        .await
    }

    pub async fn send_text(
        &self,
        number: &str,
        text: &str,
    ) -> Result<Option<String>, EvolutionError> {
        self.send_text_with_reply(number, text, None).await
    }

    pub async fn send_text_with_reply(
        &self,
        number: &str,
        text: &str,
        reply: Option<&OutboundReply>,
    ) -> Result<Option<String>, EvolutionError> {
        let number = number.trim();
        if number.is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "send without a destination number".to_owned(),
            ));
        }
        let body = to_whatsapp(text);
        if body.trim().is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "empty text send".to_owned(),
            ));
        }
        let mut payload = json!({"number": number, "text": body});
        if let Some(reply) = reply {
            payload["quoted"] = self.reply_quoted_json(reply, number).await?;
        }
        let path = format!("/message/sendText/{}", self.0.config.instance);
        let response = self
            .request(
                reqwest::Method::POST,
                &path,
                Some(payload),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::SendText,
            )
            .await?;
        Ok(sent_message_id(&response))
    }

    pub(crate) async fn reply_quoted_json(
        &self,
        reply: &OutboundReply,
        destination: &str,
    ) -> Result<Value, EvolutionError> {
        let owner_phone = self.reply_owner_phone(reply).await;
        crate::reply_out::quoted_json(reply, destination, owner_phone.as_deref())
            .map_err(EvolutionError::from)
    }

    pub(crate) async fn reply_quoted_multipart_fields(
        &self,
        reply: &OutboundReply,
        destination: &str,
    ) -> Result<Vec<(String, String)>, EvolutionError> {
        let owner_phone = self.reply_owner_phone(reply).await;
        crate::reply_out::quoted_multipart_fields(reply, destination, owner_phone.as_deref())
            .map_err(EvolutionError::from)
    }

    async fn reply_owner_phone(&self, reply: &OutboundReply) -> Option<String> {
        if reply.from_account {
            self.owner_phone().await
        } else {
            None
        }
    }

    pub async fn send_reaction(
        &self,
        key: &ReactionKey,
        participant: Option<&str>,
        emoji: &str,
    ) -> Result<ReactionSent, EvolutionError> {
        let id = key.id.trim();
        let remote_jid = key.remote_jid.trim();
        if id.is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "reaction without the target message id".to_owned(),
            ));
        }
        if remote_jid.is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "reaction without the target chat".to_owned(),
            ));
        }
        let mut target = json!({
            "id": id,
            "remoteJid": remote_jid,
            "fromMe": key.from_me,
        });
        if let Some(participant) = participant.map(str::trim).filter(|value| !value.is_empty()) {
            target["participant"] = Value::String(participant.to_owned());
        }
        let path = format!("/message/sendReaction/{}", self.0.config.instance);
        let response = tokio::time::timeout(
            REACTION_TIMEOUT,
            self.request(
                reqwest::Method::POST,
                &path,
                Some(json!({"key": target, "reaction": emoji})),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::SendReaction,
            ),
        )
        .await
        .map_err(|_| EvolutionError::Network("the reaction send timed out".to_owned()))??;
        let envelope_id = response
            .get("key")
            .and_then(|key| key.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|value| !value.trim().is_empty());
        Ok(ReactionSent {
            envelope_id,
            timestamp_seconds: integer_value(response.get("messageTimestamp")),
        })
    }

    pub async fn find_reactions(
        &self,
        chat_jid: &str,
        since: i64,
        until: i64,
        page: u32,
    ) -> Result<ReactionPage, EvolutionError> {
        let chat_jid = chat_jid.trim();
        if chat_jid.is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "reaction lookup without a chat".to_owned(),
            ));
        }
        if since <= 0 || until < since {
            return Err(EvolutionError::InvalidConfiguration(
                "reaction lookup without a valid millisecond window".to_owned(),
            ));
        }
        if page == 0 {
            return Err(EvolutionError::InvalidConfiguration(
                "reaction lookup page starts at 1".to_owned(),
            ));
        }
        let path = format!("/chat/findMessages/{}", self.0.config.instance);
        let raw = self
            .request(
                reqwest::Method::POST,
                &path,
                Some(json!({
                    "where": {
                        "messageType": "reactionMessage",
                        "key": {
                            "remoteJid": chat_jid,
                            "remoteJidAlt": chat_jid,
                        },
                        "messageTimestamp": {"gte": since, "lte": until},
                    },
                    "page": page,
                    "offset": REACTION_PAGE_SIZE,
                })),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::FindReactions,
            )
            .await?;
        let records = raw
            .get("messages")
            .and_then(|messages| messages.get("records"))
            .and_then(Value::as_array)
            .map(|records| {
                records
                    .iter()
                    .filter_map(crate::webhook::reaction_record)
                    .collect()
            })
            .unwrap_or_default();
        Ok(ReactionPage { raw, records })
    }

    pub async fn find_messages_window(
        &self,
        since_ms: i64,
        until_ms: i64,
        page: u32,
    ) -> Result<MessagePage, EvolutionError> {
        if since_ms <= 0 || until_ms < since_ms {
            return Err(EvolutionError::InvalidConfiguration(
                "message lookup without a valid millisecond window".to_owned(),
            ));
        }
        if page == 0 {
            return Err(EvolutionError::InvalidConfiguration(
                "message lookup page starts at 1".to_owned(),
            ));
        }
        let path = format!("/chat/findMessages/{}", self.0.config.instance);
        let raw = self
            .request(
                reqwest::Method::POST,
                &path,
                Some(json!({
                    "where": {
                        "messageTimestamp": {"gte": since_ms, "lte": until_ms},
                    },
                    "page": page,
                    "offset": MESSAGE_PAGE_SIZE,
                })),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::FindMessages,
            )
            .await?;
        let records = raw
            .get("messages")
            .and_then(|messages| messages.get("records"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let has_more = has_more_pages(&raw, page, records.len());
        Ok(MessagePage {
            raw,
            records,
            has_more,
        })
    }

    pub async fn find_contact_picture(&self, jid: &str) -> Result<Option<String>, EvolutionError> {
        if !valid_jid(jid) {
            return Err(EvolutionError::InvalidConfiguration(
                "picture lookup without a valid JID".to_owned(),
            ));
        }
        let path = format!("/chat/findContacts/{}", self.0.config.instance);
        let response = tokio::time::timeout(
            PICTURE_TIMEOUT,
            self.request(
                reqwest::Method::POST,
                &path,
                Some(json!({"where": {"remoteJid": jid}})),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::FindContactPicture,
            ),
        )
        .await
        .map_err(|_| EvolutionError::Network("the picture lookup timed out".to_owned()))?
        .map_err(picture_failure)?;
        Ok(contact_picture_url(&response, jid))
    }

    pub async fn profile_picture_url(&self, jid: &str) -> Result<Option<String>, EvolutionError> {
        if !valid_jid(jid) {
            return Err(EvolutionError::InvalidConfiguration(
                "picture lookup without a valid JID".to_owned(),
            ));
        }
        let path = format!("/chat/fetchProfilePictureUrl/{}", self.0.config.instance);
        let response = tokio::time::timeout(
            PICTURE_TIMEOUT,
            self.request(
                reqwest::Method::POST,
                &path,
                Some(json!({"number": jid})),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::ProfilePictureUrl,
            ),
        )
        .await
        .map_err(|_| EvolutionError::Network("the picture lookup timed out".to_owned()))?
        .map_err(picture_failure)?;
        Ok(profile_picture_url_in(&response))
    }

    pub async fn find_contacts(
        &self,
        line_phone: Option<&str>,
        observed_at: i64,
    ) -> Result<Vec<poph_types::ContactObservation>, EvolutionError> {
        self.find_contacts_with_cap(line_phone, observed_at, CONTACT_LIST_CAP)
            .await
    }

    pub async fn find_contacts_with_cap(
        &self,
        line_phone: Option<&str>,
        observed_at: i64,
        cap: u64,
    ) -> Result<Vec<poph_types::ContactObservation>, EvolutionError> {
        let path = format!("/chat/findContacts/{}", self.0.config.instance);
        let body = self
            .request_with_timeout(
                reqwest::Method::POST,
                &path,
                Some(json!({"where": {}})),
                RetryPolicy::Allowed,
                cap,
                Operation::FindContacts,
                Some(CONTACT_LIST_TIMEOUT),
            )
            .await?;
        Ok(crate::contacts::parse_contacts_snapshot(
            &body,
            line_phone,
            observed_at,
        ))
    }

    pub async fn check_whatsapp_number(
        &self,
        number: &str,
    ) -> Result<crate::contacts::NumberStatus, EvolutionError> {
        let digits: String = number.chars().filter(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "number check without digits".to_owned(),
            ));
        }
        let path = format!("/chat/checkNumberStatus/{}", self.0.config.instance);
        let body = self
            .request_with_timeout(
                reqwest::Method::POST,
                &path,
                Some(json!({"numbers": [digits]})),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::CheckWhatsAppNumber,
                Some(NUMBER_CHECK_TIMEOUT),
            )
            .await?;
        Ok(crate::contacts::parse_number_status(&body))
    }

    pub async fn fetch_contact_profile(
        &self,
        number: &str,
    ) -> Result<crate::contacts::ProfileData, EvolutionError> {
        let number = number.trim();
        if number.is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "profile fetch without a number".to_owned(),
            ));
        }
        let status_path = format!("/chat/fetchProfileStatus/{}", self.0.config.instance);
        let status = self
            .request_with_timeout(
                reqwest::Method::POST,
                &status_path,
                Some(json!({"number": number})),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::FetchProfileStatus,
                Some(PROFILE_TIMEOUT),
            )
            .await?;
        let business_path = format!("/chat/fetchBusinessProfile/{}", self.0.config.instance);
        let business = self
            .request_with_timeout(
                reqwest::Method::POST,
                &business_path,
                Some(json!({"number": number})),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::FetchBusinessProfile,
                Some(PROFILE_TIMEOUT),
            )
            .await
            .unwrap_or_else(|_| json!({}));
        Ok(crate::contacts::ProfileData { status, business })
    }

    pub async fn send_attachment(
        &self,
        number: &str,
        bytes: &[u8],
        mime: &str,
        name: &str,
        caption: Option<&str>,
    ) -> Result<Option<String>, EvolutionError> {
        self.send_attachment_with_cap(
            number,
            bytes,
            mime,
            name,
            caption,
            self.0.config.attachment_cap,
        )
        .await
    }

    pub async fn send_attachment_with_cap(
        &self,
        number: &str,
        bytes: &[u8],
        mime: &str,
        name: &str,
        caption: Option<&str>,
        cap: u64,
    ) -> Result<Option<String>, EvolutionError> {
        self.send_attachment_with_reply(number, bytes, mime, name, caption, cap, None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_attachment_with_reply(
        &self,
        number: &str,
        bytes: &[u8],
        mime: &str,
        name: &str,
        caption: Option<&str>,
        cap: u64,
        reply: Option<&OutboundReply>,
    ) -> Result<Option<String>, EvolutionError> {
        let number = number.trim();
        if number.is_empty() {
            return Err(EvolutionError::InvalidConfiguration(
                "send without a destination number".to_owned(),
            ));
        }
        let size = bytes.len() as u64;
        if size > cap {
            return Err(EvolutionError::AttachmentTooLarge { bytes: size, cap });
        }
        if size == 0 {
            return Err(EvolutionError::InvalidConfiguration(
                "empty file send".to_owned(),
            ));
        }
        let mime = normalized_mime(mime);
        let name = normalized_name(name, mime);
        let attachment_kind = if mime.to_ascii_lowercase().starts_with("image/") {
            "image"
        } else {
            "document"
        };
        let mut body = json!({
            "number": number,
            "mediatype": attachment_kind,
            "mimetype": mime,
            "fileName": name,
            "media": base64::engine::general_purpose::STANDARD.encode(bytes),
        });
        if let Some(caption) = caption.filter(|caption| !caption.trim().is_empty()) {
            body["caption"] = Value::String(truncate_caption(caption));
        }
        if let Some(reply) = reply {
            body["quoted"] = self.reply_quoted_json(reply, number).await?;
        }
        let path = format!("/message/sendMedia/{}", self.0.config.instance);
        let _permit =
            crate::transfer::TransferPermit::acquire(&self.0.config.url_base, Some(size)).await;
        let timeout = self.attachment_transfer_timeout(size);
        let response = self
            .request_with_timeout(
                reqwest::Method::POST,
                &path,
                Some(body),
                RetryPolicy::Never,
                DEFAULT_BODY_CAP,
                Operation::SendAttachment,
                Some(timeout),
            )
            .await?;
        Ok(sent_message_id(&response))
    }

    pub async fn send_presence(&self, number: &str, typing: bool) -> Result<(), EvolutionError> {
        let number = number.trim();
        if number.is_empty() {
            return Ok(());
        }
        let path = format!("/chat/sendPresence/{}", self.0.config.instance);
        let presence = if typing { "composing" } else { "paused" };
        self.request(
            reqwest::Method::POST,
            &path,
            Some(json!({"number": number, "presence": presence})),
            RetryPolicy::Never,
            DEFAULT_BODY_CAP,
            Operation::SendPresence,
        )
        .await
        .map(|_| ())
    }

    pub async fn download_attachment(
        &self,
        message_id: &str,
        data: &Value,
        cap: u64,
    ) -> Result<DownloadedAttachment, EvolutionError> {
        let downloaded = self
            .download_message_file(message_id, data, None, cap)
            .await
            .map_err(|error| match error {
                crate::error::TransferError::Evolution(error) => error,
                crate::error::TransferError::UnknownOutcome { .. } => {
                    EvolutionError::Network("timed out".to_owned())
                }
                crate::error::TransferError::Io { reason, .. } => {
                    EvolutionError::InvalidResponse(format!("temporary media file: {reason}"))
                }
            })?;
        let mime = downloaded.mime.clone();
        let name = downloaded.name.clone();
        let path = downloaded.into_path();
        let bytes = tokio::fs::read(&path).await.map_err(|error| {
            let _ = std::fs::remove_file(&path);
            EvolutionError::InvalidResponse(format!("could not read the downloaded media: {error}"))
        })?;
        let _ = std::fs::remove_file(&path);
        Ok(DownloadedAttachment { bytes, mime, name })
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
        retry: RetryPolicy,
        body_cap: u64,
        operation: Operation,
    ) -> Result<Value, EvolutionError> {
        self.request_with_timeout(method, path, body, retry, body_cap, operation, None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn request_with_timeout(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
        retry: RetryPolicy,
        body_cap: u64,
        operation: Operation,
        timeout_override: Option<Duration>,
    ) -> Result<Value, EvolutionError> {
        let url = format!("{}{}", self.0.config.url_base, path);
        let timeout = timeout_override.unwrap_or_else(|| match operation {
            Operation::DownloadAttachment => self.0.config.download_timeout,
            _ => self.0.config.timeout,
        });
        let deadline = (operation == Operation::DownloadAttachment)
            .then(|| tokio::time::Instant::now() + self.0.config.download_budget);
        let retries = match retry {
            RetryPolicy::Allowed => self.0.config.retries,
            RetryPolicy::Never => 0,
        };
        let mut last: Option<EvolutionError> = None;
        for attempt_number in 0..=retries {
            if attempt_number > 0 {
                let delay = retry_delay(self.0.config.retry_delay, attempt_number);
                if let Some(deadline) = deadline {
                    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining <= delay {
                        break;
                    }
                }
                tokio::time::sleep(delay).await;
            }
            let attempt_timeout = match deadline {
                Some(deadline) => {
                    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    timeout.min(remaining)
                }
                None => timeout,
            };
            match self
                .attempt(
                    &method,
                    &url,
                    body.clone(),
                    body_cap,
                    operation,
                    attempt_timeout,
                )
                .await
            {
                Ok(value) => return Ok(value),
                Err(error) => {
                    let repeat = error.is_transient();
                    last = Some(error);
                    if !repeat {
                        break;
                    }
                }
            }
        }
        Err(last.unwrap_or_else(|| EvolutionError::Network("the call was never made".to_owned())))
    }

    async fn attempt(
        &self,
        method: &reqwest::Method,
        url: &str,
        body: Option<Value>,
        body_cap: u64,
        operation: Operation,
        timeout: Duration,
    ) -> Result<Value, EvolutionError> {
        let metrics = self.0.config.metrics.clone();
        if let Some(m) = &metrics {
            m.evolution_calls.increment(1);
            operation.counter(&m.evolution_operations).increment(1);
        }
        let result = self
            .attempt_uncounted(method, url, body, body_cap, timeout)
            .await;
        if let (Err(_), Some(m)) = (&result, &metrics) {
            m.evolution_errors.increment(1);
        }
        result
    }

    async fn attempt_uncounted(
        &self,
        method: &reqwest::Method,
        url: &str,
        body: Option<Value>,
        body_cap: u64,
        timeout: Duration,
    ) -> Result<Value, EvolutionError> {
        let headers = self.base_headers(HeaderValue::from_static("application/json"))?;
        let mut builder = self
            .0
            .http
            .request(method.clone(), url)
            .headers(headers)
            .timeout(timeout);
        if let Some(body) = body {
            builder = builder.json(&body);
        }
        let response = match builder.send().await {
            Ok(response) => response,
            Err(error) => {
                let detail = if error.is_timeout() {
                    "timed out".to_owned()
                } else if error.is_connect() {
                    "could not connect".to_owned()
                } else {
                    error.without_url().to_string()
                };
                return Err(EvolutionError::Network(detail));
            }
        };

        let status = response.status();
        let mut response = response;
        let Some(raw) = read_body(&mut response, body_cap).await? else {
            return Err(if status.is_success() {
                EvolutionError::ResponseTooLarge { cap: body_cap }
            } else {
                EvolutionError::Response {
                    status: status.as_u16(),
                    message: "the error response exceeded the accepted size".to_owned(),
                }
            });
        };
        let text = String::from_utf8_lossy(&raw).into_owned();
        let body: Value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::Null)
        };

        if !status.is_success() {
            return Err(EvolutionError::Response {
                status: status.as_u16(),
                message: provider_message(&body, status.as_u16(), self.0.config.key.expose()),
            });
        }
        if body.is_null() {
            return Ok(json!({}));
        }
        Ok(body)
    }
}

fn has_more_pages(raw: &Value, page: u32, records: usize) -> bool {
    if records < MESSAGE_PAGE_SIZE as usize {
        return false;
    }
    match raw
        .get("messages")
        .and_then(|messages| messages.get("pages"))
        .and_then(Value::as_u64)
    {
        Some(pages) => u64::from(page) < pages,
        None => true,
    }
}

async fn read_body(
    response: &mut reqwest::Response,
    cap: u64,
) -> Result<Option<Vec<u8>>, EvolutionError> {
    if response.content_length().is_some_and(|size| size > cap) {
        return Ok(None);
    }
    let mut raw = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| EvolutionError::Network(error.without_url().to_string()))?
    {
        if raw.len() as u64 + chunk.len() as u64 > cap {
            return Ok(None);
        }
        raw.extend_from_slice(&chunk);
    }
    Ok(Some(raw))
}

fn message_field(value: &Value) -> Option<String> {
    for field in ["message", "error", "detail"] {
        if let Some(field_value) = value.get(field) {
            if let Some(text) = field_value.as_str()
                && !text.trim().is_empty()
            {
                return Some(text.to_owned());
            }
            if let Some(list) = field_value.as_array() {
                let joined: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
                if !joined.is_empty() {
                    return Some(joined.join("; "));
                }
            }
        }
    }
    None
}

fn status_phrase(status: u16) -> Option<&'static str> {
    Some(match status {
        400 => "bad request",
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not found",
        405 => "method not allowed",
        406 => "not acceptable",
        408 => "request timeout",
        409 => "conflict",
        410 => "gone",
        422 => "unprocessable entity",
        429 => "too many requests",
        500 => "internal server error",
        501 => "not implemented",
        502 => "bad gateway",
        503 => "service unavailable",
        504 => "gateway timeout",
        507 => "insufficient storage",
        _ => return None,
    })
}

fn is_reason_phrase(text: &str, statuses: &[u16]) -> bool {
    let lowered = text.trim().to_ascii_lowercase();
    if statuses
        .iter()
        .filter_map(|status| status_phrase(*status))
        .any(|phrase| phrase == lowered)
    {
        return true;
    }
    [
        "bad request",
        "unauthorized",
        "forbidden",
        "not found",
        "method not allowed",
        "not acceptable",
        "request timeout",
        "conflict",
        "gone",
        "unprocessable entity",
        "unprocessable content",
        "too many requests",
        "internal server error",
        "not implemented",
        "bad gateway",
        "service unavailable",
        "gateway timeout",
        "insufficient storage",
    ]
    .contains(&lowered.as_str())
}

pub(crate) fn provider_message(body: &Value, http_status: u16, key: &str) -> String {
    let top = message_field(body);
    let nested = body.get("response").and_then(message_field);
    let mut statuses = vec![http_status];
    if let Some(status) = body.get("status").and_then(Value::as_u64)
        && let Ok(status) = u16::try_from(status)
    {
        statuses.push(status);
    }
    if let Some(status) = body
        .get("response")
        .and_then(|response| response.get("status"))
        .and_then(Value::as_u64)
        && let Ok(status) = u16::try_from(status)
    {
        statuses.push(status);
    }
    let raw = match (top, nested) {
        (Some(top_text), Some(nested_text)) => {
            if is_reason_phrase(&top_text, &statuses) {
                nested_text
            } else {
                top_text
            }
        }
        (Some(top_text), None) => top_text,
        (None, Some(nested_text)) => nested_text,
        (None, None) => return "no detail".to_owned(),
    };
    let clean = if key.is_empty() {
        raw
    } else {
        raw.replace(key, "[key hidden]")
    };
    let masked: Vec<String> = clean
        .split_whitespace()
        .map(|word| {
            let digits = word.chars().filter(char::is_ascii_digit).count();
            if word.contains('@') || digits >= 7 {
                "[identifier hidden]".to_owned()
            } else {
                word.to_owned()
            }
        })
        .collect();
    let joined = masked.join(" ");
    if joined.chars().count() <= PROVIDER_MESSAGE_SIZE {
        joined
    } else {
        joined
            .chars()
            .take(PROVIDER_MESSAGE_SIZE - 1)
            .collect::<String>()
            + "…"
    }
}

fn valid_jid(jid: &str) -> bool {
    if jid.is_empty() || jid.len() > 128 || jid.trim() != jid {
        return false;
    }
    let Some((local, server)) = jid.split_once('@') else {
        return false;
    };
    let server_allowed = matches!(
        server,
        "s.whatsapp.net" | "lid" | "g.us" | "broadcast" | "newsletter" | "c.us"
    );
    if !server_allowed || local.is_empty() || server.contains('@') {
        return false;
    }
    let local_valid = local
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':'));
    local_valid && local.bytes().any(|byte| byte.is_ascii_digit())
}

fn contact_picture_url(body: &Value, jid: &str) -> Option<String> {
    let rows = match body.as_array() {
        Some(rows) => rows.as_slice(),
        None => body
            .get("records")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    };
    rows.iter()
        .find(|row| row.get("remoteJid").and_then(Value::as_str) == Some(jid))
        .and_then(|row| row.get("profilePicUrl"))
        .and_then(Value::as_str)
        .filter(|url| !url.trim().is_empty())
        .map(str::to_owned)
}

fn profile_picture_url_in(body: &Value) -> Option<String> {
    body.get("profilePictureUrl")
        .and_then(Value::as_str)
        .filter(|url| !url.trim().is_empty())
        .map(str::to_owned)
}

fn picture_failure(error: EvolutionError) -> EvolutionError {
    match error {
        EvolutionError::Response { status, .. } => EvolutionError::Response {
            status,
            message: "picture lookup failed".to_owned(),
        },
        EvolutionError::Network(reason) if reason.contains("timed out") => {
            EvolutionError::Network(reason)
        }
        EvolutionError::Network(_) => EvolutionError::Network("network failure".to_owned()),
        EvolutionError::InvalidResponse(_) => {
            EvolutionError::InvalidResponse("unexpected picture response".to_owned())
        }
        EvolutionError::InvalidConfiguration(_) => {
            EvolutionError::InvalidConfiguration("invalid picture lookup request".to_owned())
        }
        other => other,
    }
}

fn encode_query_value(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    encoded
}

fn owner_phone_in(body: &Value, instance: &str) -> Option<String> {
    let list = body.as_array();
    let single = list.is_none_or(|elements| elements.len() == 1);
    let elements: Vec<&Value> = match list {
        Some(list) => list.iter().collect(),
        None => vec![body],
    };
    for element in elements {
        let nested = element.get("instance");
        let name = nested
            .and_then(|value| value.get("instanceName"))
            .or_else(|| element.get("instanceName"))
            .or_else(|| element.get("name"))
            .and_then(Value::as_str);
        let owner = nested
            .and_then(|value| value.get("ownerJid"))
            .or_else(|| element.get("ownerJid"));
        let digits = owner.map(|value| {
            value
                .as_str()
                .map(|text| {
                    let local = text.split('@').next().unwrap_or_default();
                    let local = local.split(':').next().unwrap_or_default();
                    local
                        .chars()
                        .filter(char::is_ascii_digit)
                        .collect::<String>()
                })
                .or_else(|| value.as_u64().map(|number| number.to_string()))
                .unwrap_or_default()
        });
        match name {
            Some(found) if found == instance => {
                return digits.filter(|digits| !digits.is_empty());
            }
            Some(_) => continue,
            None if single => return digits.filter(|digits| !digits.is_empty()),
            None => continue,
        }
    }
    None
}

pub(crate) fn is_expired_attachment(status: u16, message: &str) -> bool {
    if status != 400 && status != 404 {
        return false;
    }
    let lowercase = message.to_ascii_lowercase();
    lowercase.contains("message not found")
        || lowercase.contains("media not found")
        || lowercase.contains("media not available")
        || lowercase.contains("expirad")
        || lowercase.contains("expired")
}

pub fn is_transient_download_error(error: &EvolutionError) -> bool {
    match error {
        EvolutionError::Response { status, message } if *status == 408 => true,
        EvolutionError::Response {
            status: 400,
            message,
        } => !is_expired_attachment(400, message) && is_media_download_failure(message),
        _ => error.is_transient(),
    }
}

fn is_media_download_failure(message: &str) -> bool {
    let lowercase = message.to_ascii_lowercase();
    const HINTS: [&str; 21] = [
        "download media failed",
        "download failed",
        "failed to download",
        "fetch failed",
        "failed to fetch",
        "unable to fetch",
        "etimedout",
        "econnreset",
        "econnrefused",
        "econnaborted",
        "enotfound",
        "eai_again",
        "epipe",
        "socket",
        "terminated",
        "timed out",
        "timeout",
        "connection reset",
        "connection closed",
        "network failure",
        "network error",
    ];
    HINTS.iter().any(|hint| lowercase.contains(hint))
}

pub(crate) fn retry_delay(base: Duration, attempt_number: u32) -> Duration {
    let exponent = attempt_number.saturating_sub(1).min(16);
    base.saturating_mul(1u32 << exponent)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pairing {
    pub qr_base64: Option<String>,
    pub qr_text: Option<String>,
    pub pairing_code: Option<String>,
    pub counter: Option<u64>,
}

fn extract_pairing(body: &Value) -> Pairing {
    let text = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let counter = body
        .get("count")
        .or_else(|| body.get("qrcode").and_then(|value| value.get("count")))
        .and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        });
    Pairing {
        qr_base64: text(body.get("qrcode").and_then(|value| value.get("base64")))
            .or_else(|| text(body.get("base64"))),
        qr_text: text(body.get("code"))
            .or_else(|| text(body.get("qrcode").and_then(|value| value.get("code")))),
        pairing_code: text(body.get("pairingCode")),
        counter,
    }
}

pub(crate) fn sent_message_id(body: &Value) -> Option<String> {
    [
        body.get("key").and_then(|key| key.get("id")),
        body.get("message")
            .and_then(|value| value.get("key"))
            .and_then(|key| key.get("id")),
        body.get("id"),
        body.get("data")
            .and_then(|value| value.get("key"))
            .and_then(|key| key.get("id")),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .map(str::to_owned)
    .find(|value| !value.trim().is_empty())
}

fn integer_value(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    value.as_i64().or_else(|| {
        value
            .as_str()
            .and_then(|text| text.trim().parse::<i64>().ok())
    })
}

pub(crate) fn normalized_mime(mime: &str) -> &str {
    let trimmed = mime.trim();
    if trimmed.is_empty() {
        "application/octet-stream"
    } else {
        trimmed
    }
}

pub(crate) fn normalized_name(name: &str, mime: &str) -> String {
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    match mime.to_ascii_lowercase().as_str() {
        "image/jpeg" => "image.jpg".to_owned(),
        "image/png" => "image.png".to_owned(),
        "image/webp" => "image.webp".to_owned(),
        "image/gif" => "image.gif".to_owned(),
        "application/pdf" => "file.pdf".to_owned(),
        _ => "file".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_download_retry_delays_double_the_base_delay() {
        let base = Duration::from_millis(500);
        assert_eq!(retry_delay(base, 1), Duration::from_millis(500));
        assert_eq!(retry_delay(base, 2), Duration::from_millis(1_000));
        assert_eq!(retry_delay(Duration::ZERO, 1), Duration::ZERO);
        assert_eq!(retry_delay(Duration::ZERO, 2), Duration::ZERO);
    }

    #[test]
    fn media_download_classifier_is_scoped_to_fetch_failures() {
        for message in [
            "TypeError: fetch failed",
            "Error: Connection terminated",
            "Error: socket hang up",
            "Error: connect ECONNREFUSED 127.0.0.1:443",
            "Error: connect ETIMEDOUT",
            "TimeoutError: request timed out",
            "Download Media failed, trying to retry in 5 seconds...",
        ] {
            let error = EvolutionError::Response {
                status: 400,
                message: message.to_owned(),
            };
            assert!(is_transient_download_error(&error), "{message}");
            assert!(
                !error.is_transient(),
                "other operations keep the old policy: {message}"
            );
        }
        for message in [
            "Message not found",
            "Media expired",
            "Media not available",
            "The message is not of the media type",
            "Invalid media key",
            "Invalid request",
            "Invalid media type for this message",
        ] {
            let error = EvolutionError::Response {
                status: 400,
                message: message.to_owned(),
            };
            assert!(!is_transient_download_error(&error), "{message}");
        }
        assert!(is_transient_download_error(&EvolutionError::Response {
            status: 408,
            message: "request timeout".to_owned(),
        }));
        assert!(!is_transient_download_error(&EvolutionError::Response {
            status: 404,
            message: "fetch failed".to_owned(),
        }));
        assert!(is_transient_download_error(&EvolutionError::Response {
            status: 503,
            message: "unavailable".to_owned(),
        }));
        assert!(is_transient_download_error(&EvolutionError::Network(
            "timed out".to_owned()
        )));
        assert!(!is_transient_download_error(
            &EvolutionError::InvalidResponse("unexpected".to_owned())
        ));
        assert!(!is_transient_download_error(
            &EvolutionError::AttachmentTooLarge { bytes: 5, cap: 4 }
        ));
    }
}
