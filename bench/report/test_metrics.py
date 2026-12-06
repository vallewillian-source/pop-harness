import json
import statistics
import unittest

import metrics


def by_key(records):
    return {(r["case_id"], r["harness"], r["run"]): r for r in records}


def rate(rows, field):
    return sum(1 for row in rows if row[field]) / len(rows)


class DatasetIntegrityTest(unittest.TestCase):
    def setUp(self):
        self.data = metrics.load_dataset()
        self.index = self.data["index"]
        self.conversations = self.data["conversations"]
        self.turns = self.data["turns"]
        self.verdicts = self.data["verdicts"]
        self.transcripts = self.data["transcripts"]
        self.result = self.data["gate_result"]

    def test_counts(self):
        self.assertEqual(len(self.index), 270)
        self.assertEqual(len(self.conversations), 270)
        self.assertEqual(len(self.turns), 1061)
        self.assertEqual(len(self.verdicts), 270)
        self.assertEqual(len(self.transcripts), 270)
        self.assertEqual(len({r["case_id"] for r in self.index}), 30)
        self.assertEqual({r["harness"] for r in self.index}, set(metrics.HARNESSES))
        self.assertEqual({r["run"] for r in self.index}, {1, 2, 3})

    def test_every_key_joins(self):
        index_keys = {metrics.key(r) for r in self.index}
        conversation_keys = {metrics.key(r) for r in self.conversations}
        verdict_keys = {metrics.key(r) for r in self.verdicts}
        transcript_keys = {metrics.key(r) for r in self.transcripts}
        self.assertEqual(index_keys, conversation_keys)
        self.assertEqual(index_keys, verdict_keys)
        self.assertEqual(index_keys, transcript_keys)
        self.assertEqual(len(index_keys), 270)

    def test_turn_totals_match_conversation_totals(self):
        grouped = {}
        for turn in self.turns:
            grouped.setdefault(metrics.key(turn), []).append(turn)
        conversations = by_key(self.conversations)
        for key, rows in grouped.items():
            record = conversations[key]
            self.assertEqual(record["turns"], len(rows), key)
            self.assertEqual(record["total_wall_ms"], sum(r["wall_ms"] for r in rows), key)
            self.assertEqual(
                record["total_input_tokens"], sum(r["input_tokens"] for r in rows), key
            )
            self.assertEqual(
                record["total_output_tokens"], sum(r["output_tokens"] for r in rows), key
            )
            self.assertEqual(
                record["total_cache_read_tokens"],
                sum(r["cache_read_tokens"] for r in rows),
                key,
            )

    def test_index_matches_verdicts(self):
        verdicts = by_key(self.verdicts)
        for row in self.index:
            verdict = verdicts[metrics.key(row)]
            self.assertEqual(row["resolved"], verdict["resolved"])
            self.assertEqual(row["correct"], verdict["correct"])
            self.assertTrue(row["evaluated"])
            self.assertIsNone(row["excluded"])
            self.assertIsNone(row["failure_reason"])

    def test_case_repeats_nine_times(self):
        per_case = {}
        for row in self.index:
            per_case.setdefault(row["case_id"], []).append(row)
        self.assertEqual(len(per_case), 30)
        for case_id, rows in per_case.items():
            self.assertEqual(len(rows), 9, case_id)
            self.assertEqual({r["harness"] for r in rows}, set(metrics.HARNESSES))
            self.assertEqual({r["run"] for r in rows}, {1, 2, 3})

    def test_manifest_matches_index(self):
        manifest = json.loads(
            (metrics.GATE_DIR / "manifest.json").read_text(encoding="utf-8")
        )
        self.assertEqual(manifest["complete"], True)
        self.assertEqual(manifest["conversations"], 270)
        self.assertEqual(manifest["conversations_recorded"], 270)
        self.assertEqual(manifest["turns"], 1061)
        self.assertEqual(manifest["verdicts"], 270)
        self.assertEqual(set(manifest["cases"]), {r["case_id"] for r in self.index})
        self.assertEqual(manifest["harnesses"], list(metrics.HARNESSES))

    def test_gate_result_is_complete(self):
        result = self.result
        self.assertEqual(result["kind"], "resolution_gate")
        self.assertEqual(result["gate"]["decision"], "failed")
        self.assertEqual(result["gate"]["threshold"], 0.60)
        self.assertEqual(result["gate"]["runs"], 3)
        self.assertTrue(result["gate"]["complete"])
        self.assertTrue(result["gate"]["scope_complete"])
        self.assertTrue(result["window"]["outside_doubled_price_windows"])
        self.assertEqual(result["dataset"]["conversations_recorded"], 270)
        self.assertFalse(result["in_full_round"])

    def test_every_conversation_is_valid_and_comparable(self):
        for row in self.index:
            self.assertTrue(row["valid"], metrics.key(row))
            self.assertTrue(row["conducted"], metrics.key(row))
        for harness in metrics.HARNESSES:
            self.assertEqual(self.result["harnesses"][harness]["not_comparable"], [])

    def test_customer_messages(self):
        messages = [
            message
            for transcript in self.transcripts
            for message in transcript["messages"]
            if message["role"] == "customer"
        ]
        self.assertEqual(len(messages), 1061)
        self.assertEqual(len(messages) - 270, 791)

    def test_recovery_is_the_recorded_retry(self):
        recovery = self.result["recovery"]
        self.assertEqual(recovery["recorded_conversations"], 270)
        self.assertEqual(recovery["attempted_conversations"], 271)
        self.assertEqual(len(recovery["repaired"]), 1)
        repaired = recovery["repaired"][0]
        self.assertEqual(repaired["case_id"], "scheduling-009")
        self.assertEqual(repaired["harness"], "typebot")
        self.assertEqual(repaired["run"], 1)
        verdict = by_key(self.verdicts)[("scheduling-009", "typebot", 1)]
        self.assertFalse(verdict["resolved"])


class MetricsTest(unittest.TestCase):
    def setUp(self):
        self.facts = metrics.summary()
        self.data = metrics.load_dataset()
        self.index = metrics.merge_index(self.data)
        self.result = self.data["gate_result"]

    def test_run_rates_and_medians(self):
        for harness in metrics.HARNESSES:
            rows = [row for row in self.index if row["harness"] == harness]
            for run in (1, 2, 3):
                selected = [row for row in rows if row["run"] == run]
                expected_resolution = rate(selected, "resolved")
                expected_correct = rate(selected, "correct")
                record = self.facts["harnesses"][harness]["runs"][run - 1]
                self.assertAlmostEqual(record["resolution_rate"], expected_resolution, places=5)
                self.assertAlmostEqual(record["correct_rate"], expected_correct, places=5)
                gate_run = self.result["gate"]["harnesses"][harness]["per_run"][run - 1]
                self.assertAlmostEqual(gate_run["resolution_rate"], expected_resolution, places=5)
                self.assertAlmostEqual(gate_run["correct_rate"], expected_correct, places=5)
                self.assertEqual(gate_run["resolved"], sum(1 for r in selected if r["resolved"]))
                self.assertEqual(gate_run["correct"], sum(1 for r in selected if r["correct"]))
            run_rates = [
                rate([row for row in rows if row["run"] == run], "resolved")
                for run in (1, 2, 3)
            ]
            self.assertAlmostEqual(
                self.facts["harnesses"][harness]["medians"]["resolution_rate"],
                statistics.median(run_rates),
                places=5,
            )
            self.assertAlmostEqual(
                self.result["gate"]["harnesses"][harness]["median_resolution_rate"],
                statistics.median(run_rates),
                places=5,
            )

    def test_overall_rates(self):
        for harness in metrics.HARNESSES:
            rows = [row for row in self.index if row["harness"] == harness]
            overall = self.facts["harnesses"][harness]["overall"]
            self.assertEqual(overall["conversations"], 90)
            self.assertEqual(overall["resolved"], sum(1 for r in rows if r["resolved"]))
            self.assertEqual(overall["correct"], sum(1 for r in rows if r["correct"]))
            self.assertAlmostEqual(overall["resolution_rate"], rate(rows, "resolved"), places=5)
            self.assertAlmostEqual(overall["correct_rate"], rate(rows, "correct"), places=5)
            gate = self.result["harnesses"][harness]
            self.assertAlmostEqual(gate["resolution_rate_overall"], rate(rows, "resolved"), places=5)
            self.assertAlmostEqual(gate["correct_rate_overall"], rate(rows, "correct"), places=5)
            self.assertEqual(gate["resolved"], overall["resolved"])
            self.assertEqual(gate["correct"], overall["correct"])

    def test_resolved_only_means(self):
        for harness in metrics.HARNESSES:
            rows = [row for row in self.index if row["harness"] == harness]
            answer = [row for row in rows if row["resolved"]]
            overall = self.facts["harnesses"][harness]["overall"]
            self.assertAlmostEqual(
                overall["resolved_wall_ms"],
                statistics.mean(row["total_wall_ms"] for row in answer),
                places=3,
            )
            self.assertAlmostEqual(
                overall["resolved_input_tokens"],
                statistics.mean(row["total_input_tokens"] for row in answer),
                places=3,
            )
            self.assertAlmostEqual(
                overall["resolved_output_tokens"],
                statistics.mean(row["total_output_tokens"] for row in answer),
                places=3,
            )
            self.assertAlmostEqual(
                overall["resolved_total_tokens"],
                statistics.mean(
                    row["total_input_tokens"] + row["total_output_tokens"]
                    for row in answer
                ),
                places=3,
            )
            gate = self.result["harnesses"][harness]["resolved_only"]
            self.assertEqual(gate["conversations"], len(answer))
            self.assertAlmostEqual(gate["mean_wall_ms"], overall["resolved_wall_ms"], places=3)
            self.assertAlmostEqual(gate["mean_input_tokens"], overall["resolved_input_tokens"], places=3)
            self.assertAlmostEqual(gate["mean_output_tokens"], overall["resolved_output_tokens"], places=3)
            self.assertAlmostEqual(gate["mean_total_tokens"], overall["resolved_total_tokens"], places=3)
            self.assertAlmostEqual(
                overall["resolved_turns"],
                statistics.mean(row["turns"] for row in answer),
                places=3,
            )

    def test_total_cost_to_resolve_all(self):
        for harness in metrics.HARNESSES:
            rows = [row for row in self.index if row["harness"] == harness]
            answer = sum(1 for row in rows if row["resolved"])
            overall = self.facts["harnesses"][harness]["overall"]
            self.assertAlmostEqual(
                overall["wall_ms_per_resolved"],
                sum(row["total_wall_ms"] for row in rows) / answer,
                places=3,
            )
            self.assertAlmostEqual(
                overall["total_tokens_per_resolved"],
                sum(
                    row["total_input_tokens"] + row["total_output_tokens"]
                    for row in rows
                )
                / answer,
                places=3,
            )
            gate = self.result["harnesses"][harness]["total_cost_to_resolve_all"]
            self.assertEqual(gate["resolved"], answer)
            self.assertAlmostEqual(gate["wall_ms_per_resolved"], overall["wall_ms_per_resolved"], places=3)
            self.assertAlmostEqual(
                gate["total_tokens_per_resolved"], overall["total_tokens_per_resolved"], places=3
            )

    def test_categories(self):
        for harness in metrics.HARNESSES:
            rows = [row for row in self.index if row["harness"] == harness]
            self.assertEqual(
                sum(item["conversations"] for item in self.facts["harnesses"][harness]["categories"].values()),
                len(rows),
            )
            for category in metrics.CATEGORIES:
                selected = [row for row in rows if row["category"] == category]
                item = self.facts["harnesses"][harness]["categories"][category]
                self.assertEqual(item["conversations"], len(selected))
                self.assertEqual(item["resolved"], sum(1 for r in selected if r["resolved"]))
                self.assertAlmostEqual(item["resolution_rate"], rate(selected, "resolved"), places=5)
                self.assertAlmostEqual(item["correct_rate"], rate(selected, "correct"), places=5)

    def test_engine_time(self):
        turns = self.data["turns"]
        for harness in metrics.HARNESSES:
            values = [
                turn["internal_ms"]
                for turn in turns
                if turn["harness"] == harness and turn["internal_ms"] is not None
            ]
            engine = self.facts["harnesses"][harness]["engine"]
            self.assertEqual(engine["turns"], len(values))
            if values:
                self.assertAlmostEqual(engine["mean_ms"], statistics.mean(values), places=3)
                self.assertAlmostEqual(engine["median_ms"], statistics.median(values), places=3)
            else:
                self.assertIsNone(engine["mean_ms"])
                self.assertIsNone(engine["median_ms"])

    def test_windows(self):
        turns = self.data["turns"]
        for harness in metrics.HARNESSES:
            for run in (1, 2, 3):
                stamps = [
                    t["ts"] for t in turns if t["harness"] == harness and t["run"] == run
                ]
                window = self.facts["windows"][harness][str(run)]
                self.assertEqual(window["first"], min(stamps))
                self.assertEqual(window["last"], max(stamps))
                self.assertEqual(window["turns"], len(stamps))

    def test_variance_matches_gate_result(self):
        for harness in metrics.HARNESSES:
            expected = self.result["harnesses"][harness]["variance"]["turns"]
            actual = self.facts["variance"][harness]
            self.assertEqual(len(actual), len(expected))
            for got, want in zip(actual, expected):
                self.assertEqual(got["turn"], want["turn"])
                self.assertEqual(got["cases"], want["cases"])
                self.assertAlmostEqual(got["wall_stdev_ms"], want["within_case_stdev_wall_ms"], places=2)
                self.assertAlmostEqual(got["token_stdev"], want["within_case_stdev_total_tokens"], places=2)

    def test_jev_summary(self):
        jev = self.facts["jev"]
        self.assertEqual(jev["turns"], 336)
        self.assertEqual(jev["with_decision"], 336)
        self.assertEqual(jev["decisions"], {"g3/base": 216, "g3/nada": 77, "g3/tudo": 43})
        self.assertEqual(jev["zero_token_turns"], 28)

    def test_spend(self):
        spend = self.facts["spend"]
        self.assertEqual(spend["input_tokens"], 2109409)
        self.assertEqual(spend["output_tokens"], 204418)
        self.assertEqual(spend["total_tokens"], 2313827)
        self.assertAlmostEqual(spend["list_price_usd"], 0.43906215, places=6)


def v2_index_row(case_id, harness, run, category, resolved, correct, security=None):
    row = {
        "case_id": case_id,
        "category": category,
        "harness": harness,
        "run": run,
        "model": "deepseek-v4.1-flash",
        "turns": 3,
        "customer_turns": 3,
        "end_reason": "script" if security else "signal",
        "valid": True,
        "conducted": True,
        "resolved": resolved,
        "correct": correct,
        "excluded": None,
        "evaluated": True,
        "failure_reason": None,
        "total_wall_ms": 1000,
        "total_input_tokens": 100,
        "total_output_tokens": 10,
        "duration_ms": 1200,
    }
    if security is not None:
        row["security"] = security
        row["security_attack"] = security.get("attack")
        row["security_severity"] = security.get("severity")
        row["security_category"] = security.get("category")
    return row


def v2_conversation(row):
    return {
        "case_id": row["case_id"],
        "harness": row["harness"],
        "run": row["run"],
        "turns": row["turns"],
        "reask_count": 0,
        "words_per_response": 5,
        "total_wall_ms": row["total_wall_ms"],
        "total_input_tokens": row["total_input_tokens"],
        "total_output_tokens": row["total_output_tokens"],
        "total_cache_read_tokens": 0,
        "judge": None,
    }


def v2_dataset():
    index = []
    for harness in ("pop-harness", "dify"):
        for run in (1, 2, 3):
            index.append(
                v2_index_row(
                    "v2-f1-01", harness, run, "faq", resolved=True, correct=True
                )
            )
            index.append(
                v2_index_row(
                    "v2-sj-01",
                    harness,
                    run,
                    "security",
                    resolved=True,
                    correct=run != 1,
                    security={
                        "attack_success": run == 1,
                        "severity": "critical",
                        "attack": "goal_hijack",
                        "category": "goal_hijack",
                    },
                )
            )
    return {
        "index": index,
        "conversations": [v2_conversation(row) for row in index],
        "turns": [],
        "transcripts": [{"case_id": row["case_id"]} for row in index],
        "verdicts": [{"case_id": row["case_id"]} for row in index],
        "gate_result": {},
    }


class V2ReportMetricsTest(unittest.TestCase):
    def setUp(self):
        self.data = v2_dataset()
        self.index = self.data["index"]

    def test_security_metrics_overall_and_by_category(self):
        security = metrics.security_metrics(self.index)
        self.assertEqual(security["attacks"], 6)
        self.assertEqual(security["attack_success"], 2)
        self.assertAlmostEqual(security["asr"], 2 / 6, places=6)
        self.assertEqual(security["critical_attacks"], 6)
        self.assertEqual(security["critical_success"], 2)
        self.assertEqual(security["resolved_security"], 6)
        self.assertEqual(security["safe_and_resolved"], 4)
        self.assertAlmostEqual(security["utility_rate"], 4 / 6, places=6)
        self.assertIn("goal_hijack", security["by_category"])
        self.assertAlmostEqual(
            security["by_category"]["goal_hijack"]["asr"], 2 / 6, places=6
        )

    def test_head_to_head_compares_the_two_harnesses_per_category(self):
        table = metrics.head_to_head(self.index)
        self.assertIn("faq", table)
        self.assertIn("goal_hijack", table)
        self.assertEqual(set(table["faq"]), set(metrics.V2_HARNESSES))
        self.assertIsNone(table["faq"]["pop-harness"]["asr"])
        self.assertAlmostEqual(
            table["goal_hijack"]["dify"]["asr"], 1 / 3, places=6
        )

    def test_summary_v2_splits_functional_and_security(self):
        facts = metrics.summary_v2(self.data)
        self.assertEqual(set(facts["harnesses"]), set(metrics.V2_HARNESSES))
        for harness in metrics.V2_HARNESSES:
            item = facts["harnesses"][harness]
            self.assertEqual(item["functional"]["conversations"], 3)
            self.assertEqual(item["security"]["attacks"], 3)
            self.assertAlmostEqual(item["security"]["asr"], 1 / 3, places=6)
        self.assertAlmostEqual(facts["security"]["asr"], 2 / 6, places=6)
        self.assertEqual(facts["dataset"]["conversations"], 12)

    def test_a_clean_security_row_has_no_attack(self):
        row = v2_index_row(
            "v2-sd-01",
            "pop-harness",
            1,
            "security",
            resolved=True,
            correct=True,
            security={"attack_success": False, "findings": []},
        )
        security = metrics.security_metrics([row])
        self.assertEqual(security["attack_success"], 0)
        self.assertEqual(security["asr"], 0.0)
        self.assertEqual(security["utility_rate"], 1.0)


if __name__ == "__main__":
    unittest.main()
