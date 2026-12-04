#!/usr/bin/env python3
"""Reads the `--json` output of `poph jev eval` and prints the gate's confusion matrix.

`poph jev eval` counts hit/abstention/error. To decide whether a gate can be turned on, what matters is
something else: the error the client feels. Each gate has its own:

- **G1** (`--gate g1`, default): a false negative is the transfer that should have happened and did not
  (abstention falls on "continue", so it counts as a false negative); a false positive is an improper
  transfer.
- **G2** (`--gate g2`): a false negative is **processing too early** (the message was incomplete and the
  sentence came out cut off); a false positive is **waiting without need** (extra latency). Abstention falls
  on "process now" in the fixed window, so it counts as a false negative when the label was wait.
- **G4** (`--gate g4`): the serious error is a **confident wrong choice** (the conversation goes to the wrong
  team); abstention falls on the agent's default department, so it is the cheap error — even when the default
  is not the ideal one. The report separates the four things and groups by department configuration (2, 3, 5, 12).

Usage:
    poph jev eval g1 tests/jev/g1.jsonl --json > report.json
    python3 scripts/jev-report.py report.json [--set tests/jev/g1.jsonl] [--gate g2]

The set is read to show the client's text for each wrong case and to group by `categoria`.
"""

from __future__ import annotations

import argparse
import json
import sys

GATES = {
    "g1": {
        "positive": "transferir_agora",
        "default": "continuar_agente",
        "positive_name": "transferred",
        "fp": "transferred improperly",
        "fn": "should have transferred, did not",
        "negative": "should not have transferred",
    },
    "g2": {
        "positive": "esperar_mais",
        "default": "processar_agora",
        "positive_name": "waited",
        "fp": "waited without need",
        "fn": "processed early (cut sentence)",
        "negative": "should have processed",
    },
}


def load_set(path: str) -> list[dict]:
    cases = []
    with open(path, encoding="utf-8") as file:
        for line in file:
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            cases.append(json.loads(line))
    return cases


def client_text(case: dict) -> str:
    messages = (case.get("estado") or {}).get("mensagens") or []
    for message in reversed(messages):
        if message.get("papel") == "cliente":
            return message.get("texto") or ""
    return ""


def main() -> int:
    parser = argparse.ArgumentParser(description="Confusion matrix of gate G1")
    parser.add_argument("report", help="JSON of `poph jev eval --json`")
    parser.add_argument("--set", default="tests/jev/g1.jsonl", help="labelled set")
    parser.add_argument(
        "--gate", default="g1", choices=sorted([*GATES, "g4"]), help="gate being measured"
    )
    parser.add_argument("--limit", type=int, default=None, help="measures only the first N cases")
    args = parser.parse_args()

    if args.gate == "g4":
        return report_g4(args)

    rule = GATES[args.gate]
    positive = rule["positive"]
    raw = json.load(open(args.report, encoding="utf-8"))
    report = raw.get("report", raw)
    details = report["detalhes"]
    try:
        cases = load_set(args.set)
    except OSError:
        cases = []

    limit = args.limit or len(details)
    rows = []
    for index, detail in enumerate(details[:limit], start=1):
        expected = detail["esperado"]
        obtained = detail["obtido"]
        decision = obtained if obtained is not None else rule["default"]
        category = detail.get("categoria") or _category_by_position(index)
        text = client_text(cases[index - 1]) if index <= len(cases) else ""
        rows.append(
            {
                "n": index,
                "expected": expected,
                "obtained": obtained,
                "decision": decision,
                "abstained": obtained is None,
                "category": category,
                "text": text,
                "confidence": detail.get("confianca"),
                "choice": detail.get("escolha"),
                "reason": detail.get("motivo"),
            }
        )

    def count(slice_: list[dict]) -> dict:
        should = [item for item in slice_ if item["expected"] == positive]
        should_not = [item for item in slice_ if item["expected"] != positive]
        tp = sum(1 for item in should if item["decision"] == positive)
        fn = [item for item in should if item["decision"] != positive]
        fp = [item for item in should_not if item["decision"] == positive]
        tn = sum(1 for item in should_not if item["decision"] != positive)
        return {"should": len(should), "should_not": len(should_not), "tp": tp, "fn": fn,
                "fp": fp, "tn": tn,
                "abstentions": sum(1 for item in slice_ if item["abstained"])}

    total = count(rows)
    print(
        f"cases: {len(rows)}  (should be {positive} {total['should']} · "
        f"{rule['negative']} {total['should_not']})"
    )
    print(
        f"{rule['positive_name']} when it should: {total['tp']}/{total['should']}"
        f"  · false negative: {len(total['fn'])}"
    )
    print(f"{rule['fp']}: {len(total['fp'])}  · abstentions: {total['abstentions']}")
    recall = total["tp"] / total["should"] if total["should"] else 0.0
    precision = total["tp"] / (total["tp"] + len(total["fp"])) if total["tp"] + len(total["fp"]) else 1.0
    print(f"recall {recall*100:.1f}% · precision {precision*100:.1f}%")

    print("\nper category:")
    categories = sorted({item["category"] for item in rows})
    for category in categories:
        slice_ = [item for item in rows if item["category"] == category]
        summary = count(slice_)
        print(
            f"  {category:24} {len(slice_):3} cases · "
            f"should {summary['should']:2} · {rule['positive_name']} {summary['tp']:2} · "
            f"FN {len(summary['fn']):2} · FP {len(summary['fp']):2} · abstention {summary['abstentions']:2}"
        )

    if total["fn"]:
        print(f"\nfalse negatives ({rule['fn']}):")
        for item in total["fn"]:
            print(f"  #{item['n']:3} [{item['category']}] {item['text'][:80]!r}")
            print(
                f"        jev chose {item['choice']!r} confidence {item['confidence']}"
                + (f" · {item['reason']}" if item["reason"] else "")
            )
    if total["fp"]:
        print(f"\nfalse positives ({rule['fp']}):")
        for item in total["fp"]:
            print(f"  #{item['n']:3} [{item['category']}] {item['text'][:80]!r}")
    return 0


def report_g4(args) -> int:
    """G4 matrix: right choice, confident wrong choice, abstention (falls on the default)."""
    raw = json.load(open(args.report, encoding="utf-8"))
    report = raw.get("report", raw)
    details = report["detalhes"]
    try:
        cases = load_set(args.set)
    except OSError:
        cases = []

    rows = []
    for index, detail in enumerate(details, start=1):
        category = detail.get("categoria") or "without_category"
        text = client_text(cases[index - 1]) if index <= len(cases) else ""
        rows.append(
            {
                "n": index,
                "expected": detail["esperado"],
                "obtained": detail["obtido"],
                "choice": detail.get("escolha"),
                "abstained": detail["obtido"] is None,
                "hit": detail["obtido"] == detail["esperado"],
                "category": category,
                "text": text,
                "confidence": detail.get("confianca"),
                "reason": detail.get("motivo"),
                "failure": detail.get("falha"),
            }
        )

    def summary(slice_: list[dict]) -> str:
        hits = [item for item in slice_ if item["hit"]]
        errors = [item for item in slice_ if not item["hit"] and not item["abstained"]]
        abstained = [item for item in slice_ if item["abstained"]]
        return (
            f"{len(slice_):3} cases · right {len(hits):2} · "
            f"wrong choice {len(errors):2} · abstention {len(abstained):2}"
        )

    total_hits = sum(1 for item in rows if item["hit"])
    total_errors = [item for item in rows if not item["hit"] and not item["abstained"]]
    total_abstained = [item for item in rows if item["abstained"]]
    decided = total_hits + len(total_errors)
    print(f"cases: {len(rows)}")
    print(
        f"right: {total_hits}/{len(rows)} ({total_hits/len(rows)*100:.1f}%)"
        f" · confident wrong choice: {len(total_errors)}"
        f" · abstention: {len(total_abstained)}"
    )
    if decided:
        print(
            f"precision among decisions: {total_hits/decided*100:.1f}%"
            f" (an abstention falls on the default department, not on an error)"
        )

    print("\nper department configuration:")
    for category in sorted({item["category"] for item in rows}):
        slice_ = [item for item in rows if item["category"] == category]
        print(f"  {category:12} {summary(slice_)}")

    if total_errors:
        print("\nconfident wrong choices (serious error: the conversation goes to the wrong team):")
        for item in total_errors:
            print(
                f"  #{item['n']:3} [{item['category']}] expected {item['expected']!r} · "
                f"jev {item['choice']!r} confidence {item['confidence']}"
            )
            print(f"        {item['text'][:90]!r}")
    if total_abstained:
        print("\nabstentions (they fall on the agent default department):")
        for item in total_abstained:
            reason = item["reason"] or item["failure"] or ""
            print(
                f"  #{item['n']:3} [{item['category']}] expected {item['expected']!r} · "
                f"jev {item['choice']!r} confidence {item['confidence']} · {reason[:70]}"
            )
    return 0


def _category_by_position(index: int) -> str:
    """Old set (no category): the block the case belongs to by its position."""
    if index <= 10:
        return "pedido_explicito*"
    if index <= 15:
        return "situacao_configurada*"
    if index <= 23:
        return "insatisfacao_urgencia*"
    if index <= 27:
        return "risco_saude*"
    if 49 <= index <= 54:
        return "armadilha_palavra_chave*"
    return "nao_transferir*"


if __name__ == "__main__":
    sys.exit(main())
