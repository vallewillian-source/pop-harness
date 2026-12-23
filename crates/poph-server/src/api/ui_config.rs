use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use poph_types::config::{AuthMode, UiConfig, UiHelpConfig, UiLinkConfig, UiModuleConfig};
use serde::Serialize;
use utoipa::ToSchema;

use crate::state::ServerState;

#[doc = " Resolved `[ui]` configuration of the Console."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct UiConfigJson {
    #[doc = " Product name shown by the Console."]
    pub product_name: String,
    #[doc = " Absolute `http(s)` address of the logo, or empty for the built-in one."]
    pub logo_url: String,
    #[doc = " Absolute `http(s)` address of the external login, or empty for the built-in one."]
    pub login_url: String,
    #[doc = " Absolute `http(s)` address of the plans page linked from the signup screen, or empty when the deployment has none."]
    pub plans_url: String,
    #[doc = " Query parameter that carries the Console return address."]
    pub return_param: String,
    #[doc = " Query parameter that carries the token handed over by the external login."]
    pub token_param: String,
    #[doc = " Support text and address."]
    pub help: UiHelpJson,
    #[doc = " Theme tokens: token name to colour."]
    pub theme: BTreeMap<String, String>,
    #[doc = " Links rendered by the Console."]
    pub links: Vec<UiLinkJson>,
    #[doc = " `[auth].mode` of the server: `token`, `external` or `token+external`."]
    pub auth_mode: String,
    #[doc = " `[auth].pop_auth` of the server: the external identity offers the account screens."]
    pub pop_auth: bool,
    #[doc = " `[ui].pop_flow`: the Console mounts the opt-in POP Flow extension."]
    pub pop_flow: bool,
    #[doc = " `[ui].pop_flow_section`: rail section key of the POP Flow item; `management` places the item in the Management group, omitted keeps the default placement."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pop_flow_section: Option<String>,
    #[doc = " `[ui].pop_flow_label`: display label of the POP Flow item by locale, omitted keeps the Console default label."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pop_flow_label: Option<BTreeMap<String, String>>,
    #[doc = " `[ui].default_locale`: the Console default locale (`pt-BR` or `en-US`), empty when unset."]
    pub default_locale: String,
    #[doc = " Per-file size limit of conversation media (`[media] max_file_bytes`)."]
    pub max_file_bytes: u64,
    #[doc = " Generic Console modules of `[[ui.modules]]`; omitted when none is configured."]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<UiModuleJson>,
}

#[doc = " Support text and address of the Console."]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct UiHelpJson {
    #[doc = " Text of the support entry."]
    pub text: String,
    #[doc = " Absolute `http(s)` address of the support page."]
    pub url: String,
}

#[doc = " Link rendered by the Console."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct UiLinkJson {
    #[doc = " Label of the link."]
    pub label: String,
    #[doc = " Absolute `http(s)` address of the link."]
    pub url: String,
}

#[doc = " Generic Console module declared under `[[ui.modules]]`."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct UiModuleJson {
    #[doc = " Slug identifier of the module."]
    pub id: String,
    #[doc = " One path segment under `/orgs/:orgId/`."]
    pub route: String,
    #[doc = " Display label by locale; `en-US` is always present."]
    pub label: BTreeMap<String, String>,
    #[doc = " SofaUI icon name in kebab case, without the `Icon` prefix."]
    pub icon: String,
    #[doc = " Asset prefix of the form `/_<slug>/`."]
    pub assets: String,
    #[doc = " API prefix of the form `/v1/<slug>/`."]
    pub api: String,
    #[doc = " Credential kind of the module; only `session` is accepted."]
    pub credential: String,
    #[doc = " Rail section key of the module; `management` places the item in the Management group, omitted keeps the default placement."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

impl From<&UiConfig> for UiConfigJson {
    fn from(config: &UiConfig) -> Self {
        Self {
            product_name: config.product_name.clone(),
            logo_url: config.logo_url.clone(),
            login_url: config.login_url.clone(),
            plans_url: config.plans_url.clone(),
            return_param: config.return_param.clone(),
            token_param: config.token_param.clone(),
            help: UiHelpJson::from(&config.help),
            theme: config.theme.clone(),
            links: config.links.iter().map(UiLinkJson::from).collect(),
            auth_mode: auth_mode_name(AuthMode::default()).to_owned(),
            pop_auth: false,
            pop_flow: config.pop_flow,
            pop_flow_section: config.pop_flow_section.clone(),
            pop_flow_label: config.pop_flow_label.clone(),
            default_locale: config.default_locale.clone(),
            max_file_bytes: poph_types::config::MEDIA_DEFAULT_MAX_FILE_BYTES,
            modules: config.modules.iter().map(UiModuleJson::from).collect(),
        }
    }
}

impl UiConfigJson {
    #[must_use]
    pub fn with_auth_mode(mut self, mode: AuthMode) -> Self {
        auth_mode_name(mode).clone_into(&mut self.auth_mode);
        self
    }

    #[must_use]
    pub fn with_pop_auth(mut self, pop_auth: bool) -> Self {
        self.pop_auth = pop_auth;
        self
    }

    #[must_use]
    pub fn with_max_file_bytes(mut self, max_file_bytes: u64) -> Self {
        self.max_file_bytes = max_file_bytes;
        self
    }
}

fn auth_mode_name(mode: AuthMode) -> &'static str {
    match mode {
        AuthMode::Token => "token",
        AuthMode::External => "external",
        AuthMode::TokenAndExternal => "token+external",
    }
}

impl From<&UiHelpConfig> for UiHelpJson {
    fn from(config: &UiHelpConfig) -> Self {
        Self {
            text: config.text.clone(),
            url: config.url.clone(),
        }
    }
}

impl From<&UiLinkConfig> for UiLinkJson {
    fn from(config: &UiLinkConfig) -> Self {
        Self {
            label: config.label.clone(),
            url: config.url.clone(),
        }
    }
}

impl From<&UiModuleConfig> for UiModuleJson {
    fn from(config: &UiModuleConfig) -> Self {
        Self {
            id: config.id.clone(),
            route: config.route.clone(),
            label: config.label.clone(),
            icon: config.icon.clone(),
            assets: config.assets.clone(),
            api: config.api.clone(),
            credential: config.credential.clone(),
            section: config.section.clone(),
        }
    }
}

#[doc = " `GET /admin/v1/ui-config` — the resolved `[ui]` configuration, without authentication."]
#[utoipa::path(
    get,
    path = "/admin/v1/ui-config",
    tag = "operation",
    operation_id = "operation_ui_config",
    responses((status = 200, description = "Resolved `[ui]` configuration of the Console", body = UiConfigJson))
)]
pub async fn show(State(state): State<ServerState>) -> Json<UiConfigJson> {
    Json(
        UiConfigJson::from(&state.config.ui)
            .with_auth_mode(state.config.auth.mode)
            .with_pop_auth(state.config.auth.pop_auth)
            .with_max_file_bytes(state.media_limit()),
    )
}

#[cfg(test)]
mod tests {
    use super::{UiConfigJson, UiLinkJson, UiModuleJson};
    use poph_types::config::{UiConfig, UiHelpConfig, UiLinkConfig, UiModuleConfig};
    use serde_json::json;

    #[test]
    fn defaults_keep_the_published_shape() {
        let body = serde_json::to_value(UiConfigJson::from(&UiConfig::default())).expect("json");
        assert_eq!(
            body,
            json!({
                "product_name": "POP Harness",
                "logo_url": "",
                "login_url": "",
                "plans_url": "",
                "return_param": "return_to",
                "token_param": "token",
                "help": { "text": "", "url": "" },
                "theme": {},
                "links": [],
                "auth_mode": "token",
                "pop_auth": false,
                "pop_flow": false,
                "default_locale": "",
                "max_file_bytes": 104_857_600
            })
        );
    }

    #[test]
    fn the_file_limit_follows_the_configuration_value() {
        let base = UiConfigJson::from(&UiConfig::default());
        assert_eq!(base.max_file_bytes, 104_857_600);
        assert_eq!(base.with_max_file_bytes(4096).max_file_bytes, 4096);
    }

    #[test]
    fn the_auth_mode_names_follow_the_configuration_values() {
        use poph_types::config::AuthMode;
        let base = UiConfigJson::from(&UiConfig::default());
        assert_eq!(
            base.clone().with_auth_mode(AuthMode::Token).auth_mode,
            "token"
        );
        assert_eq!(
            base.clone().with_auth_mode(AuthMode::External).auth_mode,
            "external"
        );
        assert_eq!(
            base.with_auth_mode(AuthMode::TokenAndExternal).auth_mode,
            "token+external"
        );
    }

    #[test]
    fn the_pop_auth_flag_follows_the_configuration_value() {
        let base = UiConfigJson::from(&UiConfig::default());
        assert!(!base.pop_auth);
        assert!(base.with_pop_auth(true).pop_auth);
    }

    #[test]
    fn the_pop_flow_flag_follows_the_configuration_value() {
        let mut config = UiConfig::default();
        assert!(!UiConfigJson::from(&config).pop_flow);
        config.pop_flow = true;
        assert!(UiConfigJson::from(&config).pop_flow);
    }

    #[test]
    fn every_configured_value_reaches_the_response() {
        let config = UiConfig {
            product_name: "POP Atende".to_owned(),
            logo_url: "https://cdn.example.com/logo.svg".to_owned(),
            login_url: "https://auth.example.com/login".to_owned(),
            plans_url: "https://example.com/plans".to_owned(),
            return_param: "return_to".to_owned(),
            token_param: "access_token".to_owned(),
            help: UiHelpConfig {
                text: "Talk to our support team".to_owned(),
                url: "https://help.example.com".to_owned(),
            },
            theme: [("accent".to_owned(), "#0af".to_owned())]
                .into_iter()
                .collect(),
            links: vec![UiLinkConfig {
                label: "Docs".to_owned(),
                url: "https://docs.example.com".to_owned(),
            }],
            pop_flow: true,
            pop_flow_section: Some("management".to_owned()),
            pop_flow_label: Some(
                [
                    ("en-US".to_owned(), "Example Flows".to_owned()),
                    ("pt-BR".to_owned(), "Exemplo".to_owned()),
                ]
                .into_iter()
                .collect(),
            ),
            default_locale: "pt-BR".to_owned(),
            modules: vec![{
                let mut module = UiModuleConfig::new(
                    "example-module",
                    "example",
                    [
                        ("en-US".to_owned(), "Example".to_owned()),
                        ("pt-BR".to_owned(), "Exemplo".to_owned()),
                    ]
                    .into_iter()
                    .collect(),
                    "grid",
                    "/_example-module/",
                    "/v1/example-module/",
                );
                module.section = Some("management".to_owned());
                module
            }],
        };
        let body = UiConfigJson::from(&config);
        assert_eq!(body.product_name, "POP Atende");
        assert_eq!(body.logo_url, "https://cdn.example.com/logo.svg");
        assert_eq!(body.login_url, "https://auth.example.com/login");
        assert_eq!(body.plans_url, "https://example.com/plans");
        assert_eq!(body.return_param, "return_to");
        assert_eq!(body.token_param, "access_token");
        assert_eq!(body.help.text, "Talk to our support team");
        assert_eq!(body.help.url, "https://help.example.com");
        assert_eq!(body.theme.get("accent"), Some(&"#0af".to_owned()));
        assert_eq!(
            body.links,
            vec![UiLinkJson {
                label: "Docs".to_owned(),
                url: "https://docs.example.com".to_owned(),
            }]
        );
        assert!(body.pop_flow);
        assert_eq!(body.pop_flow_section, Some("management".to_owned()));
        assert_eq!(
            body.pop_flow_label,
            Some(
                [
                    ("en-US".to_owned(), "Example Flows".to_owned()),
                    ("pt-BR".to_owned(), "Exemplo".to_owned()),
                ]
                .into_iter()
                .collect()
            )
        );
        assert_eq!(body.default_locale, "pt-BR");
        assert_eq!(
            body.modules,
            vec![UiModuleJson {
                id: "example-module".to_owned(),
                route: "example".to_owned(),
                label: [
                    ("en-US".to_owned(), "Example".to_owned()),
                    ("pt-BR".to_owned(), "Exemplo".to_owned()),
                ]
                .into_iter()
                .collect(),
                icon: "grid".to_owned(),
                assets: "/_example-module/".to_owned(),
                api: "/v1/example-module/".to_owned(),
                credential: "session".to_owned(),
                section: Some("management".to_owned()),
            }]
        );
    }

    #[test]
    fn an_unset_default_locale_is_published_empty() {
        assert_eq!(UiConfigJson::from(&UiConfig::default()).default_locale, "");
    }

    #[test]
    fn a_module_without_a_section_omits_the_field() {
        let config = UiConfig {
            modules: vec![UiModuleConfig::new(
                "example-module",
                "example",
                [("en-US".to_owned(), "Example".to_owned())]
                    .into_iter()
                    .collect(),
                "grid",
                "/_example-module/",
                "/v1/example-module/",
            )],
            ..UiConfig::default()
        };
        let body = UiConfigJson::from(&config);
        assert_eq!(body.modules[0].section, None);
        let text = serde_json::to_string(&body).expect("json");
        assert!(!text.contains("\"section\""), "body: {text}");
    }

    #[test]
    fn pop_flow_overrides_are_omitted_when_none_is_configured() {
        let body = UiConfigJson::from(&UiConfig::default());
        assert_eq!(body.pop_flow_section, None);
        assert_eq!(body.pop_flow_label, None);
        let text = serde_json::to_string(&body).expect("json");
        assert!(!text.contains("pop_flow_section"), "body: {text}");
        assert!(!text.contains("pop_flow_label"), "body: {text}");
    }

    #[test]
    fn modules_are_omitted_when_none_is_configured() {
        let body = UiConfigJson::from(&UiConfig::default());
        assert!(body.modules.is_empty());
        let text = serde_json::to_string(&body).expect("json");
        assert!(!text.contains("\"modules\""), "body: {text}");
    }

    #[test]
    fn empty_links_are_published_as_an_array() {
        let text = serde_json::to_string(&UiConfigJson::from(&UiConfig::default())).expect("json");
        assert!(text.contains("\"links\":[]"), "body: {text}");
    }
}
