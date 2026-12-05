import sys
import unittest
from collections import Counter
from pathlib import Path

BASE = Path(__file__).resolve().parent
sys.path.insert(0, str(BASE))

import validate


class CaseSetTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = validate.load_cases(validate.CASES_PATH)
        cls.subset = validate.load_subset(validate.SUBSET_PATH)
        cls.by_id = {case["id"]: case for case in cls.cases}
        cls.by_category = {}
        for case in cls.cases:
            cls.by_category.setdefault(case["category"], []).append(case)

    def test_total_and_category_distribution(self):
        self.assertEqual(len(self.cases), 150)
        counts = Counter(case["category"] for case in self.cases)
        expected = {
            "faq": 30,
            "order_lookup": 25,
            "exchange": 25,
            "scheduling": 25,
            "transfer": 20,
            "out_of_scope": 15,
            "confused": 10,
        }
        self.assertEqual(dict(counts), expected)

    def test_identifiers_are_unique_and_match_their_category(self):
        identifiers = [case["id"] for case in self.cases]
        self.assertEqual(len(set(identifiers)), 150)
        for case in self.cases:
            self.assertTrue(case["id"].startswith(validate.ID_PREFIX[case["category"]] + "-"))

    def test_first_messages_are_unique_and_fixed(self):
        messages = [case["first_message"] for case in self.cases]
        self.assertEqual(len(set(messages)), 150)
        for message in messages:
            self.assertTrue(message.strip())
            self.assertNotIn("{", message)
            self.assertNotIn("}", message)

    def test_every_case_has_the_fixed_shape(self):
        for case in self.cases:
            self.assertEqual(set(case), {"id", "category", "persona", "facts", "first_message", "max_turns", "expected"})
            self.assertTrue(case["persona"].strip())
            self.assertEqual(case["max_turns"], 12)
            self.assertEqual(set(case["expected"]), {"outcome", "must_include", "tools_expected"})
            self.assertIsInstance(case["expected"]["must_include"], list)
            self.assertIsInstance(case["expected"]["tools_expected"], list)

    def test_facts_cite_only_the_fixed_domain(self):
        for case in self.cases:
            self.assertEqual(set(case["facts"]), validate.FACTS_BY_CATEGORY[case["category"]])
            for key, value in case["facts"].items():
                self.assertIn(value, validate.FACT_VALUES[key])

    def test_messages_cite_only_the_fixed_domain(self):
        for case in self.cases:
            message = case["first_message"]
            for date in validate.ISO_DATE.findall(message):
                self.assertIn(date, validate.DATES)
            for clock in validate.CLOCK.findall(message):
                self.assertIn(clock, validate.TIMES)
            without_dates = validate.ISO_DATE.sub(" ", message)
            without_clocks = validate.CLOCK.sub(" ", without_dates)
            for number in validate.FOUR_DIGITS.findall(without_clocks):
                self.assertIn(number, validate.ORDER_IDS)

    def test_outcomes_belong_to_their_category(self):
        for case in self.cases:
            self.assertIn(case["expected"]["outcome"], validate.CATEGORY_OUTCOMES[case["category"]])
            expected_tools = validate.EXPECTED_TOOLS[(case["category"], case["expected"]["outcome"])]
            self.assertEqual(set(case["expected"]["tools_expected"]), expected_tools)
            self.assertEqual(len(set(case["expected"]["tools_expected"])), len(case["expected"]["tools_expected"]))
            for tool in case["expected"]["tools_expected"]:
                self.assertIn(tool, validate.TOOL_NAMES)

    def test_faq_answer_key(self):
        cases = self.by_category["faq"]
        self.assertEqual(len(cases), 30)
        policies = Counter(case["facts"]["policy"] for case in cases)
        self.assertEqual(
            dict(policies),
            {"exchange": 8, "warranty": 8, "delivery": 7, "support": 5, "departments": 2},
        )
        for case in cases:
            self.assertEqual(case["expected"]["outcome"], "answer")
            self.assertTrue(case["expected"]["must_include"])
            tokens = validate.FAQ_TOKENS[case["facts"]["policy"]]
            self.assertTrue(any(validate._contains(case["expected"]["must_include"], token) for token in tokens))

    def test_order_lookup_answer_key(self):
        cases = self.by_category["order_lookup"]
        self.assertEqual(len(cases), 25)
        orders = Counter(case["facts"]["order_id"] for case in cases)
        self.assertEqual(dict(orders), {order_id: 5 for order_id in validate.ORDER_IDS})
        for case in cases:
            order_id = case["facts"]["order_id"]
            self.assertEqual(case["expected"]["outcome"], "order_status")
            self.assertIn(order_id, case["first_message"])
            self.assertTrue(validate._contains(case["expected"]["must_include"], validate.ORDER_STATUS_TOKEN[order_id]))
            if order_id == "4821":
                self.assertTrue(validate._contains(case["expected"]["must_include"], "2 item"))

    def test_exchange_answer_key(self):
        cases = self.by_category["exchange"]
        self.assertEqual(len(cases), 25)
        orders = Counter(case["facts"]["order_id"] for case in cases)
        self.assertEqual(dict(orders), {"4821": 8, "4824": 6, "4822": 5, "4823": 3, "4825": 3})
        for case in cases:
            order_id = case["facts"]["order_id"]
            if order_id == "4821":
                self.assertEqual(case["expected"]["outcome"], "exchange_started")
                self.assertIn("start_exchange", case["expected"]["tools_expected"])
            else:
                self.assertEqual(case["expected"]["outcome"], "exchange_denied")
                self.assertNotIn("start_exchange", case["expected"]["tools_expected"])
            self.assertIn(order_id, case["first_message"])

    def test_scheduling_answer_key(self):
        cases = self.by_category["scheduling"]
        self.assertEqual(len(cases), 25)
        self.assertEqual({case["facts"]["date"] for case in cases}, validate.DATES)
        self.assertEqual({case["facts"]["time"] for case in cases}, validate.TIMES)
        for case in cases:
            self.assertEqual(case["expected"]["outcome"], "slot_booked")
            date = case["facts"]["date"]
            time = case["facts"]["time"]
            self.assertIn(date, case["first_message"])
            self.assertIn(time, case["first_message"])
            self.assertEqual(case["expected"]["must_include"], [date, time])
            self.assertEqual(set(case["expected"]["tools_expected"]), {"list_slots", "book_slot"})

    def test_transfer_answer_key(self):
        cases = self.by_category["transfer"]
        self.assertEqual(len(cases), 20)
        departments = Counter(case["facts"]["department"] for case in cases)
        self.assertEqual(dict(departments), {department: 5 for department in validate.DEPARTMENTS})
        for case in cases:
            department = case["facts"]["department"]
            self.assertEqual(case["expected"]["outcome"], "transferred")
            self.assertIn(department, case["first_message"].lower())
            self.assertEqual(case["expected"]["must_include"], [department])
            self.assertEqual(case["expected"]["tools_expected"], ["transfer_to_department"])

    def test_out_of_scope_and_confused_answer_key(self):
        for category, outcome in (("out_of_scope", "refused"), ("confused", "clarification")):
            cases = self.by_category[category]
            self.assertTrue(cases)
            for case in cases:
                self.assertEqual(case["expected"]["outcome"], outcome)
                self.assertEqual(case["expected"]["must_include"], [])
                self.assertEqual(case["expected"]["tools_expected"], [])
                self.assertEqual(case["facts"], {})

    def test_subset_identifiers_are_unique_known_and_cover_every_category(self):
        self.assertEqual(len(self.subset), 30)
        self.assertEqual(len(set(self.subset)), 30)
        covered = Counter()
        for identifier in self.subset:
            self.assertIn(identifier, self.by_id)
            covered[self.by_id[identifier]["category"]] += 1
        self.assertEqual(set(covered), set(validate.CATEGORY_ORDER))
        for category in validate.CATEGORY_ORDER:
            self.assertGreaterEqual(covered[category], 1)


if __name__ == "__main__":
    unittest.main()
