import contextlib
import copy
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

BASE = Path(__file__).resolve().parent
sys.path.insert(0, str(BASE))

import validate


class ValidatorTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = validate.load_cases(validate.CASES_PATH)
        cls.subset = validate.load_subset(validate.SUBSET_PATH)

    def setUp(self):
        self.working = copy.deepcopy(self.cases)

    def assert_rejected(self, fragment):
        errors = validate.validate_cases(self.working)
        self.assertTrue(any(fragment in error for error in errors), f"{fragment!r} not in {errors}")

    def find(self, case_id):
        for case in self.working:
            if case["id"] == case_id:
                return case
        raise AssertionError(f"missing case {case_id}")

    def test_real_files_are_valid(self):
        self.assertEqual(validate.validate_cases(self.cases), [])
        self.assertEqual(validate.validate_subset(self.subset, self.cases), [])

    def test_main_succeeds_on_the_repository(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            code = validate.main([])
        self.assertEqual(code, 0)
        text = output.getvalue()
        self.assertIn("faq: 30", text)
        self.assertIn("total: 150", text)
        self.assertIn("ok: cases and subset are valid", text)

    def test_main_fails_when_a_case_is_missing(self):
        lines = Path(validate.CASES_PATH).read_text(encoding="utf-8").splitlines()
        with tempfile.TemporaryDirectory() as directory:
            cases_path = Path(directory) / "cases.jsonl"
            cases_path.write_text("\n".join(lines[:-1]) + "\n", encoding="utf-8")
            output = io.StringIO()
            errors = io.StringIO()
            with contextlib.redirect_stdout(output), contextlib.redirect_stderr(errors):
                code = validate.main(["--cases", str(cases_path)])
        self.assertEqual(code, 1)
        self.assertIn("total: 149", output.getvalue())
        self.assertIn("expected 150 cases", errors.getvalue())

    def test_main_fails_on_invalid_json(self):
        with tempfile.TemporaryDirectory() as directory:
            cases_path = Path(directory) / "cases.jsonl"
            cases_path.write_text("{not json}\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                validate.load_cases(cases_path)
            errors = io.StringIO()
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(errors):
                code = validate.main(["--cases", str(cases_path)])
        self.assertEqual(code, 1)
        self.assertIn("invalid JSON", errors.getvalue())

    def test_missing_key_is_rejected(self):
        del self.find("faq-001")["persona"]
        self.assert_rejected("missing key 'persona'")

    def test_unexpected_key_is_rejected(self):
        self.find("faq-001")["notes"] = "extra"
        self.assert_rejected("unexpected key 'notes'")

    def test_empty_first_message_is_rejected(self):
        self.find("faq-001")["first_message"] = "   "
        self.assert_rejected("first_message must be a non-empty string")

    def test_duplicate_first_message_is_rejected(self):
        self.find("faq-002")["first_message"] = self.find("faq-001")["first_message"]
        self.assert_rejected("duplicate first_message")

    def test_wrong_max_turns_is_rejected(self):
        self.find("faq-001")["max_turns"] = 13
        self.assert_rejected("max_turns must be the integer 12")

    def test_boolean_max_turns_is_rejected(self):
        self.find("faq-001")["max_turns"] = True
        self.assert_rejected("max_turns must be the integer 12")

    def test_invalid_category_is_rejected(self):
        self.find("faq-001")["category"] = "small_talk"
        self.assert_rejected("invalid category")

    def test_id_prefix_must_match_category(self):
        self.find("faq-001")["id"] = "order-901"
        self.assert_rejected("id prefix does not match category")

    def test_duplicate_id_is_rejected(self):
        self.find("faq-002")["id"] = self.find("faq-001")["id"]
        self.assert_rejected("duplicate id")

    def test_fact_outside_the_domain_is_rejected(self):
        self.find("order-001")["facts"] = {"order_id": "9999"}
        self.assert_rejected("outside the fixed domain")

    def test_unknown_fact_key_is_rejected(self):
        self.find("order-001")["facts"] = {"order_id": "4821", "coupon": "ABC"}
        self.assert_rejected("unknown fact key")

    def test_order_outside_the_domain_in_the_message_is_rejected(self):
        self.find("order-002")["first_message"] = "Where is order 9999?"
        self.assert_rejected("cites order '9999' outside the fixed domain")

    def test_time_outside_the_domain_is_rejected(self):
        case = self.find("scheduling-001")
        case["first_message"] = "Book a delivery on 2026-12-07 at 10:00."
        self.assert_rejected("cites time '10:00' outside the fixed domain")

    def test_unknown_tool_is_rejected(self):
        self.find("faq-001")["expected"]["tools_expected"] = ["refund_order"]
        self.assert_rejected("unknown tool")

    def test_wrong_tool_set_is_rejected(self):
        self.find("order-001")["expected"]["tools_expected"] = ["search_knowledge"]
        self.assert_rejected("tools_expected must be exactly get_order")

    def test_empty_must_include_is_rejected(self):
        self.find("faq-001")["expected"]["must_include"] = []
        self.assert_rejected("must_include must not be empty")

    def test_must_include_on_out_of_scope_is_rejected(self):
        self.find("scope-001")["expected"]["must_include"] = ["weather"]
        self.assert_rejected("must_include must be empty")

    def test_outcome_from_another_category_is_rejected(self):
        self.find("order-001")["expected"]["outcome"] = "transferred"
        self.assert_rejected("does not belong to category")

    def test_exchange_outcome_must_match_the_order(self):
        self.find("exchange-001")["expected"]["outcome"] = "exchange_denied"
        self.assert_rejected("order 4821 must end in exchange_started")

    def test_order_answer_key_must_carry_the_status(self):
        self.find("order-006")["expected"]["must_include"] = ["4822"]
        self.assert_rejected("lacks the status of order 4822")

    def test_faq_answer_key_must_carry_the_policy_fact(self):
        self.find("faq-009")["expected"]["must_include"] = ["refund"]
        self.assert_rejected("does not carry")

    def test_subset_size_is_enforced(self):
        self.assertIn("expected 30 identifiers", "\n".join(validate.validate_subset(self.subset[:-1], self.cases)))

    def test_subset_duplicate_is_rejected(self):
        subset = list(self.subset)
        subset[1] = subset[0]
        errors = validate.validate_subset(subset, self.cases)
        self.assertTrue(any("duplicate identifier" in error for error in errors), errors)

    def test_subset_unknown_identifier_is_rejected(self):
        subset = list(self.subset)
        subset[0] = "faq-999"
        errors = validate.validate_subset(subset, self.cases)
        self.assertTrue(any("does not exist" in error for error in errors), errors)

    def test_subset_must_cover_every_category(self):
        non_faq = [case["id"] for case in self.cases if case["category"] != "faq"][:30]
        errors = validate.validate_subset(non_faq, self.cases)
        self.assertTrue(any("category faq is not covered" in error for error in errors), errors)


if __name__ == "__main__":
    unittest.main()
