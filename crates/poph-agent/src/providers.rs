use std::collections::BTreeMap;
use std::sync::Arc;

use poph_core::llm::{LlmError, LlmProvider};
use poph_types::VisionMode;

#[derive(Clone)]
pub struct ResolvedProvider {
    name: String,
    client: Arc<dyn LlmProvider>,
    model: String,
    vision: VisionMode,
}

impl ResolvedProvider {
    pub fn new(
        name: impl Into<String>,
        client: Arc<dyn LlmProvider>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            client,
            model: model.into(),
            vision: VisionMode::Auto,
        }
    }

    pub fn with_vision(mut self, vision: VisionMode) -> Self {
        self.vision = vision;
        self
    }

    pub fn vision(&self) -> VisionMode {
        self.vision
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn client(&self) -> Arc<dyn LlmProvider> {
        Arc::clone(&self.client)
    }

    pub fn model(&self) -> &str {
        &self.model
    }
}

impl std::fmt::Debug for ResolvedProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProvedorResolvido")
            .field("nome", &self.name)
            .field("modelo", &self.model)
            .finish_non_exhaustive()
    }
}

pub struct Providers {
    default: ResolvedProvider,
    named: BTreeMap<String, ResolvedProvider>,
}

impl Providers {
    pub fn new(default: ResolvedProvider, named: BTreeMap<String, ResolvedProvider>) -> Self {
        Self { default, named }
    }

    pub fn default(&self) -> &ResolvedProvider {
        &self.default
    }

    pub fn names(&self) -> Vec<String> {
        self.named.keys().cloned().collect()
    }

    pub fn resolver(&self, choice: &str) -> Result<ResolvedProvider, LlmError> {
        let choice = choice.trim();
        if choice.is_empty() || poph_types::llm_provider_accepted(choice) {
            return Ok(self.default.clone());
        }
        if let Some(provider) = self.named.get(choice) {
            return Ok(provider.clone());
        }
        let declared = self.names();
        let list = if declared.is_empty() {
            "no named provider configured".to_owned()
        } else {
            declared.join(", ")
        };
        Err(LlmError::Configuration(format!(
            "provider `{choice}` does not exist in this instance; use an empty value (the [llm] \
default) or one of [providers]: {list}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use poph_core::llm::{FakeProvider, FinishReason, Script};

    use super::*;

    fn fake(name: &str) -> Arc<dyn LlmProvider> {
        Arc::new(FakeProvider::with_scripts(vec![Script::Events(vec![
            poph_core::llm::LlmEvent::Text(name.to_owned()),
            poph_core::llm::LlmEvent::End(FinishReason::Completed),
        ])]))
    }

    fn registration() -> Providers {
        let default = ResolvedProvider::new("antigravity2api", fake("default"), "default-model");
        let mut named = BTreeMap::new();
        named.insert(
            "openai".to_owned(),
            ResolvedProvider::new("openai", fake("openai"), "gpt-de-teste"),
        );
        Providers::new(default, named)
    }

    #[test]
    fn empty_name_of_protocolo_caem_default() {
        let provider = registration();
        for choice in ["", "  ", "antigravity2api", "openai_compativel"] {
            let resolvido = provider.resolver(choice).expect("resolves to the default");
            assert_eq!(resolvido.name(), "antigravity2api");
            assert_eq!(resolvido.model(), "default-model");
        }
    }

    #[test]
    fn name_declared_returns_o_client_dele() {
        let provider = registration();
        let resolvido = provider.resolver("openai").expect("resolve o nomeado");
        assert_eq!(resolvido.name(), "openai");
        assert_eq!(resolvido.model(), "gpt-de-teste");
    }

    #[test]
    fn name_unknown_error_claro_with_disponiveis() {
        let provider = registration();
        let error = provider.resolver("inexistente").expect_err("recusa");
        let text = error.to_string();
        assert!(text.contains("inexistente"), "{text}");
        assert!(text.contains("openai"), "{text}");
    }
}
