use blake3 as _;

pub mod authoring;
pub mod availability;
pub mod cache;
pub mod compiler;
pub mod diagnostics;
pub mod diff;
pub mod engine;
pub mod formatter;
pub mod ir;
pub mod language;
pub mod locales;
pub mod prompt;
pub mod rules;
pub mod simulation;
pub mod validator;

pub use authoring::{
    Anchor, AnchorKind, PROJECTION_VERSION, Projection, ProjectionStatus, ProjectionStop, project,
};
pub use availability::{Availability, availability};
pub use cache::{
    DEFAULT_CAP_MB, ENTRY_FIXED_COST, MAX_BATCH_WAIT, Metrics, RevisionCache, RevisionKey,
    WEIGHT_FACTOR, entry_weight, sha256_of_source,
};
pub use compiler::{Compiled, Limits, LoadFailure, compile, load};
pub use diagnostics::{Code, Diagnostic, Severity};
pub use diff::{Change, ChangeType, Impact, diff};
pub use engine::{
    Context, Event, Fields, MAX_DECISION_HOPS, ProducedEffect, Receipt, State, TransitionOutcome,
    abandon, entry_effects, execute_action, missing_fields, required_actors, start, step_data,
};
pub use formatter::{FormatFailure, WIDTH, format, format_with, print};
pub use ir::Ir;
pub use prompt::{BLOCK_CAP, render_block, render_block_with_locale, stage_block};
pub use rules::{Data, RuleError, RuleEvaluator, RuleLimits, evaluate, snapshot_from_json};
pub use simulation::{
    CandidateAction, EffectIntent, MAX_DATA_BYTES, MAX_OUTPUT_BYTES, MAX_SIMULATION_NODES,
    MAX_TOTAL_TIME, MAX_TRANSITIONS, MissingField, SIMULATION_VERSION, SYNTHETIC_CASE_ID,
    SYNTHETIC_CLIENT_PEER, Simulation, SimulationAction, SimulationContext, SimulationError,
    SimulationFailure, SimulationOptions, SimulationRequest, SimulationState, SimulationStatus,
    SimulationStop, SimulationStopResult, SimulationStopStatus, TimelineEntry, simulate,
};
pub use validator::{Department, MAX_NODES, Resolution, resolve_departments, validate};
