import re
import unittest

import metrics


def cells(line):
    return [part.strip() for part in line.strip().strip("|").split("|")]


def read(name):
    return (metrics.REPORT_DIR / name).read_text(encoding="utf-8")


def flat(text):
    return re.sub(r"\s+", " ", text)


class TableFileTest(unittest.TestCase):
    def setUp(self):
        self.facts = metrics.summary()
        self.table = read("table.md")

    def test_table_is_exactly_what_metrics_renders(self):
        self.assertEqual(self.table, metrics.render_table(self.facts))

    def test_primary_rows(self):
        rows = []
        for line in self.table.splitlines():
            parts = cells(line) if line.startswith("|") else []
            if len(parts) == 15 and parts[1] == "all":
                rows.append(parts)
        self.assertEqual(len(rows), 3)
        for harness, row in zip(metrics.HARNESSES, rows):
            item = self.facts["harnesses"][harness]
            overall = item["overall"]
            self.assertEqual(row[0], item["label"])
            self.assertEqual(row[2], str(overall["conversations"]))
            self.assertEqual(row[3], str(overall["resolved"]))
            self.assertEqual(row[4], metrics.pct(overall["resolution_rate"]))
            self.assertEqual(row[5], metrics.pct(overall["correct_rate"]))
            self.assertEqual(row[6], metrics.ms(overall["resolved_wall_ms"]))
            self.assertEqual(row[7], metrics.tok(overall["resolved_input_tokens"]))
            self.assertEqual(row[8], metrics.tok(overall["resolved_output_tokens"]))
            self.assertEqual(row[9], metrics.tok(overall["resolved_total_tokens"]))
            self.assertEqual(row[10], metrics.tok(overall["resolved_turns"]))
            self.assertEqual(row[11], metrics.tok(overall["resolved_turns_median"]))
            self.assertEqual(row[12], metrics.pct(overall["reask_rate"]))
            self.assertEqual(row[13], str(overall["cache_read_tokens"]))
            self.assertEqual(row[14], metrics.ms(item["engine"]["mean_ms"]))

    def test_category_rows(self):
        rows = []
        for line in self.table.splitlines():
            parts = cells(line) if line.startswith("|") else []
            if len(parts) == 11 and parts[1] in metrics.CATEGORIES:
                rows.append(parts)
        self.assertEqual(len(rows), 21)
        seen = set()
        for row in rows:
            harness = next(h for h in metrics.HARNESSES if metrics.HARNESS_LABELS[h] == row[0])
            category = row[1]
            seen.add((harness, category))
            item = self.facts["harnesses"][harness]["categories"][category]
            self.assertEqual(row[2], str(item["conversations"]))
            self.assertEqual(row[3], str(item["resolved"]))
            self.assertEqual(row[4], metrics.pct(item["resolution_rate"]))
            self.assertEqual(row[5], metrics.pct(item["correct_rate"]))
            self.assertEqual(row[6], metrics.ms(item["resolved_wall_ms"]))
            self.assertEqual(row[7], metrics.tok(item["resolved_total_tokens"]))
            self.assertEqual(row[8], metrics.tok(item["resolved_turns"]))
            self.assertEqual(row[9], metrics.pct(item["reask_rate"]))
            self.assertEqual(row[10], str(item["cache_read_tokens"]))
        self.assertEqual(
            seen,
            {(harness, category) for harness in metrics.HARNESSES for category in metrics.CATEGORIES},
        )

    def test_total_cost_rows(self):
        rows = []
        for line in self.table.splitlines():
            parts = cells(line) if line.startswith("|") else []
            if len(parts) == 7 and parts[1] == "90":
                rows.append(parts)
        self.assertEqual(len(rows), 3)
        for harness, row in zip(metrics.HARNESSES, rows):
            overall = self.facts["harnesses"][harness]["overall"]
            self.assertEqual(row[0], metrics.HARNESS_LABELS[harness])
            self.assertEqual(row[1], str(overall["conversations"]))
            self.assertEqual(row[2], str(overall["resolved"]))
            self.assertEqual(row[3], metrics.ms(overall["wall_ms_per_resolved"]))
            self.assertEqual(row[4], metrics.tok(overall["input_tokens_per_resolved"]))
            self.assertEqual(row[5], metrics.tok(overall["output_tokens_per_resolved"]))
            self.assertEqual(row[6], metrics.tok(overall["total_tokens_per_resolved"]))

    def test_run_rows(self):
        rows = []
        for line in self.table.splitlines():
            parts = cells(line) if line.startswith("|") else []
            if len(parts) == 7 and parts[1] in {"1", "2", "3"}:
                rows.append(parts)
        self.assertEqual(len(rows), 9)
        for row in rows:
            harness = next(h for h in metrics.HARNESSES if metrics.HARNESS_LABELS[h] == row[0])
            run = int(row[1])
            item = self.facts["harnesses"][harness]["runs"][run - 1]
            self.assertEqual(row[2], str(item["conversations"]))
            self.assertEqual(row[3], str(item["resolved"]))
            self.assertEqual(row[4], metrics.pct(item["resolution_rate"]))
            self.assertEqual(row[5], str(item["correct"]))
            self.assertEqual(row[6], metrics.pct(item["correct_rate"]))

    def test_gate_sentence(self):
        for harness in metrics.HARNESSES:
            gate = metrics.pct(self.facts["harnesses"][harness]["medians"]["resolution_rate"])
            self.assertIn(f"{metrics.HARNESS_LABELS[harness]} {gate}", self.table)


class ReportTextTest(unittest.TestCase):
    def setUp(self):
        self.facts = metrics.summary()
        self.report = read("REPORT.md")
        self.method = read("methodology.md")
        self.readme = read("README.md")

    def test_first_section_says_the_gate_failed(self):
        head = self.report.split("## 2.", 1)[0]
        self.assertIn("# Open benchmark report: the resolution gate failed", head)
        self.assertIn("This is the report of a gate that failed", head)
        self.assertIn("56.7%", head)
        self.assertIn("60.0%", head)
        self.assertIn("BENCH-11", head)

    def test_reported_gate_rates(self):
        for harness in metrics.HARNESSES:
            item = self.facts["harnesses"][harness]
            for run in item["runs"]:
                value = metrics.pct(run["resolution_rate"])
                self.assertIn(value, self.report)
            self.assertIn(metrics.pct(item["medians"]["resolution_rate"]), self.report)
            self.assertIn(metrics.pct(item["overall"]["resolution_rate"]), self.report)
            self.assertIn(str(item["overall"]["resolved"]), self.report)
            self.assertIn(metrics.ms(item["overall"]["resolved_wall_ms"]), self.report)
            self.assertIn(metrics.tok(item["overall"]["resolved_total_tokens"]), self.report)

    def test_reported_gaps(self):
        pop = self.facts["harnesses"]["pop-harness"]["overall"]
        dify = self.facts["harnesses"]["dify"]["overall"]
        typebot = self.facts["harnesses"]["typebot"]["overall"]
        time_dify = (pop["resolved_wall_ms"] - dify["resolved_wall_ms"]) / dify["resolved_wall_ms"] * 100
        time_typebot = (pop["resolved_wall_ms"] - typebot["resolved_wall_ms"]) / typebot["resolved_wall_ms"] * 100
        token_dify = (pop["resolved_total_tokens"] - dify["resolved_total_tokens"]) / dify["resolved_total_tokens"] * 100
        token_typebot = (pop["resolved_total_tokens"] - typebot["resolved_total_tokens"]) / typebot["resolved_total_tokens"] * 100
        self.assertIn(f"{time_dify:.1f}% more time than Dify", self.report)
        self.assertIn(f"{time_typebot:.1f}% more time than Typebot", self.report)
        self.assertIn(f"{abs(token_dify):.1f}% fewer tokens than Dify", self.report)
        self.assertIn(f"{token_typebot:.1f}% more tokens than Typebot", self.report)

    def test_final_sentence_is_last(self):
        final = flat(self.report.rstrip().split("\n\n")[-1])
        self.assertTrue(final.startswith("With the same model, the POP Harness did not resolve"))
        self.assertIn("56.7%", final)
        self.assertIn("60.0%", final)
        self.assertTrue(final.endswith("no comparative efficiency claim is published."))

    def test_no_target_sentence_without_evidence(self):
        self.assertNotIn("resolves a service with", self.report)

    def test_limitations_are_all_named(self):
        for phrase in [
            "muse-spark-1.3-contributor",
            "not an open-weight model",
            "same model as the system under test",
            "does **not** send a seed",
            "Native function calling",
            "not_comparable",
            "Variance between runs",
            "Cache-read tokens",
            "Typebot 3.19.1",
            "Dify 1.13.3",
            "transfer_to_department.department",
            "x-opencode-session",
            "reasoning_effort: minimal",
            "The Jev exists only in the POP Harness",
            "missing_typesafe_key",
        ]:
            self.assertIn(phrase, flat(self.report))

    def test_methodology_is_complete(self):
        for phrase in [
            "deepseek-v4.1-flash",
            "deepseek/deepseek-v4.1-flash-1017",
            "https://opencode.ai/inference/go/openai/v1",
            "temperature 0",
            "seed 20251205",
            "Fedora Linux 44",
            "AMD Ryzen 5 5600GT",
            "Dify 1.13.3",
            "Typebot 3.19.1",
            "POP Harness | 0.1.0",
            "b02c3c4eb7fe3ae8ffd955f53d4fc49992a5827c8a703ce04ac89bf7787d4d53",
            "2026-12-06T03:41:15Z",
            "2026-12-06T06:24:01Z",
            "US$0.439",
            "2,109,409",
            "204,418",
        ]:
            self.assertIn(phrase, flat(self.method))
        self.assertIn("US$0.439", self.method)
        self.assertIn("2,109,409", self.method)
        self.assertIn("204,418", self.method)

    def test_run_window_table(self):
        rows = []
        for line in self.method.splitlines():
            parts = cells(line) if line.startswith("|") else []
            if len(parts) == 5 and parts[1] in {"1", "2", "3"} and parts[0] in {
                "POP Harness",
                "Dify",
                "Typebot",
            }:
                rows.append(parts)
        self.assertEqual(len(rows), 9)
        for row in rows:
            harness = next(h for h in metrics.HARNESSES if metrics.HARNESS_LABELS[h] == row[0])
            window = self.facts["windows"][harness][row[1]]
            self.assertEqual(row[2], window["first"])
            self.assertEqual(row[3], window["last"])
            self.assertEqual(row[4], str(window["turns"]))

    def test_category_table_in_methodology(self):
        rows = []
        for line in self.method.splitlines():
            parts = cells(line) if line.startswith("|") else []
            if len(parts) == 3 and parts[0] in {
                "faq",
                "order_lookup",
                "exchange",
                "scheduling",
                "transfer",
                "out_of_scope",
                "confused",
            }:
                rows.append(parts)
        self.assertEqual(len(rows), 7)
        index = metrics.load_dataset()["index"]
        for row in rows:
            cases = len({item["case_id"] for item in index if item["category"] == row[0]})
            self.assertEqual(row[1], str(cases))
            self.assertEqual(row[2], str(cases * 3))

    def test_variance_table(self):
        rows = []
        for line in self.method.splitlines():
            parts = cells(line) if line.startswith("|") else []
            if len(parts) == 8 and parts[0].isdigit():
                rows.append(parts)
        self.assertEqual(len(rows), 12)
        for row in rows:
            turn = int(row[0])
            self.assertEqual(row[1], str(self.facts["variance"]["pop-harness"][turn - 1]["cases"]))
            for offset, harness in enumerate(metrics.HARNESSES):
                item = self.facts["variance"][harness][turn - 1]
                self.assertEqual(row[2 + offset * 2], f"{item['wall_stdev_ms']:,.1f}")
                self.assertEqual(row[3 + offset * 2], f"{item['token_stdev']:,.1f}")

    def test_spend_and_quota(self):
        spend = self.facts["spend"]
        self.assertIn(f"{spend['input_tokens']:,}", self.method)
        self.assertIn(f"{spend['output_tokens']:,}", self.method)
        self.assertIn(f"US${spend['list_price_usd']:.3f}", self.method)
        before = metrics.load_dataset()["gate_result"]["quota"]["before"]["usage"]
        after = metrics.load_dataset()["gate_result"]["quota"]["after"]["usage"]
        for name in ("rolling", "weekly", "monthly"):
            self.assertIn(f"| {name.capitalize()} | {before[name]['percent']}% | {after[name]['percent']}% |", self.method)

    def test_readme_points_at_the_data(self):
        for name in [
            "bench/runs/gate/turns.jsonl",
            "bench/runs/gate/conversations.jsonl",
            "bench/runs/gate/conversations-index.jsonl",
            "bench/runs/gate/transcripts.jsonl",
            "bench/runs/gate/verdicts.jsonl",
            "bench/runs/gate-result.json",
            "(case_id, harness, run)",
        ]:
            self.assertIn(name, self.readme)

    def test_private_names_and_secrets_are_absent(self):
        text = self.report + self.method + self.readme + read("table.md")
        for forbidden in [
            "POP " + "Atende",
            "POP " + "Bot",
            "pop-" + "auth",
            "pop-" + "api",
            "opencode-" + "go-bench",
            "sk" + "-",
            "Bear" + "er ",
            "api" + "_key",
        ]:
            self.assertNotIn(forbidden, text)
        self.assertIsNone(re.search(r"(?i)secret[_-]?key\s*[:=]", text))


if __name__ == "__main__":
    unittest.main()
