use poph_store::Page;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::ApiError;

#[doc = " Listing parameters common to every collection."]
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[schema(as = PageQuery)]
pub struct PageQuery {
    #[doc = " How many records to bring (1 to 200). Default 50."]
    pub limit: Option<u32>,
    #[doc = " Last id of the previous page."]
    pub cursor: Option<String>,
}

impl PageQuery {
    pub fn page(&self) -> Result<Page, ApiError> {
        let limit = self.limit.unwrap_or(50).clamp(1, 200);
        let after = match &self.cursor {
            Some(text) if !text.is_empty() => Some(text.parse::<uuid::Uuid>().map_err(|_| {
                ApiError::invalid("invalid cursor: use the `next_cursor` of the previous response")
                    .with_details(serde_json::json!({ "field": "cursor", "value": text }))
            })?),
            _ => None,
        };
        Ok(Page { after, limit })
    }
}

#[doc = " Page of results."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ListJson)]
pub struct ListJson<T> {
    #[doc = " The records of this page."]
    pub items: Vec<T>,
    #[doc = " Cursor for the next page; `null` when this is the last one."]
    pub next_cursor: Option<String>,
}

impl<T> ListJson<T> {
    pub fn is_empty() -> Self {
        Self {
            items: Vec::new(),
            next_cursor: None,
        }
    }
}

pub fn next_cursor<T, F>(items: &[T], limit: u32, id: F) -> Option<String>
where
    F: Fn(&T) -> String,
{
    if items.len() < limit as usize {
        return None;
    }
    items.last().map(id)
}
