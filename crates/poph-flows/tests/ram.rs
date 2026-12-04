use poph_flows::{Ir, Limits, RevisionCache, RevisionKey, compile, entry_weight};

const CAP_DEFAULT_MB: usize = 16;

const REVISIONS: usize = 1_000;

fn rss_kb() -> u64 {
    let statm = std::fs::read_to_string("/proc/self/statm").expect("/proc/self/statm");
    let pages: u64 = statm
        .split_whitespace()
        .nth(1)
        .expect("second statm field")
        .parse()
        .expect("resident pages");
    pages * 4
}

fn script(flow: &str, steps: usize, enchimento: usize) -> String {
    let recheio = "x".repeat(enchimento.max(1));
    let mut text = format!(
        "flow(\n    id = \"{flow}\",\n    name = \"Flow {flow}\",\n    start = \"e0\",\n    trigger = trigger(\n        when = \"The customer wants to test the flow.\",\n        examples = [\"I want to test\"],\n    ),\n)\n\n"
    );
    for index in 0..steps {
        let target = if index + 1 < steps {
            format!("\"e{}\"", index + 1)
        } else {
            "end(\"ready\", result = \"Done\")".to_owned()
        };
        text.push_str(&format!(
            "step(\n    id = \"e{index}\",\n    name = \"Step {index}\",\n    instruction = \"{recheio}\",\n    actions = [action(\"next\", \"Next\", goes_to = {target})],\n)\n\n"
        ));
    }
    text
}

fn ir_do_script(source: &str) -> Ir {
    compile(source, &Limits::default())
        .ir()
        .cloned()
        .unwrap_or_else(|diagnostics| panic!("the test script does not compile: {diagnostics:?}"))
}

#[test]
#[ignore = "measures real RSS (/proc/self/statm): run by hand with --ignored --nocapture"]
fn ram_with_0_100_and_1000_revisions_loaded() {
    let cap_mb = std::env::var("POPH_RAM_CAP_MB")
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(CAP_DEFAULT_MB);

    let first_pass = script("request0", 8, 200);
    let weight = entry_weight(&ir_do_script(&first_pass));

    let cache = RevisionCache::new(cap_mb);
    let without_revision = rss_kb();

    let mut rss_100 = without_revision;
    for number in 1..=REVISIONS {
        let source = script(&format!("request{number}"), 8, 200);
        let ir = ir_do_script(&source);
        let key = RevisionKey::new(format!("flow{number}"), 1, &source);
        cache
            .load(&key, &ir, &source, &Limits::default())
            .unwrap_or_else(|failure| panic!("revision {number} did not load: {failure:?}"));
        if number == 100 {
            rss_100 = rss_kb();
        }
    }
    let with_thousand = rss_kb();
    let metrics = cache.metrics();

    println!(
        "ceiling {cap_mb} MB · estimated weight {weight} B per revision · {REVISIONS} revisions loaded, \\n         {} cached, {} evicted, {} not cached, {} B stored",
        metrics.entries, metrics.evictions, metrics.not_cached, metrics.bytes
    );
    println!("RSS with 0 revisions: {without_revision} KB");
    println!(
        "RSS with 100 revisions: {rss_100} KB (+{} KB, {:.0} B per revision)",
        rss_100.saturating_sub(without_revision),
        rss_100.saturating_sub(without_revision) as f64 * 1024.0 / 100.0
    );
    println!(
        "RSS with {REVISIONS} revisions: {with_thousand} KB (+{} KB, {:.0} B per revision)",
        with_thousand.saturating_sub(without_revision),
        with_thousand.saturating_sub(without_revision) as f64 * 1024.0 / REVISIONS as f64
    );

    assert!(
        metrics.bytes <= cap_mb * 1024 * 1024,
        "the cache says it stores {} B and the ceiling is {cap_mb} MB",
        metrics.bytes
    );
    assert!(
        weight < 300 * 1024,
        "the 8-step revision weighs {weight} B and the FX-01 target is 300 KB"
    );
}
