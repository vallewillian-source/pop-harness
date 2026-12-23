pub mod agent_avatar;
pub mod config;
pub mod error;
pub mod flows;
pub mod ids;
pub mod instructions;
pub mod integration;
pub mod metrics;
pub mod prompt_locale;
pub mod secret;
pub mod unsupported_content;
pub mod whatsapp_text;

pub use agent_avatar::{AgentAvatarColor, MAX_AGENT_AVATAR_BYTES, MAX_AGENT_AVATAR_DIMENSION};
pub use config::{
    ACCEPTED_LLM_PROVIDERS, AUTO_CLOSE_EXCLUDED_CHANNELS, AVATAR_ABSENT_DAYS_CAP,
    AVATAR_MAX_AGE_DAYS_CAP, AutoCloseConfig, AvatarsConfig, ClusterConfig, ClusterInstance,
    DataConfig, EvolutionConfig, FlowsConfig, Format, HandoffConfig, HarnessConfig, JevConfig,
    JevGates, LimitsConfig, LlmConfig, LogConfig, MatrixConfig, McpConfig, ProviderConfig,
    RetentionConfig, ServerConfig, TranscriptionConfig, VisionMode, llm_provider_accepted,
};
pub use error::{DomainError, DomainResult};
pub use flows::{
    ActionActor, ClosedBy, EffectState, EventActor, ExecutionStatus, FieldKind, FlowTrigger,
    RecordEventKind, RecordStatus, StepStatus,
};
pub use ids::*;
pub use instructions::{
    FlowStep, HandoffScope, Identity, Principle, Scope, StructuredInstructions, TOOLS_V1, Tone,
    ToolConfig,
};
pub use integration::{
    Capabilities, ChannelLimits, CommandError, CommandFuture, DeclaredPlugin, EventSink, Handshake,
    Health, HealthFuture, HostMessage, InboundAttachment, InboundEvent, Integration,
    IntegrationError, IntegrationEvent, IntegrationState, JsonSchema, Manifest, OutboundCommand,
    PROTOCOL_VERSION, PluginMessage, PluginsConfig, Presence, SendFile, SendText, SetPresence,
    StateEvent,
};
pub use metrics::{
    AutoCloseMetrics, AvatarMetrics, BaseMetrics, Counter, EvolutionOperationMetrics, Gauge,
    Histogram, Registry,
};
pub use prompt_locale::PromptLocale;
pub use secret::{Secret, Sensitive};
pub use unsupported_content::UnsupportedContent;
pub use whatsapp_text::{TEXT_LIMIT, to_whatsapp, truncate, truncate_caption};
