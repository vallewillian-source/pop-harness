use std::time::Duration;

use poph_agent::entry_output::Fluxo;
use poph_agent::turn::TransportConsole;
use tokio::task::JoinHandle;

use crate::state::ServerState;

pub const INTERRUPTED_REASON: &str =
    "interrupted: the process crashed in the middle of the interaction; the message was kept";

pub fn start(state: &ServerState) -> Option<JoinHandle<()>> {
    let flow = state.turn.clone()?;
    let interval: Duration = state.turn_interval;
    tracing::info!(
        target: "poph_server::turno",
        interval_ms = u64::try_from(interval.as_millis()).unwrap_or(u64::MAX),
        "turn enabled: the received messages are read and answered"
    );
    Some(tokio::spawn(async move {
        acknowledge_console_output(&flow).await;
        loop {
            dispatch_once(&flow);
            tokio::time::sleep(interval).await;
        }
    }))
}

pub fn recover_interrupted_turns(state: &ServerState) -> u64 {
    let before = state
        .started_at
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(i64::MAX);
    let mut closed = 0u64;
    let mut orgs = 0u64;
    for org in known_orgs(state) {
        orgs += 1;
        match state
            .store
            .turns()
            .fail_orphans(org, INTERRUPTED_REASON, before)
        {
            Ok(count) => closed += count,
            Err(error) => tracing::warn!(
                target: "poph_server::turno",
                org = %org,
                reason = %error,
                "could not close the interrupted turns of this org; it tries on the next start"
            ),
        }
    }
    if closed > 0 {
        tracing::warn!(
            target: "poph_server::turno",
            closed_turns = closed,
            "turns interrupted by a previous crash closed as failure"
        );
    } else {
        tracing::debug!(
            target: "poph_server::turno",
            orgs,
            "no turn interrupted by a previous crash"
        );
    }
    closed
}

async fn acknowledge_console_output(flow: &Fluxo) {
    let orgs = match flow.orgs() {
        Ok(orgs) => orgs,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::turno",
                reason = %error,
                "could not list the orgs to confirm the console exit; the loop goes on"
            );
            return;
        }
    };
    let transport = TransportConsole::silencioso();
    for org in orgs {
        match flow.send_pending_console(org, &transport).await {
            Ok(report) if report.sent > 0 => tracing::info!(
                target: "poph_server::turno",
                org = %org,
                items = report.sent,
                "console exit confirmed at start"
            ),
            Ok(_) => {}
            Err(error) => tracing::warn!(
                target: "poph_server::turno",
                org = %org,
                reason = %error,
                "could not confirm the console exit at start; it tries on the next turn"
            ),
        }
    }
}

fn known_orgs(state: &ServerState) -> Vec<poph_types::OrgId> {
    let mut orgs = Vec::new();
    let mut after = None;
    loop {
        match state
            .store
            .orgs()
            .list(poph_store::Page { after, limit: 200 })
        {
            Ok(page) => {
                let last = page.len() < 200;
                after = page.last().map(|org| org.id.as_uuid());
                orgs.extend(page.into_iter().map(|org| org.id));
                if last {
                    break;
                }
            }
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::turno",
                    reason = %error,
                    "could not list the orgs for the turn recovery"
                );
                break;
            }
        }
    }
    orgs
}

fn dispatch_once(flow: &Fluxo) {
    let orgs = match flow.orgs() {
        Ok(orgs) => orgs,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::turno",
                reason = %error,
                "could not list the orgs to read the queue; it tries on the next cycle"
            );
            return;
        }
    };
    for org in orgs {
        if let Err(error) = flow.dispatch(org) {
            tracing::warn!(
                target: "poph_server::turno",
                org = %org,
                reason = %error,
                "could not read the incoming message queue; it tries on the next cycle"
            );
        }
    }
    if let Err(error) = flow.update_medidores() {
        tracing::warn!(
            target: "poph_server::turno",
            reason = %error,
            "could not update the queue measurements"
        );
    }
}
