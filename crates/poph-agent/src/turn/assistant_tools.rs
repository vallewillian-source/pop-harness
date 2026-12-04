use poph_core::llm::Tool;
use poph_store::{
    Conversation, ConversationVisibility, FilterConversations, RecordFilter, Status, Store,
};
use poph_types::config::AuthLevel;
use poph_types::{ConversationId, DepartmentId, OrgId, RecordStatus};
use serde::Deserialize;
use serde_json::{Value, json};

pub const NAME_QUERY: &str = "query";
pub const REASON_FORBIDDEN: &str = "forbidden";
pub const DEFAULT_LIMIT: u32 = 10;
pub const MAX_LIMIT: u32 = 20;
pub const LIMIT_SEARCH: usize = 200;

pub const RESOURCES: [&str; 9] = [
    "conversations",
    "queue",
    "assistants",
    "knowledge",
    "products",
    "departments",
    "members",
    "cases",
    "usage",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub level: AuthLevel,
    pub actor: String,
}

impl Caller {
    pub fn new(level: AuthLevel, actor: impl Into<String>) -> Self {
        Self {
            level,
            actor: actor.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    pub reason: &'static str,
    pub message: String,
}

impl ToolError {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            reason: crate::turn::tools::REASON_ARGUMENT_INVALID,
            message: message.into(),
        }
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self {
            reason: REASON_FORBIDDEN,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ToolError {}

impl From<String> for ToolError {
    fn from(message: String) -> Self {
        Self::invalid(message)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resource {
    Conversations,
    Queue,
    Assistants,
    Knowledge,
    Products,
    Departments,
    Members,
    Cases,
    Usage,
}

impl Resource {
    fn parse(text: &str) -> Result<Self, String> {
        match text.trim() {
            "conversations" => Ok(Self::Conversations),
            "queue" => Ok(Self::Queue),
            "assistants" => Ok(Self::Assistants),
            "knowledge" => Ok(Self::Knowledge),
            "products" => Ok(Self::Products),
            "departments" => Ok(Self::Departments),
            "members" => Ok(Self::Members),
            "cases" => Ok(Self::Cases),
            "usage" => Ok(Self::Usage),
            other => Err(format!(
                "unknown resource `{other}`; use one of: {}",
                RESOURCES.join(", ")
            )),
        }
    }

    fn as_text(self) -> &'static str {
        match self {
            Self::Conversations => "conversations",
            Self::Queue => "queue",
            Self::Assistants => "assistants",
            Self::Knowledge => "knowledge",
            Self::Products => "products",
            Self::Departments => "departments",
            Self::Members => "members",
            Self::Cases => "cases",
            Self::Usage => "usage",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    resource: String,
    #[serde(default)]
    filter: Option<Filter>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    status: Option<String>,
    department: Option<String>,
    assignee: Option<String>,
    #[serde(default)]
    unassigned: bool,
    search: Option<String>,
    period: Option<String>,
}

pub fn is_query(name: &str) -> bool {
    name == NAME_QUERY
}

pub fn definition() -> Tool {
    Tool {
        name: NAME_QUERY.to_owned(),
        description: format!(
            "Reads the console resources. `resource` is one of: {}. `filter` accepts status, \
             department, assignee, unassigned, search and period where they apply. Every row \
             carries a `ref`; `limit` defaults to {DEFAULT_LIMIT} and is capped at {MAX_LIMIT}.",
            RESOURCES.join(", ")
        ),
        parameters: json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["resource"],
            "properties": {
                "resource": {"type": "string", "enum": RESOURCES},
                "filter": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "status": {"type": "string"},
                        "department": {"type": "string"},
                        "assignee": {"type": "string"},
                        "unassigned": {"type": "boolean"},
                        "search": {"type": "string"},
                        "period": {"type": "string"}
                    }
                },
                "limit": {"type": "integer", "minimum": 1, "maximum": MAX_LIMIT}
            }
        }),
    }
}

pub fn caller_for_turn(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    explicit: Option<&Caller>,
) -> Caller {
    let level = explicit
        .map(|caller| caller.level)
        .unwrap_or(AuthLevel::Read);
    let explicit_actor = explicit
        .map(|caller| caller.actor.trim().to_owned())
        .filter(|actor| !actor.is_empty());
    let actor = explicit_actor
        .or_else(|| {
            store
                .assistant()
                .by_conversation(org, conversation)
                .ok()
                .flatten()
                .map(|thread| thread.user_sub)
        })
        .unwrap_or_default();
    Caller { level, actor }
}

pub fn run(
    store: &Store,
    org: OrgId,
    caller: &Caller,
    arguments: &Value,
) -> Result<String, ToolError> {
    let parsed: Arguments = serde_json::from_value(arguments.clone())
        .map_err(|error| ToolError::invalid(format!("invalid `query` arguments: {error}")))?;
    let resource = Resource::parse(&parsed.resource)?;
    let filter = parsed.filter.unwrap_or_default();
    let limit = match parsed.limit.unwrap_or(DEFAULT_LIMIT) {
        0 => return Err(ToolError::invalid("`limit` must be at least 1")),
        value => value.min(MAX_LIMIT),
    };
    if matches!(resource, Resource::Members | Resource::Usage)
        && rank(caller.level) < rank(AuthLevel::Admin)
    {
        return Err(ToolError::forbidden(format!(
            "the `{}` resource requires the admin level",
            resource.as_text()
        )));
    }
    check_filter(resource, &filter)?;
    Ok(render(store, org, caller, resource, &filter, limit)?)
}

fn rank(level: AuthLevel) -> u8 {
    match level {
        AuthLevel::Read => 0,
        AuthLevel::Write => 1,
        AuthLevel::Admin => 2,
        AuthLevel::Platform => 3,
    }
}

fn check_filter(resource: Resource, filter: &Filter) -> Result<(), String> {
    let allowed: &[&str] = match resource {
        Resource::Conversations | Resource::Queue => {
            &["status", "department", "assignee", "unassigned", "search"]
        }
        Resource::Assistants | Resource::Knowledge | Resource::Products | Resource::Departments => {
            &["status", "search"]
        }
        Resource::Members | Resource::Cases => &["status", "search"],
        Resource::Usage => &["period"],
    };
    let used: [(&str, bool); 6] = [
        ("status", filter.status.is_some()),
        ("department", filter.department.is_some()),
        ("assignee", filter.assignee.is_some()),
        ("unassigned", filter.unassigned),
        ("search", filter.search.is_some()),
        ("period", filter.period.is_some()),
    ];
    for (name, present) in used {
        if present && !allowed.contains(&name) {
            return Err(format!(
                "filter `{name}` does not apply to `{}`",
                resource.as_text()
            ));
        }
    }
    if filter.assignee.is_some() && filter.unassigned {
        return Err("`assignee` and `unassigned=true` cannot be combined".to_owned());
    }
    if let Some(search) = &filter.search
        && search.trim().chars().count() > LIMIT_SEARCH
    {
        return Err(format!(
            "filter `search` accepts at most {LIMIT_SEARCH} characters"
        ));
    }
    Ok(())
}

fn search_of(filter: &Filter) -> Option<&str> {
    filter
        .search
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn render(
    store: &Store,
    org: OrgId,
    caller: &Caller,
    resource: Resource,
    filter: &Filter,
    limit: u32,
) -> Result<String, String> {
    let (rows, total) = match resource {
        Resource::Conversations | Resource::Queue => {
            conversations(store, org, caller, resource, filter, limit)?
        }
        Resource::Assistants => assistants(store, org, filter, limit)?,
        Resource::Knowledge => knowledge(store, org, filter, limit)?,
        Resource::Products => products(store, org, filter, limit)?,
        Resource::Departments => departments(store, org, filter, limit)?,
        Resource::Members => members(store, org, filter, limit)?,
        Resource::Cases => cases(store, org, filter, limit)?,
        Resource::Usage => usage(store, org, filter, limit)?,
    };
    if rows.is_empty() {
        return Ok(format!("no rows for {}", resource.as_text()));
    }
    let mut lines = rows;
    if total > u64::try_from(lines.len()).unwrap_or(u64::MAX) {
        lines.push(format!("total={total}"));
    }
    Ok(lines.join("\n"))
}

fn conversations(
    store: &Store,
    org: OrgId,
    caller: &Caller,
    resource: Resource,
    filter: &Filter,
    limit: u32,
) -> Result<(Vec<String>, u64), String> {
    let status = match filter.status.as_deref() {
        None => None,
        Some("open") => Some(poph_store::ConversationStatus::Open),
        Some("transferred") => Some(poph_store::ConversationStatus::Transferred),
        Some("closed") => Some(poph_store::ConversationStatus::Closed),
        Some(other) => {
            return Err(format!(
                "invalid status `{other}`; use open, transferred or closed"
            ));
        }
    };
    let department = match filter.department.as_deref() {
        None => None,
        Some(text) => Some(
            text.trim()
                .parse::<DepartmentId>()
                .map_err(|_| "filter `department` must be a department id".to_owned())?,
        ),
    };
    let assignee = filter.assignee.as_deref().map(|text| match text.trim() {
        "me" => caller.actor.clone(),
        other => other.to_owned(),
    });
    let store_filter = FilterConversations {
        status,
        department,
        assignee,
        unassigned: filter.unassigned,
        search: search_of(filter).map(str::to_owned),
        queue: resource == Resource::Queue,
        visibility: visibility_of(store, org, caller)?,
        ..FilterConversations::default()
    };
    let (rows, total) = store
        .conversations()
        .assistant_list(org, &store_filter, limit)
        .map_err(|error| format!("could not query conversations: {error}"))?;
    let ids: Vec<ConversationId> = rows.iter().map(|row| row.id).collect();
    let assignments = store
        .conversations()
        .assignments(org, &ids)
        .map_err(|error| format!("could not query conversation assignments: {error}"))?;
    let now = store.now();
    let lines = rows
        .iter()
        .map(|conversation| {
            let assignee = assignments
                .get(&conversation.id)
                .and_then(|assignment| assignment.assignee_id.as_deref());
            conversation_line(conversation, assignee, &caller.actor, now)
        })
        .collect();
    Ok((lines, total))
}

fn visibility_of(
    store: &Store,
    org: OrgId,
    caller: &Caller,
) -> Result<Option<ConversationVisibility>, String> {
    if caller.level != AuthLevel::Write {
        return Ok(None);
    }
    let departments = store
        .department_memberships()
        .departments_of(org, &caller.actor)
        .map_err(|error| format!("could not read the caller departments: {error}"))?;
    Ok(Some(ConversationVisibility {
        actor_id: caller.actor.clone(),
        departments,
    }))
}

fn assistants(
    store: &Store,
    org: OrgId,
    filter: &Filter,
    limit: u32,
) -> Result<(Vec<String>, u64), String> {
    let status = status_of(filter.status.as_deref())?;
    let (rows, total) = store
        .agents()
        .list_customer_query(org, search_of(filter), status, limit)
        .map_err(|error| format!("could not query assistants: {error}"))?;
    let lines = rows
        .iter()
        .map(|agent| {
            let department = agent
                .default_department
                .map(|id| format!(" d:{}", short_id(&id.to_string(), 4)))
                .unwrap_or_default();
            format!(
                "agent:{} {} {}{} {}",
                agent.id,
                agent.status.as_text(),
                agent.model,
                department,
                quote(&agent.name, 20)
            )
        })
        .collect();
    Ok((lines, total))
}

fn knowledge(
    store: &Store,
    org: OrgId,
    filter: &Filter,
    limit: u32,
) -> Result<(Vec<String>, u64), String> {
    let status = status_of(filter.status.as_deref())?;
    let (rows, total) = store
        .knowledge()
        .list_groups_query(org, search_of(filter), status, limit)
        .map_err(|error| format!("could not query knowledge: {error}"))?;
    let lines = rows
        .iter()
        .map(|group| {
            format!(
                "kb:{} {} {} {}",
                group.id,
                group.status.as_text(),
                quote(&group.name, 20),
                quote(&group.description, 16)
            )
        })
        .collect();
    Ok((lines, total))
}

fn products(
    store: &Store,
    org: OrgId,
    filter: &Filter,
    limit: u32,
) -> Result<(Vec<String>, u64), String> {
    let status = status_of(filter.status.as_deref())?;
    let (rows, total) = store
        .products()
        .list_query(org, search_of(filter), status, limit)
        .map_err(|error| format!("could not query products: {error}"))?;
    let lines = rows
        .iter()
        .map(|product| {
            let price = if product.price_text.trim().is_empty() {
                format!("{}c", product.price_cents)
            } else {
                product.price_text.replace(' ', "_")
            };
            format!(
                "product:{} {} {} {}",
                product.id,
                product.status.as_text(),
                price,
                quote(&product.name, 18)
            )
        })
        .collect();
    Ok((lines, total))
}

fn departments(
    store: &Store,
    org: OrgId,
    filter: &Filter,
    limit: u32,
) -> Result<(Vec<String>, u64), String> {
    let status = status_of(filter.status.as_deref())?;
    let (rows, total) = store
        .departments()
        .list_query(org, search_of(filter), status, limit)
        .map_err(|error| format!("could not query departments: {error}"))?;
    let lines = rows
        .iter()
        .map(|department| {
            format!(
                "dept:{} {} {} {}",
                department.id,
                department.status.as_text(),
                quote(&department.name, 20),
                quote(&department.description, 16)
            )
        })
        .collect();
    Ok((lines, total))
}

fn members(
    store: &Store,
    org: OrgId,
    filter: &Filter,
    limit: u32,
) -> Result<(Vec<String>, u64), String> {
    let (rows, total) = store
        .department_memberships()
        .list_query(org, search_of(filter), limit)
        .map_err(|error| format!("could not query members: {error}"))?;
    let lines = rows
        .iter()
        .map(|(department, name, actor)| {
            format!(
                "member:{} d:{} {}",
                actor,
                short_id(&department.to_string(), 4),
                quote(name, 20)
            )
        })
        .collect();
    Ok((lines, total))
}

fn cases(
    store: &Store,
    org: OrgId,
    filter: &Filter,
    limit: u32,
) -> Result<(Vec<String>, u64), String> {
    let status = match filter.status.as_deref() {
        None => None,
        Some("open") => Some(RecordStatus::Open),
        Some("closed") => Some(RecordStatus::Closed),
        Some(other) => return Err(format!("invalid status `{other}`; use open or closed")),
    };
    let record_filter = RecordFilter {
        status,
        ..RecordFilter::default()
    };
    let (rows, total) = store
        .cases()
        .list_query(org, &record_filter, search_of(filter), limit)
        .map_err(|error| format!("could not query cases: {error}"))?;
    let now = store.now();
    let lines = rows
        .iter()
        .map(|case| {
            format!(
                "case:{} {} {} a:{} {} {}",
                case.id,
                case.status.as_text(),
                channel_short(&case.channel),
                short_id(&case.agent_id.to_string(), 8),
                quote(case.external_peer.as_deref().unwrap_or("-"), 12),
                age(now, case.opened_at)
            )
        })
        .collect();
    Ok((lines, total))
}

fn usage(
    store: &Store,
    org: OrgId,
    filter: &Filter,
    limit: u32,
) -> Result<(Vec<String>, u64), String> {
    let to = store.now();
    let from = to.saturating_sub(period_ms(filter.period.as_deref())?);
    let tokens = store
        .usage()
        .tokens(org, from, to)
        .map_err(|error| format!("could not query usage: {error}"))?;
    let mut rows = Vec::new();
    rows.push(format!(
        "usage:total turns={} in={} out={} cost={}",
        tokens.turn_count,
        tokens.total_input_tokens,
        tokens.total_output_tokens,
        tokens.total_cost_micros
    ));
    for day in &tokens.by_day {
        rows.push(format!(
            "usage:day:{} turns={} out={}",
            day.date, day.turn_count, day.output_tokens
        ));
    }
    for agent in &tokens.by_agent {
        rows.push(format!(
            "usage:agent:{} turns={} in={} out={}",
            agent.agent_id.as_deref().unwrap_or("none"),
            agent.turn_count,
            agent.input_tokens,
            agent.output_tokens
        ));
    }
    let total = u64::try_from(rows.len()).unwrap_or(u64::MAX);
    rows.truncate(usize::try_from(limit).unwrap_or(MAX_LIMIT as usize));
    Ok((rows, total))
}

fn period_ms(period: Option<&str>) -> Result<i64, String> {
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;
    let Some(text) = period.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(30 * DAY);
    };
    match text {
        "today" | "24h" => Ok(DAY),
        "7d" => Ok(7 * DAY),
        "30d" => Ok(30 * DAY),
        "90d" => Ok(90 * DAY),
        other => {
            let (number, unit) = if let Some(number) = other.strip_suffix('d') {
                (number, "d")
            } else if let Some(number) = other.strip_suffix('h') {
                (number, "h")
            } else {
                return Err("filter `period` accepts 24h, today, 7d, 30d or 90d".to_owned());
            };
            let value: i64 = number
                .parse()
                .map_err(|_| "filter `period` accepts 24h, today, 7d, 30d or 90d".to_owned())?;
            match unit {
                "d" if (1..=365).contains(&value) => Ok(value * DAY),
                "h" if (1..=720).contains(&value) => Ok(value * HOUR),
                _ => Err("filter `period` accepts 24h, today, 7d, 30d or 90d".to_owned()),
            }
        }
    }
}

fn status_of(text: Option<&str>) -> Result<Option<Status>, String> {
    match text {
        None => Ok(None),
        Some(value) => Status::from_text(value.trim())
            .map(Some)
            .map_err(|_| "invalid status; use active, inactive or archived".to_owned()),
    }
}

fn conversation_line(
    conversation: &Conversation,
    assignee: Option<&str>,
    caller: &str,
    now: i64,
) -> String {
    let department = conversation
        .target_department
        .map(|id| format!(" d:{}", short_id(&id.to_string(), 4)))
        .unwrap_or_default();
    let assignee = match assignee {
        Some(actor) if actor == caller => " me".to_owned(),
        Some(actor) => format!(" asg:{}", short_actor(actor)),
        None => String::new(),
    };
    let name = conversation
        .customer_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .or(conversation.external_peer.as_deref())
        .unwrap_or("-");
    let last = conversation
        .last_message_at
        .unwrap_or(conversation.updated_at);
    format!(
        "conv:{} {} {}{}{} {} {}",
        conversation.id,
        conversation.status.as_text(),
        channel_short(&conversation.channel),
        department,
        assignee,
        token_text(name, 10),
        age(now, last)
    )
}

fn token_text(text: &str, limit: usize) -> String {
    let clean: String = text
        .chars()
        .map(|character| {
            if character.is_whitespace() || character.is_control() {
                '_'
            } else {
                character
            }
        })
        .collect();
    clean.chars().take(limit).collect()
}

fn channel_short(channel: &str) -> &str {
    match channel {
        "whatsapp" => "wa",
        "matrix" => "mx",
        "email" => "em",
        "site" => "si",
        "cli" => "cl",
        "internal" => "in",
        "assistant" => "as",
        other => other,
    }
}

fn short_id(text: &str, size: usize) -> String {
    text.chars().take(size).collect()
}

fn short_actor(actor: &str) -> String {
    let name = actor.strip_prefix("user:").unwrap_or(actor);
    name.chars().take(12).collect()
}

fn quote(text: &str, limit: usize) -> String {
    let clean: String = text
        .chars()
        .map(|character| match character {
            '"' => '\'',
            value if value.is_control() => ' ',
            value => value,
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = clean.chars().take(limit).collect();
    format!("\"{cut}\"")
}

fn age(now: i64, at: i64) -> String {
    let minutes = now.saturating_sub(at).max(0) / 60_000;
    if minutes < 60 {
        format!("{minutes}m")
    } else if minutes < 24 * 60 {
        format!("{}h", minutes / 60)
    } else {
        format!("{}d", minutes / (24 * 60))
    }
}
