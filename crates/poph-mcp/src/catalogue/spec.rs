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
    pub optional: bool,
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
            optional: false,
        }
    }

    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderArg {
    pub argument: String,
    pub header: String,
    pub description: Option<String>,
}

impl HeaderArg {
    pub fn new(argument: impl Into<String>, header: impl Into<String>) -> Self {
        Self {
            argument: argument.into(),
            header: header.into(),
            description: None,
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathVariant {
    pub argument: String,
    pub path_template: String,
    pub description: Option<String>,
}

impl PathVariant {
    pub fn new(argument: impl Into<String>, path_template: impl Into<String>) -> Self {
        Self {
            argument: argument.into(),
            path_template: path_template.into(),
            description: None,
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyArg {
    pub argument: String,
    pub field: String,
    pub preserve_null: bool,
    pub description: Option<String>,
}

impl BodyArg {
    pub fn new(argument: impl Into<String>) -> Self {
        let argument = argument.into();
        Self {
            field: argument.clone(),
            argument,
            preserve_null: false,
            description: None,
        }
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = field.into();
        self
    }

    pub fn preserve_null(mut self) -> Self {
        self.preserve_null = true;
        self
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraOperation {
    pub method: Method,
    pub path_template: String,
}

impl ExtraOperation {
    pub fn new(method: Method, path_template: impl Into<String>) -> Self {
        Self {
            method,
            path_template: path_template.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmationSpec {
    pub lead: String,
    pub preview_arguments: Vec<String>,
    pub preview_label: Option<String>,
}

impl ConfirmationSpec {
    pub fn new(lead: impl Into<String>) -> Self {
        Self {
            lead: lead.into(),
            preview_arguments: Vec::new(),
            preview_label: None,
        }
    }

    pub fn with_preview_argument(mut self, argument: impl Into<String>) -> Self {
        self.preview_arguments.push(argument.into());
        self
    }

    pub fn with_preview_label(mut self, label: impl Into<String>) -> Self {
        self.preview_label = Some(label.into());
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArgMapping {
    pub path: Vec<String>,
    pub query: Vec<String>,
    pub body: Vec<String>,
    pub body_args: Vec<BodyArg>,
    pub headers: Vec<HeaderArg>,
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

    pub fn with_body_args(mut self, arguments: impl IntoIterator<Item = BodyArg>) -> Self {
        self.body_args = arguments.into_iter().collect();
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

    pub fn with_headers(mut self, headers: impl IntoIterator<Item = HeaderArg>) -> Self {
        self.headers = headers.into_iter().collect();
        self
    }

    pub fn with_header(mut self, argument: impl Into<String>, header: impl Into<String>) -> Self {
        self.headers.push(HeaderArg::new(argument, header));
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
    pub image_field: Option<String>,
    pub image_note: Option<String>,
    pub redact_sensitive: bool,
    pub omitted_fields: Vec<String>,
}

impl ShapingHints {
    pub fn pagination(cursor_argument: impl Into<String>, cursor_field: impl Into<String>) -> Self {
        Self {
            cursor_field: Some(cursor_field.into()),
            cursor_argument: Some(cursor_argument.into()),
            ..Self::default()
        }
    }

    pub fn with_image_field(mut self, field: impl Into<String>) -> Self {
        self.image_field = Some(field.into());
        self
    }

    pub fn with_image_note(mut self, note: impl Into<String>) -> Self {
        self.image_note = Some(note.into());
        self
    }

    pub fn with_sensitive_redaction(mut self) -> Self {
        self.redact_sensitive = true;
        self
    }

    pub fn without_fields<I, S>(mut self, fields: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.omitted_fields = fields.into_iter().map(Into::into).collect();
        self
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
    pub path_variants: Vec<PathVariant>,
    pub destructive_hint: bool,
    pub extra_operations: Vec<ExtraOperation>,
    pub confirmation: Option<ConfirmationSpec>,
    pub raw_upload_body: bool,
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
            path_variants: Vec::new(),
            destructive_hint: false,
            extra_operations: Vec::new(),
            confirmation: None,
            raw_upload_body: false,
        }
    }

    pub fn with_raw_upload_body(mut self) -> Self {
        self.raw_upload_body = true;
        self
    }

    pub fn with_args(mut self, args: ArgMapping) -> Self {
        self.args = args;
        self
    }

    pub fn with_shaping(mut self, shaping: ShapingHints) -> Self {
        self.shaping = shaping;
        self
    }

    pub fn without_fields<I, S>(mut self, fields: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.shaping = self.shaping.without_fields(fields);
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

    pub fn with_path_variant(
        mut self,
        argument: impl Into<String>,
        path_template: impl Into<String>,
    ) -> Self {
        self.path_variants
            .push(PathVariant::new(argument, path_template));
        self
    }

    pub fn with_path_variant_description(mut self, description: impl Into<String>) -> Self {
        if let Some(variant) = self.path_variants.last_mut() {
            variant.description = Some(description.into());
        }
        self
    }

    pub fn with_destructive_hint(mut self) -> Self {
        self.destructive_hint = true;
        self
    }

    pub fn with_extra_operation(mut self, extra: ExtraOperation) -> Self {
        self.extra_operations.push(extra);
        self
    }

    pub fn with_confirmation(mut self, confirmation: ConfirmationSpec) -> Self {
        self.confirmation = Some(confirmation);
        self
    }

    pub fn operations(&self) -> impl Iterator<Item = (String, &str)> + '_ {
        self.path_templates()
            .map(move |template| (self.method.as_str().to_ascii_uppercase(), template))
            .chain(self.folded_operations.iter().map(|folded| {
                (
                    folded.method.as_str().to_ascii_uppercase(),
                    folded.path_template.as_str(),
                )
            }))
            .chain(self.extra_operations.iter().map(|extra| {
                (
                    extra.method.as_str().to_ascii_uppercase(),
                    extra.path_template.as_str(),
                )
            }))
    }

    pub fn annotations(&self) -> ToolAnnotations {
        let mut annotations = self.effect.annotations(Some(self.title.clone()));
        if self.destructive_hint {
            annotations.destructive_hint = Some(true);
        }
        annotations
    }

    pub fn path_templates(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.path_template.as_str()).chain(
            self.path_variants
                .iter()
                .map(|variant| variant.path_template.as_str()),
        )
    }

    pub fn supports_response_format(&self) -> bool {
        self.effect == Effect::Read
    }
}
