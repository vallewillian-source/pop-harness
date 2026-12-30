use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use argon2::password_hash::PasswordHash;
use poph_agent::entry_output::Flow;
use poph_agent::turn::TurnEngine;
use poph_core::transcription::TranscriptionClient;
use poph_evolution::EvolutionClient;
use poph_files::FileConfig;
use poph_flows::{Compiled, Ir, Limits, LoadFailure, RevisionCache, RevisionKey, compile};
use poph_media::MediaStore;
use poph_store::Store;
use poph_types::config::{
    AuthMode, EvolutionInbound, EvolutionWebsocketConfig, ExternalAuthConfig,
};
use poph_types::metrics::MediaMetrics;
use poph_types::{BaseMetrics, ConversationId, HarnessConfig, MessageId, OrgId, Registry, Secret};
use tokio::sync::Semaphore;

use crate::auth_external::{ExternalAuthConfig as ExternalVerifierConfig, ExternalJwtVerifier};
use crate::cipher::CipherKey;
use crate::cluster::LiveCluster;
use crate::contact_sync::ContactSync;
use crate::evolution::{EvolutionChannel, EvolutionRuntime, WhatsAppResolver};
use crate::flow_metrics::FlowMetrics;
use crate::http_effects::HttpEffectRegistry;
use crate::instance_settings::InstanceSettings;
use crate::manifests::ManifestCatalog;

type ReactionLocks = Mutex<HashMap<(OrgId, MessageId), std::sync::Weak<tokio::sync::Mutex<()>>>>;

#[derive(Debug, Clone)]
pub struct GlobalToken {
    pub label: String,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthSettings {
    pub mode: AuthMode,
    pub external: Option<ExternalAuthConfig>,
}

impl AuthSettings {
    pub fn from_config(config: &HarnessConfig) -> Self {
        Self {
            mode: config.auth.mode,
            external: config
                .auth
                .mode
                .uses_external()
                .then(|| config.auth.external.clone()),
        }
    }

    pub fn accepts_tokens(&self) -> bool {
        self.mode.uses_tokens()
    }

    pub fn accepts_external(&self) -> bool {
        self.external.is_some()
    }
}

#[derive(Clone)]
pub struct ServerState {
    pub store: Arc<Store>,
    pub config: Arc<HarnessConfig>,
    pub registry: Arc<Registry>,
    pub metrics: BaseMetrics,
    pub global_tokens: Vec<GlobalToken>,
    pub auth: AuthSettings,
    pub external_verifier: Option<Arc<ExternalJwtVerifier>>,
    pub started_at: SystemTime,
    pub evolution_channels: Arc<Vec<EvolutionChannel>>,
    evolution_runtime: Option<Arc<EvolutionRuntime>>,
    evolution_clients: Arc<Mutex<HashMap<String, EvolutionClient>>>,
    pub turn: Option<Flow>,
    pub turn_interval: Duration,
    pub turn_inbound_quiet: Duration,
    pub manifests: Arc<ManifestCatalog>,
    pub encryption_key: Option<Arc<CipherKey>>,
    pub engine: Option<Arc<TurnEngine>>,
    pub(crate) site_workers: Arc<crate::site_chat::SiteWorkers>,
    pub(crate) adapter_workers: Arc<crate::adapter_chat::AdapterWorkers>,
    pub files: Arc<FileConfig>,
    pub active_test_turns: Arc<Mutex<HashMap<ConversationId, Instant>>>,
    pub reservation_ttl: Duration,
    pub matrix_as: Option<Arc<crate::api::matrix_as::AsReceiver>>,
    matrix_metrics: Arc<Mutex<Option<Arc<crate::matrix_metrics::MetricsMatrix>>>>,
    matrix_connection: Option<Arc<crate::matrix_beginning::ConnectionSignal>>,
    matrix_spaces: Option<Arc<crate::matrix_beginning::ModuleSpaces>>,
    pub flow_cache: Arc<RevisionCache>,
    pub http_effects: Arc<HttpEffectRegistry>,
    pub push: Option<Arc<crate::push_service::PushService>>,
    pub media_signing_key: Option<Arc<Secret>>,
    media: MediaStore,
    flow_metrics: Option<Arc<FlowMetrics>>,
    simulation_admission: Arc<Semaphore>,
    cluster: Arc<RwLock<LiveCluster>>,
    seen_nonces: Arc<Mutex<HashMap<String, Instant>>>,
    reaction_locks: Arc<ReactionLocks>,
    pub avatar_sync: Arc<crate::avatar_sync::AvatarSync>,
    pub contact_profile: Arc<crate::contact_profile::ContactProfile>,
    pub contact_sync: ContactSync,
    instance_settings: Option<InstanceSettings>,
    output_stop: tokio::sync::watch::Sender<bool>,
    shutdown: tokio::sync::watch::Sender<bool>,
    turn_drain_timeout_override: Option<Duration>,
    avatar_cdn_base: Option<Arc<str>>,
    pub(crate) instance_name_lock: Arc<tokio::sync::Mutex<()>>,
    pub(crate) whatsapp_mutation_lock: Arc<tokio::sync::Mutex<()>>,
    pub(crate) mcp_cache: Arc<crate::mcp::settings::SettingsCache>,
    evolution_socket: Arc<crate::evolution_socket::SupervisorHandle>,
    inbound_reconciled: Arc<AtomicBool>,
    media_download_wake: Arc<tokio::sync::Notify>,
    media_process_wake: Arc<tokio::sync::Notify>,
    disk_space_override: Arc<Mutex<Option<u64>>>,
    transcription: Option<Arc<TranscriptionClient>>,
    update_check: Arc<crate::update_check::UpdateCheck>,
}

pub const RESERVATION_TTL: Duration = Duration::from_secs(30 * 60);

pub const SIMULATION_CONCURRENCY: usize = 2;

pub const MEDIA_SIGNING_KEY_VAR: &str = "POPH_MEDIA_SIGNING_KEY";

static WARN_MEDIA_SIGNING: std::sync::Once = std::sync::Once::new();

fn media_signing_key() -> Option<Arc<Secret>> {
    let value = std::env::var(MEDIA_SIGNING_KEY_VAR).ok()?;
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    Some(Arc::new(Secret::new(value.to_owned())))
}

fn build_external_verifier(
    config: Option<&ExternalAuthConfig>,
) -> Result<Option<Arc<ExternalJwtVerifier>>, String> {
    let Some(config) = config else {
        return Ok(None);
    };
    let verifier = ExternalVerifierConfig::new(&config.issuer, &config.audience)
        .with_clock_skew_seconds(config.clock_skew_seconds);
    if let Some(url) = config.jwks_url.as_deref() {
        return Ok(Some(Arc::new(ExternalJwtVerifier::from_url(verifier, url))));
    }
    if let Some(path) = config.jwks_file.as_deref() {
        return Ok(Some(Arc::new(ExternalJwtVerifier::from_file(
            verifier, path,
        ))));
    }
    Err("[auth.external] requires jwks_url or jwks_file".to_owned())
}

fn build_transcription<F>(config: &HarnessConfig, lookup: &F) -> Option<Arc<TranscriptionClient>>
where
    F: Fn(&str) -> Option<String>,
{
    let section = config.transcription.as_ref()?;
    let Some(key) = lookup(&section.key_env)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
    else {
        tracing::warn!(
            target: "poph_server::state",
            key_env = %section.key_env,
            "transcription is configured but its provider key is not set; received audio is not transcribed"
        );
        return None;
    };
    match TranscriptionClient::from_config(section, Secret::new(key)) {
        Ok(client) => Some(Arc::new(client)),
        Err(error) => {
            tracing::warn!(
                target: "poph_server::state",
                reason = %error,
                "transcription is configured but its client could not be built; received audio is not transcribed"
            );
            None
        }
    }
}

fn build_media<F>(
    config: &HarnessConfig,
    metrics: &MediaMetrics,
    lookup: &F,
) -> Result<MediaStore, String>
where
    F: Fn(&str) -> Option<String>,
{
    MediaStore::from_config(&config.media, config.blobs(), lookup, Some(metrics.clone()))
        .map_err(|error| format!("media: {error}"))
}

fn spawn_media_check(media: MediaStore) {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn(media_check_task(media));
        }
        Err(_) => {
            let _ = std::thread::Builder::new()
                .name("poph-media-check".to_owned())
                .spawn(move || {
                    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        tracing::error!(
                            target: "poph::server::media",
                            "could not start the media store bucket check"
                        );
                        return;
                    };
                    runtime.block_on(media_check_task(media));
                });
        }
    }
}

async fn media_check_task(media: MediaStore) {
    if let Err(error) = media.refresh_availability().await {
        tracing::error!(
            target: "poph::server::media",
            %error,
            "media store bucket check failed: uploads are unavailable until the store recovers"
        );
    }
}

impl ServerState {
    pub fn new(store: Arc<Store>, config: HarnessConfig) -> Result<Self, String> {
        Self::with_environment(store, config, |name| std::env::var(name).ok())
    }

    fn with_environment<F>(
        store: Arc<Store>,
        config: HarnessConfig,
        lookup: F,
    ) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut global_tokens = Vec::with_capacity(config.admin.global_tokens.len());
        for token in &config.admin.global_tokens {
            PasswordHash::new(&token.hash).map_err(|error| {
                format!(
                    "global token `{}`: invalid argon2 hash ({}); generate another with `poph token global`",
                    token.label, error
                )
            })?;
            global_tokens.push(GlobalToken {
                label: token.label.clone(),
                hash: token.hash.clone(),
            });
        }
        if global_tokens.is_empty() {
            tracing::warn!(
                "no global token configured ([admin].global_tokens): only org tokens authenticate in the API"
            );
        }
        let auth = AuthSettings::from_config(&config);
        let external_verifier = build_external_verifier(auth.external.as_ref())?;
        if auth.accepts_tokens() && auth.accepts_external() && !global_tokens.is_empty() {
            tracing::warn!(
                "[auth].mode = \"token+external\" keeps global tokens alongside external \
                 identities; this mode is for migration only"
            );
        }
        let manifests = Arc::new(ManifestCatalog::new(&config.plugins));
        let files = Arc::new(FileConfig::default(config.blobs()));
        let transcription = build_transcription(&config, &lookup);
        let registry = Arc::new(Registry::new());
        let metrics = BaseMetrics::register(&registry)
            .map_err(|error| format!("could not record the metrics: {error}"))?;
        for warning in config.avatars.startup_warnings() {
            tracing::warn!(target: "poph_server::state", "{warning}");
        }
        let avatar_sync = Arc::new(crate::avatar_sync::AvatarSync::new(
            Arc::clone(&store),
            metrics.avatars.clone(),
            config.avatars.enabled,
        ));
        let contact_profile = Arc::new(crate::contact_profile::ContactProfile::new());
        let flow_cache = Arc::new(RevisionCache::new(
            usize::try_from(config.flows.revision_cache_mb).unwrap_or(usize::MAX),
        ));
        let flow_metrics = if config.flows.enabled {
            let metrics = FlowMetrics::register(&registry)
                .map_err(|error| format!("could not record the flow metrics: {error}"))?;
            store.publish_execution_metrics(metrics.execution_metrics());
            Some(Arc::new(metrics))
        } else {
            None
        };
        let http_effects = Arc::new(HttpEffectRegistry::from_environment(&config.http_effects)?);
        let push = match crate::push_service::PushSettings::from_environment() {
            Ok(None) => None,
            Ok(Some(settings)) => match crate::push_service::PushService::new(settings) {
                Ok(service) => Some(Arc::new(service)),
                Err(error) => {
                    tracing::warn!(%error, "Web Push is configured but did not start");
                    None
                }
            },
            Err(error) => {
                tracing::warn!(%error, "Web Push is configured but did not start");
                None
            }
        };
        for warning in config.media.startup_warnings() {
            tracing::warn!(target: "poph::server::media", "{warning}");
        }
        let media = build_media(&config, &metrics.media, &lookup)?;
        let media_check = media.clone();
        let media_signing_key = media_signing_key();
        if media_signing_key.is_none() {
            WARN_MEDIA_SIGNING.call_once(|| {
                tracing::warn!(
                    "`{MEDIA_SIGNING_KEY_VAR}` is not set: signed conversation attachment URLs are disabled"
                );
            });
        }
        let contact_sync = ContactSync::new();
        let update_check = Arc::new(crate::update_check::UpdateCheck::from_config(&config));
        let state = Self {
            store,
            config: Arc::new(config),
            registry,
            metrics,
            global_tokens,
            auth,
            external_verifier,
            started_at: SystemTime::now(),
            evolution_channels: Arc::new(Vec::new()),
            evolution_runtime: None,
            evolution_clients: Arc::new(Mutex::new(HashMap::new())),
            turn: None,
            turn_interval: Duration::from_millis(1000),
            turn_inbound_quiet: Duration::ZERO,
            manifests,
            encryption_key: CipherKey::from_environment().map(Arc::new),
            engine: None,
            site_workers: Arc::default(),
            adapter_workers: Arc::default(),
            files,
            active_test_turns: Arc::new(Mutex::new(HashMap::new())),
            reservation_ttl: RESERVATION_TTL,
            matrix_as: None,
            matrix_metrics: Arc::new(Mutex::new(None)),
            matrix_connection: None,
            matrix_spaces: None,
            cluster: Arc::new(RwLock::new(LiveCluster::single_instance(PathBuf::from(
                "cluster.toml",
            )))),
            seen_nonces: Arc::new(Mutex::new(HashMap::new())),
            instance_name_lock: Arc::new(tokio::sync::Mutex::new(())),
            whatsapp_mutation_lock: Arc::new(tokio::sync::Mutex::new(())),
            flow_cache,
            http_effects,
            push,
            media,
            media_signing_key,
            flow_metrics,
            simulation_admission: Arc::new(Semaphore::new(SIMULATION_CONCURRENCY)),
            reaction_locks: Arc::new(Mutex::new(HashMap::new())),
            avatar_sync,
            contact_profile,
            contact_sync,
            instance_settings: None,
            output_stop: {
                let (sender, _) = tokio::sync::watch::channel(false);
                sender
            },
            shutdown: {
                let (sender, _) = tokio::sync::watch::channel(false);
                sender
            },
            turn_drain_timeout_override: None,
            avatar_cdn_base: None,
            mcp_cache: Arc::new(crate::mcp::settings::SettingsCache::new()),
            evolution_socket: Arc::default(),
            inbound_reconciled: Arc::new(AtomicBool::new(false)),
            media_download_wake: Arc::new(tokio::sync::Notify::new()),
            media_process_wake: Arc::new(tokio::sync::Notify::new()),
            disk_space_override: Arc::new(Mutex::new(None)),
            transcription,
            update_check,
        };
        if media_check.is_s3() {
            spawn_media_check(media_check);
        }
        Ok(state)
    }

    pub fn media(&self) -> MediaStore {
        self.media.clone()
    }

    pub fn with_media(mut self, media: MediaStore) -> Self {
        self.media = media;
        self
    }

    pub(crate) fn mcp_settings_cache(&self) -> &Arc<crate::mcp::settings::SettingsCache> {
        &self.mcp_cache
    }

    pub fn invalidate_mcp_settings(&self, org: OrgId) {
        self.mcp_cache.invalidate(org);
    }

    pub fn media_limit(&self) -> u64 {
        self.config.media.max_file_bytes
    }

    pub fn wake_media_download(&self) {
        self.media_download_wake.notify_one();
    }

    pub(crate) fn media_download_wake(&self) -> Arc<tokio::sync::Notify> {
        Arc::clone(&self.media_download_wake)
    }

    pub fn wake_media_process(&self) {
        self.media_process_wake.notify_one();
    }

    pub(crate) fn media_process_wake(&self) -> Arc<tokio::sync::Notify> {
        Arc::clone(&self.media_process_wake)
    }

    pub fn transcription_client(&self) -> Option<Arc<TranscriptionClient>> {
        self.transcription.clone()
    }

    pub fn with_transcription_client(mut self, client: Option<Arc<TranscriptionClient>>) -> Self {
        self.transcription = client;
        self
    }

    pub fn update_check(&self) -> &Arc<crate::update_check::UpdateCheck> {
        &self.update_check
    }

    #[doc(hidden)]
    pub fn with_update_check(mut self, update_check: crate::update_check::UpdateCheck) -> Self {
        self.update_check = Arc::new(update_check);
        self
    }

    pub fn with_available_disk_bytes(mut self, bytes: u64) -> Self {
        self.disk_space_override = Arc::new(Mutex::new(Some(bytes)));
        self
    }

    pub fn set_available_disk_bytes(&self, bytes: u64) {
        *self
            .disk_space_override
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(bytes);
    }

    pub fn available_disk_bytes(&self) -> Option<u64> {
        if let Some(bytes) = *self
            .disk_space_override
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
        {
            return Some(bytes);
        }
        crate::media_download::available_disk_bytes(&self.files.blob_folder)
    }

    pub fn avatar_sync(&self) -> &Arc<crate::avatar_sync::AvatarSync> {
        &self.avatar_sync
    }

    pub fn contact_sync(&self) -> &ContactSync {
        &self.contact_sync
    }

    pub fn with_instance_settings(mut self, settings: InstanceSettings) -> Self {
        self.instance_settings = Some(settings);
        self
    }

    pub fn instance_settings(&self) -> Option<&InstanceSettings> {
        self.instance_settings.as_ref()
    }

    pub fn stop_output(&self) {
        let _ = self.output_stop.send_replace(true);
    }

    pub(crate) fn output_stop(&self) -> tokio::sync::watch::Receiver<bool> {
        self.output_stop.subscribe()
    }

    pub fn begin_shutdown(&self) {
        let _ = self.shutdown.send_replace(true);
    }

    pub fn shutdown_signal(&self) -> tokio::sync::watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub fn with_turn_drain_timeout(mut self, timeout: Duration) -> Self {
        self.turn_drain_timeout_override = Some(timeout);
        self
    }

    pub(crate) fn turn_drain_timeout(&self) -> Duration {
        self.turn_drain_timeout_override.unwrap_or_else(|| {
            Duration::from_secs(u64::from(self.config.llm.timeout_seconds).max(150) + 30)
        })
    }

    pub fn wake_contact_sync(&self) {
        self.contact_sync.wake();
    }

    #[doc(hidden)]
    pub fn avatar_cdn_base(&self) -> Option<&str> {
        self.avatar_cdn_base.as_deref()
    }

    #[doc(hidden)]
    pub fn with_avatar_cdn_base(mut self, base: impl Into<String>) -> Self {
        self.avatar_cdn_base = Some(Arc::from(base.into()));
        self
    }

    pub fn flow_metrics(&self) -> Option<Arc<FlowMetrics>> {
        self.flow_metrics.clone()
    }

    pub fn simulation_admission(&self) -> Arc<Semaphore> {
        Arc::clone(&self.simulation_admission)
    }

    pub fn compile_flow(&self, source: &str) -> Compiled {
        compile(source, &Limits::from_config(&self.config.flows))
    }

    pub fn load_flow_revision(
        &self,
        key: &RevisionKey,
        stored_ir: &Ir,
        source: &str,
    ) -> Result<Arc<Ir>, LoadFailure> {
        self.flow_cache.load(
            key,
            stored_ir,
            source,
            &Limits::from_config(&self.config.flows),
        )
    }

    pub fn reaction_lock(&self, org: OrgId, message: MessageId) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .reaction_locks
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        locks.retain(|_, held| held.upgrade().is_some());
        if let Some(held) = locks.get(&(org, message)).and_then(|held| held.upgrade()) {
            return held;
        }
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        locks.insert((org, message), Arc::downgrade(&lock));
        lock
    }

    pub fn forget_reaction_lock(&self, org: OrgId, message: MessageId) {
        let mut locks = self
            .reaction_locks
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if locks
            .get(&(org, message))
            .is_some_and(|held| held.upgrade().is_none())
        {
            locks.remove(&(org, message));
        }
    }

    pub fn register_nonce(&self, nonce: &str) -> bool {
        let mut seen = self
            .seen_nonces
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let window = crate::forwarding::REPLAY_WINDOW;
        seen.retain(|_, when| when.elapsed() < window);
        if seen.len() >= crate::forwarding::MAX_NONCES {
            tracing::warn!(
                stored_nonces = seen.len(),
                "forwarding nonce memory full: cleared to keep accepting requests"
            );
            seen.clear();
        }
        if seen.contains_key(nonce) {
            return false;
        }
        seen.insert(nonce.to_owned(), Instant::now());
        true
    }

    pub fn with_engine(mut self, engine: Arc<TurnEngine>) -> Self {
        self.engine = Some(engine);
        self
    }

    pub fn with_files(mut self, files: FileConfig) -> Self {
        self.files = Arc::new(files);
        self
    }

    pub fn reserve_test_turn(&self, conversation_id: ConversationId) -> bool {
        let mut reservations = self
            .active_test_turns
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(started_at) = reservations.get(&conversation_id) {
            if started_at.elapsed() < self.reservation_ttl {
                return false;
            }
            tracing::warn!(
                conversation_id = %conversation_id,
                ttl_ms = u64::try_from(self.reservation_ttl.as_millis()).unwrap_or(u64::MAX),
                "test turn reservation expired: the conversation accepts a message again"
            );
        }
        reservations.insert(conversation_id, Instant::now());
        true
    }

    pub fn release_test_turn(&self, conversation_id: ConversationId) {
        self.active_test_turns
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&conversation_id);
    }

    pub fn with_reservation_ttl(mut self, ttl: Duration) -> Self {
        self.reservation_ttl = ttl;
        self
    }

    pub fn with_cluster(mut self, cluster: LiveCluster) -> Self {
        self.cluster = Arc::new(RwLock::new(cluster));
        self
    }

    pub fn with_media_signing_key(mut self, key: Secret) -> Self {
        self.media_signing_key = Some(Arc::new(key));
        self
    }

    pub fn cluster(&self) -> LiveCluster {
        self.cluster
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    pub fn replace_cluster(&self, new: LiveCluster) {
        *self
            .cluster
            .write()
            .unwrap_or_else(|poison| poison.into_inner()) = new;
        self.evolution_socket.wake();
    }

    pub fn with_evolution_channels(mut self, channels: Vec<EvolutionChannel>) -> Self {
        let metrics = self.metrics.clone();
        let channels = channels
            .into_iter()
            .map(|mut channel| {
                if let Some(client) = channel.client.take() {
                    channel.client = Some(client.with_metrics(metrics.clone()));
                }
                channel
            })
            .collect();
        self.evolution_channels = Arc::new(channels);
        self
    }

    pub fn with_evolution_runtime(mut self, runtime: EvolutionRuntime) -> Self {
        self.evolution_runtime = Some(Arc::new(runtime.with_metrics(self.metrics.clone())));
        self
    }

    pub fn evolution_runtime(&self) -> Option<&EvolutionRuntime> {
        self.evolution_runtime.as_deref()
    }

    pub fn evolution_client(&self, instance: &str) -> Option<EvolutionClient> {
        let instance = instance.trim();
        if instance.is_empty() {
            return None;
        }
        if let Some(client) = self
            .evolution_clients
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(instance)
            .cloned()
        {
            return Some(client);
        }
        let client = self.evolution_runtime.as_deref()?.client(instance).ok()?;
        self.evolution_clients
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(instance.to_owned(), client.clone());
        Some(client)
    }

    pub fn with_matrix_as(mut self, receiver: Arc<crate::api::matrix_as::AsReceiver>) -> Self {
        self.matrix_as = Some(receiver);
        self
    }

    pub(crate) fn matrix_blob_folder(&self) -> &std::path::Path {
        &self.files.blob_folder
    }

    pub fn set_matrix_as(&mut self, receiver: Arc<crate::api::matrix_as::AsReceiver>) {
        self.matrix_as = Some(receiver);
    }

    pub fn set_matrix_connection_signal(
        &mut self,
        signal: Arc<crate::matrix_beginning::ConnectionSignal>,
    ) {
        self.matrix_connection = Some(signal);
    }

    pub fn set_matrix_spaces(&mut self, spaces: Arc<crate::matrix_beginning::ModuleSpaces>) {
        self.matrix_spaces = Some(spaces);
    }

    pub fn matrix_spaces(&self) -> Option<Arc<crate::matrix_beginning::ModuleSpaces>> {
        self.matrix_spaces.as_ref().map(Arc::clone)
    }

    pub fn matrix_connected(&self) -> Option<bool> {
        self.matrix_connection
            .as_ref()
            .map(|signal| signal.connected())
    }

    pub fn matrix_metrics(
        &self,
    ) -> poph_types::DomainResult<Option<Arc<crate::matrix_metrics::MetricsMatrix>>> {
        if !self.matrix_module_enabled() {
            return Ok(None);
        }
        let mut guard = self
            .matrix_metrics
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(existing) = guard.as_ref() {
            return Ok(Some(Arc::clone(existing)));
        }
        let metrics = Arc::new(crate::matrix_metrics::MetricsMatrix::register(
            &self.registry,
        )?);
        *guard = Some(Arc::clone(&metrics));
        Ok(Some(metrics))
    }

    fn matrix_module_enabled(&self) -> bool {
        self.config
            .matrix
            .as_ref()
            .is_some_and(|matrix| matrix.enabled)
    }

    pub fn with_encryption_key(mut self, key: Option<CipherKey>) -> Self {
        self.encryption_key = key.map(Arc::new);
        self
    }

    pub fn with_turn(mut self, flow: Flow, interval: Duration) -> Self {
        self.turn = Some(flow);
        self.turn_interval = interval;
        self
    }

    pub fn with_inbound_quiet(mut self, quiet: Duration) -> Self {
        self.turn_inbound_quiet = quiet;
        self
    }

    pub fn evolution_channel(&self, org: &str, instance: &str) -> Option<&EvolutionChannel> {
        let org: OrgId = org.parse().ok()?;
        self.evolution_channels
            .iter()
            .find(|channel| channel.org == org && channel.instance == instance)
    }

    pub fn whatsapp_resolver(&self) -> WhatsAppResolver {
        WhatsAppResolver::new(
            Arc::clone(&self.store),
            (*self.evolution_channels).clone(),
            self.evolution_runtime.clone(),
            self.encryption_key.clone(),
            self.config
                .evolution
                .as_ref()
                .and_then(|evolution| evolution.webhook_base_url.clone()),
        )
    }

    pub fn evolution_channel_for_integration(
        &self,
        org: OrgId,
        integration: poph_types::IntegrationId,
    ) -> Option<&EvolutionChannel> {
        self.evolution_channels
            .iter()
            .find(|channel| channel.org == org && channel.integration == integration)
    }

    pub fn evolution_inbound(&self) -> EvolutionInbound {
        self.config
            .evolution
            .as_ref()
            .map(|evolution| evolution.inbound)
            .unwrap_or(EvolutionInbound::Webhook)
    }

    pub fn evolution_websocket(&self) -> EvolutionWebsocketConfig {
        self.config
            .evolution
            .as_ref()
            .and_then(|evolution| evolution.websocket.clone())
            .unwrap_or_default()
    }

    pub fn wake_evolution_socket(&self) {
        self.evolution_socket.wake();
    }

    pub async fn refresh_evolution_socket(&self) {
        if let Some(ticket) = self.evolution_socket.request_refresh() {
            self.evolution_socket.wait_refreshed(ticket).await;
        }
    }

    pub fn evolution_socket_active(&self) -> bool {
        self.evolution_socket.is_active()
    }

    pub(crate) fn evolution_socket_handle(&self) -> Arc<crate::evolution_socket::SupervisorHandle> {
        Arc::clone(&self.evolution_socket)
    }

    pub fn last_websocket_event_at(&self, instance: &str) -> Option<i64> {
        self.evolution_socket.last_event_at(instance)
    }

    pub fn inbound_reconciled(&self) -> bool {
        self.inbound_reconciled.load(Ordering::SeqCst)
    }

    pub(crate) fn mark_inbound_reconciled(&self) {
        self.inbound_reconciled.store(true, Ordering::SeqCst);
    }
}

impl std::fmt::Debug for ServerState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("tokens_globais", &self.global_tokens.len())
            .field("inicio", &self.started_at)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_settings_expose_external_only_when_enabled() {
        let mut config = HarnessConfig::default();
        let settings = AuthSettings::from_config(&config);
        assert_eq!(settings.mode, AuthMode::Token);
        assert!(settings.accepts_tokens());
        assert!(!settings.accepts_external());
        assert!(settings.external.is_none());

        config.auth.mode = AuthMode::TokenAndExternal;
        let settings = AuthSettings::from_config(&config);
        assert!(settings.accepts_tokens());
        assert!(settings.accepts_external());
        assert!(settings.external.is_some());

        config.auth.mode = AuthMode::External;
        let settings = AuthSettings::from_config(&config);
        assert!(!settings.accepts_tokens());
        assert!(settings.accepts_external());
    }

    #[test]
    fn reaction_lock_entries_do_not_linger_after_the_holder_drops() {
        let dir = std::env::temp_dir().join(format!(
            "poph-state-lock-test-{}-{}",
            std::process::id(),
            MessageId::generate()
        ));
        std::fs::create_dir_all(dir.join("data")).expect("data folder");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("data");
        config.validate().expect("valid configuration");
        let store = Arc::new(poph_store::Store::open(&config).expect("opens the database"));
        let state = ServerState::new(store, config).expect("server state");
        let org = OrgId::generate();
        let message = MessageId::generate();
        let other = MessageId::generate();
        let lock = state.reaction_lock(org, message);
        assert!(
            state
                .reaction_locks
                .lock()
                .unwrap()
                .contains_key(&(org, message))
        );
        drop(lock);
        let _held = state.reaction_lock(org, other);
        let locks = state.reaction_locks.lock().unwrap();
        assert!(
            !locks.contains_key(&(org, message)),
            "the dead entry is purged on the next acquire"
        );
        assert!(locks.contains_key(&(org, other)));
        drop(locks);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn media_config(endpoint: &str) -> HarnessConfig {
        let mut config = HarnessConfig::default();
        config.media.backend = poph_types::config::MediaBackend::S3;
        config.media.s3 = Some(poph_types::config::MediaS3Config {
            endpoint: endpoint.to_owned(),
            ..poph_types::config::MediaS3Config::default()
        });
        config
    }

    fn media_metrics() -> (Registry, BaseMetrics) {
        let registry = Registry::new();
        let metrics = BaseMetrics::register(&registry).expect("metrics");
        (registry, metrics)
    }

    #[test]
    fn media_defaults_to_disk_and_exposes_the_limit() {
        let dir = std::env::temp_dir().join(format!(
            "poph-state-media-test-{}-{}",
            std::process::id(),
            MessageId::generate()
        ));
        std::fs::create_dir_all(dir.join("data")).expect("data folder");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("data");
        config.validate().expect("valid configuration");
        let store = Arc::new(poph_store::Store::open(&config).expect("opens the database"));
        let state = ServerState::new(store, config).expect("server state");
        assert!(state.media().is_disk());
        assert!(state.media().available());
        assert_eq!(state.media_limit(), 104_857_600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn media_s3_missing_environment_variable_aborts_naming_it() {
        let config = media_config("http://127.0.0.1:9000");
        config.validate().expect("valid configuration");
        let (_registry, metrics) = media_metrics();
        let error = build_media(&config, &metrics.media, &|_| None).expect_err("missing variable");
        assert!(
            error.contains("POPH_MEDIA_S3_ACCESS_KEY"),
            "error names the variable: {error}"
        );
        let error = build_media(&config, &metrics.media, &|name| {
            (name == "POPH_MEDIA_S3_ACCESS_KEY").then(|| "switch-access".to_owned())
        })
        .expect_err("missing secret variable");
        assert!(
            error.contains("POPH_MEDIA_S3_SECRET_KEY"),
            "error names the variable: {error}"
        );
        let secret = "switch-secret-value-42";
        let media = build_media(&config, &metrics.media, &|name| {
            Some(
                if name == "POPH_MEDIA_S3_SECRET_KEY" {
                    secret
                } else {
                    "switch-access"
                }
                .to_owned(),
            )
        })
        .expect("s3 store");
        assert!(media.is_s3());
        assert!(!media.available());
        let text = format!("{media:?}");
        assert!(!text.contains(secret), "{text}");
        assert!(!text.contains("switch-access"), "{text}");
    }

    #[tokio::test]
    async fn media_s3_unreachable_bucket_check_keeps_the_server_starting() {
        let dir = std::env::temp_dir().join(format!(
            "poph-state-media-s3-test-{}-{}",
            std::process::id(),
            MessageId::generate()
        ));
        std::fs::create_dir_all(dir.join("data")).expect("data folder");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        drop(listener);
        let mut config = media_config(&format!("http://127.0.0.1:{port}"));
        config.data.directory = dir.join("data");
        config.validate().expect("valid configuration");
        let store = Arc::new(poph_store::Store::open(&config).expect("opens the database"));
        let state = ServerState::with_environment(Arc::clone(&store), config, |_| {
            Some("test-value".to_owned())
        })
        .expect("server state still starts");
        assert!(state.media().is_s3());
        assert!(!state.media().available());
        let result = state.media().refresh_availability().await;
        assert!(
            matches!(result, Err(poph_media::MediaError::Unavailable { .. })),
            "{result:?}"
        );
        assert!(!state.media().available());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[derive(Clone, Default)]
    struct CaptureBuffer(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for CaptureBuffer {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureBuffer {
        type Writer = CaptureBuffer;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    impl CaptureBuffer {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap_or_else(|poison| poison.into_inner()))
                .into_owned()
        }
    }

    #[test]
    fn media_plain_http_non_loopback_logs_a_warning_at_startup() {
        let dir = std::env::temp_dir().join(format!(
            "poph-state-media-warning-test-{}-{}",
            std::process::id(),
            MessageId::generate()
        ));
        std::fs::create_dir_all(dir.join("data")).expect("data folder");
        let mut config = media_config("http://192.0.2.5:9000");
        config.data.directory = dir.join("data");
        config.validate().expect("valid configuration");
        let store = Arc::new(poph_store::Store::open(&config).expect("opens the database"));
        let buffer = CaptureBuffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buffer.clone())
            .with_ansi(false)
            .finish();
        let result = tracing::subscriber::with_default(subscriber, || {
            ServerState::with_environment(Arc::clone(&store), config, |_| None)
        });
        assert!(result.is_err(), "missing environment must abort startup");
        let log = buffer.text();
        assert!(
            log.contains("media.s3.endpoint uses plain HTTP to `192.0.2.5`"),
            "{log}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
