use poph_types::{
    ActionActor, AgentId, AssistantThreadId, AssistantTrayItemId, AttachmentId, ClosedBy,
    ConversationId, DepartmentId, EffectId, EffectState, EventActor, ExecutionId, ExecutionStatus,
    FileId, FlowId, IntegrationId, KnowledgeGroupId, KnowledgeItemId, MessageId, OrgId,
    ProductCategoryId, ProductId, RecordEventId, RecordEventKind, RecordId, RecordStatus,
    RevisionId, StepStatus, TurnId,
};
use serde::{Deserialize, Serialize};

use crate::error::{StoreError, TransitionOutcome};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Active,
    Inactive,
    Archived,
}

impl Status {
    pub fn as_text(self) -> &'static str {
        match self {
            Status::Active => "active",
            Status::Inactive => "inactive",
            Status::Archived => "archived",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "active" => Ok(Status::Active),
            "inactive" => Ok(Status::Inactive),
            "archived" => Ok(Status::Archived),
            other => Err(StoreError::Internal(format!(
                "unknown status in the database: `{other}`"
            ))),
        }
    }

    pub fn is_active(self) -> bool {
        self == Status::Active
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub after: Option<uuid::Uuid>,
    pub limit: u32,
}

impl Page {
    pub fn with_limit(limit: u32) -> Self {
        Self {
            after: None,
            limit: limit.clamp(1, 200),
        }
    }
}

impl Default for Page {
    fn default() -> Self {
        Self::with_limit(50)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Org {
    pub id: OrgId,
    pub name: String,
    pub slug: String,
    pub status: Status,
    pub config_json: String,
    pub external_tenant_id: Option<String>,
    pub version: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct NewOrg {
    pub name: String,
    pub slug: String,
    pub config_json: String,
}

#[derive(Debug, Clone, Default)]
pub struct OrgChange {
    pub name: Option<String>,
    pub status: Option<Status>,
    pub config_json: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Read,
    Write,
    Admin,
}

impl Level {
    pub fn as_text(self) -> &'static str {
        match self {
            Level::Read => "read",
            Level::Write => "write",
            Level::Admin => "admin",
        }
    }

    pub fn from_text(value: &str) -> Option<Self> {
        match value {
            "read" => Some(Level::Read),
            "write" => Some(Level::Write),
            "admin" => Some(Level::Admin),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    #[default]
    Api,
    Mcp,
}

impl Audience {
    pub fn as_text(self) -> &'static str {
        match self {
            Audience::Api => "api",
            Audience::Mcp => "mcp",
        }
    }

    pub fn from_text(value: &str) -> Option<Self> {
        match value {
            "api" => Some(Audience::Api),
            "mcp" => Some(Audience::Mcp),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalActions {
    #[default]
    ConfirmWhenSupported,
    AlwaysConfirm,
    Off,
}

impl ExternalActions {
    pub fn as_text(self) -> &'static str {
        match self {
            ExternalActions::ConfirmWhenSupported => "confirm_when_supported",
            ExternalActions::AlwaysConfirm => "always_confirm",
            ExternalActions::Off => "off",
        }
    }

    pub fn from_text(value: &str) -> Option<Self> {
        match value {
            "confirm_when_supported" => Some(ExternalActions::ConfirmWhenSupported),
            "always_confirm" => Some(ExternalActions::AlwaysConfirm),
            "off" => Some(ExternalActions::Off),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenAdmin {
    pub id: poph_types::AdminTokenId,
    pub org_id: Option<OrgId>,
    pub label: String,
    pub hash: String,
    pub created_at: i64,
    pub revoked_at: Option<i64>,
    pub access_level: Option<Level>,
    pub audience: Audience,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgMcpSettings {
    pub org_id: OrgId,
    pub enabled: bool,
    pub toolsets_json: String,
    pub external_actions: ExternalActions,
    pub version: u64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewOrgMcpSettings {
    pub enabled: bool,
    pub toolsets_json: String,
    pub external_actions: ExternalActions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductCategory {
    pub id: ProductCategoryId,
    pub org_id: OrgId,
    pub name: String,
    pub description: String,
    pub status: Status,
    pub version: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct NewCategory {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Default)]
pub struct CategoryChange {
    pub name: Option<String>,
    pub description: Option<String>,
    pub status: Option<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub id: ProductId,
    pub org_id: OrgId,
    pub category_id: ProductCategoryId,
    pub name: String,
    pub slug: String,
    pub aliases: Vec<String>,
    pub description: String,
    pub price_text: String,
    pub price_cents: i64,
    pub unit: String,
    pub includes: String,
    pub exclui: String,
    pub conditions: String,
    pub tags: Vec<String>,
    pub status: Status,
    pub version: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct NewProduct {
    pub category_id: Option<ProductCategoryId>,
    pub name: String,
    pub slug: Option<String>,
    pub aliases: Vec<String>,
    pub description: String,
    pub price_text: String,
    pub price_cents: i64,
    pub unit: String,
    pub includes: String,
    pub exclui: String,
    pub conditions: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ProductChange {
    pub category_id: Option<ProductCategoryId>,
    pub name: Option<String>,
    pub slug: Option<String>,
    pub aliases: Option<Vec<String>>,
    pub description: Option<String>,
    pub price_text: Option<String>,
    pub price_cents: Option<i64>,
    pub unit: Option<String>,
    pub includes: Option<String>,
    pub exclui: Option<String>,
    pub conditions: Option<String>,
    pub tags: Option<Vec<String>>,
    pub status: Option<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductForIndex {
    pub id: ProductId,
    pub name: String,
    pub category: String,
    pub text: String,
    pub version: u64,
}

pub fn slugificar(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut last_trace = false;
    for character in name
        .chars()
        .flat_map(char::to_lowercase)
        .map(without_accent)
    {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            last_trace = false;
        } else if !last_trace && !slug.is_empty() {
            slug.push('-');
            last_trace = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug.truncate(64);
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

fn without_accent(character: char) -> char {
    match character {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Department {
    pub id: DepartmentId,
    pub org_id: OrgId,
    pub name: String,
    pub description: String,
    pub status: Status,
    pub version: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct NewDepartment {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Default)]
pub struct DepartmentChange {
    pub name: Option<String>,
    pub description: Option<String>,
    pub status: Option<Status>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    pub id: AgentId,
    pub org_id: OrgId,
    pub name: String,
    pub slug: String,
    pub description: String,
    pub status: Status,
    pub kind: String,
    pub agent_type: String,
    pub category: String,
    pub default_department: Option<DepartmentId>,
    pub handoff_active: bool,
    pub handoff_department: Option<DepartmentId>,
    pub provider: String,
    pub model: String,
    pub temperature: Option<f64>,
    pub max_output_tokens: Option<i64>,
    pub max_context_messages: u32,
    pub max_context_tokens: u32,
    pub max_tool_rounds: u32,
    pub max_tools_per_message: u32,
    pub rag_top_k: u32,
    pub rag_cutoff: f64,
    pub jev_json: String,
    pub avatar_sha256: Option<String>,
    pub avatar_mime: Option<String>,
    pub avatar_size_bytes: Option<u64>,
    pub avatar_version: Option<String>,
    pub avatar_border_color: Option<String>,
    pub version: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Agent {
    pub fn can_open_turn(&self) -> bool {
        self.status.is_active()
    }
}

#[derive(Debug, Clone)]
pub struct NewAgent {
    pub name: String,
    pub slug: String,
    pub description: String,
    pub kind: String,
    pub agent_type: String,
    pub category: String,
    pub default_department: Option<DepartmentId>,
    pub provider: String,
    pub model: String,
    pub temperature: Option<f64>,
    pub max_output_tokens: Option<i64>,
    pub max_context_tokens: u32,
    pub max_tool_rounds: u32,
    pub max_tools_per_message: u32,
    pub rag_top_k: u32,
    pub rag_cutoff: f64,
}

impl Default for NewAgent {
    fn default() -> Self {
        Self {
            name: String::new(),
            slug: String::new(),
            description: String::new(),
            kind: "customer".to_owned(),
            agent_type: "custom".to_owned(),
            category: "generic".to_owned(),
            default_department: None,
            provider: String::new(),
            model: String::new(),
            temperature: None,
            max_output_tokens: None,
            max_context_tokens: 64_000,
            max_tool_rounds: 4,
            max_tools_per_message: 10,
            rag_top_k: 3,
            rag_cutoff: 0.0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AgentChange {
    pub name: Option<String>,
    pub description: Option<String>,
    pub status: Option<Status>,
    pub default_department: Option<DepartmentId>,
    pub handoff_active: Option<bool>,
    pub handoff_department: Option<DepartmentId>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub temperature: Option<f64>,
    pub max_output_tokens: Option<i64>,
    pub max_context_tokens: Option<u32>,
    pub max_tool_rounds: Option<u32>,
    pub max_tools_per_message: Option<u32>,
    pub rag_top_k: Option<u32>,
    pub rag_cutoff: Option<f64>,
    pub jev_json: Option<String>,
    pub avatar_border_color: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentAvatarMetadata {
    pub sha256: String,
    pub mime: String,
    pub size_bytes: u64,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSummary {
    pub id: AgentId,
    pub name: String,
    pub avatar_version: Option<String>,
    pub avatar_border_color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instructions {
    pub agent_id: AgentId,
    pub org_id: OrgId,
    pub structured_json: String,
    pub markdown: String,
    pub derived_from_json: bool,
    pub version: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationStatus {
    Open,
    Transferred,
    Closed,
}

impl ConversationStatus {
    pub fn as_text(self) -> &'static str {
        match self {
            ConversationStatus::Open => "open",
            ConversationStatus::Transferred => "transferred",
            ConversationStatus::Closed => "closed",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "open" => Ok(ConversationStatus::Open),
            "transferred" => Ok(ConversationStatus::Transferred),
            "closed" => Ok(ConversationStatus::Closed),
            other => Err(StoreError::Internal(format!(
                "unknown conversation status in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistantThreadStatus {
    Open,
    Archived,
}

impl AssistantThreadStatus {
    pub fn as_text(self) -> &'static str {
        match self {
            AssistantThreadStatus::Open => "open",
            AssistantThreadStatus::Archived => "archived",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "open" => Ok(AssistantThreadStatus::Open),
            "archived" => Ok(AssistantThreadStatus::Archived),
            other => Err(StoreError::Internal(format!(
                "unknown assistant thread status in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssistantThread {
    pub id: AssistantThreadId,
    pub org_id: OrgId,
    pub user_sub: String,
    pub title: String,
    pub status: AssistantThreadStatus,
    pub conversation_id: ConversationId,
    pub created_at: i64,
    pub updated_at: i64,
    pub version: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistantTrayKind {
    Ui,
    Server,
}

impl AssistantTrayKind {
    pub fn as_text(self) -> &'static str {
        match self {
            AssistantTrayKind::Ui => "ui",
            AssistantTrayKind::Server => "server",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "ui" => Ok(AssistantTrayKind::Ui),
            "server" => Ok(AssistantTrayKind::Server),
            other => Err(StoreError::Internal(format!(
                "unknown assistant tray kind in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistantRisk {
    R1,
    R2,
    R3,
}

impl AssistantRisk {
    pub fn as_text(self) -> &'static str {
        match self {
            AssistantRisk::R1 => "R1",
            AssistantRisk::R2 => "R2",
            AssistantRisk::R3 => "R3",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "R1" => Ok(AssistantRisk::R1),
            "R2" => Ok(AssistantRisk::R2),
            "R3" => Ok(AssistantRisk::R3),
            other => Err(StoreError::Internal(format!(
                "unknown assistant risk in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistantTrayState {
    Pending,
    Applied,
    Stale,
    Failed,
}

impl AssistantTrayState {
    pub fn as_text(self) -> &'static str {
        match self {
            AssistantTrayState::Pending => "pending",
            AssistantTrayState::Applied => "applied",
            AssistantTrayState::Stale => "stale",
            AssistantTrayState::Failed => "failed",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "pending" => Ok(AssistantTrayState::Pending),
            "applied" => Ok(AssistantTrayState::Applied),
            "stale" => Ok(AssistantTrayState::Stale),
            "failed" => Ok(AssistantTrayState::Failed),
            other => Err(StoreError::Internal(format!(
                "unknown assistant tray state in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantTrayItem {
    pub id: AssistantTrayItemId,
    pub org_id: OrgId,
    pub thread_id: AssistantThreadId,
    pub turn_id: TurnId,
    pub kind: AssistantTrayKind,
    pub affordance_id: Option<String>,
    pub summary: String,
    pub diff: String,
    pub risk: AssistantRisk,
    pub destructive: bool,
    pub state: AssistantTrayState,
    pub payload: String,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub applied_at: Option<i64>,
    pub version: u64,
}

#[derive(Debug, Clone)]
pub struct NewAssistantTrayItem {
    pub thread_id: AssistantThreadId,
    pub turn_id: TurnId,
    pub kind: AssistantTrayKind,
    pub affordance_id: Option<String>,
    pub summary: String,
    pub diff: String,
    pub risk: AssistantRisk,
    pub destructive: bool,
    pub payload: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InboxCounts {
    pub all: u64,
    pub queue: u64,
    pub mine: u64,
    pub ai: u64,
    pub unread: u64,
    pub closed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepartmentCount {
    pub department_id: DepartmentId,
    pub open: u64,
    pub unread: u64,
    pub waiting: u64,
    pub activity: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationQueue {
    pub count: u64,
    pub oldest_waiting_at: Option<i64>,
    pub department_id: Option<DepartmentId>,
    pub department_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationAgentCount {
    pub agent_id: AgentId,
    pub name: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationAi {
    pub count: u64,
    pub by_agent: Vec<OperationAgentCount>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationTeam {
    pub count: u64,
    pub mine: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationChannel {
    pub channel: String,
    pub connected: bool,
    pub online: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationChannels {
    pub connected: u64,
    pub total: u64,
    pub online: bool,
    pub items: Vec<OperationChannel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationSnapshot {
    pub queue: OperationQueue,
    pub ai: OperationAi,
    pub team: OperationTeam,
    pub channels: OperationChannels,
    pub generated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub id: ConversationId,
    pub org_id: OrgId,
    pub agent_id: AgentId,
    pub integration_id: Option<IntegrationId>,
    pub channel: String,
    pub external_peer: Option<String>,
    pub status: ConversationStatus,
    pub target_department: Option<DepartmentId>,
    pub summary: Option<String>,
    pub version: u64,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_message_at: Option<i64>,
    pub customer_name: Option<String>,
    pub personal_owner_id: Option<String>,
    pub last_outbound_at: Option<i64>,
    pub assistant_after_first_message: bool,
}

#[derive(Debug, Clone)]
pub struct NewConversation {
    pub agent_id: AgentId,
    pub integration_id: Option<IntegrationId>,
    pub channel: String,
    pub external_peer: Option<String>,
    pub target_department: Option<DepartmentId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Inbound,
    Outbound,
}

impl Direction {
    pub fn as_text(self) -> &'static str {
        match self {
            Direction::Inbound => "in",
            Direction::Outbound => "out",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    Tool,
    System,
}

impl Role {
    pub fn as_text(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
            Role::System => "system",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "user" => Ok(Role::User),
            "assistant" => Ok(Role::Assistant),
            "tool" => Ok(Role::Tool),
            "system" => Ok(Role::System),
            other => Err(StoreError::Internal(format!(
                "unknown message role in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Agent,
    Human,
    Device,
}

impl Origin {
    pub fn as_text(self) -> &'static str {
        match self {
            Origin::Agent => "agent",
            Origin::Human => "human",
            Origin::Device => "device",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "agent" => Ok(Origin::Agent),
            "human" => Ok(Origin::Human),
            "device" => Ok(Origin::Device),
            other => Err(StoreError::Internal(format!(
                "unknown message origin in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationLastMedia {
    pub kind: String,
    pub duration_ms: Option<i64>,
    pub name: String,
    pub transcription: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationLastMessage {
    pub conversation_id: ConversationId,
    pub text: String,
    pub created_at: i64,
    pub direction: Direction,
    pub role: Role,
    pub origin: Origin,
    pub author_name: Option<String>,
    pub author_id: Option<String>,
    pub media: Option<ConversationLastMedia>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: MessageId,
    pub org_id: OrgId,
    pub conversation_id: ConversationId,
    pub direction: Direction,
    pub role: Role,
    pub origin: Origin,
    pub author_name: Option<String>,
    pub text: String,
    pub attachments_json: String,
    pub external_id: Option<String>,
    pub turn_id: Option<TurnId>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct NewHumanResponse<'a> {
    pub event_id: &'a str,
    pub raw_text: &'a str,
    pub sent_text: &'a str,
    pub author_id: &'a str,
    pub author_name: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct ResponseFile<'a> {
    pub name: &'a str,
    pub mime: &'a str,
    pub size_bytes: u64,
    pub sha256: &'a str,
    pub blob_path: &'a str,
    pub caption: &'a str,
    pub extraction_status: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct HumanResponseWithFile<'a> {
    pub event_id: &'a str,
    pub author_id: &'a str,
    pub author_name: &'a str,
    pub file: ResponseFile<'a>,
}

#[derive(Debug, Clone, Copy)]
pub struct NewAttachmentFile<'a> {
    pub name: &'a str,
    pub mime: &'a str,
    pub size_bytes: u64,
    pub sha256: &'a str,
    pub blob_path: &'a str,
    pub extracted_text: Option<&'a str>,
    pub extraction_status: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct NewHumanFile<'a> {
    pub client_message_id: &'a str,
    pub author_id: &'a str,
    pub author_name: &'a str,
    pub caption: &'a str,
    pub file: NewAttachmentFile<'a>,
    pub stored_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanRecording {
    pub message: Message,
    pub output: OutboxItem,
    pub just_transferred: bool,
    pub reopened: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HumanResponse {
    Stored(Box<HumanRecording>),
    Duplicate,
    ConversationClosed,
    ConversationMissing,
}

#[derive(Debug, Clone, Copy)]
pub struct NewHumanMessage<'a> {
    pub client_message_id: &'a str,
    pub raw_text: &'a str,
    pub sent_text: &'a str,
    pub author_id: &'a str,
    pub author_name: &'a str,
    pub attachment_ids: &'a [AttachmentId],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanMessage {
    pub message: Message,
    pub author_id: String,
    pub outbox: OutboxItem,
    pub transferred: bool,
    pub reopened: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HumanMessageOutcome {
    Stored(Box<HumanMessage>),
    Repeated(Box<HumanMessage>),
    Conflict,
    ConversationClosed,
    ConversationMissing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationAssignment {
    pub assignee_id: Option<String>,
    pub assigned_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationRead {
    pub conversation_id: ConversationId,
    pub actor_id: String,
    pub last_read_message_id: Option<MessageId>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConversationReadState {
    pub unread: u64,
    pub last_read_message_id: Option<MessageId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgEvent {
    pub seq: u64,
    pub org_id: OrgId,
    pub conversation_id: Option<ConversationId>,
    pub kind: String,
    pub payload: String,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewOrgEvent<'a> {
    pub conversation_id: Option<ConversationId>,
    pub kind: &'a str,
    pub payload: String,
}

#[derive(Debug, Clone)]
pub struct NewMessage {
    pub conversation_id: ConversationId,
    pub direction: Direction,
    pub role: Role,
    pub origin: Origin,
    pub author_name: Option<String>,
    pub text: String,
    pub attachments_json: String,
    pub external_id: Option<String>,
    pub turn_id: Option<TurnId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub id: RecordId,
    pub org_id: OrgId,
    pub conversation_id: Option<ConversationId>,
    pub agent_id: AgentId,
    pub channel: String,
    pub external_peer: Option<String>,
    pub status: RecordStatus,
    pub opened_at: i64,
    pub closed_at: Option<i64>,
    pub closed_by: Option<ClosedBy>,
    pub closed_reason: Option<String>,
    pub version: u64,
}

#[derive(Debug, Clone)]
pub struct NewRecord {
    pub conversation_id: Option<ConversationId>,
    pub agent_id: AgentId,
    pub channel: String,
    pub external_peer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordEvent {
    pub id: RecordEventId,
    pub org_id: OrgId,
    pub case_id: RecordId,
    pub execution_id: Option<ExecutionId>,
    pub seq: i64,
    pub kind: RecordEventKind,
    pub actor_kind: EventActor,
    pub actor_ref: Option<String>,
    pub payload_json: String,
    pub idempotency_key: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewRecordEvent<'a> {
    pub execution_id: Option<ExecutionId>,
    pub kind: RecordEventKind,
    pub actor_kind: EventActor,
    pub actor_ref: Option<&'a str>,
    pub payload_json: String,
    pub idempotency_key: Option<&'a str>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordFilter {
    pub status: Option<RecordStatus>,
    pub agent: Option<AgentId>,
    pub channel: Option<String>,
    pub since: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    pub id: FlowId,
    pub org_id: OrgId,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub status: Status,
    pub draft_source: String,
    pub current_revision: Option<u64>,
    pub version: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewFlow {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub draft_source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlowChange {
    pub name: Option<String>,
    pub description: Option<String>,
    pub status: Option<Status>,
    pub draft_source: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlowFilter {
    pub status: Option<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRevision {
    pub id: RevisionId,
    pub org_id: OrgId,
    pub flow_id: FlowId,
    pub number: u64,
    pub source: String,
    pub source_sha256: String,
    pub definition_json: String,
    pub schema_version: u32,
    pub published_at: i64,
    pub published_by: String,
    pub resolutions_json: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevisionPublication {
    pub expected: u64,
    pub source: String,
    pub definition_json: String,
    pub schema_version: Option<u32>,
    pub resolutions_json: String,
    pub actor_kind: String,
    pub actor_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowPublication {
    pub id: String,
    pub org_id: OrgId,
    pub actor_key: String,
    pub actor_kind: String,
    pub actor_id: Option<String>,
    pub operation_id: String,
    pub flow_id: FlowId,
    pub revision_id: RevisionId,
    pub revision_number: u64,
    pub source_sha256: String,
    pub request_digest: String,
    pub outcome: String,
    pub receipt_json: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicationTarget {
    Create { slug: String },
    Update { flow_id: FlowId, expected: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFlowPublication {
    pub operation_id: String,
    pub request_digest: String,
    pub source: String,
    pub source_sha256: String,
    pub definition_json: String,
    pub schema_version: u32,
    pub resolutions_json: String,
    pub warnings_json: String,
    pub name: String,
    pub description: String,
    pub actor_kind: String,
    pub actor_id: Option<String>,
    pub target: PublicationTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Execution {
    pub id: ExecutionId,
    pub org_id: OrgId,
    pub case_id: RecordId,
    pub flow_id: FlowId,
    pub revision_id: RevisionId,
    pub status: ExecutionStatus,
    pub current_node: String,
    pub data_json: String,
    pub result: Option<String>,
    pub end_reason: Option<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRun {
    pub execution: Execution,
    pub revision_number: u64,
    pub definition_json: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunFilter {
    pub status: Option<ExecutionStatus>,
    pub revision: Option<RevisionId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionStep {
    pub id: String,
    pub org_id: OrgId,
    pub execution_id: ExecutionId,
    pub node_id: String,
    pub order: i64,
    pub status: StepStatus,
    pub data_json: String,
    pub acting_actors: Vec<ActionActor>,
    pub entered_at: i64,
    pub completed_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowEffect {
    pub id: EffectId,
    pub org_id: OrgId,
    pub case_id: RecordId,
    pub execution_id: ExecutionId,
    pub key: String,
    pub kind: String,
    pub payload_json: String,
    pub state: EffectState,
    pub attempts: u32,
    pub last_error: Option<String>,
    pub next_attempt: Option<i64>,
    pub sent_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionState {
    pub status: ExecutionStatus,
    pub current_node: String,
    pub data_json: String,
    pub acting_actors: Vec<ActionActor>,
    pub result: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionEvent {
    pub kind: RecordEventKind,
    pub actor_kind: EventActor,
    pub payload_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionEffect {
    pub key: String,
    pub kind: String,
    pub payload_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowTransition {
    pub new_state: ExecutionState,
    pub events: Vec<TransitionEvent>,
    pub effects: Vec<TransitionEffect>,
    pub closes_service: bool,
    pub repeated: bool,
    pub rule_error: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JevDecision<'a> {
    pub choice: &'a str,
    pub confidence: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct ExecutionStart<'a> {
    pub case: RecordId,
    pub flow: FlowId,
    pub revision: RevisionId,
    pub actor: EventActor,
    pub actor_ref: Option<&'a str>,
    pub jev_decision: Option<JevDecision<'a>>,
    pub initial_state: ExecutionState,
    pub inbound_effects: Vec<TransitionEffect>,
    pub idempotency_key: Option<&'a str>,
}

#[derive(Debug, Clone, Default)]
pub struct TransitionExtras<'a> {
    pub actor_ref: Option<&'a str>,
    pub closed_by: Option<ClosedBy>,
    pub close_reason: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredExecution {
    pub execution: Execution,
    pub events: Vec<RecordEvent>,
    pub effects: Vec<FlowEffect>,
    pub closed_service: bool,
    pub repeated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxItem {
    pub id: poph_types::InboxId,
    pub org_id: OrgId,
    pub integration_id: IntegrationId,
    pub external_id: String,
    pub event_json: String,
    pub received_at: i64,
    pub processed_at: Option<i64>,
    pub attempts: u32,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewInboxItem {
    pub integration_id: IntegrationId,
    pub external_id: String,
    pub event_json: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Received {
    New,
    Duplicate,
}

#[derive(Debug, Clone)]
pub struct NewInboxItemWithMessage {
    pub integration_id: IntegrationId,
    pub external_id: String,
    pub event_json: String,
    pub conversation_id: ConversationId,
    pub message_id: MessageId,
    pub text: String,
    pub attachments_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedWithMessage {
    pub situation: Received,
    pub item: InboxItem,
    pub message: Message,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxState {
    Pending,
    Sending,
    Sent,
    Failed,
}

impl OutboxState {
    pub fn as_text(self) -> &'static str {
        match self {
            OutboxState::Pending => "pending",
            OutboxState::Sending => "sending",
            OutboxState::Sent => "sent",
            OutboxState::Failed => "failed",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "pending" => Ok(OutboxState::Pending),
            "sending" => Ok(OutboxState::Sending),
            "sent" => Ok(OutboxState::Sent),
            "failed" => Ok(OutboxState::Failed),
            other => Err(StoreError::Internal(format!(
                "unknown outbox state in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxItem {
    pub id: poph_types::OutboxId,
    pub org_id: OrgId,
    pub conversation_id: ConversationId,
    pub turn_id: TurnId,
    pub seq: u32,
    pub kind: String,
    pub content_json: String,
    pub state: OutboxState,
    pub attempts: u32,
    pub last_error: Option<String>,
    pub created_at: i64,
    pub sent_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct NewOutboxItem {
    pub conversation_id: ConversationId,
    pub turn_id: TurnId,
    pub seq: u32,
    pub kind: String,
    pub content_json: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnState {
    Running,
    Completed,
    Failed,
    Skipped,
}

impl TurnState {
    pub fn as_text(self) -> &'static str {
        match self {
            TurnState::Running => "running",
            TurnState::Completed => "done",
            TurnState::Failed => "failed",
            TurnState::Skipped => "skipped",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "running" => Ok(TurnState::Running),
            "done" => Ok(TurnState::Completed),
            "failed" => Ok(TurnState::Failed),
            "skipped" => Ok(TurnState::Skipped),
            other => Err(StoreError::Internal(format!(
                "unknown turn state in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub id: TurnId,
    pub org_id: OrgId,
    pub conversation_id: ConversationId,
    pub agent_id: Option<AgentId>,
    pub state: TurnState,
    pub jev_json: String,
    pub passages_json: String,
    pub tools_json: String,
    pub times_json: String,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cost_micros: i64,
    pub error: Option<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub id: poph_types::AuditId,
    pub org_id: Option<OrgId>,
    pub actor_kind: String,
    pub actor_id: Option<String>,
    pub action: String,
    pub entity: String,
    pub entity_id: Option<String>,
    pub detail_json: String,
    pub via: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationTurnProof {
    pub conversation_id: ConversationId,
    pub answered_turns: u64,
    pub last_turn_state: Option<TurnState>,
}

#[derive(Debug, Clone, Default)]
pub struct TurnFinalization {
    pub state: Option<TurnState>,
    pub jev_json: Option<String>,
    pub passages_json: Option<String>,
    pub tools_json: Option<String>,
    pub times_json: Option<String>,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub cost_micros: Option<i64>,
    pub error: Option<String>,
}

impl TurnFinalization {
    pub fn completed(times_json: &str) -> Self {
        Self {
            state: Some(TurnState::Completed),
            times_json: Some(times_json.to_owned()),
            ..Self::default()
        }
    }

    pub fn failed(error: &str) -> Self {
        Self {
            state: Some(TurnState::Failed),
            error: Some(error.to_owned()),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NewAuditEntry {
    pub actor_kind: String,
    pub actor_id: Option<String>,
    pub action: String,
    pub entity: String,
    pub entity_id: Option<String>,
    pub detail_json: String,
}

pub const MAX_ITEM_CONTENT: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnowledgeGroup {
    pub id: KnowledgeGroupId,
    pub org_id: OrgId,
    pub name: String,
    pub description: String,
    pub status: Status,
    pub version: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewKnowledgeGroup {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnowledgeGroupChange {
    pub name: Option<String>,
    pub description: Option<String>,
    pub status: Option<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnowledgeItem {
    pub id: KnowledgeItemId,
    pub org_id: OrgId,
    pub group_id: KnowledgeGroupId,
    pub title: String,
    pub content: String,
    pub tags: Vec<String>,
    pub position: i64,
    pub status: Status,
    pub version: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewKnowledgeItem {
    pub group_id: KnowledgeGroupId,
    pub title: String,
    pub content: String,
    pub tags: Vec<String>,
    pub position: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnowledgeItemChange {
    pub group_id: Option<KnowledgeGroupId>,
    pub title: Option<String>,
    pub content: Option<String>,
    pub tags: Option<Vec<String>>,
    pub position: Option<i64>,
    pub status: Option<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexItem {
    pub id: KnowledgeItemId,
    pub group_id: KnowledgeGroupId,
    pub group: String,
    pub title: String,
    pub content: String,
    pub version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryFile {
    pub id: FileId,
    pub org_id: OrgId,
    pub agent_id: AgentId,
    pub name: String,
    pub description: String,
    pub mime: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub blob_path: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLibraryFile {
    pub agent_id: AgentId,
    pub name: String,
    pub description: String,
    pub mime: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub blob_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewChannelAttachment {
    pub name: String,
    pub mime: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub blob_path: String,
    pub extracted_text: Option<String>,
    pub extraction_status: &'static str,
    pub stored_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewChannelInboxItem {
    pub integration_id: poph_types::IntegrationId,
    pub channel: String,
    pub external_id: String,
    pub peer: String,
    pub event_json: String,
    pub text: String,
    pub attachments: Vec<NewChannelAttachment>,
    pub customer_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceMedia {
    pub mime: String,
    pub caption: Option<String>,
    pub name: Option<String>,
    pub declared_size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDeviceMessage {
    pub integration_id: poph_types::IntegrationId,
    pub channel: String,
    pub peer: String,
    pub external_id: String,
    pub text: String,
    pub media: Option<DeviceMedia>,
    pub occurred_at: i64,
}

#[derive(Debug, Clone)]
pub struct ReceivedFromDevice {
    pub situation: Received,
    pub conversation: ConversationId,
    pub message: Message,
    pub just_transferred: bool,
    pub echo: bool,
    pub deferred: bool,
    pub stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaWorkKind {
    Download,
    Reading,
    Transcription,
}

impl MediaWorkKind {
    pub fn as_text(self) -> &'static str {
        match self {
            MediaWorkKind::Download => "download",
            MediaWorkKind::Reading => "reading",
            MediaWorkKind::Transcription => "transcription",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "download" => Ok(MediaWorkKind::Download),
            "reading" => Ok(MediaWorkKind::Reading),
            "transcription" => Ok(MediaWorkKind::Transcription),
            other => Err(StoreError::Internal(format!(
                "unknown media work kind in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaLease {
    pub org_id: OrgId,
    pub attachment_id: poph_types::AttachmentId,
    pub kind: MediaWorkKind,
    pub worker: String,
    pub until: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedMedia {
    pub name: Option<String>,
    pub mime: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub blob_path: String,
    pub kind: String,
    pub voice: bool,
    pub forwarded: bool,
    pub dangerous: bool,
    pub duration_ms: Option<i64>,
    pub stored_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingMediaMetadata {
    pub kind: String,
    pub voice: bool,
    pub forwarded: bool,
    pub duration_ms: Option<i64>,
    pub declared_size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentContext {
    pub message_id: MessageId,
    pub conversation_id: ConversationId,
    pub integration_id: Option<IntegrationId>,
    pub channel: String,
    pub external_peer: Option<String>,
    pub message_external_id: Option<String>,
    pub message_origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadingOutcome {
    pub status: String,
    pub reason: Option<String>,
    pub truncated: bool,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptionOutcome {
    pub status: String,
    pub text: Option<String>,
    pub language: Option<String>,
    pub model: Option<String>,
    pub cost_micros: Option<i64>,
}

pub const MEDIA_STATE_PENDING: &str = "pending";
pub const MEDIA_STATE_READY: &str = "ready";
pub const MEDIA_STATE_FAILED: &str = "failed";

pub const MEDIA_REASON_EXPIRED: &str = "expired";
pub const MEDIA_REASON_TOO_LARGE: &str = "too_large";
pub const MEDIA_REASON_DOWNLOAD_FAILED: &str = "download_failed";
pub const MEDIA_REASON_STORAGE_LOW: &str = "storage_low";

pub const MEDIA_KIND_IMAGE: &str = "image";
pub const MEDIA_KIND_AUDIO: &str = "audio";
pub const MEDIA_KIND_VIDEO: &str = "video";
pub const MEDIA_KIND_STICKER: &str = "sticker";
pub const MEDIA_KIND_DOCUMENT: &str = "document";

pub const TRANSCRIPTION_STATUS_NONE: &str = "none";
pub const TRANSCRIPTION_STATUS_PENDING: &str = "pending";

pub fn media_kind_from_mime(mime: &str) -> &'static str {
    let base = mime
        .split(';')
        .next()
        .unwrap_or(mime)
        .trim()
        .to_ascii_lowercase();
    if base.starts_with("image/") {
        MEDIA_KIND_IMAGE
    } else if base.starts_with("audio/") {
        MEDIA_KIND_AUDIO
    } else if base.starts_with("video/") {
        MEDIA_KIND_VIDEO
    } else {
        MEDIA_KIND_DOCUMENT
    }
}

pub fn effective_media_kind(stored: &str, mime: &str) -> String {
    if stored == MEDIA_KIND_DOCUMENT {
        let derived = media_kind_from_mime(mime);
        if derived != MEDIA_KIND_DOCUMENT {
            return derived.to_owned();
        }
    }
    stored.to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentRecord {
    pub id: poph_types::AttachmentId,
    pub message_id: poph_types::MessageId,
    pub name: String,
    pub mime: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub blob_path: String,
    pub extraction_status: String,
    pub extracted_text: Option<String>,
    pub stored_at: Option<i64>,
    pub media_state: String,
    pub media_reason: Option<String>,
    pub kind: String,
    pub voice: bool,
    pub forwarded: bool,
    pub dangerous: bool,
    pub duration_ms: Option<i64>,
    pub extraction_reason: Option<String>,
    pub extraction_truncated: bool,
    pub transcription_status: String,
    pub transcription_text: Option<String>,
    pub transcription_language: Option<String>,
    pub transcription_model: Option<String>,
    pub transcription_cost_micros: Option<i64>,
    pub download_origin: Option<String>,
    pub download_attempts: i64,
    pub download_next_attempt_at: Option<i64>,
    pub lease_kind: Option<String>,
    pub lease_owner: Option<String>,
    pub lease_until: Option<i64>,
    pub created_at: i64,
    pub declared_size: Option<u64>,
}

pub const LIMIT_ACTOR_ID: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegrationOwner {
    Agent(AgentId),
    Member(String),
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelIntegration {
    pub id: poph_types::IntegrationId,
    pub agent_id: poph_types::AgentId,
    pub has_assistant: bool,
    pub owner_actor_id: Option<String>,
    pub department_id: Option<DepartmentId>,
    pub kind: String,
    pub status: String,
}

impl ChannelIntegration {
    pub fn owner_kind(&self) -> &'static str {
        owner_kind_of(self.has_assistant, self.owner_actor_id.as_deref())
    }
}

pub(crate) fn owner_kind_of(has_assistant: bool, owner_actor_id: Option<&str>) -> &'static str {
    if has_assistant {
        "agent"
    } else if owner_actor_id.is_some() {
        "member"
    } else {
        "none"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactorKind {
    Account,
    Contact,
    Participant,
}

impl ReactorKind {
    pub fn as_text(self) -> &'static str {
        match self {
            ReactorKind::Account => "account",
            ReactorKind::Contact => "contact",
            ReactorKind::Participant => "participant",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "account" => Ok(ReactorKind::Account),
            "contact" => Ok(ReactorKind::Contact),
            "participant" => Ok(ReactorKind::Participant),
            other => Err(StoreError::Internal(format!(
                "unknown reactor kind in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimestampPrecision {
    Second,
    Millisecond,
}

impl TimestampPrecision {
    pub fn as_text(self) -> &'static str {
        match self {
            TimestampPrecision::Second => "s",
            TimestampPrecision::Millisecond => "ms",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "s" => Ok(TimestampPrecision::Second),
            "ms" => Ok(TimestampPrecision::Millisecond),
            other => Err(StoreError::Internal(format!(
                "unknown timestamp precision in the database: `{other}`"
            ))),
        }
    }

    pub(crate) fn rank(self) -> u8 {
        match self {
            TimestampPrecision::Second => 0,
            TimestampPrecision::Millisecond => 1,
        }
    }

    pub(crate) fn normalise(self, timestamp_ms: i64) -> i64 {
        match self {
            TimestampPrecision::Second => timestamp_ms.div_euclid(1000) * 1000,
            TimestampPrecision::Millisecond => timestamp_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionSource {
    Webhook,
    Console,
    Reconciliation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReaction<'a> {
    pub integration_id: poph_types::IntegrationId,
    pub chat_key: &'a str,
    pub chat_alias: Option<&'a str>,
    pub target_external_id: &'a str,
    pub reactor_key: &'a str,
    pub reactor_kind: ReactorKind,
    pub reactor_alias: Option<&'a str>,
    pub reactor_name: Option<&'a str>,
    pub emoji: &'a str,
    pub source_ts_ms: i64,
    pub source_ts_precision: TimestampPrecision,
    pub source_event_id: &'a str,
    pub operator_actor_id: Option<&'a str>,
    pub operator_name: Option<&'a str>,
    pub source: ReactionSource,
    pub requested_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionApplyOutcome {
    Applied,
    Pending,
    Duplicate,
    Ignored,
    Dropped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionApply {
    pub outcome: ReactionApplyOutcome,
    pub message_id: Option<poph_types::MessageId>,
    pub conversation_id: Option<poph_types::ConversationId>,
    pub revision: Option<u64>,
    pub visible_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionActor {
    pub kind: ReactorKind,
    pub name: Option<String>,
    pub participant_number: Option<u32>,
    pub operator_actor_id: Option<String>,
    pub operator_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionGroup {
    pub emoji: String,
    pub count: u64,
    pub reactors: Vec<ReactionActor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageReactions {
    pub reactions: Vec<ReactionGroup>,
    pub reactions_revision: u64,
    pub can_react: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionTarget {
    pub integration_id: IntegrationId,
    pub chat_key: String,
    pub chat_alias: Option<String>,
    pub external_id: String,
    pub remote_jid: Option<String>,
    pub from_me: bool,
    pub participant: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionChat {
    pub conversation_id: poph_types::ConversationId,
    pub chat_key: String,
    pub chat_alias: Option<String>,
    pub remote_jid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionChatScope {
    Startup,
    Periodic,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReactionPurge {
    pub events: u64,
    pub pending: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReactionCleanup {
    pub events: u64,
    pub pending: u64,
    pub reactions: u64,
}
