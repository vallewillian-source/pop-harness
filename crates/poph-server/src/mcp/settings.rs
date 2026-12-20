use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use poph_mcp::catalogue::spec::Toolset;
use poph_mcp::policy::{Effective, ExternalActions, Level};
use poph_mcp::server::{RequestSettings, SettingsSource};
use poph_store::{ExternalActions as StoreExternalActions, OrgMcpSettings, Store};
use poph_types::OrgId;
use rmcp::RoleServer;
use rmcp::service::RequestContext;
use serde_json::Value;

use super::auth::McpRequestContext;
use crate::state::ServerState;

const SETTINGS_TTL: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgSettingsView {
    pub enabled: bool,
    pub toolsets: BTreeSet<Toolset>,
    pub write_toolsets: BTreeSet<Toolset>,
    pub external_actions: ExternalActions,
}

fn default_toolsets() -> BTreeSet<Toolset> {
    Toolset::ALL
        .into_iter()
        .filter(|toolset| toolset.default_enabled())
        .collect()
}

fn default_write_toolsets() -> BTreeSet<Toolset> {
    default_toolsets()
        .into_iter()
        .filter(|toolset| toolset.default_writes_enabled())
        .collect()
}

impl OrgSettingsView {
    pub(crate) fn disabled() -> Self {
        Self {
            enabled: false,
            toolsets: default_toolsets(),
            write_toolsets: default_write_toolsets(),
            external_actions: ExternalActions::default(),
        }
    }
}

fn map_external_actions(policy: StoreExternalActions) -> ExternalActions {
    match policy {
        StoreExternalActions::ConfirmWhenSupported => ExternalActions::ConfirmWhenSupported,
        StoreExternalActions::AlwaysConfirm => ExternalActions::AlwaysConfirm,
        StoreExternalActions::Off => ExternalActions::Off,
    }
}

fn explicit_writes(map: &serde_json::Map<String, Value>) -> Option<bool> {
    map.get("writes")
        .and_then(Value::as_bool)
        .or_else(|| map.get("writes_enabled").and_then(Value::as_bool))
        .or_else(|| map.get("write").and_then(Value::as_bool))
        .or_else(|| map.get("write_enabled").and_then(Value::as_bool))
        .or_else(|| map.get("allow_writes").and_then(Value::as_bool))
        .or_else(|| {
            map.get("read_only")
                .and_then(Value::as_bool)
                .map(|read_only| !read_only)
        })
}

pub(crate) fn parse_toolsets(raw: &str) -> (BTreeSet<Toolset>, BTreeSet<Toolset>) {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return (BTreeSet::new(), BTreeSet::new());
    };
    if items.is_empty() {
        return (default_toolsets(), default_write_toolsets());
    }
    let mut selected = BTreeSet::new();
    let mut writes = BTreeSet::new();
    for item in items {
        match item {
            Value::String(id) => {
                if let Some(toolset) = Toolset::from_id(&id) {
                    selected.insert(toolset);
                    writes.insert(toolset);
                }
            }
            Value::Object(map) => {
                let enabled = map.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                if !enabled {
                    continue;
                }
                let id = map.get("id").and_then(Value::as_str);
                if let Some(toolset) = id.and_then(Toolset::from_id) {
                    selected.insert(toolset);
                    let allow_writes =
                        explicit_writes(&map).unwrap_or_else(|| toolset.default_writes_enabled());
                    if allow_writes {
                        writes.insert(toolset);
                    }
                }
            }
            _ => {}
        }
    }
    (selected, writes)
}

pub(crate) fn view_for_row(row: Option<&OrgMcpSettings>) -> OrgSettingsView {
    match row {
        Some(row) => {
            let (toolsets, write_toolsets) = parse_toolsets(&row.toolsets_json);
            OrgSettingsView {
                enabled: row.enabled,
                toolsets,
                write_toolsets,
                external_actions: map_external_actions(row.external_actions),
            }
        }
        None => OrgSettingsView::disabled(),
    }
}

fn load_view(store: &Store, org: OrgId) -> OrgSettingsView {
    match store.mcp_settings().get(org) {
        Ok(row) => view_for_row(row.as_ref()),
        Err(error) => {
            tracing::warn!(
                error = %error,
                org = %org,
                "could not read the MCP settings; treating the organization as disabled"
            );
            OrgSettingsView::disabled()
        }
    }
}

struct CachedSettings {
    view: OrgSettingsView,
    loaded: Instant,
}

#[derive(Default)]
pub struct SettingsCache {
    entries: Mutex<HashMap<OrgId, CachedSettings>>,
    generation: AtomicU64,
}

impl SettingsCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn invalidate(&self, org: OrgId) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        entries.remove(&org);
    }

    pub fn invalidate_all(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        entries.clear();
    }

    pub fn get_or_load(&self, store: &Store, org: OrgId) -> OrgSettingsView {
        {
            let entries = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = entries.get(&org)
                && entry.loaded.elapsed() < SETTINGS_TTL
            {
                return entry.view.clone();
            }
        }
        let generation = self.generation.load(Ordering::Acquire);
        let view = load_view(store, org);
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.generation.load(Ordering::Acquire) == generation {
            entries.insert(
                org,
                CachedSettings {
                    view: view.clone(),
                    loaded: Instant::now(),
                },
            );
        }
        view
    }
}

#[derive(Clone)]
pub struct McpSettingsSource {
    state: ServerState,
}

impl McpSettingsSource {
    pub fn new(state: ServerState) -> Self {
        Self { state }
    }

    fn disabled_settings() -> RequestSettings {
        RequestSettings::new(Effective::for_level(Level::Read)).enabled(false)
    }

    fn settings_for_context(&self, context: &McpRequestContext) -> RequestSettings {
        match context.identity.org() {
            Some(org) => {
                let view = self
                    .state
                    .mcp_settings_cache()
                    .get_or_load(&self.state.store, org);
                let mut effective = Effective::for_level(context.level)
                    .with_external_actions(view.external_actions);
                effective.toolsets = match context.filters.toolsets.as_ref() {
                    Some(selected) => view.toolsets.intersection(selected).copied().collect(),
                    None => view.toolsets.clone(),
                };
                effective.write_toolsets = match context.filters.toolsets.as_ref() {
                    Some(selected) => view
                        .write_toolsets
                        .intersection(selected)
                        .copied()
                        .collect(),
                    None => view.write_toolsets.clone(),
                };
                effective.read_only = context.filters.read_only;
                RequestSettings {
                    enabled: view.enabled,
                    effective,
                    org_id: Some(org.to_string()),
                    authorization: Some(context.authorization.clone()),
                    actor: context.actor_id.clone(),
                    actor_kind: context.actor_kind.to_owned(),
                    platform_authority: context.platform_authority,
                    url_toolsets: context.filters.toolsets.clone(),
                }
            }
            None => {
                let mut effective = Effective::for_level(context.level);
                let base = default_toolsets();
                let base_writes = default_write_toolsets();
                effective.toolsets = match context.filters.toolsets.as_ref() {
                    Some(selected) => base.intersection(selected).copied().collect(),
                    None => base,
                };
                effective.write_toolsets = match context.filters.toolsets.as_ref() {
                    Some(selected) => base_writes.intersection(selected).copied().collect(),
                    None => base_writes,
                };
                effective.read_only = context.filters.read_only;
                RequestSettings {
                    enabled: context.platform_authority,
                    effective,
                    org_id: None,
                    authorization: Some(context.authorization.clone()),
                    actor: context.actor_id.clone(),
                    actor_kind: context.actor_kind.to_owned(),
                    platform_authority: context.platform_authority,
                    url_toolsets: context.filters.toolsets.clone(),
                }
            }
        }
    }
}

impl SettingsSource for McpSettingsSource {
    fn settings(&self) -> RequestSettings {
        Self::disabled_settings()
    }

    fn settings_for(&self, context: &RequestContext<RoleServer>) -> RequestSettings {
        let Some(parts) = context.extensions.get::<axum::http::request::Parts>() else {
            return Self::disabled_settings();
        };
        let Some(request) = parts.extensions.get::<McpRequestContext>() else {
            return Self::disabled_settings();
        };
        self.settings_for_context(request)
    }

    fn resolve_org(
        &self,
        settings: &RequestSettings,
        explicit_org: Option<&str>,
    ) -> RequestSettings {
        if settings.org_id.is_some() || !settings.platform_authority {
            return settings.clone();
        }
        let Some(org_text) = explicit_org else {
            return settings.clone();
        };
        let Ok(org) = org_text.parse::<OrgId>() else {
            return settings.clone();
        };
        let view = self
            .state
            .mcp_settings_cache()
            .get_or_load(&self.state.store, org);
        let mut next = settings.clone();
        next.org_id = Some(org.to_string());
        next.enabled = view.enabled;
        next.effective.external_actions = view.external_actions;
        next.effective.toolsets = match settings.url_toolsets.as_ref() {
            Some(selected) => view.toolsets.intersection(selected).copied().collect(),
            None => view.toolsets.clone(),
        };
        next.effective.write_toolsets = match settings.url_toolsets.as_ref() {
            Some(selected) => view
                .write_toolsets
                .intersection(selected)
                .copied()
                .collect(),
            None => view.write_toolsets.clone(),
        };
        next
    }
}
