use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use poph_flows::ir::Component;
use poph_flows::{
    Code, Compiled, Department, Ir, Limits, RevisionKey, compile, diff, format_with,
    resolve_departments, sha256_of_source, stage_block, validate,
};

pub use poph_flows::{Change, Diagnostic, Resolution, RevisionCache};
use poph_store::{
    DocumentStatus, Flow, FlowPublication, FlowRevision, NewAuditEntry, NewFlow,
    NewFlowPublication, NewFlowRevisionDocument, Page, PublicationTarget, RevisionPublication,
    Store, StoreError,
};
use poph_types::{DomainError, FileId, FlowId, HarnessConfig, OrgId};
use serde_json::{Value, json};

const DEPARTMENT_LIMIT: u32 = 200;

#[derive(Debug, Clone)]
pub struct Actor {
    pub kind: String,
    pub id: Option<String>,
}

impl Actor {
    pub fn token(id: String) -> Self {
        Self {
            kind: "admin_token".to_owned(),
            id: Some(id),
        }
    }

    pub fn cli() -> Self {
        Self {
            kind: "cli".to_owned(),
            id: None,
        }
    }
}

#[derive(Debug)]
pub enum FlowError {
    StaleVersion {
        id: String,
        expected: u64,
        current: u64,
    },
    EmptyScript,
    InvalidScript(Vec<Diagnostic>),
    DigestMismatch {
        expected: String,
        found: String,
    },
    SlugMismatch {
        declared: String,
        script: String,
    },
    SlugChanged {
        flow_id: String,
        expected: String,
        found: String,
    },
    PublicationKeyReused {
        operation_id: String,
    },
    MissingRevision,
    DivergentIr(&'static str),
    Internal,
    FlowLimit {
        current: u64,
        cap: u64,
    },
    Database(StoreError),
}

impl From<StoreError> for FlowError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::PublicationKeyReused { operation_id } => {
                Self::PublicationKeyReused { operation_id }
            }
            StoreError::FlowLimitPerOrg { current, cap } => Self::FlowLimit { current, cap },
            other => Self::Database(other),
        }
    }
}

impl fmt::Display for FlowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StaleVersion {
                expected, current, ..
            } => write!(
                f,
                "the version does not match: you provided version {expected}, but the flow is at version {current}. Read again and repeat with the current version"
            ),
            Self::EmptyScript => write!(f, "the script is empty: there is nothing to publish"),
            Self::InvalidScript(diagnostics) => {
                let errors = diagnostics.iter().filter(|d| d.is_error()).count();
                write!(
                    f,
                    "the script does not pass validation: {errors} error(s) to fix; nothing was written"
                )
            }
            Self::DigestMismatch { expected, found } => write!(
                f,
                "the reviewed digest does not match the sent source: reviewed {expected}, sent {found}; nothing was written"
            ),
            Self::SlugMismatch { declared, script } => write!(
                f,
                "the declared slug `{declared}` does not match the `id` of the script (`{script}`)"
            ),
            Self::SlugChanged {
                flow_id,
                expected,
                found,
            } => write!(
                f,
                "the script changes the slug of flow {flow_id}: it is `{expected}` and the script declares `{found}`; nothing was written"
            ),
            Self::PublicationKeyReused { operation_id } => write!(
                f,
                "the operation key {operation_id} was already used with a different reviewed input; nothing was written"
            ),
            Self::MissingRevision => write!(
                f,
                "the flow has no published revision yet: publish the draft first"
            ),
            Self::DivergentIr(_) => write!(
                f,
                "the published revision does not match the stored text: the read fails closed"
            ),
            Self::Internal => write!(
                f,
                "internal error while reading or writing the flow (see the server log)"
            ),
            Self::FlowLimit { current, cap } => {
                write!(
                    f,
                    "the organization already has {current} flows and the cap is {cap}"
                )
            }
            Self::Database(error) => write!(f, "{error}"),
        }
    }
}

#[derive(Debug)]
pub struct Validation {
    pub ir: Option<Ir>,
    pub diagnostics: Vec<Diagnostic>,
    pub resolutions: Vec<Resolution>,
}

impl Validation {
    pub fn is_valid(&self) -> bool {
        !self.diagnostics.iter().any(Diagnostic::is_error)
    }
}

#[derive(Debug)]
pub struct Publication {
    pub revision: FlowRevision,
    pub warnings: Vec<Diagnostic>,
    pub flow_version: u64,
}

#[derive(Debug)]
pub struct AuthoredRequest {
    pub operation_id: String,
    pub digest: String,
    pub source: String,
    pub create: bool,
    pub slug: Option<String>,
    pub flow_id: Option<FlowId>,
    pub expected: Option<u64>,
}

#[derive(Debug)]
pub struct AuthoredPublication {
    pub publication: FlowPublication,
    pub replayed: bool,
}

#[derive(Debug)]
pub struct Creation {
    pub flow: Flow,
    pub publication: Option<Publication>,
}

#[derive(Debug)]
pub struct Comparison {
    pub from: FlowRevision,
    pub to: FlowRevision,
    pub changes: Vec<Change>,
    pub active_from: u64,
    pub active_to: u64,
}

#[derive(Debug)]
pub struct Preview {
    pub stage: String,
    pub revision: u64,
    pub block: String,
}

pub struct FlowOperations<'a> {
    store: &'a Store,
    cache: &'a RevisionCache,
    limits: Limits,
    max_flows_per_org: u64,
}

impl<'a> FlowOperations<'a> {
    pub fn new(store: &'a Store, cache: &'a RevisionCache, config: &HarnessConfig) -> Self {
        Self {
            store,
            cache,
            limits: Limits::from_config(&config.flows),
            max_flows_per_org: u64::from(config.flows.max_flows_per_org),
        }
    }

    pub fn compile(&self, source: &str) -> Compiled {
        compile(source, &self.limits)
    }

    pub fn departments(&self, org: OrgId) -> Result<Vec<Department>, StoreError> {
        let mut all: Vec<Department> = Vec::new();
        let mut after: Option<uuid::Uuid> = None;
        loop {
            let batch_size = self.store.departments().list(
                org,
                Page {
                    after,
                    limit: DEPARTMENT_LIMIT,
                },
            )?;
            if batch_size.is_empty() {
                return Ok(all);
            }
            let full_page = batch_size.len() >= DEPARTMENT_LIMIT as usize;
            after = batch_size.last().map(|department| department.id.as_uuid());
            all.extend(batch_size.into_iter().map(|department| Department {
                id: department.id.to_string(),
                name: department.name,
            }));
            if !full_page {
                return Ok(all);
            }
        }
    }

    fn publication_errors(
        &self,
        org: OrgId,
        ir: &Ir,
    ) -> Result<(Vec<Diagnostic>, Vec<NewFlowRevisionDocument>), StoreError> {
        let mut errors: Vec<Diagnostic> = validate(ir)
            .into_iter()
            .filter(Diagnostic::is_error)
            .collect();
        let (documents, document_errors) = resolve_documents(self.store, org, ir)?;
        errors.extend(document_errors);
        Ok((errors, documents))
    }

    pub fn validate(&self, org: Option<OrgId>, source: &str) -> Result<Validation, StoreError> {
        let compiled = self.compile(source);
        let mut diagnostics = compiled.diagnostics;
        let mut resolutions = Vec::new();
        if let (Some(ir), Some(org)) = (&compiled.ir, org) {
            let (found, warnings) = resolve_departments(ir, &self.departments(org)?);
            diagnostics.extend(warnings);
            resolutions = found;
            let (_, document_errors) = resolve_documents(self.store, org, ir)?;
            diagnostics.extend(document_errors);
        }
        Ok(Validation {
            ir: compiled.ir,
            diagnostics,
            resolutions,
        })
    }

    pub fn format(&self, source: &str) -> Result<String, FlowError> {
        format_with(source, &self.limits)
            .map_err(|failure| FlowError::InvalidScript(failure.diagnostics))
    }

    pub fn create(
        &self,
        org: OrgId,
        source: &str,
        publish: bool,
        actor: &Actor,
    ) -> Result<Creation, FlowError> {
        let compiled = self.compile(source);
        if compiled.has_error() {
            return Err(FlowError::InvalidScript(compiled.diagnostics));
        }
        let Some(ir) = compiled.ir else {
            tracing::error!("the compiler returned a script without error and without IR");
            return Err(FlowError::Internal);
        };
        if publish {
            let (errors, _) = self.publication_errors(org, &ir)?;
            if !errors.is_empty() {
                return Err(FlowError::InvalidScript(errors));
            }
        }
        let today = self.store.flows().count_rows(org)?;
        if today >= self.max_flows_per_org {
            return Err(FlowError::FlowLimit {
                current: today,
                cap: self.max_flows_per_org,
            });
        }
        let flow = self.store.flows().create(
            org,
            NewFlow {
                slug: ir.flow.id.clone(),
                name: ir.flow.name.clone(),
                description: ir.flow.description.clone().unwrap_or_default(),
                draft_source: source.to_owned(),
            },
        )?;
        audit(
            self.store,
            org,
            actor,
            "flow_create",
            "flow",
            flow.id.to_string(),
        )?;
        let publication = if publish {
            Some(self.publish(org, &flow, flow.version, source, actor)?)
        } else {
            None
        };
        Ok(Creation { flow, publication })
    }

    pub fn publish(
        &self,
        org: OrgId,
        flow: &Flow,
        expected: u64,
        source: &str,
        actor: &Actor,
    ) -> Result<Publication, FlowError> {
        if expected != flow.version {
            return Err(FlowError::StaleVersion {
                id: flow.id.to_string(),
                expected,
                current: flow.version,
            });
        }
        if source.trim().is_empty() {
            return Err(FlowError::EmptyScript);
        }
        let compiled = self.compile(source);
        if compiled.has_error() {
            return Err(FlowError::InvalidScript(compiled.diagnostics));
        }
        let Some(ir) = compiled.ir else {
            tracing::error!("the compiler returned a script without error and without IR");
            return Err(FlowError::Internal);
        };
        let (errors, documents) = self.publication_errors(org, &ir)?;
        if !errors.is_empty() {
            return Err(FlowError::InvalidScript(errors));
        }
        let (resolutions, department_warnings) = resolve_departments(&ir, &self.departments(org)?);
        let definition_json = serde_json::to_string(&ir).map_err(|error| {
            tracing::error!(error = %error, "the compiled IR does not serialize");
            FlowError::Internal
        })?;
        let resolutions_json = serde_json::to_string(&json!({ "departments": resolutions }))
            .map_err(|_| FlowError::Internal)?;
        let revision = self.store.revisions().publish_revision_with_documents(
            org,
            flow.id,
            RevisionPublication {
                expected,
                source: source.to_owned(),
                definition_json,
                schema_version: Some(ir.schema_version),
                resolutions_json,
                actor_kind: actor.kind.clone(),
                actor_id: actor.id.clone(),
            },
            documents,
        )?;
        let flow_version = self.store.flows().get(org, flow.id)?.version;
        let mut warnings: Vec<Diagnostic> = compiled
            .diagnostics
            .into_iter()
            .filter(|d| !d.is_error())
            .collect();
        warnings.extend(department_warnings);
        Ok(Publication {
            revision,
            warnings,
            flow_version,
        })
    }

    pub fn publish_authored(
        &self,
        org: OrgId,
        request: AuthoredRequest,
        actor: &Actor,
    ) -> Result<AuthoredPublication, FlowError> {
        let request_digest = publication_identity(&request);
        let stored = self.store.flow_publications().get(
            org,
            &actor.kind,
            actor.id.as_deref(),
            &request.operation_id,
        )?;
        if let Some(stored) = stored {
            if stored.request_digest != request_digest {
                return Err(FlowError::PublicationKeyReused {
                    operation_id: request.operation_id,
                });
            }
            return Ok(AuthoredPublication {
                publication: stored,
                replayed: true,
            });
        }
        if request.source.trim().is_empty() {
            return Err(FlowError::EmptyScript);
        }
        let source_sha256 = sha256_of_source(&request.source);
        if !request.digest.eq_ignore_ascii_case(&source_sha256) {
            return Err(FlowError::DigestMismatch {
                expected: request.digest,
                found: source_sha256,
            });
        }
        let compiled = self.compile(&request.source);
        if compiled.has_error() {
            return Err(FlowError::InvalidScript(compiled.diagnostics));
        }
        let Some(ir) = compiled.ir else {
            tracing::error!("the compiler returned a script without error and without IR");
            return Err(FlowError::Internal);
        };
        let (errors, documents) = self.publication_errors(org, &ir)?;
        if !errors.is_empty() {
            return Err(FlowError::InvalidScript(errors));
        }
        let target = if request.create {
            let declared = request.slug.clone().unwrap_or_default();
            if declared != ir.flow.id {
                return Err(FlowError::SlugMismatch {
                    declared,
                    script: ir.flow.id.clone(),
                });
            }
            PublicationTarget::Create {
                slug: ir.flow.id.clone(),
            }
        } else {
            let flow_id = request.flow_id.ok_or(FlowError::Internal)?;
            let flow = self.store.flows().get(org, flow_id)?;
            if flow.slug != ir.flow.id {
                return Err(FlowError::SlugChanged {
                    flow_id: flow_id.to_string(),
                    expected: flow.slug,
                    found: ir.flow.id.clone(),
                });
            }
            let expected = request.expected.ok_or(FlowError::Internal)?;
            PublicationTarget::Update { flow_id, expected }
        };
        let (resolutions, department_warnings) = resolve_departments(&ir, &self.departments(org)?);
        let definition_json = serde_json::to_string(&ir).map_err(|error| {
            tracing::error!(error = %error, "the compiled IR does not serialize");
            FlowError::Internal
        })?;
        let resolutions_json = serde_json::to_string(&json!({ "departments": resolutions }))
            .map_err(|_| FlowError::Internal)?;
        let mut warnings: Vec<Diagnostic> = compiled
            .diagnostics
            .into_iter()
            .filter(|d| !d.is_error())
            .collect();
        warnings.extend(department_warnings);
        let warnings_json = serde_json::to_string(&warnings).map_err(|error| {
            tracing::error!(error = %error, "the publication warnings do not serialize");
            FlowError::Internal
        })?;
        let outcome = self.store.flow_publications().publish_with_documents(
            org,
            self.max_flows_per_org,
            NewFlowPublication {
                operation_id: request.operation_id,
                request_digest,
                source: request.source,
                source_sha256,
                definition_json,
                schema_version: ir.schema_version,
                resolutions_json,
                warnings_json,
                name: ir.flow.name.clone(),
                description: ir.flow.description.clone().unwrap_or_default(),
                actor_kind: actor.kind.clone(),
                actor_id: actor.id.clone(),
                target,
            },
            documents,
        )?;
        Ok(AuthoredPublication {
            publication: outcome.publication,
            replayed: outcome.replayed,
        })
    }

    pub fn revision_ir(&self, flow: &Flow, revision: &FlowRevision) -> Result<Arc<Ir>, FlowError> {
        let stored: Ir = serde_json::from_str(&revision.definition_json).map_err(|error| {
            tracing::error!(
                error = %error,
                revision_id = %revision.id,
                "the stored IR of the revision is not readable JSON"
            );
            FlowError::Internal
        })?;
        let key = RevisionKey::with_hash(
            flow.slug.clone(),
            u32::try_from(revision.number).unwrap_or(u32::MAX),
            revision.source_sha256.clone(),
        );
        self.cache
            .load(&key, &stored, &revision.source, &self.limits)
            .map_err(|failure| {
                tracing::error!(
                    failure = %failure.code(),
                    revision_id = %revision.id,
                    "the published revision does not match the stored text"
                );
                FlowError::DivergentIr(failure.code())
            })
    }

    pub fn compare(
        &self,
        org: OrgId,
        flow: &Flow,
        from: Option<u64>,
        to: Option<u64>,
    ) -> Result<Comparison, FlowError> {
        let to = match to {
            Some(number) => number,
            None => flow.current_revision.ok_or(FlowError::MissingRevision)?,
        };
        let from = from.unwrap_or_else(|| to.saturating_sub(1).max(1));
        let from_revision = self.store.revisions().get(org, flow.id, from)?;
        let to_revision = self.store.revisions().get(org, flow.id, to)?;
        let from_ir = self.revision_ir(flow, &from_revision)?;
        let to_ir = self.revision_ir(flow, &to_revision)?;
        let changes = diff(&from_ir, &to_ir);
        let counts = self.store.executions().active_by_revision(org, flow.id)?;
        let active_count = |revision: &FlowRevision| -> u64 {
            counts
                .iter()
                .find(|(count_id, _)| *count_id == revision.id)
                .map_or(0, |(_, count)| *count)
        };
        Ok(Comparison {
            active_from: active_count(&from_revision),
            active_to: active_count(&to_revision),
            from: from_revision,
            to: to_revision,
            changes,
        })
    }

    pub fn preview(
        &self,
        org: OrgId,
        flow: &Flow,
        stage: Option<&str>,
    ) -> Result<Preview, FlowError> {
        let revision = self
            .store
            .revisions()
            .current(org, flow.id)?
            .ok_or(FlowError::MissingRevision)?;
        let ir = self.revision_ir(flow, &revision)?;
        let stage = stage
            .filter(|text| !text.is_empty())
            .map_or_else(|| ir.start.clone(), str::to_owned);
        let block = stage_block(&ir, &stage)
            .map_err(|error: DomainError| FlowError::Database(StoreError::Domain(error)))?;
        Ok(Preview {
            stage,
            revision: revision.number,
            block,
        })
    }
}

fn is_pdf_mime(mime: &str) -> bool {
    mime.split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("application/pdf")
}

struct DocumentField {
    key: String,
    label: String,
}

fn document_fields(fields_json: &str) -> Option<Vec<DocumentField>> {
    let parsed: Value = serde_json::from_str(fields_json).ok()?;
    let entries = parsed.as_array()?;
    let mut fields = Vec::with_capacity(entries.len());
    for entry in entries {
        let key = entry.get("key")?.as_str()?.to_owned();
        let label = entry.get("label")?.as_str()?.to_owned();
        if label.trim().is_empty() {
            return None;
        }
        fields.push(DocumentField { key, label });
    }
    Some(fields)
}

fn document_unavailable(reference: &str, path: String) -> Diagnostic {
    Diagnostic::error_at(
        Code::DocumentUnavailable,
        format!("Document `{reference}` does not exist in this organisation or cannot be read."),
        path,
    )
}

fn resolve_documents(
    store: &Store,
    org: OrgId,
    ir: &Ir,
) -> Result<(Vec<NewFlowRevisionDocument>, Vec<Diagnostic>), StoreError> {
    let mut documents = Vec::new();
    let mut diagnostics = Vec::new();
    for (index, component) in ir.components.iter().enumerate() {
        let Component::SendDocument {
            id,
            document,
            values,
            ..
        } = component;
        let base = format!("components[{index}] (id \"{id}\")");
        let reference = document.trim();
        if reference.is_empty() {
            continue;
        }
        let document_path = format!("{base} > document");
        let Ok(file_id) = reference.parse::<FileId>() else {
            diagnostics.push(document_unavailable(reference, document_path));
            continue;
        };
        let file = match store.library().by_id(org, file_id) {
            Ok(file) => file,
            Err(StoreError::Domain(DomainError::NotFound { .. })) => {
                diagnostics.push(document_unavailable(reference, document_path));
                continue;
            }
            Err(error) => return Err(error),
        };
        if !is_pdf_mime(&file.mime) {
            diagnostics.push(document_unavailable(reference, document_path));
            continue;
        }
        let fields_json = match store.document_templates().get(org, file.id)? {
            Some(template) => {
                if template.status != DocumentStatus::Ready {
                    diagnostics.push(document_unavailable(reference, document_path));
                    continue;
                }
                template.fields_json
            }
            None => "[]".to_owned(),
        };
        let Some(fields) = document_fields(&fields_json) else {
            diagnostics.push(document_unavailable(reference, document_path));
            continue;
        };
        let mapped: BTreeSet<&str> = values.iter().map(|value| value.field.as_str()).collect();
        for field in &fields {
            if !mapped.contains(field.key.as_str()) {
                let field_ref = if field.label == field.key {
                    format!("`{}`", field.key)
                } else {
                    format!("`{}` (key `{}`)", field.label, field.key)
                };
                diagnostics.push(Diagnostic::error_at(
                    Code::DocumentFieldUnmapped,
                    format!(
                        "Document `{}` has field {field_ref} without a mapping in component `{id}`.",
                        file.name
                    ),
                    format!("{base} > values"),
                ));
            }
        }
        let available: BTreeSet<&str> = fields.iter().map(|field| field.key.as_str()).collect();
        for (value_index, value) in values.iter().enumerate() {
            if value.field.trim().is_empty() {
                continue;
            }
            if !available.contains(value.field.as_str()) {
                diagnostics.push(Diagnostic::error_at(
                    Code::DocumentFieldUnmapped,
                    format!(
                        "Component `{id}` maps field key `{}`, which document `{}` no longer has.",
                        value.field, file.name
                    ),
                    format!("{base} > values[{value_index}]"),
                ));
            }
        }
        documents.push(NewFlowRevisionDocument {
            component_id: id.clone(),
            file_id: file.id,
            sha256: file.sha256,
            name: file.name,
            fields_json,
        });
    }
    Ok((documents, diagnostics))
}

pub fn document_diagnostics(
    store: &Store,
    org: OrgId,
    ir: &Ir,
) -> Result<Vec<Diagnostic>, StoreError> {
    Ok(resolve_documents(store, org, ir)?.1)
}

fn publication_identity(request: &AuthoredRequest) -> String {
    sha256_of_source(
        &json!({
            "create": request.create,
            "flow_id": request.flow_id.map(|id| id.to_string()),
            "slug": request.slug,
            "source": request.source,
            "expected": request.expected,
            "digest": request.digest,
        })
        .to_string(),
    )
}

pub fn audit(
    store: &Store,
    org: OrgId,
    actor: &Actor,
    action: &str,
    entity: &str,
    id: String,
) -> Result<(), StoreError> {
    store.audit().register(
        Some(org),
        NewAuditEntry {
            actor_kind: actor.kind.clone(),
            actor_id: actor.id.clone(),
            action: action.into(),
            entity: entity.into(),
            entity_id: Some(id),
            detail_json: "{}".into(),
        },
    )?;
    Ok(())
}

pub fn flow_json(f: &Flow) -> Value {
    json!({
        "id": f.id.to_string(),
        "slug": f.slug,
        "name": f.name,
        "description": f.description,
        "status": f.status.as_text(),
        "current_revision": f.current_revision,
        "version": f.version,
    })
}

pub fn flow_with_draft_json(f: &Flow) -> Value {
    let mut body = flow_json(f);
    body["draft_source"] = json!(f.draft_source);
    body
}

pub fn revision_summary_json(r: &FlowRevision) -> Value {
    json!({
        "id": r.id.to_string(),
        "flow_id": r.flow_id.to_string(),
        "number": r.number,
        "schema_version": r.schema_version,
        "source_sha256": r.source_sha256,
        "published_at": r.published_at,
        "published_by": r.published_by,
        "resolutions": serde_json::from_str::<Value>(&r.resolutions_json).unwrap_or(Value::Null),
    })
}

pub fn full_revision_json(r: &FlowRevision) -> Value {
    let mut body = revision_summary_json(r);
    body["source"] = json!(r.source);
    body["definition"] = serde_json::from_str::<Value>(&r.definition_json).unwrap_or(Value::Null);
    body
}

pub fn validation_json(v: &Validation) -> Value {
    json!({
        "valid": v.is_valid(),
        "ir": v.ir,
        "diagnostics": v.diagnostics,
        "resolutions": v.resolutions,
    })
}

pub fn comparison_json(flow: FlowId, c: &Comparison) -> Value {
    json!({
        "flow_id": flow.to_string(),
        "from": { "revision": c.from.number, "active_runs": c.active_from },
        "to": { "revision": c.to.number, "active_runs": c.active_to },
        "changes": c.changes,
    })
}

pub fn preview_json(p: &Preview) -> Value {
    json!({
        "stage": p.stage,
        "revision": p.revision,
        "prompt": p.block,
    })
}

#[cfg(test)]
mod tests {
    use super::document_fields;

    #[test]
    fn document_fields_reads_key_and_label() {
        let fields = document_fields(
            r#"[{"key":"campo_1","label":"Aceite"},{"key":"name","label":"name"}]"#,
        )
        .expect("valid fields");
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].key, "campo_1");
        assert_eq!(fields[0].label, "Aceite");
        assert_eq!(fields[1].key, "name");
        assert_eq!(fields[1].label, "name");
    }

    #[test]
    fn document_fields_rejects_malformed_entries() {
        for malformed in [
            r#"[{"key":"campo_1"}]"#,
            r#"[{"label":"Aceite"}]"#,
            r#"[{"key":"campo_1","label":"  "}]"#,
            r#"[{"key":1,"label":"Aceite"}]"#,
            r#"{"key":"campo_1","label":"Aceite"}"#,
            "not json",
        ] {
            assert!(
                document_fields(malformed).is_none(),
                "must reject: {malformed}"
            );
        }
        assert!(document_fields("[]").is_some_and(|fields| fields.is_empty()));
    }
}
