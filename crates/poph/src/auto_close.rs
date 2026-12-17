use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use poph_store::{Org, Page, Store};
use poph_types::{AutoCloseConfig, HarnessConfig, OrgId};
use serde::Serialize;
use serde_json::json;

use crate::config;
use crate::support::{describe, failure, open_with_configuration, print_json, resolve_org};

const REPORT_VERSION: u64 = 1;
const ORG_PAGE_LIMIT: u32 = 200;
const MINUTE_MS: i64 = 60_000;

#[derive(Debug, Subcommand)]
pub enum AutoCloseAction {
    #[command(
        about = "Shows which conversations the automatic close would close now, with the effective configuration. Writes nothing"
    )]
    Preview(PreviewArgs),
}

#[derive(Debug, Args)]
pub struct PreviewArgs {
    #[arg(long, help = "JSON output (stable format, with `report_version`)")]
    json: bool,
}

pub fn run(
    flag: Option<PathBuf>,
    environment: &config::Environment,
    org: Option<&str>,
    action: AutoCloseAction,
) -> ExitCode {
    let (store, harness_config) = match open_with_configuration(flag, environment) {
        Ok(pair) => pair,
        Err(error) => return failure(error),
    };
    match action {
        AutoCloseAction::Preview(args) => preview(&store, &harness_config, org, args),
    }
}

#[derive(Debug, Serialize)]
struct ConfigView {
    enabled: bool,
    interval_minutes: u32,
    inactivity_minutes: u32,
    max_per_cycle: u32,
    channels: Vec<String>,
}

#[derive(Debug, Serialize)]
struct ItemView {
    id: String,
    channel: String,
    status: String,
    last_customer_age_minutes: i64,
}

#[derive(Debug, Serialize)]
struct OrgView {
    org_id: String,
    slug: String,
    count: usize,
    items: Vec<ItemView>,
}

#[derive(Debug, Serialize)]
struct Report {
    report_version: u64,
    config: ConfigView,
    cutoff_ms: i64,
    orgs: Vec<OrgView>,
    total: usize,
    capped: bool,
}

fn preview(
    store: &Store,
    harness_config: &HarnessConfig,
    org: Option<&str>,
    args: PreviewArgs,
) -> ExitCode {
    let now = poph_store::system_now();
    let report = match build_report(store, &harness_config.auto_close, org, now) {
        Ok(report) => report,
        Err(error) => return failure(error),
    };
    if args.json {
        print_json(&serde_json::to_value(&report).unwrap_or_else(|_| json!({})));
    } else {
        print_report(&report);
    }
    ExitCode::SUCCESS
}

fn build_report(
    store: &Store,
    auto_close: &AutoCloseConfig,
    org: Option<&str>,
    now: i64,
) -> Result<Report, String> {
    let orgs = match org {
        Some(text) => {
            let id = resolve_org(store, text)?;
            vec![org_by_id(store, id)?]
        }
        None => all_orgs(store)?,
    };
    let cutoff = cutoff_ms(now, auto_close.inactivity_minutes);
    let mut remaining = i64::from(auto_close.max_per_cycle);
    let mut capped = false;
    let mut views = Vec::with_capacity(orgs.len());
    for org in &orgs {
        let probe_limit = if remaining > 0 {
            u32::try_from(remaining + 1).unwrap_or(u32::MAX)
        } else {
            1
        };
        let candidates = store
            .auto_close()
            .candidates(org.id, cutoff, &auto_close.channels, probe_limit)
            .map_err(|error| error.to_string())?;
        let shown = usize::try_from(remaining.max(0))
            .unwrap_or(0)
            .min(candidates.len());
        if candidates.len() > shown {
            capped = true;
        }
        let mut items = Vec::with_capacity(shown);
        for candidate in &candidates[..shown] {
            let conversation = store
                .conversations()
                .get(org.id, candidate.id)
                .map_err(|error| describe(&error))?;
            items.push(ItemView {
                id: candidate.id.to_string(),
                channel: conversation.channel,
                status: conversation.status.as_text().to_owned(),
                last_customer_age_minutes: age_minutes(now, candidate.last_customer_at),
            });
        }
        remaining -= i64::try_from(shown).unwrap_or(0);
        views.push(OrgView {
            org_id: org.id.to_string(),
            slug: org.slug.clone(),
            count: items.len(),
            items,
        });
    }
    let total = views.iter().map(|view| view.count).sum();
    Ok(Report {
        report_version: REPORT_VERSION,
        config: ConfigView {
            enabled: auto_close.enabled,
            interval_minutes: auto_close.interval_minutes,
            inactivity_minutes: auto_close.inactivity_minutes,
            max_per_cycle: auto_close.max_per_cycle,
            channels: auto_close.channels.clone(),
        },
        cutoff_ms: cutoff,
        orgs: views,
        total,
        capped,
    })
}

fn org_by_id(store: &Store, id: OrgId) -> Result<Org, String> {
    store.orgs().get(id).map_err(|error| describe(&error))
}

fn all_orgs(store: &Store) -> Result<Vec<Org>, String> {
    let mut orgs = Vec::new();
    let mut after = None;
    loop {
        let batch = store
            .orgs()
            .list(Page {
                after,
                limit: ORG_PAGE_LIMIT,
            })
            .map_err(|error| error.to_string())?;
        let reached_end = batch.len() < usize::try_from(ORG_PAGE_LIMIT).unwrap_or(0);
        after = batch.last().map(|org| org.id.as_uuid());
        orgs.extend(batch);
        if reached_end {
            return Ok(orgs);
        }
    }
}

fn cutoff_ms(now: i64, inactivity_minutes: u32) -> i64 {
    now - i64::from(inactivity_minutes) * MINUTE_MS
}

fn age_minutes(now: i64, last_customer_at: i64) -> i64 {
    (now - last_customer_at).div_euclid(MINUTE_MS)
}

fn print_report(report: &Report) {
    println!("POP Harness: automatic close preview (nothing will be closed)\n");
    println!(
        "Effective configuration: enabled={}, interval_minutes={}, inactivity_minutes={}, max_per_cycle={}, channels={}",
        report.config.enabled,
        report.config.interval_minutes,
        report.config.inactivity_minutes,
        report.config.max_per_cycle,
        report.config.channels.join(",")
    );
    println!(
        "Cutoff: a conversation would close now when its last customer message is before {}.\n",
        report.cutoff_ms
    );
    if report.orgs.is_empty() {
        println!("No org registered.");
        return;
    }
    for org in &report.orgs {
        println!("Org {}: {} would be closed now", org.slug, org.count);
        for item in &org.items {
            println!(
                "  {}  {}  {}  last customer message {} minutes ago",
                item.id, item.channel, item.status, item.last_customer_age_minutes
            );
        }
        println!();
    }
    println!("Total: {} would be closed now.", report.total);
    if report.capped {
        println!("The preview stopped at max_per_cycle: the rest would close on the next cycles.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn auto_close_cutoff_and_age_use_whole_minutes() {
        let now = 1_700_000_000_000;
        assert_eq!(cutoff_ms(now, 60), now - 3_600_000);
        assert_eq!(age_minutes(now, now - 180 * MINUTE_MS), 180);
        assert_eq!(age_minutes(now, now - 180 * MINUTE_MS - 59_999), 180);
        assert_eq!(age_minutes(now, now), 0);
    }

    #[test]
    fn auto_close_report_json_shape_is_stable() {
        let report = Report {
            report_version: REPORT_VERSION,
            config: ConfigView {
                enabled: false,
                interval_minutes: 20,
                inactivity_minutes: 60,
                max_per_cycle: 500,
                channels: vec!["whatsapp".to_owned()],
            },
            cutoff_ms: 1_700_000_000_000,
            orgs: vec![OrgView {
                org_id: "11111111-1111-1111-1111-111111111111".to_owned(),
                slug: "org-one".to_owned(),
                count: 1,
                items: vec![ItemView {
                    id: "22222222-2222-2222-2222-222222222222".to_owned(),
                    channel: "whatsapp".to_owned(),
                    status: "open".to_owned(),
                    last_customer_age_minutes: 180,
                }],
            }],
            total: 1,
            capped: false,
        };
        let value: Value = serde_json::to_value(&report).expect("report serializes");
        let mut top: Vec<&str> = value
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        top.sort_unstable();
        assert_eq!(
            top,
            [
                "capped",
                "config",
                "cutoff_ms",
                "orgs",
                "report_version",
                "total"
            ]
        );
        let mut item_keys: Vec<&str> = value["orgs"][0]["items"][0]
            .as_object()
            .expect("item object")
            .keys()
            .map(String::as_str)
            .collect();
        item_keys.sort_unstable();
        assert_eq!(
            item_keys,
            ["channel", "id", "last_customer_age_minutes", "status"]
        );
        assert_eq!(value["orgs"][0]["count"], 1);
    }
}
