use super::TurnEngine;

impl TurnEngine {
    pub fn knowledge_search_enabled(&self) -> bool {
        self.search.is_some()
    }
}
