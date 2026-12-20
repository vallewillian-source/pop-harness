use std::fmt;

use http::Method;
use rmcp::model::ToolAnnotations;
use serde::{Deserialize, Serialize};

use crate::policy::Level;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Toolset {
    Org,
    Platform,
    Inbox,
    Internal,
    Agents,
    AgentTesting,
    Knowledge,
    Catalog,
    Team,
    Channels,
    Flows,
    Cases,
    Analytics,
    Events,
    Access,
}

impl Toolset {
    pub const ALL: [Toolset; 15] = [
        Toolset::Org,
        Toolset::Platform,
        Toolset::Inbox,
        Toolset::Internal,
        Toolset::Agents,
        Toolset::AgentTesting,
        Toolset::Knowledge,
        Toolset::Catalog,
        Toolset::Team,
        Toolset::Channels,
        Toolset::Flows,
        Toolset::Cases,
        Toolset::Analytics,
        Toolset::Events,
        Toolset::Access,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Toolset::Org => "org",
            Toolset::Platform => "platform",
            Toolset::Inbox => "inbox",
            Toolset::Internal => "internal",
            Toolset::Agents => "agents",
            Toolset::AgentTesting => "agent_testing",
            Toolset::Knowledge => "knowledge",
            Toolset::Catalog => "catalog",
            Toolset::Team => "team",
            Toolset::Channels => "channels",
            Toolset::Flows => "flows",
            Toolset::Cases => "cases",
            Toolset::Analytics => "analytics",
            Toolset::Events => "events",
            Toolset::Access => "access",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|toolset| toolset.id() == id)
    }

    pub fn description(self) -> &'static str {
        match self {
            Toolset::Org => "Instance and organization status, settings and channel manifests",
            Toolset::Platform => "Platform-wide organization and cluster administration",
            Toolset::Inbox => "Customer conversations: reading, replying, reactions and lifecycle",
            Toolset::Internal => "Internal chat between attendants",
            Toolset::Agents => "Agents, instructions, flows, knowledge links, avatar and files",
            Toolset::AgentTesting => {
                "Test chats that run the agent with the configured model and may incur model cost"
            }
            Toolset::Knowledge => "Knowledge groups and items",
            Toolset::Catalog => "Products and categories",
            Toolset::Team => "Departments, members and invites",
            Toolset::Channels => "Channel integrations, WhatsApp pairing and Matrix",
            Toolset::Flows => "Flow scripts, validation, publication, revisions and runs",
            Toolset::Cases => "Interaction cases, flow actions and closing",
            Toolset::Analytics => "Usage, SLA and conversation analytics",
            Toolset::Events => "Organization event polling",
            Toolset::Access => "Access keys listing and revocation",
        }
    }

    pub fn default_enabled(self) -> bool {
        !matches!(self, Toolset::AgentTesting)
    }

    pub fn default_writes_enabled(self) -> bool {
        !matches!(
            self,
            Toolset::Inbox
                | Toolset::Agents
                | Toolset::Knowledge
                | Toolset::Catalog
                | Toolset::Team
                | Toolset::Channels
                | Toolset::Flows
                | Toolset::Cases
        )
    }
}

impl fmt::Display for Toolset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Read,
    Write,
    Destructive,
    External,
}

impl Effect {
    pub fn is_read(self) -> bool {
        matches!(self, Effect::Read)
    }

    pub fn is_write(self) -> bool {
        !self.is_read()
    }

    pub fn annotations(self, title: Option<String>) -> ToolAnnotations {
        let (read_only, destructive, idempotent, open_world) = match self {
            Effect::Read => (true, false, true, false),
            Effect::Write => (false, false, false, false),
            Effect::Destructive => (false, true, false, false),
            Effect::External => (false, false, false, true),
        };
        let mut annotations = ToolAnnotations::new()
            .read_only(read_only)
            .destructive(destructive)
            .idempotent(idempotent)
            .open_world(open_world);
        annotations.title = title;
        annotations
    }
}

impl fmt::Display for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Effect::Read => "read",
            Effect::Write => "write",
            Effect::Destructive => "destructive",
            Effect::External => "external",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadArg {
    pub argument: String,
    pub part_name: String,
    pub filename_argument: Option<String>,
    pub content_type_argument: Option<String>,
    pub default_filename: Option<String>,
    pub default_content_type: Option<String>,
}

impl UploadArg {
    pub fn new(argument: impl Into<String>, part_name: impl Into<String>) -> Self {
        Self {
            argument: argument.into(),
            part_name: part_name.into(),
            filename_argument: Some("filename".to_string()),
            content_type_argument: Some("content_type".to_string()),
            default_filename: None,
            default_content_type: None,
        }
    }

    pub fn with_filename_argument(mut self, argument: impl Into<String>) -> Self {
        self.filename_argument = Some(argument.into());
        self
    }

    pub fn with_content_type_argument(mut self, argument: impl Into<String>) -> Self {
        self.content_type_argument = Some(argument.into());
        self
    }

    pub fn with_default_filename(mut self, filename: impl Into<String>) -> Self {
        self.default_filename = Some(filename.into());
        self
    }

    pub fn with_default_content_type(mut self, content_type: impl Into<String>) -> Self {
        self.default_content_type = Some(content_type.into());
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArgMapping {
    pub path: Vec<String>,
    pub query: Vec<String>,
    pub body: Vec<String>,
    pub upload: Vec<UploadArg>,
    pub if_match: Option<String>,
}

impl ArgMapping {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_path<I, S>(mut self, arguments: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.path = arguments.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_query<I, S>(mut self, arguments: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.query = arguments.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_body<I, S>(mut self, arguments: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.body = arguments.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_upload(mut self, uploads: impl IntoIterator<Item = UploadArg>) -> Self {
        self.upload = uploads.into_iter().collect();
        self
    }

    pub fn with_if_match(mut self, argument: impl Into<String>) -> Self {
        self.if_match = Some(argument.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoldedOperation {
    pub method: Method,
    pub path_template: String,
    pub merge_field: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShapingHints {
    pub cursor_field: Option<String>,
    pub cursor_argument: Option<String>,
}

impl ShapingHints {
    pub fn pagination(cursor_argument: impl Into<String>, cursor_field: impl Into<String>) -> Self {
        Self {
            cursor_field: Some(cursor_field.into()),
            cursor_argument: Some(cursor_argument.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: String,
    pub title: String,
    pub description: String,
    pub toolset: Toolset,
    pub method: Method,
    pub path_template: String,
    pub args: ArgMapping,
    pub effect: Effect,
    pub min_level: Option<Level>,
    pub shaping: ShapingHints,
    pub concise_fields: Vec<String>,
    pub untrusted_fields: Vec<String>,
    pub folded_operations: Vec<FoldedOperation>,
}

impl ToolSpec {
    pub fn new(
        name: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        toolset: Toolset,
        method: Method,
        path_template: impl Into<String>,
        effect: Effect,
    ) -> Self {
        Self {
            name: name.into(),
            title: title.into(),
            description: description.into(),
            toolset,
            method,
            path_template: path_template.into(),
            args: ArgMapping::default(),
            effect,
            min_level: None,
            shaping: ShapingHints::default(),
            concise_fields: Vec::new(),
            untrusted_fields: Vec::new(),
            folded_operations: Vec::new(),
        }
    }

    pub fn with_args(mut self, args: ArgMapping) -> Self {
        self.args = args;
        self
    }

    pub fn with_shaping(mut self, shaping: ShapingHints) -> Self {
        self.shaping = shaping;
        self
    }

    pub fn with_concise_fields<I, S>(mut self, fields: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.concise_fields = fields.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_untrusted_fields<I, S>(mut self, fields: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.untrusted_fields = fields.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_min_level(mut self, level: Level) -> Self {
        self.min_level = Some(level);
        self
    }

    pub fn with_folded_read(
        mut self,
        path_template: impl Into<String>,
        field: impl Into<String>,
    ) -> Self {
        self.folded_operations.push(FoldedOperation {
            method: Method::GET,
            path_template: path_template.into(),
            merge_field: Some(field.into()),
        });
        self
    }

    pub fn with_covered_operation(
        mut self,
        method: Method,
        path_template: impl Into<String>,
    ) -> Self {
        self.folded_operations.push(FoldedOperation {
            method,
            path_template: path_template.into(),
            merge_field: None,
        });
        self
    }

    pub fn annotations(&self) -> ToolAnnotations {
        self.effect.annotations(Some(self.title.clone()))
    }

    pub fn supports_response_format(&self) -> bool {
        self.effect == Effect::Read
    }
}
