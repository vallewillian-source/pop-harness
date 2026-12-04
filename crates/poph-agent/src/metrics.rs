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
    pub config_invalidated: Counter,
    pub config_bytes: Gauge,
    pub agents_load: Gauge,
    pub wait_slot_seconds: Histogram,
}

impl MetricsMemory {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        Ok(Self {
            actors_live: registration.gauge(
                "poph_actors_live",
                "Conversations with a live actor in process memory.",
            )?,
            actors_despejados: registration.counter(
                "poph_actors_evicted_total",
                "Actors discarded for idleness.",
            )?,
            actors_above_cap: registration.counter(
                "poph_actors_above_cap_total",
                "Requests that went over the actor cap because there was no idle actor to evict.",
            )?,
            events_delivered: registration.counter(
                "poph_events_delivered_total",
                "Events delivered to the queue of a conversation actor.",
            )?,
            events_refused: registration.counter(
                "poph_events_refused_total",
                "Events refused because the conversation queue was full.",
            )?,
            config_hits: registration.counter(
                "poph_config_hot_hits_total",
                "Agent config reads served from the cache.",
            )?,
            config_errors: registration.counter(
                "poph_config_hot_errors_total",
                "Agent config reads that had to reread the database.",
            )?,
            config_invalidated: registration.counter(
                "poph_config_hot_invalidated_total",
                "Hot config reloaded because the agent version changed.",
            )?,
            config_bytes: registration.gauge(
                "poph_config_hot_bytes",
                "Estimated memory held by the hot config cache, in bytes.",
            )?,
            agents_load: registration.gauge(
                "poph_config_agents_total",
                "Agents with hot config loaded (distinct from poph_agents_loaded of the base catalog).",
            )?,
            wait_slot_seconds: registration.histogram(
                "poph_slot_wait_seconds",
                "Wait time for a concurrency slot, in seconds.",
                &[0.0001, 0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 30.0],
            )?,
        })
    }

    pub fn own() -> Self {
        let registration = Registry::new();
        Self::register(&registration).expect("metrics catalog without a name conflict")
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
                "G9 decisions that started a service flow.",
            )?,
            none: registration.counter(
                "poph_flows_g9_none_total",
                "G9 decisions in which the Jev answered that no flow applies.",
            )?,
            below_threshold: registration.counter(
                "poph_flows_g9_below_threshold_total",
                "G9 decisions with confidence or margin below the threshold (nothing starts).",
            )?,
            fallback: registration.counter(
                "poph_flows_g9_fallback_total",
                "Turns in which G9 did not decide and the catalog was offered to the model.",
            )?,
        })
    }

    pub fn own() -> Self {
        let registration = Registry::new();
        Self::register(&registration).expect("G9 catalog without a name conflict")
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
                "Inbox items not processed yet, summed across orgs.",
            )?,
            outbox_sending: registration.gauge(
                "poph_flow_outbox_sending",
                "Outbox items in sending (delivered to the channel, without confirmation).",
            )?,
            entries_new: registration.counter(
                "poph_flow_entries_new_total",
                "New deliveries written to the inbox.",
            )?,
            entries_duplicated: registration.counter(
                "poph_flow_entries_duplicated_total",
                "Repeated deliveries discarded by the inbox unique key.",
            )?,
            entries_invalid: registration.counter(
                "poph_flow_entries_invalid_total",
                "Inbox items whose event could not be read.",
            )?,
            entries_deferred: registration.counter(
                "poph_flow_entries_deferred_total",
                "Dispatches deferred because the queue was full or the actor was busy.",
            )?,
            entries_desistentes: registration.counter(
                "poph_flow_entries_abandoned_total",
                "Inbox items recorded without processing after the dispatch attempts ran out.",
            )?,
            entries_finished: registration.counter(
                "poph_flow_entries_finished_total",
                "Inbox items completed by the turn.",
            )?,
            outputs_sent: registration.counter(
                "poph_flow_outputs_sent_total",
                "Outputs delivered to the channel with confirmation.",
            )?,
            outputs_transient: registration.counter(
                "poph_flow_outputs_transient_total",
                "Send attempts that failed transiently.",
            )?,
            outputs_definitive: registration.counter(
                "poph_flow_outputs_definitive_total",
                "Send attempts that failed definitively.",
            )?,
            outputs_exhausted: registration.counter(
                "poph_flow_outputs_exhausted_total",
                "Outputs that ran out of attempts before a successful send.",
            )?,
            resends_resumption: registration.counter(
                "poph_flow_resends_resumption_total",
                "Outputs in sending resent when the startup resumes.",
            )?,
        })
    }

    pub fn own() -> Self {
        let registration = Registry::new();
        Self::register(&registration).expect("flow metrics catalog without a name conflict")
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
                "Turns opened in the database.",
            )?,
            turns_finished: registration.counter(
                "poph_turns_finished_total",
                "Turns completed with a stored reply.",
            )?,
            turns_faulty: registration.counter(
                "poph_turns_faulty_total",
                "Turns that failed (provider, maximum time or no slot).",
            )?,
            turns_ignored: registration.counter(
                "poph_turns_ignored_total",
                "Turns skipped (inactive agent, transferred conversation or message already answered).",
            )?,
            responses_stored: registration.counter(
                "poph_turns_responses_total",
                "Agent replies stored in messages and in the outbox.",
            )?,
            tokens_entry: registration.counter(
                "poph_turns_input_tokens_total",
                "Input tokens summed across turns.",
            )?,
            tokens_output: registration.counter(
                "poph_turns_output_tokens_total",
                "Output tokens summed across turns.",
            )?,
            first_text_ms: registration.histogram(
                "poph_turns_first_text_ms",
                "Time until the first piece of text from the model, in milliseconds.",
                &[100.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 12_000.0, 30_000.0],
            )?,
            duration_turn_ms: registration.histogram(
                "poph_turns_duration_ms",
                "Total turn duration, in milliseconds.",
                &[50.0, 200.0, 500.0, 1_000.0, 3_000.0, 8_000.0, 20_000.0, 60_000.0],
            )?,
            wait_grouping_ms: registration.histogram(
                "poph_turns_wait_grouping_ms",
                "Wait of the grouping window before assembling the turn, in milliseconds.",
                &[0.0, 100.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0],
            )?,
            window_esticadas: registration.counter(
                "poph_turns_windows_stretched_total",
                "Grouping windows stretched by G2 (wait more, HR-30).",
            )?,
            window_direct: registration.counter(
                "poph_turns_windows_direct_total",
                "Grouping windows shortened by G2 (process now, HR-30).",
            )?,
            passages_recovered: registration.counter(
                "poph_turns_passages_recovered_total",
                "Knowledge base passages injected into the prompts.",
            )?,
            search_failures: registration.counter(
                "poph_turns_search_failures_total",
                "Knowledge base searches that failed (the turn continued without passages).",
            )?,
            failures_model_deferred: registration.counter(
                "poph_turns_model_failure_deferred_total",
                "Messages deferred because the model failed; they will be tried again.",
            )?,
            failures_model_definitive: registration.counter(
                "poph_turns_model_failure_definitive_total",
                "Messages completed without a reply after the model attempts ran out.",
            )?,
            failures_model_refused: registration.counter(
                "poph_turns_model_failure_refused_total",
                "Messages completed without retrying because the provider refused the request (key, model or request).",
            )?,
            searches_puladas_g3: registration.counter(
                "poph_turns_searches_skipped_g3_total",
                "Turns in which G3 dismissed the base and the catalog (message classified as nothing).",
            )?,
            products_chosen_g5: registration.counter(
                "poph_turns_products_chosen_g5_total",
                "Turns in which G5 chose the customer product among the search candidates.",
            )?,
            closed_g8: registration.counter(
                "poph_turns_closed_g8_total",
                "Turns in which G8 closed the conversation on the customer's behalf, without calling the text model.",
            )?,
            revisions_g6: registration.counter(
                "poph_turns_revisions_g6_total",
                "Replies revised by G6 before sending (HR-34).",
            )?,
            reprovadas_g6: registration.counter(
                "poph_turns_rejected_g6_total",
                "Replies rejected by G6 that cost one regeneration from the model.",
            )?,
            responses_safe_g6: registration.counter(
                "poph_turns_safe_responses_g6_total",
                "Replies replaced by the agent safe reply, after a regeneration that was also rejected.",
            )?,
            g7_detectados: registration.counter(
                "poph_turns_g7_detected_total",
                "Turns in which G7 classified the message or the file text as injection or abuse.",
            )?,
            g7_responses_default: registration.counter(
                "poph_turns_g7_default_responses_total",
                "Turns in which G7 answered the neutral text without calling the text model.",
            )?,
            g7_transfer: registration.counter(
                "poph_turns_g7_transferred_total",
                "Turns in which G7 transferred the conversation to a human through the G1 path.",
            )?,
            guard_blocks: registration.counter(
                "poph_turns_guard_blocks_total",
                "Turns blocked by Stage 1 of the guards before the text model.",
            )?,
            guard_quarantines: registration.counter(
                "poph_turns_guard_quarantines_total",
                "Tool outputs quarantined by Stage 2 of the guards.",
            )?,
            guard_regenerations: registration.counter(
                "poph_turns_guard_regenerations_total",
                "Replies rejected by Stage 3 of the guards that cost one regeneration.",
            )?,
            guard_safe_replies: registration.counter(
                "poph_turns_guard_safe_responses_total",
                "Replies replaced by the safe reply after the second rejection from the guards.",
            )?,
        })
    }

    pub fn own() -> Self {
        let registration = Registry::new();
        Self::register(&registration).expect("turn metrics catalog without a name conflict")
    }
}
