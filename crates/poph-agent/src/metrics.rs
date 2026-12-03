use poph_types::{Counter, DomainResult, Gauge, Histogram, Registry};

#[derive(Debug, Clone)]
pub struct MetricsMemory {
    pub actors_live: Gauge,
    pub actors_despejados: Counter,
    pub actors_above_cap: Counter,
    pub events_delivered: Counter,
    pub events_refused: Counter,
    pub config_hits: Counter,
    pub config_errors: Counter,
    pub config_invalidadas: Counter,
    pub config_bytes: Gauge,
    pub agents_load: Gauge,
    pub wait_slot_seconds: Histogram,
}

impl MetricsMemory {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        Ok(Self {
            actors_live: registration.gauge(
                "poph_actors_live",
                "Conversas com ator vivo na memória do processo.",
            )?,
            actors_despejados: registration.counter(
                "poph_actors_evicted_total",
                "Atores descartados por ociosidade.",
            )?,
            actors_above_cap: registration.counter(
                "poph_actors_above_cap_total",
                "Pedidos que passaram do teto de atores por não haver ator ocioso para despejar.",
            )?,
            events_delivered: registration.counter(
                "poph_events_delivered_total",
                "Eventos entregues à fila do ator de uma conversa.",
            )?,
            events_refused: registration.counter(
                "poph_events_refused_total",
                "Eventos recusados porque a fila da conversa estava cheia.",
            )?,
            config_hits: registration.counter(
                "poph_config_hot_hits_total",
                "Leituras de config do agente atendidas pelo cache.",
            )?,
            config_errors: registration.counter(
                "poph_config_hot_errors_total",
                "Leituras de config do agente que precisaram reler o banco.",
            )?,
            config_invalidadas: registration.counter(
                "poph_config_hot_invalidated_total",
                "Config quente recarregada porque a versão do agente mudou.",
            )?,
            config_bytes: registration.gauge(
                "poph_config_hot_bytes",
                "Memória estimada ocupada pelo cache de config quente, em bytes.",
            )?,
            agents_load: registration.gauge(
                "poph_config_agents_total",
                "Agentes com config quente carregada (distinto de poph_agents_loaded do catálogo base).",
            )?,
            wait_slot_seconds: registration.histogram(
                "poph_slot_wait_seconds",
                "Tempo de espera por vaga de simultaneidade, em segundos.",
                &[0.0001, 0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 30.0],
            )?,
        })
    }

    pub fn own() -> Self {
        let registration = Registry::new();
        Self::register(&registration).expect("catálogo de métricas sem conflito de nome")
    }
}

#[derive(Debug, Clone)]
pub struct MetricsG9 {
    pub start: Counter,
    pub none: Counter,
    pub below_threshold: Counter,
    pub fallback: Counter,
}

impl MetricsG9 {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        Ok(Self {
            start: registration.counter(
                "poph_flows_g9_started_total",
                "Decisões do G9 que iniciaram um fluxo de atendimento.",
            )?,
            none: registration.counter(
                "poph_flows_g9_none_total",
                "Decisões do G9 em que o Jev respondeu que nenhum fluxo se aplica.",
            )?,
            below_threshold: registration.counter(
                "poph_flows_g9_below_threshold_total",
                "Decisões do G9 com confiança ou margem abaixo do limiar (nada inicia).",
            )?,
            fallback: registration.counter(
                "poph_flows_g9_fallback_total",
                "Turnos em que o G9 não decidiu e o catálogo foi oferecido ao modelo.",
            )?,
        })
    }

    pub fn own() -> Self {
        let registration = Registry::new();
        Self::register(&registration).expect("catálogo do G9 sem conflito de nome")
    }
}

#[derive(Debug, Clone)]
pub struct MetricsFlow {
    pub inbox_pending: Gauge,
    pub outbox_sending: Gauge,
    pub entries_new: Counter,
    pub entries_duplicated: Counter,
    pub entries_invalid: Counter,
    pub entries_deferred: Counter,
    pub entries_desistentes: Counter,
    pub entries_finished: Counter,
    pub outputs_sent: Counter,
    pub outputs_transient: Counter,
    pub outputs_definitive: Counter,
    pub outputs_exhausted: Counter,
    pub resends_resumption: Counter,
}

impl MetricsFlow {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        Ok(Self {
            inbox_pending: registration.gauge(
                "poph_flow_inbox_pending",
                "Itens da inbox ainda não processados, somados entre as orgs.",
            )?,
            outbox_sending: registration.gauge(
                "poph_flow_outbox_sending",
                "Itens da outbox em sending (entregues ao canal, sem confirmação).",
            )?,
            entries_new: registration.counter(
                "poph_flow_entries_new_total",
                "Entregas novas gravadas na inbox.",
            )?,
            entries_duplicated: registration.counter(
                "poph_flow_entries_duplicated_total",
                "Entregas repetidas descartadas pela chave única da inbox.",
            )?,
            entries_invalid: registration.counter(
                "poph_flow_entries_invalid_total",
                "Itens da inbox cujo evento não pôde ser lido.",
            )?,
            entries_deferred: registration.counter(
                "poph_flow_entries_deferred_total",
                "Despachos adiados por fila cheia ou ator ocupado.",
            )?,
            entries_desistentes: registration.counter(
                "poph_flow_entries_abandoned_total",
                "Itens da inbox registrados sem processar depois de esgotar as tentativas de despacho.",
            )?,
            entries_finished: registration.counter(
                "poph_flow_entries_finished_total",
                "Itens da inbox concluídos pelo turno.",
            )?,
            outputs_sent: registration.counter(
                "poph_flow_outputs_sent_total",
                "Saídas entregues ao canal com confirmação.",
            )?,
            outputs_transient: registration.counter(
                "poph_flow_outputs_transient_total",
                "Tentativas de envio que falharam de forma transitória.",
            )?,
            outputs_definitive: registration.counter(
                "poph_flow_outputs_definitive_total",
                "Tentativas de envio que falharam de forma definitiva.",
            )?,
            outputs_exhausted: registration.counter(
                "poph_flow_outputs_exhausted_total",
                "Saídas que esgotaram as tentativas antes de um envio bem-sucedido.",
            )?,
            resends_resumption: registration.counter(
                "poph_flow_resends_resumption_total",
                "Saídas em sending reenviadas na retomada da subida.",
            )?,
        })
    }

    pub fn own() -> Self {
        let registration = Registry::new();
        Self::register(&registration).expect("catálogo de métricas de fluxo sem conflito de nome")
    }
}

#[derive(Debug, Clone)]
pub struct MetricsTurn {
    pub turns_started: Counter,
    pub turns_finished: Counter,
    pub turns_faulty: Counter,
    pub turns_ignored: Counter,
    pub responses_stored: Counter,
    pub tokens_entry: Counter,
    pub tokens_output: Counter,
    pub first_text_ms: Histogram,
    pub duration_turn_ms: Histogram,
    pub wait_grouping_ms: Histogram,
    pub window_esticadas: Counter,
    pub window_direct: Counter,
    pub passages_recovered: Counter,
    pub search_failures: Counter,
    pub failures_model_deferred: Counter,
    pub failures_model_definitive: Counter,
    pub failures_model_refused: Counter,
    pub searches_puladas_g3: Counter,
    pub products_chosen_g5: Counter,
    pub closed_g8: Counter,
    pub revisions_g6: Counter,
    pub reprovadas_g6: Counter,
    pub responses_safe_g6: Counter,
    pub g7_detectados: Counter,
    pub g7_responses_default: Counter,
    pub g7_transfer: Counter,
    pub guard_blocks: Counter,
    pub guard_quarantines: Counter,
    pub guard_regenerations: Counter,
    pub guard_safe_replies: Counter,
}

impl MetricsTurn {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        Ok(Self {
            turns_started: registration.counter(
                "poph_turns_started_total",
                "Turnos abertos no banco.",
            )?,
            turns_finished: registration.counter(
                "poph_turns_finished_total",
                "Turnos concluídos com resposta gravada.",
            )?,
            turns_faulty: registration.counter(
                "poph_turns_faulty_total",
                "Turnos que falharam (provedor, tempo máximo ou sem vaga).",
            )?,
            turns_ignored: registration.counter(
                "poph_turns_ignored_total",
                "Turnos ignorados (agente inativo, conversa transferida ou mensagem já respondida).",
            )?,
            responses_stored: registration.counter(
                "poph_turns_responses_total",
                "Respostas do agente gravadas em messages e na outbox.",
            )?,
            tokens_entry: registration.counter(
                "poph_turns_input_tokens_total",
                "Tokens de entrada somados nos turnos.",
            )?,
            tokens_output: registration.counter(
                "poph_turns_output_tokens_total",
                "Tokens de saída somados nos turnos.",
            )?,
            first_text_ms: registration.histogram(
                "poph_turns_first_text_ms",
                "Tempo até o primeiro pedaço de texto do modelo, em milissegundos.",
                &[100.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 12_000.0, 30_000.0],
            )?,
            duration_turn_ms: registration.histogram(
                "poph_turns_duration_ms",
                "Duração total do turno, em milissegundos.",
                &[50.0, 200.0, 500.0, 1_000.0, 3_000.0, 8_000.0, 20_000.0, 60_000.0],
            )?,
            wait_grouping_ms: registration.histogram(
                "poph_turns_wait_grouping_ms",
                "Espera da janela de agrupamento antes de montar o turno, em milissegundos.",
                &[0.0, 100.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0],
            )?,
            window_esticadas: registration.counter(
                "poph_turns_windows_stretched_total",
                "Janelas de agrupamento esticadas pelo G2 (esperar mais, HR-30).",
            )?,
            window_direct: registration.counter(
                "poph_turns_windows_direct_total",
                "Janelas de agrupamento encurtadas pelo G2 (processar agora, HR-30).",
            )?,
            passages_recovered: registration.counter(
                "poph_turns_passages_recovered_total",
                "Trechos da base de conhecimento injetados nos prompts.",
            )?,
            search_failures: registration.counter(
                "poph_turns_search_failures_total",
                "Buscas na base de conhecimento que falharam (o turno seguiu sem trechos).",
            )?,
            failures_model_deferred: registration.counter(
                "poph_turns_model_failure_deferred_total",
                "Mensagens adiadas porque o modelo falhou; serão tentadas de novo.",
            )?,
            failures_model_definitive: registration.counter(
                "poph_turns_model_failure_definitive_total",
                "Mensagens concluídas sem resposta depois de esgotar as tentativas do modelo.",
            )?,
            failures_model_refused: registration.counter(
                "poph_turns_model_failure_refused_total",
                "Mensagens concluídas sem repetir porque o provedor recusou o pedido (chave, modelo ou pedido).",
            )?,
            searches_puladas_g3: registration.counter(
                "poph_turns_searches_skipped_g3_total",
                "Turnos em que o G3 dispensou a base e o catálogo (mensagem classificada como nada).",
            )?,
            products_chosen_g5: registration.counter(
                "poph_turns_products_chosen_g5_total",
                "Turnos em que o G5 escolheu o produto do cliente entre os candidatos da busca.",
            )?,
            closed_g8: registration.counter(
                "poph_turns_closed_g8_total",
                "Turnos em que o G8 encerrou a conversa pelo cliente, sem chamar o modelo de texto.",
            )?,
            revisions_g6: registration.counter(
                "poph_turns_revisions_g6_total",
                "Respostas revisadas pelo G6 antes do envio (HR-34).",
            )?,
            reprovadas_g6: registration.counter(
                "poph_turns_rejected_g6_total",
                "Respostas reprovadas pelo G6 que custaram uma regeneração ao modelo.",
            )?,
            responses_safe_g6: registration.counter(
                "poph_turns_safe_responses_g6_total",
                "Respostas trocadas pela resposta segura do agente, depois de uma regeneração também reprovada.",
            )?,
            g7_detectados: registration.counter(
                "poph_turns_g7_detected_total",
                "Turnos em que o G7 classificou a mensagem ou o texto do arquivo como injeção ou abuso.",
            )?,
            g7_responses_default: registration.counter(
                "poph_turns_g7_default_responses_total",
                "Turnos em que o G7 respondeu o texto neutro sem chamar o modelo de texto.",
            )?,
            g7_transfer: registration.counter(
                "poph_turns_g7_transferred_total",
                "Turnos em que o G7 transferiu a conversa para humano pelo caminho do G1.",
            )?,
            guard_blocks: registration.counter(
                "poph_turns_guard_blocks_total",
                "Turnos bloqueados pelo Estágio 1 dos guards antes do modelo de texto.",
            )?,
            guard_quarantines: registration.counter(
                "poph_turns_guard_quarantines_total",
                "Saídas de ferramenta colocadas em quarentena pelo Estágio 2 dos guards.",
            )?,
            guard_regenerations: registration.counter(
                "poph_turns_guard_regenerations_total",
                "Respostas reprovadas pelo Estágio 3 dos guards que custaram uma regeneração.",
            )?,
            guard_safe_replies: registration.counter(
                "poph_turns_guard_safe_responses_total",
                "Respostas trocadas pela resposta segura depois da segunda reprovação dos guards.",
            )?,
        })
    }

    pub fn own() -> Self {
        let registration = Registry::new();
        Self::register(&registration).expect("catálogo de métricas de turno sem conflito de nome")
    }
}
