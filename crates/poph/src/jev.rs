use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_jev::{
    EvalReport, GuardId, IdGate, JevClient, JevClientConfig, JevEngine, LabeledCase,
    evaluate_dataset, evaluate_guard_dataset, read_dataset,
};
use poph_types::BaseMetrics;

use crate::config;
use crate::support;

#[derive(Debug, Subcommand)]
pub enum JevAction {
    #[command(
        about = "Measures a gate over a labelled set (JSON Lines with `estado` and `esperado`)"
    )]
    Eval(EvalArgs),
}

#[derive(Debug, Args)]
pub struct EvalArgs {
    #[arg(help = "Gate to measure: `g1` to `g9` or one of `guard_*`", long_help = GATE_HELP)]
    pub gate: String,

    #[arg(value_name = "FILE", help = "Labelled set file (JSON Lines)")]
    pub dataset: PathBuf,

    #[arg(long, help = "JSON output (stable format, with the per-case detail)")]
    pub json: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    action: JevAction,
) -> ExitCode {
    match action {
        JevAction::Eval(args) => match run_eval(flag, environment, args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => support::failure(message),
        },
    }
}

const GATE_HELP: &str = concat!(
    "Gate to measure: g1 to g9 or one of the following identifiers:\n",
    "guard_2a_override, guard_2b_leak, guard_2c_indirect, guard_2d_authority, ",
    "guard_2e_jailbreak, guard_3_invented_info, guard_4_commitment, ",
    "guard_5_third_party_leak, guard_10_unexecuted_claim"
);

enum EvalGate {
    Legacy(IdGate),
    Guard(GuardId),
}

impl EvalGate {
    fn parse(text: &str) -> Option<Self> {
        IdGate::from_text(text)
            .map(Self::Legacy)
            .or_else(|| GuardId::from_text(text).map(Self::Guard))
    }

    async fn measure(
        self,
        engine: &JevEngine,
        cases: &[LabeledCase],
    ) -> Result<EvalReport, String> {
        match self {
            Self::Legacy(id) => Ok(evaluate_dataset(engine, id, cases).await),
            Self::Guard(id) if engine.has_guard(id) => {
                Ok(evaluate_guard_dataset(engine, id, cases).await)
            }
            Self::Guard(id) => Err(format!("guard {id} has no definition in this binary yet")),
        }
    }
}

fn run_eval(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    args: EvalArgs,
) -> Result<(), String> {
    let gate = EvalGate::parse(&args.gate)
        .ok_or_else(|| format!("unknown gate `{}`; see poph jev eval --help", args.gate))?;
    let cases = read_dataset(&args.dataset).map_err(|error| error.to_string())?;

    let current_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let config_path = config::resolve_file(flag.as_deref(), environment, &current_dir);
    let harness_config = config::load(config_path.as_deref(), environment)
        .map_err(|error| format!("invalid configuration: {error}"))?;
    let api_key = config::secrets(environment).typesafe.ok_or_else(|| {
        "set TYPESAFE_API_KEY in this session environment to measure the gate on the real Jev"
            .to_owned()
    })?;
    let client_config = JevClientConfig::from_config(&harness_config.jev, api_key)
        .map_err(|error| error.to_string())?;
    let registry = poph_types::Registry::new();
    let metrics =
        BaseMetrics::register(&registry).map_err(|error| format!("base metrics: {error}"))?;
    let client = JevClient::new(client_config, metrics).map_err(|error| error.to_string())?;
    let engine = JevEngine::new(
        std::sync::Arc::new(client),
        harness_config.jev.gates,
        harness_config.jev.model.clone(),
    );

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("could not start the runtime: {error}"))?;
    let report = runtime.block_on(gate.measure(&engine, &cases))?;

    if args.json {
        let value = serde_json::json!({
            "versao_relatorio": 1,
            "arquivo": args.dataset.display().to_string(),
            "relatorio": report,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        );
    } else {
        print!("{}", report.texto(&args.dataset.display().to_string()));
    }
    Ok(())
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    #[test]
    fn eval_help_lists_all_guard_ids_and_parser_keeps_legacy_aliases() {
        let mut eval = EvalArgs::augment_args(clap::Command::new("eval"));
        let help = eval.render_long_help().to_string();
        for id in GuardId::ALL {
            assert!(help.contains(id.as_text()));
            assert!(
                matches!(EvalGate::parse(id.as_text()), Some(EvalGate::Guard(found)) if found == id)
            );
        }
        assert!(matches!(
            EvalGate::parse(" GUARD-2C-INDIRECT "),
            Some(EvalGate::Guard(GuardId::IndirectInjection))
        ));
        assert!(matches!(
            EvalGate::parse("1"),
            Some(EvalGate::Legacy(IdGate::G1))
        ));
    }
}
