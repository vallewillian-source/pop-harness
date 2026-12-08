use std::collections::HashMap;
use std::path::Path;

use poph_types::{AgentId, OrgId, ProductCategoryId};
use rusqlite::{OptionalExtension, Row, named_params, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{Agent, AgentChange, NewAgent, Page, Status};
use crate::repos::{
    belongs, column_id, column_status, column_u32, column_u64, conflict_or_missing, id_optional,
};

pub fn agents_by_provider_at(path: &Path) -> TransitionOutcome<Vec<(String, u64)>> {
    let conn = crate::connection::open_for_read(path)?;
    let mut statement = conn.prepare(
        "SELECT provider, COUNT(*) FROM agents WHERE slug <> ?1 GROUP BY provider ORDER BY provider",
    )?;
    let rows = statement.query_map(params![SLUG_RESERVED_AGENT], |row| {
        let name: String = row.get(0)?;
        let total: i64 = row.get(1)?;
        Ok((name, total.max(0) as u64))
    })?;
    let mut count = Vec::new();
    for row in rows {
        count.push(row?);
    }
    Ok(count)
}

const FIELDS_AGENT: &[(&str, &str)] = &[
    ("name", "name"),
    ("status", "status"),
    ("agent_type", "type"),
    ("category", "category"),
    ("human_handoff_enabled", "handoff"),
    ("provider", "provider"),
    ("model", "model"),
    ("temperature", "temperature"),
    ("max_output_tokens", "max_output_tokens"),
    ("max_context_tokens", "max_context_tokens"),
    ("max_tool_rounds", "max_tool_rounds"),
    ("max_tool_calls_per_message", "max_tool_calls"),
    ("rag_top_k", "rag_top_k"),
    ("rag_min_score", "rag_min_score"),
];

const COLUMNS: &str = "id, org_id, name, slug, description, status, kind, agent_type, category,
    default_department_id, human_handoff_enabled, human_handoff_department_id,
    provider, model, temperature, max_output_tokens,
    max_context_messages, max_context_tokens,
    max_tool_rounds, max_tool_calls_per_message,
    rag_top_k, rag_min_score, jev_json, version, created_at, updated_at";

pub const SLUG_RESERVED_AGENT: &str = "internal-chat";

pub struct Agents<'a>(pub(crate) &'a Store);

impl Agents<'_> {
    pub fn create(&self, org: OrgId, new: NewAgent) -> TransitionOutcome<Agent> {
        let id = AgentId::generate();
        let now = self.0.now();
        let text_id = id.to_string();
        let text_org = org.to_string();
        self.0.write(move |conn| {
            if let Some(department) = new.default_department {
                belongs(
                    conn,
                    "departments",
                    "department",
                    &text_org,
                    &department.to_string(),
                )?;
            }
            conn.execute(
                "INSERT INTO agents (
                    id, org_id, name, slug, description, status, kind, agent_type, category,
                    default_department_id, human_handoff_enabled, human_handoff_department_id,
                    provider, model, temperature, max_output_tokens,
                    max_context_messages, max_context_tokens,
                    max_tool_rounds, max_tool_calls_per_message,
                    rag_top_k, rag_min_score, jev_json, version, created_at, updated_at
                 ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, 'active', ?6, ?7, ?8,
                    ?9, 0, NULL,
                    ?10, ?11, ?12, ?13,
                    30, ?14,
                    ?15, ?16,
                    ?17, ?18, '{}', 1, ?19, ?19
                 )",
                params![
                    text_id,
                    text_org,
                    new.name,
                    new.slug,
                    new.description,
                    new.kind,
                    new.agent_type,
                    new.category,
                    new.default_department.map(|dep| dep.to_string()),
                    new.provider,
                    new.model,
                    new.temperature,
                    new.max_output_tokens,
                    new.max_context_tokens,
                    new.max_tool_rounds,
                    new.max_tools_per_message,
                    new.rag_top_k,
                    new.rag_cutoff,
                    now
                ],
            )
            .map_err(|error| StoreError::from_write_with("slug", FIELDS_AGENT, error))?;
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn get(&self, org: OrgId, id: AgentId) -> TransitionOutcome<Agent> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let located = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM agents WHERE id = ?1 AND org_id = ?2"),
                params![text_id, text_org],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(located, "agent", &id.to_string())
    }

    pub fn by_slug(&self, org: OrgId, slug: &str) -> TransitionOutcome<Agent> {
        let text_org = org.to_string();
        let procurado = slug.to_owned();
        let label = slug.to_owned();
        let located = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM agents WHERE org_id = ?1 AND slug = ?2"),
                params![text_org, procurado],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(located, "agent", &format!("slug `{label}`"))
    }

    pub fn version(&self, org: OrgId, id: AgentId) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let found = self.0.read(move |conn| {
            conn.query_row(
                "SELECT version FROM agents WHERE id = ?1 AND org_id = ?2",
                params![text_id, text_org],
                |row| column_u64(row, 0),
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(found, "agent", &id.to_string())
    }

    pub fn list(&self, org: OrgId, page: Page) -> TransitionOutcome<Vec<Agent>> {
        let text_org = org.to_string();
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM agents
                  WHERE org_id = ?1 AND slug <> ?2 AND (?3 IS NULL OR id > ?3)
                  ORDER BY id LIMIT ?4"
            ))?;
            let rows =
                statement.query_map(params![text_org, SLUG_RESERVED_AGENT, after, limit], row)?;
            let mut agents = Vec::new();
            for row in rows {
                agents.push(row?);
            }
            Ok(agents)
        })
    }

    pub fn list_customer(&self, org: OrgId, page: Page) -> TransitionOutcome<Vec<Agent>> {
        let text_org = org.to_string();
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM agents
                  WHERE org_id = ?1 AND kind = 'customer' AND slug <> ?2
                    AND (?3 IS NULL OR id > ?3)
                  ORDER BY id LIMIT ?4"
            ))?;
            let rows =
                statement.query_map(params![text_org, SLUG_RESERVED_AGENT, after, limit], row)?;
            let mut agents = Vec::new();
            for row in rows {
                agents.push(row?);
            }
            Ok(agents)
        })
    }

    pub fn list_customer_query(
        &self,
        org: OrgId,
        search: Option<&str>,
        status: Option<Status>,
        limit: u32,
    ) -> TransitionOutcome<(Vec<Agent>, u64)> {
        let text_org = org.to_string();
        let status = status.map(|value| value.as_text().to_owned());
        let search = search.map(|text| text.trim().to_lowercase());
        let limit = i64::from(limit.clamp(1, 20));
        let conditions = "org_id = ?1 AND kind = 'customer' AND slug <> ?2
            AND (?3 IS NULL OR status = ?3)
            AND (?4 IS NULL OR instr(lower(name), ?4) > 0
                 OR instr(lower(slug), ?4) > 0
                 OR instr(lower(COALESCE(description, '')), ?4) > 0)";
        let count_sql = format!("SELECT COUNT(*) FROM agents WHERE {conditions}");
        let list_sql =
            format!("SELECT {COLUMNS} FROM agents WHERE {conditions} ORDER BY name, id LIMIT ?5");
        self.0.read(move |conn| {
            let total: i64 = conn
                .query_row(
                    &count_sql,
                    params![text_org, SLUG_RESERVED_AGENT, status, search],
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;
            let mut statement = conn.prepare(&list_sql)?;
            let rows = statement.query_map(
                params![text_org, SLUG_RESERVED_AGENT, status, search, limit],
                row,
            )?;
            let mut agents = Vec::new();
            for agent in rows {
                agents.push(agent?);
            }
            Ok((agents, u64::try_from(total).unwrap_or(0)))
        })
    }

    pub fn assistant(&self, org: OrgId) -> TransitionOutcome<Option<Agent>> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM agents
                      WHERE org_id = ?1 AND kind = 'assistant' LIMIT 1"
                ),
                params![text_org],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn catalog(&self, org: OrgId) -> TransitionOutcome<Vec<(AgentId, String)>> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT id, name FROM agents
                  WHERE org_id = ?1 AND kind = 'customer' AND slug <> ?2
                  ORDER BY name, id",
            )?;
            let rows = statement.query_map(params![text_org, SLUG_RESERVED_AGENT], |row| {
                Ok((column_id::<AgentId>(row, 0)?, row.get::<_, String>(1)?))
            })?;
            let mut agents = Vec::new();
            for row in rows {
                agents.push(row?);
            }
            Ok(agents)
        })
    }

    pub fn names(
        &self,
        org: OrgId,
        ids: &[AgentId],
    ) -> TransitionOutcome<std::collections::HashMap<AgentId, String>> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let text_org = org.to_string();
        let list = serde_json::to_string(&ids.iter().map(ToString::to_string).collect::<Vec<_>>())
            .unwrap_or_else(|_| "[]".to_owned());
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT id, name FROM agents
                  WHERE org_id = ?1 AND id IN (SELECT value FROM json_each(?2))",
            )?;
            let rows = statement.query_map(params![text_org, list], |row| {
                Ok((column_id::<AgentId>(row, 0)?, row.get::<_, String>(1)?))
            })?;
            let mut names = std::collections::HashMap::new();
            for row in rows {
                let (id, name) = row?;
                names.insert(id, name);
            }
            Ok(names)
        })
    }

    pub fn count_active_by_org(&self, orgs: &[OrgId]) -> TransitionOutcome<HashMap<OrgId, u32>> {
        if orgs.is_empty() {
            return Ok(HashMap::new());
        }
        let list = serde_json::to_string(&orgs.iter().map(ToString::to_string).collect::<Vec<_>>())
            .unwrap_or_else(|_| "[]".to_owned());
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT org_id, count(*) FROM agents
                  WHERE status = 'active' AND slug <> ?2
                    AND org_id IN (SELECT value FROM json_each(?1))
                  GROUP BY org_id",
            )?;
            let rows = statement.query_map(params![list, SLUG_RESERVED_AGENT], |row| {
                Ok((column_id::<OrgId>(row, 0)?, column_u32(row, 1)?))
            })?;
            let mut count = HashMap::new();
            for row in rows {
                let (org, total) = row?;
                count.insert(org, total);
            }
            Ok(count)
        })
    }

    pub fn get_for_turn(&self, org: OrgId, id: AgentId) -> TransitionOutcome<Agent> {
        let agent = self.get(org, id)?;
        if !agent.can_open_turn() {
            return Err(StoreError::Domain(poph_types::DomainError::AgentInactive {
                id: agent.id.to_string(),
                status: agent.status.as_text().to_owned(),
            }));
        }
        Ok(agent)
    }

    pub fn list_active(&self, org: OrgId) -> TransitionOutcome<Vec<Agent>> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM agents
                  WHERE org_id = ?1 AND slug <> ?2 AND status = 'active'
                  ORDER BY id"
            ))?;
            let rows = statement.query_map(params![text_org, SLUG_RESERVED_AGENT], row)?;
            let mut agents = Vec::new();
            for row in rows {
                agents.push(row?);
            }
            Ok(agents)
        })
    }

    pub fn update(
        &self,
        org: OrgId,
        id: AgentId,
        expected: u64,
        change: AgentChange,
    ) -> TransitionOutcome<Agent> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let status = change.status.map(Status::as_text);
        let handoff_active = change.handoff_active.map(i64::from);
        let expected_i64 = expected as i64;
        let effect = self.0.write(move |conn| {
            for department in [change.default_department, change.handoff_department]
                .into_iter()
                .flatten()
            {
                belongs(
                    conn,
                    "departments",
                    "department",
                    &text_org,
                    &department.to_string(),
                )?;
            }
            conn.execute(
                "UPDATE agents SET
                    name = COALESCE(:name, name),
                    description = COALESCE(:description, description),
                    status = COALESCE(:status, status),
                    default_department_id = COALESCE(:default_department, default_department_id),
                    human_handoff_enabled = COALESCE(:handoff_active, human_handoff_enabled),
                    human_handoff_department_id = COALESCE(:handoff_department, human_handoff_department_id),
                    provider = COALESCE(:provider, provider),
                    model = COALESCE(:model, model),
                    temperature = COALESCE(:temperature, temperature),
                    max_output_tokens = COALESCE(:max_output_tokens, max_output_tokens),
                    max_context_tokens = COALESCE(:max_context_tokens, max_context_tokens),
                    max_tool_rounds = COALESCE(:rounds, max_tool_rounds),
                    max_tool_calls_per_message = COALESCE(:calls, max_tool_calls_per_message),
                    rag_top_k = COALESCE(:top_k, rag_top_k),
                    rag_min_score = COALESCE(:cutoff, rag_min_score),
                    jev_json = COALESCE(:jev, jev_json),
                    version = version + 1,
                    updated_at = :now
                  WHERE id = :id AND org_id = :org AND version = :expected",
                named_params! {
                    ":name": change.name,
                    ":description": change.description,
                    ":status": status,
                    ":default_department": change.default_department.map(|dep| dep.to_string()),
                    ":handoff_active": handoff_active,
                    ":handoff_department": change.handoff_department.map(|dep| dep.to_string()),
                    ":provider": change.provider,
                    ":model": change.model,
                    ":temperature": change.temperature,
                    ":max_output_tokens": change.max_output_tokens,
                    ":max_context_tokens": change.max_context_tokens.map(i64::from),
                    ":rounds": change.max_tool_rounds.map(i64::from),
                    ":calls": change.max_tools_per_message.map(i64::from),
                    ":top_k": change.rag_top_k.map(i64::from),
                    ":cutoff": change.rag_cutoff,
                    ":jev": change.jev_json,
                    ":now": now,
                    ":id": text_id,
                    ":org": text_org,
                    ":expected": expected_i64,
                },
            )
            .map_err(|error| StoreError::from_write_with("slug", FIELDS_AGENT, error))
        })?;
        if effect == 0 {
            return Err(self.conflict(org, id, expected));
        }
        self.get(org, id)
    }

    pub fn delete(&self, org: OrgId, id: AgentId) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let deleted = self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM agents WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id],
            )
            .map_err(StoreError::from)
        })?;
        if deleted == 0 {
            return Err(not_found(id));
        }
        Ok(())
    }

    pub fn define_categories(
        &self,
        org: OrgId,
        id: AgentId,
        expected: u64,
        categories: &[ProductCategoryId],
    ) -> TransitionOutcome<Agent> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let categories: Vec<String> = categories.iter().map(ToString::to_string).collect();
        let expected_i64 = expected as i64;
        self.0.write(move |conn| {
            for category in &categories {
                belongs(
                    conn,
                    "product_categories",
                    "product category",
                    &text_org,
                    category,
                )?;
            }
            let effect = conn
                .execute(
                    "UPDATE agents SET version = version + 1, updated_at = ?3
                      WHERE id = ?1 AND org_id = ?2 AND version = ?4",
                    params![text_id, text_org, now, expected_i64],
                )
                .map_err(StoreError::from)?;
            if effect == 0 {
                return Err(conflict_or_missing(
                    conn, "agents", "agent", &text_id, &text_org, expected,
                ));
            }
            conn.execute(
                "DELETE FROM agent_product_categories WHERE org_id = ?1 AND agent_id = ?2",
                params![text_org, text_id],
            )
            .map_err(StoreError::from)?;
            for category in &categories {
                conn.execute(
                    "INSERT INTO agent_product_categories (org_id, agent_id, category_id)
                     VALUES (?1, ?2, ?3)",
                    params![text_org, text_id, category],
                )
                .map_err(StoreError::from)?;
            }
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn categories(&self, org: OrgId, id: AgentId) -> TransitionOutcome<Vec<ProductCategoryId>> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT category_id FROM agent_product_categories
                  WHERE org_id = ?1 AND agent_id = ?2 ORDER BY category_id",
            )?;
            let rows = statement.query_map(params![text_org, text_id], |row| {
                column_id::<ProductCategoryId>(row, 0)
            })?;
            let mut categories = Vec::new();
            for row in rows {
                categories.push(row?);
            }
            Ok(categories)
        })
    }

    fn conflict(&self, org: OrgId, id: AgentId, expected: u64) -> StoreError {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0
            .read(move |conn| {
                Ok(conflict_or_missing(
                    conn, "agents", "agent", &text_id, &text_org, expected,
                ))
            })
            .unwrap_or_else(|error| error)
    }
}

fn not_found(id: AgentId) -> StoreError {
    StoreError::Domain(poph_types::DomainError::NotFound {
        entity: "agent",
        id: id.to_string(),
    })
}

fn row(row: &Row<'_>) -> rusqlite::Result<Agent> {
    Ok(Agent {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        name: row.get(2)?,
        slug: row.get(3)?,
        description: row.get(4)?,
        status: column_status(row, 5)?,
        kind: row.get(6)?,
        agent_type: row.get(7)?,
        category: row.get(8)?,
        default_department: id_optional(row, 9)?,
        handoff_active: row.get::<_, i64>(10)? != 0,
        handoff_department: id_optional(row, 11)?,
        provider: row.get(12)?,
        model: row.get(13)?,
        temperature: row.get(14)?,
        max_output_tokens: row.get(15)?,
        max_context_messages: column_u32(row, 16)?,
        max_context_tokens: column_u32(row, 17)?,
        max_tool_rounds: column_u32(row, 18)?,
        max_tools_per_message: column_u32(row, 19)?,
        rag_top_k: column_u32(row, 20)?,
        rag_cutoff: row.get(21)?,
        jev_json: row.get(22)?,
        version: column_u64(row, 23)?,
        created_at: row.get(24)?,
        updated_at: row.get(25)?,
    })
}
