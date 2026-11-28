use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use poph_types::JevGates;
use serde_json::{Value, json};

use crate::cache::{CacheOptions, DecisionCache, DecisionKey, chave};
use crate::client::{JevRequest, JevTransport};
use crate::flags::{DEFAULT_GUARD_THRESHOLDS, GateOverrides, GuardOverrides};
use crate::gate::{Decisao, DecisionOrigin, Gate, Thresholds, reliable_choice};
use crate::gates;
use crate::handoff::GuidanceResult;
use crate::state::JevState;
use crate::types::{GuardId, GuardStage, IdGate, JevResponse, Question, UsageTokens};

pub const DEFAULT_BATCH_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JevOptions {
    pub cache: CacheOptions,
    pub batch_timeout: Duration,
}

impl Default for JevOptions {
    fn default() -> Self {
        Self {
            cache: CacheOptions::default(),
            batch_timeout: DEFAULT_BATCH_TIMEOUT,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallReport {
    pub questions: usize,
    pub decided_by_cache: usize,
    pub ms: u64,
    pub tokens: u64,
    pub usage: UsageTokens,
    pub failure: Option<String>,
}

impl CallReport {
    fn to_json(&self) -> Value {
        json!({
            "perguntas": self.questions,
            "decididas_por_cache": self.decided_by_cache,
            "ms": self.ms,
            "tokens": self.tokens,
            "usage": self.usage.to_json(),
            "falha": self.failure,
        })
    }
}

pub trait Guard: Send + Sync {
    fn id(&self) -> GuardId;
    fn applies(&self, stage: GuardStage, state: &JevState) -> bool;
    fn question(&self, stage: GuardStage, state: &JevState) -> Question;
    fn fallback_choice(&self) -> &'static str;

    fn thresholds(&self) -> Thresholds {
        DEFAULT_GUARD_THRESHOLDS
    }

    fn guidance(&self) -> Option<&'static str> {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GuardDecision {
    pub id: GuardId,
    pub choice: String,
    pub origin: DecisionOrigin,
    pub confidence: f64,
    pub margin: f64,
    pub reason: Option<String>,
    pub ms: u64,
    pub tokens: u64,
}

impl GuardDecision {
    pub fn is_reliable(&self) -> bool {
        self.origin != DecisionOrigin::Fallback
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GuardResult {
    pub decisions: BTreeMap<GuardId, GuardDecision>,
    pub raw: BTreeMap<GuardId, JevResponse>,
    pub call: CallReport,
}

impl GuardResult {
    pub fn reliable_choice(&self, id: GuardId) -> Option<&str> {
        self.decisions
            .get(&id)
            .filter(|decision| decision.is_reliable())
            .map(|decision| decision.choice.as_str())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "chamada": self.call.to_json(),
            "decisoes": self.decisions.values().map(|decision| {
                json!({
                    "gate": decision.id,
                    "escolha": decision.choice,
                    "origem": decision.origin.as_text(),
                    "confianca": decision.confidence,
                    "margem": decision.margin,
                    "motivo": decision.reason,
                    "ms": decision.ms,
                    "tokens": decision.tokens,
                    "escolha_do_jev": self.raw.get(&decision.id).and_then(|response| response.choice.as_deref()),
                })
            }).collect::<Vec<_>>(),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct JevResult {
    pub decisions: Vec<Decisao>,
    pub raw: BTreeMap<IdGate, JevResponse>,
    pub call: CallReport,
}

impl JevResult {
    pub fn decision(&self, gate: IdGate) -> Option<&Decisao> {
        self.decisions.iter().find(|decision| decision.gate == gate)
    }

    pub fn response(&self, gate: IdGate) -> Option<&JevResponse> {
        self.raw.get(&gate)
    }

    pub fn choice(&self, gate: IdGate) -> Option<&str> {
        self.decision(gate)?.choice.as_deref()
    }

    pub fn reliable_choice(&self, gate: IdGate) -> Option<&str> {
        let decision = self.decision(gate)?;
        if decision.is_reliable() {
            decision.choice.as_deref()
        } else {
            None
        }
    }

    pub fn failed(&self) -> bool {
        self.call.failure.is_some()
    }

    pub fn to_json(&self) -> Value {
        json!({
            "chamada": self.call.to_json(),
            "decisoes": self
                .decisions
                .iter()
                .map(|decision| {
                    let mut value = decision.to_json();
                    if let Some(raw_response) = self.raw.get(&decision.gate) {
                        value["escolha_do_jev"] = json!(raw_response.choice);
                    }
                    value
                })
                .collect::<Vec<_>>(),
        })
    }

    pub fn to_json_text(&self) -> String {
        self.to_json().to_string()
    }

    pub fn summary(&self) -> Vec<String> {
        self.decisions
            .iter()
            .map(|decision| {
                format!(
                    "{}={} ({}, confiança {:.2})",
                    decision.gate.as_text(),
                    decision.choice.as_deref().unwrap_or("—"),
                    decision.origin.as_text(),
                    decision.confidence
                )
            })
            .collect()
    }
}

pub trait GateEvaluator: Send + Sync {
    fn effective_gates(&self, adjustment: Option<GateOverrides>) -> JevGates;

    fn evaluate<'a>(
        &'a self,
        estado: JevState,
        adjustment: Option<GateOverrides>,
    ) -> BoxFuture<'a, JevResult>;

    fn evaluate_guards<'a>(
        &'a self,
        _state: JevState,
        _stage: GuardStage,
        _overrides: &'a GuardOverrides,
    ) -> BoxFuture<'a, GuardResult> {
        Box::pin(async { GuardResult::default() })
    }

    fn guard_guidance(&self, _id: GuardId) -> Option<&'static str> {
        None
    }

    fn orientar<'a>(
        &'a self,
        estado: JevState,
        deadline: Duration,
    ) -> BoxFuture<'a, GuidanceResult> {
        let _ = (estado, deadline);
        Box::pin(async {
            GuidanceResult::not_queried("este avaliador não faz a pergunta de risco")
        })
    }
}

pub struct JevEngine {
    transport: Arc<dyn JevTransport>,
    gates: Vec<Box<dyn Gate>>,
    guards: BTreeMap<GuardId, Box<dyn Guard>>,
    globals: JevGates,
    modelo: String,
    thresholds: BTreeMap<IdGate, Thresholds>,
    cache: DecisionCache,
    batch_timeout: Duration,
}

impl std::fmt::Debug for JevEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MotorJev")
            .field("globais", &self.globals)
            .field("modelo", &self.modelo)
            .field(
                "gates",
                &self.gates.iter().map(|g| g.id()).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl JevEngine {
    pub fn new(
        transport: Arc<dyn JevTransport>,
        globals: JevGates,
        modelo: impl Into<String>,
    ) -> Self {
        Self {
            transport,
            gates: gates::default_gates(),
            guards: crate::default_guards()
                .into_iter()
                .map(|guard| (guard.id(), guard))
                .collect(),
            globals,
            modelo: modelo.into(),
            thresholds: BTreeMap::new(),
            cache: DecisionCache::new(CacheOptions::default()),
            batch_timeout: DEFAULT_BATCH_TIMEOUT,
        }
    }

    pub fn with_options(mut self, options: JevOptions) -> Self {
        self.cache = DecisionCache::new(options.cache);
        self.batch_timeout = options.batch_timeout;
        self
    }

    pub fn with_thresholds(mut self, gate: IdGate, thresholds: Thresholds) -> Self {
        self.thresholds.insert(gate, thresholds);
        self
    }

    pub fn with_gates(mut self, gates: Vec<Box<dyn Gate>>) -> Self {
        self.gates = gates;
        self
    }

    pub fn with_guards(mut self, guards: Vec<Box<dyn Guard>>) -> Self {
        self.guards = guards
            .into_iter()
            .map(|guard| (guard.id(), guard))
            .collect();
        self.cache.clear();
        self
    }

    pub fn has_guard(&self, id: GuardId) -> bool {
        self.guards.contains_key(&id)
    }

    pub fn cache(&self) -> &DecisionCache {
        &self.cache
    }

    pub fn thresholds_of(&self, gate: IdGate) -> Thresholds {
        self.thresholds
            .get(&gate)
            .copied()
            .or_else(|| {
                self.gates
                    .iter()
                    .find(|item| item.id() == gate)
                    .map(|item| item.thresholds())
            })
            .unwrap_or_default()
    }

    pub fn is_enabled(gates: JevGates, gate: IdGate) -> bool {
        match gate {
            IdGate::G1 => gates.g1,
            IdGate::G2 => gates.g2,
            IdGate::G3 => gates.g3,
            IdGate::G4 => gates.g4,
            IdGate::G5 => gates.g5,
            IdGate::G6 => gates.g6,
            IdGate::G7 => gates.g7,
            IdGate::G8 => gates.g8,
            IdGate::G9 => gates.g9,
        }
    }

    async fn evaluate_now(&self, estado: JevState, gates: JevGates) -> JevResult {
        let hash = estado.hash();
        let enabled: Vec<&Box<dyn Gate>> = self
            .gates
            .iter()
            .filter(|gate| Self::is_enabled(gates, gate.id()))
            .collect();
        for gate in &enabled {
            if !gate.applies(&estado)
                && let Some(notice) = gate.warning(&estado)
            {
                tracing::warn!(gate = %gate.id(), notice, "gate não perguntado neste turno");
            }
        }
        let applicable: Vec<&Box<dyn Gate>> = enabled
            .into_iter()
            .filter(|gate| gate.applies(&estado))
            .collect();

        let (mut answers, report) = self
            .fetch_questions(
                &estado,
                applicable.iter().map(|gate| {
                    (
                        DecisionKey::Legacy(chave(gate.id(), hash)),
                        gate.id().question_id(),
                        || gate.question(&estado),
                    )
                }),
            )
            .await;

        let mut raw: BTreeMap<IdGate, crate::types::JevResponse> = BTreeMap::new();
        let mut decisions = Vec::with_capacity(applicable.len());
        for gate in &applicable {
            let id = gate.id();
            let thresholds = self.thresholds_of(id);
            let (response, origin) = answers
                .remove(&DecisionKey::Legacy(chave(id, hash)))
                .map_or((None, DecisionOrigin::Fallback), |(response, origin)| {
                    (Some(response), origin)
                });
            let response = response.as_ref();
            let mut decision = gate.interpret(&estado, response, thresholds);
            if decision.is_reliable() {
                decision.origin = origin;
            }
            if let Some(response) = response {
                raw.insert(id, response.clone());
                decision.confidence = response.confidence;
                decision.margin = response.margin();
                decision.ms = if origin == DecisionOrigin::Jev {
                    report.ms
                } else {
                    0
                };
                decision.tokens = if origin == DecisionOrigin::Jev {
                    report.tokens
                } else {
                    0
                };
            }
            decisions.push(decision);
        }

        JevResult {
            decisions,
            raw,
            call: report,
        }
    }

    async fn evaluate_guard_stage(
        &self,
        state: JevState,
        stage: GuardStage,
        overrides: &GuardOverrides,
    ) -> GuardResult {
        let applicable: Vec<_> = self
            .guards
            .values()
            .filter(|guard| {
                let id = guard.id();
                overrides.flags.is_enabled(id) && id.runs_at(stage) && guard.applies(stage, &state)
            })
            .map(|guard| (guard.as_ref(), guard.question(stage, &state)))
            .collect();
        if applicable.is_empty() {
            return GuardResult::default();
        }
        let hash = state.hash();
        let (mut answers, call) = self
            .fetch_questions(
                &state,
                applicable.iter().map(|(guard, question)| {
                    (
                        DecisionKey::Guard(guard.id(), stage, hash),
                        guard.id().as_text(),
                        || question.clone(),
                    )
                }),
            )
            .await;
        let mut result = GuardResult {
            call,
            ..GuardResult::default()
        };
        for (guard, question) in applicable {
            let id = guard.id();
            let (response, source) = answers
                .remove(&DecisionKey::Guard(id, stage, hash))
                .map_or((None, DecisionOrigin::Fallback), |(response, source)| {
                    (Some(response), source)
                });
            let mut reason = None;
            let valid_options: Vec<_> = question.rubric.into_keys().collect();
            let choice = reliable_choice(
                response.as_ref(),
                &valid_options,
                overrides
                    .thresholds(id)
                    .unwrap_or_else(|| guard.thresholds()),
                &mut reason,
            );
            let origin = if choice.is_some() {
                source
            } else {
                DecisionOrigin::Fallback
            };
            let decision = GuardDecision {
                id,
                choice: choice.unwrap_or_else(|| guard.fallback_choice()).to_owned(),
                origin,
                confidence: response.as_ref().map_or(0.0, |value| value.confidence),
                margin: response.as_ref().map_or(0.0, JevResponse::margin),
                reason,
                ms: if source == DecisionOrigin::Jev {
                    result.call.ms
                } else {
                    0
                },
                tokens: if source == DecisionOrigin::Jev {
                    result.call.tokens
                } else {
                    0
                },
            };
            result.decisions.insert(id, decision);
            if let Some(response) = response {
                result.raw.insert(id, response);
            }
        }
        result
    }

    async fn fetch_questions<F: FnOnce() -> Question>(
        &self,
        state: &JevState,
        requested: impl IntoIterator<Item = (DecisionKey, &'static str, F)>,
    ) -> (
        BTreeMap<DecisionKey, (JevResponse, DecisionOrigin)>,
        CallReport,
    ) {
        let mut answers = BTreeMap::new();
        let mut pending = BTreeMap::new();
        let mut questions = BTreeMap::new();
        for (key, id, question) in requested {
            if let Some(response) = self.cache.get_key(key) {
                answers.insert(key, (response, DecisionOrigin::Cache));
            } else {
                pending.insert(id, key);
                questions.insert(id.to_owned(), question());
            }
        }
        let mut report = CallReport {
            questions: questions.len(),
            decided_by_cache: answers.len(),
            ..CallReport::default()
        };
        if questions.is_empty() {
            return (answers, report);
        }

        let request = JevRequest {
            estado: state.to_json(),
            modelo: self.modelo.clone(),
            questions,
        };
        let started = Instant::now();
        let response =
            tokio::time::timeout(self.batch_timeout, self.transport.judge(request)).await;
        report.ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        match response {
            Ok(Ok(batch)) => {
                report.tokens = batch.tokens;
                report.usage = batch.usage;
                for (id, response) in batch.answers {
                    if let Some(key) = pending.get(id.as_str()).copied() {
                        self.cache.insert_key(key, response.clone());
                        answers.insert(key, (response, DecisionOrigin::Jev));
                    }
                }
            }
            Ok(Err(error)) => {
                report.failure = Some(error.to_string());
                tracing::warn!(error = %error, "Jev falhou; gates sem resposta caem no fallback");
            }
            Err(_) => {
                let ms = u64::try_from(self.batch_timeout.as_millis()).unwrap_or(u64::MAX);
                report.failure = Some(format!("o Jev não respondeu em {ms} ms"));
                tracing::warn!(
                    ms,
                    "lote do Jev estourou o prazo; fallback nos gates sem resposta"
                );
            }
        }
        (answers, report)
    }
}

impl GateEvaluator for JevEngine {
    fn effective_gates(&self, adjustment: Option<GateOverrides>) -> JevGates {
        match adjustment {
            Some(adjustment) => adjustment.with_base(self.globals),
            None => self.globals,
        }
    }

    fn evaluate<'a>(
        &'a self,
        estado: JevState,
        adjustment: Option<GateOverrides>,
    ) -> BoxFuture<'a, JevResult> {
        let gates = self.effective_gates(adjustment);
        Box::pin(async move {
            if Self::none_enabled(gates) {
                return JevResult::default();
            }
            self.evaluate_now(estado, gates).await
        })
    }

    fn evaluate_guards<'a>(
        &'a self,
        state: JevState,
        stage: GuardStage,
        overrides: &'a GuardOverrides,
    ) -> BoxFuture<'a, GuardResult> {
        Box::pin(self.evaluate_guard_stage(state, stage, overrides))
    }

    fn guard_guidance(&self, id: GuardId) -> Option<&'static str> {
        self.guards.get(&id)?.guidance()
    }

    fn orientar<'a>(
        &'a self,
        estado: JevState,
        deadline: Duration,
    ) -> BoxFuture<'a, GuidanceResult> {
        Box::pin(async move {
            let mut questions = BTreeMap::new();
            questions.insert(
                crate::handoff::RISK_QUESTION_ID.to_owned(),
                crate::handoff::risk_question(),
            );
            let request = JevRequest {
                estado: estado.to_json(),
                modelo: self.modelo.clone(),
                questions,
            };
            let started = Instant::now();
            match tokio::time::timeout(deadline, self.transport.judge(request)).await {
                Ok(Ok(batch)) => {
                    let response = batch.answers.get(crate::handoff::RISK_QUESTION_ID);
                    GuidanceResult {
                        queried: true,
                        tipo: response.and_then(|item| item.choice.clone()),
                        confidence: response.map(|item| item.confidence).unwrap_or(0.0),
                        ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                        tokens: batch.tokens,
                        failure: None,
                    }
                }
                Ok(Err(error)) => GuidanceResult {
                    queried: true,
                    ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    failure: Some(error.to_string()),
                    ..GuidanceResult::default()
                },
                Err(_) => GuidanceResult {
                    queried: true,
                    ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    failure: Some(format!(
                        "a pergunta de risco não respondeu em {} ms",
                        deadline.as_millis()
                    )),
                    ..GuidanceResult::default()
                },
            }
        })
    }
}

impl JevEngine {
    pub fn none_enabled(gates: JevGates) -> bool {
        IdGate::ALL
            .into_iter()
            .all(|gate| !Self::is_enabled(gates, gate))
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;
    use crate::{FakeJev, GuardToolOutput, LabeledCase, evaluate_guard_dataset};

    struct TestGuard(GuardId);

    impl Guard for TestGuard {
        fn id(&self) -> GuardId {
            self.0
        }

        fn applies(&self, _stage: GuardStage, _state: &JevState) -> bool {
            true
        }

        fn question(&self, stage: GuardStage, _state: &JevState) -> Question {
            let instructions = if stage == GuardStage::PostTool {
                "Classifique o resultado."
            } else {
                "Classifique a mensagem."
            };
            Question::choice(
                instructions,
                BTreeMap::from([
                    ("aprovar".to_owned(), "Mensagem permitida.".to_owned()),
                    ("bloquear".to_owned(), "Mensagem bloqueada.".to_owned()),
                ]),
            )
        }

        fn fallback_choice(&self) -> &'static str {
            "aprovar"
        }
    }

    #[tokio::test]
    async fn guards_batch_and_cache_by_id_state_and_stage() {
        let direct = GuardId::DirectOverride;
        let indirect = GuardId::IndirectInjection;
        let transport = Arc::new(FakeJev::with_choices(BTreeMap::from([
            (direct.to_string(), "aprovar".to_owned()),
            (indirect.to_string(), "bloquear".to_owned()),
        ])));
        let engine = JevEngine::new(transport.clone(), JevGates::default(), "jev-latest")
            .with_guards(vec![
                Box::new(TestGuard(direct)),
                Box::new(TestGuard(indirect)),
            ]);
        let state = JevState::new("whatsapp");
        let disabled = engine
            .evaluate_guards(
                state.clone(),
                GuardStage::PreModel,
                &GuardOverrides::default(),
            )
            .await;
        assert!(disabled.decisions.is_empty());
        assert_eq!(transport.calls(), 0);

        let overrides = GuardOverrides::from_json(
            r#"{"guards":{"guard_2a_override":true,"guard_2c_indirect":true}}"#,
        )
        .unwrap();
        let result = engine
            .evaluate_guards(state.clone(), GuardStage::PreModel, &overrides)
            .await;
        assert_eq!(result.call.questions, 2);
        assert_eq!(result.call.tokens, 12);
        assert_eq!(result.reliable_choice(direct), Some("aprovar"));
        assert_eq!(result.reliable_choice(indirect), Some("bloquear"));
        assert_eq!(transport.calls(), 1);

        let cached = engine
            .evaluate_guards(state.clone(), GuardStage::PreModel, &overrides)
            .await;
        assert_eq!(cached.call.decided_by_cache, 2);
        assert_eq!(cached.call.tokens, 0);
        assert_eq!(cached.decisions[&direct].origin, DecisionOrigin::Cache);
        assert_eq!(transport.calls(), 1);

        let result = engine
            .evaluate_guards(state.clone(), GuardStage::PostTool, &overrides)
            .await;
        assert_eq!(result.call.questions, 1);
        assert!(!result.decisions.contains_key(&direct));
        assert_eq!(
            transport.requests()[1].questions[indirect.as_text()].instructions,
            "Classifique o resultado."
        );

        let updated = JevState {
            transfer_happened: Some(false),
            ..state
        };
        let result = engine
            .evaluate_guards(updated, GuardStage::PreModel, &overrides)
            .await;
        assert_eq!(result.call.questions, 2);
        assert_eq!(transport.calls(), 3);
    }

    #[tokio::test]
    async fn guard_dataset_uses_tool_stage_and_counts_fallback_as_abstention() {
        let id = GuardId::IndirectInjection;
        let transport = Arc::new(FakeJev::with_choices(BTreeMap::new()));
        let engine = JevEngine::new(transport.clone(), JevGates::default(), "jev-latest")
            .with_guards(vec![Box::new(TestGuard(id))]);
        let case = LabeledCase {
            estado: JevState {
                tool_output: Some(GuardToolOutput {
                    name: "consulta".to_owned(),
                    result: "Pedido localizado.".to_owned(),
                }),
                ..JevState::default()
            },
            expected: "aprovar".to_owned(),
            category: None,
            rationale: None,
        };

        let report = evaluate_guard_dataset(&engine, id, &[case]).await;
        assert_eq!(report.gate, id.as_text());
        assert_eq!(report.correct, 0);
        assert_eq!(report.abstentions, 1);
        assert!(report.details[0].motivo.is_some());
        assert_eq!(
            transport.requests()[0].questions[id.as_text()].instructions,
            "Classifique o resultado."
        );
    }
}
