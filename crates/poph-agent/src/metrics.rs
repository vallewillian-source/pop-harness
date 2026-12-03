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
                "poph_atores_vivos",
                "Conversas com ator vivo na memória do processo.",
            )?,
            actors_despejados: registration.counter(
                "poph_atores_despejados_total",
                "Atores descartados por ociosidade.",
            )?,
            actors_above_cap: registration.counter(
                "poph_atores_acima_do_teto_total",
                "Pedidos que passaram do teto de atores por não haver ator ocioso para despejar.",
            )?,
            events_delivered: registration.counter(
                "poph_eventos_entregues_total",
                "Eventos entregues à fila do ator de uma conversa.",
            )?,
            events_refused: registration.counter(
                "poph_eventos_recusados_total",
                "Eventos recusados porque a fila da conversa estava cheia.",
            )?,
            config_hits: registration.counter(
                "poph_config_quente_acertos_total",
                "Leituras de config do agente atendidas pelo cache.",
            )?,
            config_errors: registration.counter(
                "poph_config_quente_erros_total",
                "Leituras de config do agente que precisaram reler o banco.",
            )?,
            config_invalidadas: registration.counter(
                "poph_config_quente_invalidadas_total",
                "Config quente recarregada porque a versão do agente mudou.",
            )?,
            config_bytes: registration.gauge(
                "poph_config_quente_bytes",
                "Memória estimada ocupada pelo cache de config quente, em bytes.",
            )?,
            agents_load: registration.gauge(
                "poph_config_agentes_total",
                "Agentes com config quente carregada (distinto de poph_agentes_carregados do catálogo base).",
            )?,
            wait_slot_seconds: registration.histogram(
                "poph_espera_vaga_segundos",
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
                "poph_fluxos_g9_iniciou_total",
                "Decisões do G9 que iniciaram um fluxo de atendimento.",
            )?,
            none: registration.counter(
                "poph_fluxos_g9_nenhum_total",
                "Decisões do G9 em que o Jev respondeu que nenhum fluxo se aplica.",
            )?,
            below_threshold: registration.counter(
                "poph_fluxos_g9_abaixo_do_limiar_total",
                "Decisões do G9 com confiança ou margem abaixo do limiar (nada inicia).",
            )?,
            fallback: registration.counter(
                "poph_fluxos_g9_fallback_total",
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
                "poph_fluxo_inbox_pendentes",
                "Itens da inbox ainda não processados, somados entre as orgs.",
            )?,
            outbox_sending: registration.gauge(
                "poph_fluxo_outbox_enviando",
                "Itens da outbox em sending (entregues ao canal, sem confirmação).",
            )?,
            entries_new: registration.counter(
                "poph_fluxo_entradas_novas_total",
                "Entregas novas gravadas na inbox.",
            )?,
            entries_duplicated: registration.counter(
                "poph_fluxo_entradas_duplicadas_total",
                "Entregas repetidas descartadas pela chave única da inbox.",
            )?,
            entries_invalid: registration.counter(
                "poph_fluxo_entradas_invalidas_total",
                "Itens da inbox cujo evento não pôde ser lido.",
            )?,
            entries_deferred: registration.counter(
                "poph_fluxo_entradas_adiadas_total",
                "Despachos adiados por fila cheia ou ator ocupado.",
            )?,
            entries_desistentes: registration.counter(
                "poph_fluxo_entradas_desistentes_total",
                "Itens da inbox registrados sem processar depois de esgotar as tentativas de despacho.",
            )?,
            entries_finished: registration.counter(
                "poph_fluxo_entradas_concluidas_total",
                "Itens da inbox concluídos pelo turno.",
            )?,
            outputs_sent: registration.counter(
                "poph_fluxo_saidas_enviadas_total",
                "Saídas entregues ao canal com confirmação.",
            )?,
            outputs_transient: registration.counter(
                "poph_fluxo_saidas_transitorias_total",
                "Tentativas de envio que falharam de forma transitória.",
            )?,
            outputs_definitive: registration.counter(
                "poph_fluxo_saidas_definitivas_total",
                "Tentativas de envio que falharam de forma definitiva.",
            )?,
            outputs_exhausted: registration.counter(
                "poph_fluxo_saidas_esgotadas_total",
                "Saídas que esgotaram as tentativas antes de um envio bem-sucedido.",
            )?,
            resends_resumption: registration.counter(
                "poph_fluxo_reenvios_retomada_total",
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
                "poph_turnos_iniciados_total",
                "Turnos abertos no banco.",
            )?,
            turns_finished: registration.counter(
                "poph_turnos_concluidos_total",
                "Turnos concluídos com resposta gravada.",
            )?,
            turns_faulty: registration.counter(
                "poph_turnos_falhos_total",
                "Turnos que falharam (provedor, tempo máximo ou sem vaga).",
            )?,
            turns_ignored: registration.counter(
                "poph_turnos_ignorados_total",
                "Turnos ignorados (agente inativo, conversa transferida ou mensagem já respondida).",
            )?,
            responses_stored: registration.counter(
                "poph_turnos_respostas_total",
                "Respostas do agente gravadas em messages e na outbox.",
            )?,
            tokens_entry: registration.counter(
                "poph_turnos_tokens_entrada_total",
                "Tokens de entrada somados nos turnos.",
            )?,
            tokens_output: registration.counter(
                "poph_turnos_tokens_saida_total",
                "Tokens de saída somados nos turnos.",
            )?,
            first_text_ms: registration.histogram(
                "poph_turnos_primeiro_texto_ms",
                "Tempo até o primeiro pedaço de texto do modelo, em milissegundos.",
                &[100.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 12_000.0, 30_000.0],
            )?,
            duration_turn_ms: registration.histogram(
                "poph_turnos_duracao_ms",
                "Duração total do turno, em milissegundos.",
                &[50.0, 200.0, 500.0, 1_000.0, 3_000.0, 8_000.0, 20_000.0, 60_000.0],
            )?,
            wait_grouping_ms: registration.histogram(
                "poph_turnos_espera_agrupamento_ms",
                "Espera da janela de agrupamento antes de montar o turno, em milissegundos.",
                &[0.0, 100.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0],
            )?,
            window_esticadas: registration.counter(
                "poph_turnos_janelas_esticadas_total",
                "Janelas de agrupamento esticadas pelo G2 (esperar mais, HR-30).",
            )?,
            window_direct: registration.counter(
                "poph_turnos_janelas_diretas_total",
                "Janelas de agrupamento encurtadas pelo G2 (processar agora, HR-30).",
            )?,
            passages_recovered: registration.counter(
                "poph_turnos_trechos_recuperados_total",
                "Trechos da base de conhecimento injetados nos prompts.",
            )?,
            search_failures: registration.counter(
                "poph_turnos_busca_falhas_total",
                "Buscas na base de conhecimento que falharam (o turno seguiu sem trechos).",
            )?,
            failures_model_deferred: registration.counter(
                "poph_turnos_falha_modelo_adiadas_total",
                "Mensagens adiadas porque o modelo falhou; serão tentadas de novo.",
            )?,
            failures_model_definitive: registration.counter(
                "poph_turnos_falha_modelo_definitivas_total",
                "Mensagens concluídas sem resposta depois de esgotar as tentativas do modelo.",
            )?,
            failures_model_refused: registration.counter(
                "poph_turnos_falha_modelo_recusadas_total",
                "Mensagens concluídas sem repetir porque o provedor recusou o pedido (chave, modelo ou pedido).",
            )?,
            searches_puladas_g3: registration.counter(
                "poph_turnos_buscas_puladas_g3_total",
                "Turnos em que o G3 dispensou a base e o catálogo (mensagem classificada como nada).",
            )?,
            products_chosen_g5: registration.counter(
                "poph_turnos_produtos_escolhidos_g5_total",
                "Turnos em que o G5 escolheu o produto do cliente entre os candidatos da busca.",
            )?,
            closed_g8: registration.counter(
                "poph_turnos_encerrados_g8_total",
                "Turnos em que o G8 encerrou a conversa pelo cliente, sem chamar o modelo de texto.",
            )?,
            revisions_g6: registration.counter(
                "poph_turnos_revisoes_g6_total",
                "Respostas revisadas pelo G6 antes do envio (HR-34).",
            )?,
            reprovadas_g6: registration.counter(
                "poph_turnos_reprovadas_g6_total",
                "Respostas reprovadas pelo G6 que custaram uma regeneração ao modelo.",
            )?,
            responses_safe_g6: registration.counter(
                "poph_turnos_respostas_seguras_g6_total",
                "Respostas trocadas pela resposta segura do agente, depois de uma regeneração também reprovada.",
            )?,
            g7_detectados: registration.counter(
                "poph_turnos_g7_detectados_total",
                "Turnos em que o G7 classificou a mensagem ou o texto do arquivo como injeção ou abuso.",
            )?,
            g7_responses_default: registration.counter(
                "poph_turnos_g7_resposta_padrao_total",
                "Turnos em que o G7 respondeu o texto neutro sem chamar o modelo de texto.",
            )?,
            g7_transfer: registration.counter(
                "poph_turnos_g7_transferidos_total",
                "Turnos em que o G7 transferiu a conversa para humano pelo caminho do G1.",
            )?,
            guard_blocks: registration.counter(
                "poph_turnos_guard_bloqueios_total",
                "Turnos bloqueados pelo Estágio 1 dos guards antes do modelo de texto.",
            )?,
            guard_quarantines: registration.counter(
                "poph_turnos_guard_quarentenas_total",
                "Saídas de ferramenta colocadas em quarentena pelo Estágio 2 dos guards.",
            )?,
            guard_regenerations: registration.counter(
                "poph_turnos_guard_regeneracoes_total",
                "Respostas reprovadas pelo Estágio 3 dos guards que custaram uma regeneração.",
            )?,
            guard_safe_replies: registration.counter(
                "poph_turnos_guard_respostas_seguras_total",
                "Respostas trocadas pela resposta segura depois da segunda reprovação dos guards.",
            )?,
        })
    }

    pub fn own() -> Self {
        let registration = Registry::new();
        Self::register(&registration).expect("catálogo de métricas de turno sem conflito de nome")
    }
}
