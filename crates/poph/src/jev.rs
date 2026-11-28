//! `poph jev eval <gate> <arquivo>`: mede um gate do Jev sobre um conjunto rotulado (HR-28).
//!
//! Uso: `poph jev eval g1 tests/jev/g1.jsonl` (e `--json` para o relatório estável).
//!
//! O comando é a ferramenta de calibração de cada gate: imprime acerto, abstenção e latência, que
//! são os três números que o PRD §10 exige antes de ligar um gate por padrão. Sem `TYPESAFE_API_KEY`
//! no ambiente ele não inventa medição: falha com a instrução do que falta.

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

/// Subcomandos do `poph jev`.
#[derive(Debug, Subcommand)]
pub enum AcaoJev {
    /// Mede um gate sobre um conjunto rotulado (JSON Lines com `estado` e `esperado`).
    Eval(EvalArgs),
}

/// Opções do `poph jev eval`.
#[derive(Debug, Args)]
pub struct EvalArgs {
    /// Gate a medir: `g1` a `g9`.
    #[arg(help = "Gate a medir: g1 a g9 ou um dos guard_*.", long_help = GATE_HELP)]
    pub gate: String,

    /// Arquivo do conjunto rotulado (JSON Lines).
    pub arquivo: PathBuf,

    /// Saída em JSON (formato estável, com o detalhe por caso).
    #[arg(long)]
    pub json: bool,
}

/// Executa o `poph jev`.
pub fn executar(flag: Option<PathBuf>, ambiente: &config::Environment, acao: AcaoJev) -> ExitCode {
    match acao {
        AcaoJev::Eval(args) => match rodar_eval(flag, ambiente, args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(mensagem) => support::failure(mensagem),
        },
    }
}

const GATE_HELP: &str = concat!(
    "Gate a medir: g1 a g9 ou um dos seguintes identificadores:\n",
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
            Self::Guard(id) => Err(format!(
                "o guard {id} ainda não tem uma definição neste binário"
            )),
        }
    }
}

fn rodar_eval(
    flag: Option<PathBuf>,
    ambiente: &config::Environment,
    args: EvalArgs,
) -> Result<(), String> {
    let gate = EvalGate::parse(&args.gate).ok_or_else(|| {
        format!(
            "gate `{}` desconhecido; consulte poph jev eval --help",
            args.gate
        )
    })?;
    let casos = read_dataset(&args.arquivo).map_err(|erro| erro.to_string())?;

    let pasta = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let arquivo = config::resolve_file(flag.as_deref(), ambiente, &pasta);
    let configuracao = config::load(arquivo.as_deref(), ambiente)
        .map_err(|erro| format!("configuração inválida: {erro}"))?;
    let chave = config::secrets(ambiente).typesafe.ok_or_else(|| {
        "defina TYPESAFE_API_KEY no ambiente desta sessão para medir o gate no Jev de verdade"
            .to_owned()
    })?;
    let cliente =
        JevClientConfig::from_config(&configuracao.jev, chave).map_err(|erro| erro.to_string())?;
    let registro = poph_types::Registry::new();
    let metricas =
        BaseMetrics::register(&registro).map_err(|erro| format!("métricas base: {erro}"))?;
    let transporte = JevClient::new(cliente, metricas).map_err(|erro| erro.to_string())?;
    let motor = JevEngine::new(
        std::sync::Arc::new(transporte),
        configuracao.jev.gates,
        configuracao.jev.model.clone(),
    );

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|erro| format!("não consegui iniciar o runtime: {erro}"))?;
    let relatorio = runtime.block_on(gate.measure(&motor, &casos))?;

    if args.json {
        let valor = serde_json::json!({
            "versao_relatorio": 1,
            "arquivo": args.arquivo.display().to_string(),
            "relatorio": relatorio,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&valor).unwrap_or_default()
        );
    } else {
        print!("{}", relatorio.texto(&args.arquivo.display().to_string()));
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
