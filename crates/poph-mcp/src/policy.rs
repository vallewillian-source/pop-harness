use std::collections::BTreeSet;
use std::fmt;

use http::Method;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::catalogue::Catalogue;
use crate::catalogue::ResolvedTool;
use crate::catalogue::spec::{ToolSpec, Toolset};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    #[default]
    Read,
    Write,
    Admin,
    Platform,
}

impl Level {
    pub fn scope(self) -> Scope {
        match self {
            Level::Read => Scope::Read,
            Level::Write => Scope::Write,
            Level::Admin | Level::Platform => Scope::Admin,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Read => "read",
            Level::Write => "write",
            Level::Admin => "admin",
            Level::Platform => "platform",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "read" => Some(Level::Read),
            "write" => Some(Level::Write),
            "admin" => Some(Level::Admin),
            "platform" => Some(Level::Platform),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Read,
    Write,
    Admin,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Read => "mcp:read",
            Scope::Write => "mcp:write",
            Scope::Admin => "mcp:admin",
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalActions {
    #[default]
    ConfirmWhenSupported,
    AlwaysConfirm,
    Off,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Effective {
    pub level: Level,
    pub toolsets: BTreeSet<Toolset>,
    pub write_toolsets: BTreeSet<Toolset>,
    pub read_only: bool,
    pub external_actions: ExternalActions,
}

impl Default for Effective {
    fn default() -> Self {
        Self::for_level(Level::Read)
    }
}

impl Effective {
    pub fn for_level(level: Level) -> Self {
        Self {
            level,
            toolsets: Toolset::ALL.into_iter().collect(),
            write_toolsets: Toolset::ALL
                .into_iter()
                .filter(|toolset| toolset.default_writes_enabled())
                .collect(),
            read_only: false,
            external_actions: ExternalActions::default(),
        }
    }

    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    pub fn with_toolsets(mut self, toolsets: impl IntoIterator<Item = Toolset>) -> Self {
        self.toolsets = toolsets.into_iter().collect();
        self.write_toolsets = self
            .toolsets
            .iter()
            .copied()
            .filter(|toolset| toolset.default_writes_enabled())
            .collect();
        self
    }

    pub fn with_write_toolsets(
        mut self,
        write_toolsets: impl IntoIterator<Item = Toolset>,
    ) -> Self {
        self.write_toolsets = write_toolsets.into_iter().collect();
        self
    }

    pub fn with_external_actions(mut self, external_actions: ExternalActions) -> Self {
        self.external_actions = external_actions;
        self
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Denial {
    #[error("MCP is disabled for this organization")]
    OrgDisabled,
    #[error("toolset `{}` is disabled for this organization", .0.id())]
    ToolsetDisabled(Toolset),
    #[error("writes are disabled for toolset `{}`", .0.id())]
    ToolsetWritesDisabled(Toolset),
    #[error("insufficient scope: requires {0}")]
    InsufficientScope(Scope),
}

impl Denial {
    pub fn code(&self) -> &'static str {
        match self {
            Denial::OrgDisabled => "org_disabled",
            Denial::ToolsetDisabled(_) => "toolset_disabled",
            Denial::ToolsetWritesDisabled(_) => "toolset_writes_disabled",
            Denial::InsufficientScope(_) => "insufficient_scope",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmationDecision {
    NotRequired,
    Elicit,
    Refuse,
}

pub fn confirmation(
    spec: &ToolSpec,
    effective: &Effective,
    client_can_elicit: bool,
) -> ConfirmationDecision {
    if spec.effect != crate::catalogue::spec::Effect::External {
        return ConfirmationDecision::NotRequired;
    }
    match effective.external_actions {
        ExternalActions::Off => ConfirmationDecision::NotRequired,
        ExternalActions::ConfirmWhenSupported => {
            if client_can_elicit {
                ConfirmationDecision::Elicit
            } else {
                ConfirmationDecision::NotRequired
            }
        }
        ExternalActions::AlwaysConfirm => {
            if client_can_elicit {
                ConfirmationDecision::Elicit
            } else {
                ConfirmationDecision::Refuse
            }
        }
    }
}

pub fn required_level(spec: &ToolSpec) -> Level {
    if let Some(level) = spec.min_level {
        return level;
    }
    if spec.toolset == Toolset::Platform {
        return Level::Platform;
    }
    if spec.toolset == Toolset::Access {
        return Level::Admin;
    }
    match spec.method {
        Method::GET | Method::HEAD => Level::Read,
        _ => Level::Write,
    }
}

pub fn check_tool(spec: &ToolSpec, effective: &Effective, org_enabled: bool) -> Result<(), Denial> {
    if !org_enabled {
        return Err(Denial::OrgDisabled);
    }
    if !effective.toolsets.contains(&spec.toolset) {
        return Err(Denial::ToolsetDisabled(spec.toolset));
    }
    if spec.effect.is_write() && !effective.write_toolsets.contains(&spec.toolset) {
        return Err(Denial::ToolsetWritesDisabled(spec.toolset));
    }
    let required = required_level(spec);
    if effective.level < required || (effective.read_only && required > Level::Read) {
        return Err(Denial::InsufficientScope(required.scope()));
    }
    Ok(())
}

pub fn allowed<'a>(
    catalogue: &'a Catalogue,
    effective: &Effective,
    org_enabled: bool,
) -> Vec<&'a ResolvedTool> {
    catalogue
        .tools()
        .iter()
        .filter(|tool| check_tool(&tool.spec, effective, org_enabled).is_ok())
        .collect()
}
