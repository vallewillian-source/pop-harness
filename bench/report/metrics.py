#!/usr/bin/env python3
"""Compute every measured number of the gate report from the committed JSONL."""

import argparse
import json
import statistics
from collections import defaultdict
from pathlib import Path

REPORT_DIR = Path(__file__).resolve().parent
BENCH_DIR = REPORT_DIR.parent
GATE_DIR = BENCH_DIR / "runs" / "gate"
GATE_RESULT = BENCH_DIR / "runs" / "gate-result.json"
HARNESSES = ("pop-harness", "dify", "typebot")
HARNESS_LABELS = {
    "pop-harness": "POP Harness",
    "dify": "Dify",
    "typebot": "Typebot",
}
CATEGORIES = (
    "faq",
    "order_lookup",
    "exchange",
    "scheduling",
    "transfer",
    "out_of_scope",
    "confused",
)
RUNS = (1, 2, 3)
INPUT_PRICE_PER_MILLION = 0.15
OUTPUT_PRICE_PER_MILLION = 0.60


def read_jsonl(path):
    records = []
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if line:
            records.append(json.loads(line))
    return records


def load_dataset(gate_dir=GATE_DIR, gate_result=GATE_RESULT):
    directory = Path(gate_dir)
    return {
        "conversations": read_jsonl(directory / "conversations.jsonl"),
        "index": read_jsonl(directory / "conversations-index.jsonl"),
        "turns": read_jsonl(directory / "turns.jsonl"),
        "transcripts": read_jsonl(directory / "transcripts.jsonl"),
        "verdicts": read_jsonl(directory / "verdicts.jsonl"),
        "gate_result": json.loads(Path(gate_result).read_text(encoding="utf-8")),
    }


def key(record):
    return (record["case_id"], record["harness"], record["run"])


def merge_index(data):
    conversations = {key(record): record for record in data["conversations"]}
    merged = []
    for record in data["index"]:
        conversation = conversations.get(key(record))
        if conversation is None:
            raise ValueError(f"conversation record missing for {key(record)}")
        row = dict(record)
        row["reask_count"] = conversation["reask_count"]
        row["total_cache_read_tokens"] = conversation["total_cache_read_tokens"]
        row["words_per_response"] = conversation["words_per_response"]
        merged.append(row)
    return merged


def select(records, harness=None, category=None):
    chosen = []
    for record in records:
        if harness is not None and record["harness"] != harness:
            continue
        if category is not None and record["category"] != category:
            continue
        chosen.append(record)
    return chosen


def mean(values):
    values = list(values)
    if not values:
        return None
    return statistics.mean(values)


def median(values):
    values = list(values)
    if not values:
        return None
    return statistics.median(values)


def resolved(rows):
    return [row for row in rows if row["resolved"]]


def conversation_metrics(rows):
    answer = resolved(rows)
    total_input = sum(row["total_input_tokens"] for row in answer)
    total_output = sum(row["total_output_tokens"] for row in answer)
    total_cache = sum(row["total_cache_read_tokens"] for row in rows)
    count = len(rows)
    resolved_count = len(answer)
    return {
        "conversations": count,
        "resolved": resolved_count,
        "resolution_rate": resolved_count / count if count else None,
        "correct": sum(1 for row in rows if row["correct"]),
        "correct_rate": (
            sum(1 for row in rows if row["correct"]) / count if count else None
        ),
        "resolved_input_tokens": mean(row["total_input_tokens"] for row in answer),
        "resolved_output_tokens": mean(row["total_output_tokens"] for row in answer),
        "resolved_total_tokens": mean(
            row["total_input_tokens"] + row["total_output_tokens"] for row in answer
        ),
        "resolved_wall_ms": mean(row["total_wall_ms"] for row in answer),
        "resolved_turns": mean(row["turns"] for row in answer),
        "resolved_turns_median": median(row["turns"] for row in answer),
        "reask_rate": (
            sum(row["reask_count"] for row in rows) / sum(row["turns"] for row in rows)
            if rows
            else None
        ),
        "cache_read_tokens": total_cache,
        "all_wall_ms": sum(row["total_wall_ms"] for row in rows),
        "all_input_tokens": sum(row["total_input_tokens"] for row in rows),
        "all_output_tokens": sum(row["total_output_tokens"] for row in rows),
        "all_total_tokens": sum(
            row["total_input_tokens"] + row["total_output_tokens"] for row in rows
        ),
        "wall_ms_per_resolved": (
            sum(row["total_wall_ms"] for row in rows) / resolved_count
            if resolved_count
            else None
        ),
        "input_tokens_per_resolved": (
            sum(row["total_input_tokens"] for row in rows) / resolved_count
            if resolved_count
            else None
        ),
        "output_tokens_per_resolved": (
            sum(row["total_output_tokens"] for row in rows) / resolved_count
            if resolved_count
            else None
        ),
        "total_tokens_per_resolved": (
            sum(
                row["total_input_tokens"] + row["total_output_tokens"] for row in rows
            )
            / resolved_count
            if resolved_count
            else None
        ),
        "signal_end": sum(1 for row in rows if row["end_reason"] == "signal"),
        "turn_cap_end": sum(1 for row in rows if row["end_reason"] == "turn_cap"),
        "single_turn": sum(1 for row in rows if row["turns"] == 1),
        "resolved_input_total": total_input,
        "resolved_output_total": total_output,
    }


def engine_time(turns, harness):
    values = [
        turn["internal_ms"]
        for turn in turns
        if turn["harness"] == harness and turn["internal_ms"] is not None
    ]
    return {
        "turns": len(values),
        "mean_ms": mean(values),
        "median_ms": median(values),
    }


def per_run(rows):
    result = []
    for run in RUNS:
        selected = [row for row in rows if row["run"] == run]
        result.append(
            {
                "run": run,
                "conversations": len(selected),
                "resolved": sum(1 for row in selected if row["resolved"]),
                "correct": sum(1 for row in selected if row["correct"]),
                "resolution_rate": (
                    sum(1 for row in selected if row["resolved"]) / len(selected)
                    if selected
                    else None
                ),
                "correct_rate": (
                    sum(1 for row in selected if row["correct"]) / len(selected)
                    if selected
                    else None
                ),
            }
        )
    return result


def medians(runs):
    return {
        "resolution_rate": median(run["resolution_rate"] for run in runs),
        "correct_rate": median(run["correct_rate"] for run in runs),
    }


def run_windows(turns):
    windows = {}
    for harness in HARNESSES:
        windows[harness] = {}
        for run in RUNS:
            stamps = [
                turn["ts"]
                for turn in turns
                if turn["harness"] == harness and turn["run"] == run
            ]
            windows[harness][str(run)] = {
                "first": min(stamps) if stamps else None,
                "last": max(stamps) if stamps else None,
                "turns": len(stamps),
            }
    return windows


def variance(turns):
    table = {}
    for harness in HARNESSES:
        rows = []
        for number in range(1, 13):
            by_case = defaultdict(dict)
            for turn in turns:
                if turn["harness"] == harness and turn["turn"] == number:
                    by_case[turn["case_id"]][turn["run"]] = turn
            complete = [
                values
                for values in by_case.values()
                if all(run in values for run in RUNS)
            ]
            if not complete:
                continue
            wall = [
                statistics.stdev([values[run]["wall_ms"] for run in RUNS])
                for values in complete
            ]
            tokens = [
                statistics.stdev(
                    [
                        values[run]["input_tokens"] + values[run]["output_tokens"]
                        for run in RUNS
                    ]
                )
                for values in complete
            ]
            rows.append(
                {
                    "turn": number,
                    "cases": len(complete),
                    "wall_stdev_ms": mean(wall),
                    "token_stdev": mean(tokens),
                }
            )
        table[harness] = rows
    return table


def jev_summary(turns):
    pop_turns = [turn for turn in turns if turn["harness"] == "pop-harness"]
    decisions = defaultdict(int)
    zero_token = 0
    for turn in pop_turns:
        jev = turn["jev"]
        decisions[(jev or {}).get("gate", "null") + "/" + (jev or {}).get("decision", "null")] += 1
        if turn["input_tokens"] == 0 and turn["output_tokens"] == 0:
            zero_token += 1
    return {
        "turns": len(pop_turns),
        "with_decision": sum(1 for turn in pop_turns if turn["jev"] is not None),
        "decisions": dict(sorted(decisions.items())),
        "zero_token_turns": zero_token,
    }


def summary(dataset=None):
    data = load_dataset() if dataset is None else dataset
    index = merge_index(data)
    turns = data["turns"]
    harnesses = {}
    for harness in HARNESSES:
        rows = select(index, harness=harness)
        runs = per_run(rows)
        harnesses[harness] = {
            "label": HARNESS_LABELS[harness],
            "overall": conversation_metrics(rows),
            "runs": runs,
            "medians": medians(runs),
            "engine": engine_time(turns, harness),
            "categories": {
                category: conversation_metrics(
                    select(index, harness=harness, category=category)
                )
                for category in CATEGORIES
            },
        }
    under_test_input = sum(
        metrics["all_input_tokens"] for metrics in (item["overall"] for item in harnesses.values())
    )
    under_test_output = sum(
        metrics["all_output_tokens"] for metrics in (item["overall"] for item in harnesses.values())
    )
    under_test_total = under_test_input + under_test_output
    return {
        "harnesses": harnesses,
        "windows": run_windows(turns),
        "variance": variance(turns),
        "jev": jev_summary(turns),
        "dataset": {
            "conversations": len(index),
            "turns": len(turns),
            "transcripts": len(data["transcripts"]),
            "verdicts": len(data["verdicts"]),
            "cases": len({row["case_id"] for row in index}),
            "harnesses": len({row["harness"] for row in index}),
            "runs": len({row["run"] for row in index}),
        },
        "spend": {
            "input_tokens": under_test_input,
            "output_tokens": under_test_output,
            "total_tokens": under_test_total,
            "list_price_usd": (
                under_test_input * INPUT_PRICE_PER_MILLION
                + under_test_output * OUTPUT_PRICE_PER_MILLION
            )
            / 1_000_000,
        },
    }


def pct(value):
    return "n/a" if value is None else f"{value * 100:.1f}%"


def ms(value):
    return "n/a" if value is None else f"{value:,.1f}"


def tok(value):
    return "n/a" if value is None else f"{value:,.1f}"


def integer(value):
    return f"{value:,}"


def render_table(data=None):
    facts = summary() if data is None else data
    lines = [
        "# Table by harness",
        "",
        "Generated by `metrics.py` from `bench/runs/gate/conversations-index.jsonl`, "
        "`conversations.jsonl` and `turns.jsonl`; the join key is "
        "`(case_id, harness, run)`. A number is a mean over the resolved "
        "conversations of the three runs unless the column says otherwise. The "
        "resolution rate and the correct rate always sit beside the cost, and "
        "`n/a` means there was no resolved conversation to average.",
        "",
        "## Table 1 — Primary metric, all categories",
        "",
        "| Harness | Category | Conversations | Resolved | Resolution rate | Correct rate | Time per resolved (ms) | Input tokens per resolved | Output tokens per resolved | Total tokens per resolved | Turns to resolve (mean) | Turns to resolve (median) | Re-ask rate | Cache-read tokens | Engine time per turn (ms) |",
        "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for harness in HARNESSES:
        item = facts["harnesses"][harness]
        overall = item["overall"]
        engine = item["engine"]
        lines.append(
            "| "
            + " | ".join(
                [
                    item["label"],
                    "all",
                    integer(overall["conversations"]),
                    integer(overall["resolved"]),
                    pct(overall["resolution_rate"]),
                    pct(overall["correct_rate"]),
                    ms(overall["resolved_wall_ms"]),
                    tok(overall["resolved_input_tokens"]),
                    tok(overall["resolved_output_tokens"]),
                    tok(overall["resolved_total_tokens"]),
                    tok(overall["resolved_turns"]),
                    tok(overall["resolved_turns_median"]),
                    pct(overall["reask_rate"]),
                    integer(overall["cache_read_tokens"]),
                    ms(engine["mean_ms"]),
                ]
            )
            + " |"
        )
    lines.extend(
        [
            "",
            "## Table 2 — By category",
            "",
            "| Harness | Category | Conversations | Resolved | Resolution rate | Correct rate | Time per resolved (ms) | Total tokens per resolved | Turns to resolve (mean) | Re-ask rate | Cache-read tokens |",
            "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
        ]
    )
    for harness in HARNESSES:
        item = facts["harnesses"][harness]
        for category in CATEGORIES:
            row = item["categories"][category]
            lines.append(
                "| "
                + " | ".join(
                    [
                        item["label"],
                        category,
                        integer(row["conversations"]),
                        integer(row["resolved"]),
                        pct(row["resolution_rate"]),
                        pct(row["correct_rate"]),
                        ms(row["resolved_wall_ms"]),
                        tok(row["resolved_total_tokens"]),
                        tok(row["resolved_turns"]),
                        pct(row["reask_rate"]),
                        integer(row["cache_read_tokens"]),
                    ]
                )
                + " |"
            )
    lines.extend(
        [
            "",
            "## Table 3 — Total cost to resolve everything",
            "",
            "Every conversation of the three runs is in the numerator, including "
            "the ones that were not resolved, and the denominator is the number "
            "of resolved conversations. This is the counterpoint, not the "
            "primary number.",
            "",
            "| Harness | Conversations | Resolved | Wall ms per resolved | Input tokens per resolved | Output tokens per resolved | Total tokens per resolved |",
            "| --- | ---: | ---: | ---: | ---: | ---: | ---: |",
        ]
    )
    for harness in HARNESSES:
        overall = facts["harnesses"][harness]["overall"]
        lines.append(
            "| "
            + " | ".join(
                [
                    HARNESS_LABELS[harness],
                    integer(overall["conversations"]),
                    integer(overall["resolved"]),
                    ms(overall["wall_ms_per_resolved"]),
                    tok(overall["input_tokens_per_resolved"]),
                    tok(overall["output_tokens_per_resolved"]),
                    tok(overall["total_tokens_per_resolved"]),
                ]
            )
            + " |"
        )
    lines.extend(
        [
            "",
            "## Table 4 — Each run",
            "",
            "| Harness | Run | Conversations | Resolved | Resolution rate | Correct | Correct rate |",
            "| --- | ---: | ---: | ---: | ---: | ---: | ---: |",
        ]
    )
    for harness in HARNESSES:
        for run in facts["harnesses"][harness]["runs"]:
            lines.append(
                "| "
                + " | ".join(
                    [
                        HARNESS_LABELS[harness],
                        str(run["run"]),
                        integer(run["conversations"]),
                        integer(run["resolved"]),
                        pct(run["resolution_rate"]),
                        integer(run["correct"]),
                        pct(run["correct_rate"]),
                    ]
                )
                + " |"
            )
    lines.extend(
        [
            "",
            "The gate number is the median of the three run rates: "
            + ", ".join(
                f"{HARNESS_LABELS[harness]} {pct(facts['harnesses'][harness]['medians']['resolution_rate'])}"
                for harness in HARNESSES
            )
            + ". The floor is 60.0%.",
            "",
        ]
    )
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--json", action="store_true", help="print the summary as JSON")
    parser.add_argument("--out", default=None, help="write table.md to this path")
    arguments = parser.parse_args(argv)
    facts = summary()
    if arguments.json:
        print(json.dumps(facts, indent=2, sort_keys=True))
    if arguments.out:
        Path(arguments.out).write_text(render_table(facts), encoding="utf-8")
    if not arguments.json and not arguments.out:
        print(render_table(facts))


if __name__ == "__main__":
    main()
