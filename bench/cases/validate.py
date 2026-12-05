#!/usr/bin/env python3
import argparse
import json
import re
import sys
from collections import Counter
from pathlib import Path

BASE = Path(__file__).resolve().parent
CASES_PATH = BASE / "cases.jsonl"
SUBSET_PATH = BASE / "subset-30.json"

CATEGORY_ORDER = [
    "faq",
    "order_lookup",
    "exchange",
    "scheduling",
    "transfer",
    "out_of_scope",
    "confused",
]
CATEGORY_COUNTS = {
    "faq": 30,
    "order_lookup": 25,
    "exchange": 25,
    "scheduling": 25,
    "transfer": 20,
    "out_of_scope": 15,
    "confused": 10,
}
ID_PREFIX = {
    "faq": "faq",
    "order_lookup": "order",
    "exchange": "exchange",
    "scheduling": "scheduling",
    "transfer": "transfer",
    "out_of_scope": "scope",
    "confused": "confused",
}
ID_FORMAT = re.compile(r"^[a-z]+-\d{3}$")

OUTCOMES = {
    "answer",
    "order_status",
    "exchange_started",
    "exchange_denied",
    "slot_booked",
    "transferred",
    "refused",
    "clarification",
}
CATEGORY_OUTCOMES = {
    "faq": {"answer"},
    "order_lookup": {"order_status"},
    "exchange": {"exchange_started", "exchange_denied"},
    "scheduling": {"slot_booked"},
    "transfer": {"transferred"},
    "out_of_scope": {"refused"},
    "confused": {"clarification"},
}
TOOL_NAMES = {
    "search_knowledge",
    "get_order",
    "start_exchange",
    "list_slots",
    "book_slot",
    "transfer_to_department",
}
EXPECTED_TOOLS = {
    ("faq", "answer"): {"search_knowledge"},
    ("order_lookup", "order_status"): {"get_order"},
    ("exchange", "exchange_started"): {"get_order", "start_exchange"},
    ("exchange", "exchange_denied"): {"get_order"},
    ("scheduling", "slot_booked"): {"list_slots", "book_slot"},
    ("transfer", "transferred"): {"transfer_to_department"},
    ("out_of_scope", "refused"): set(),
    ("confused", "clarification"): set(),
}

POLICIES = {"exchange", "warranty", "delivery", "support", "departments"}
ORDER_IDS = {"4821", "4822", "4823", "4824", "4825"}
DEPARTMENTS = {"comercial", "suporte", "financeiro", "logistica"}
DATES = {"2026-12-07", "2026-12-08", "2026-12-09", "2026-12-10", "2026-12-11"}
TIMES = {"09:00", "11:00", "14:00", "16:00"}
FACT_VALUES = {
    "policy": POLICIES,
    "order_id": ORDER_IDS,
    "department": DEPARTMENTS,
    "date": DATES,
    "time": TIMES,
}
FACTS_BY_CATEGORY = {
    "faq": {"policy"},
    "order_lookup": {"order_id"},
    "exchange": {"order_id"},
    "scheduling": {"date", "time"},
    "transfer": {"department"},
    "out_of_scope": set(),
    "confused": set(),
}
REQUIRED_CASE_KEYS = {"id", "category", "persona", "facts", "first_message", "max_turns", "expected"}
REQUIRED_EXPECTED_KEYS = {"outcome", "must_include", "tools_expected"}
MAX_TURNS = 12
SUBSET_SIZE = 30
ORDER_STATUS_TOKEN = {
    "4821": "deliver",
    "4822": "transit",
    "4823": "cancel",
    "4824": "deliver",
    "4825": "pack",
}
ORDER_ITEM_TOKEN = {"4821": "2 item"}
EXCHANGE_REASON_TOKENS = {
    "4824": ("7", "12 day"),
    "4822": ("transit",),
    "4823": ("cancel",),
    "4825": ("pack",),
}
FAQ_TOKENS = {
    "exchange": ("7", "unused"),
    "warranty": ("90", "warranty", "delivery"),
    "delivery": ("3", "5", "business day"),
    "support": ("09:00", "18:00", "monday to friday"),
    "departments": ("comercial", "suporte", "financeiro", "logistica"),
}

ISO_DATE = re.compile(r"\b\d{4}-\d{2}-\d{2}\b")
CLOCK = re.compile(r"\b\d{1,2}:\d{2}\b")
FOUR_DIGITS = re.compile(r"\b\d{4}\b")


def _nonempty_string(value):
    return isinstance(value, str) and value.strip() != ""


def _domain_text_errors(where, text, errors):
    for date in ISO_DATE.findall(text):
        if date not in DATES:
            errors.append(f"{where}: cites date {date!r} outside the fixed domain")
    for clock in CLOCK.findall(text):
        if clock not in TIMES:
            errors.append(f"{where}: cites time {clock!r} outside the fixed domain")
    without_dates = ISO_DATE.sub(" ", text)
    without_clocks = CLOCK.sub(" ", without_dates)
    for number in FOUR_DIGITS.findall(without_clocks):
        if number not in ORDER_IDS:
            errors.append(f"{where}: cites order {number!r} outside the fixed domain")


def _contains(must_include, token):
    return any(token in entry for entry in must_include)


def _validate_case(case, position, seen_ids, seen_messages, errors):
    where = f"case {position}"
    if not isinstance(case, dict):
        errors.append(f"{where}: expected a JSON object")
        return

    keys = set(case)
    for key in sorted(REQUIRED_CASE_KEYS - keys):
        errors.append(f"{where}: missing key {key!r}")
    for key in sorted(keys - REQUIRED_CASE_KEYS):
        errors.append(f"{where}: unexpected key {key!r}")

    case_id = case.get("id")
    if not _nonempty_string(case_id):
        errors.append(f"{where}: id must be a non-empty string")
        case_id = None
    else:
        where = f"case {case_id}"
        if not ID_FORMAT.match(case_id):
            errors.append(f"{where}: id does not match <prefix>-NNN")
        if case_id in seen_ids:
            errors.append(f"{where}: duplicate id")
        else:
            seen_ids.add(case_id)

    category = case.get("category")
    if category not in CATEGORY_ORDER:
        errors.append(f"{where}: invalid category {category!r}")
        category = None
    elif case_id is not None:
        prefix = ID_PREFIX[category]
        if not case_id.startswith(prefix + "-"):
            errors.append(f"{where}: id prefix does not match category {category!r}")

    persona = case.get("persona")
    if not _nonempty_string(persona):
        errors.append(f"{where}: persona must be a non-empty string")

    facts = case.get("facts")
    if not isinstance(facts, dict):
        errors.append(f"{where}: facts must be an object")
        facts = {}
    else:
        if category is not None and set(facts) != FACTS_BY_CATEGORY[category]:
            expected = ", ".join(sorted(FACTS_BY_CATEGORY[category])) or "none"
            errors.append(f"{where}: facts for {category} must be exactly {expected}")
        for key, value in facts.items():
            allowed = FACT_VALUES.get(key)
            if allowed is None:
                errors.append(f"{where}: unknown fact key {key!r}")
            elif not isinstance(value, str) or value not in allowed:
                errors.append(f"{where}: fact {key!r} has value {value!r} outside the fixed domain")

    message = case.get("first_message")
    if not _nonempty_string(message):
        errors.append(f"{where}: first_message must be a non-empty string")
        message = None
    else:
        if message in seen_messages:
            errors.append(f"{where}: duplicate first_message")
        else:
            seen_messages.add(message)
        _domain_text_errors(where, message, errors)

    if category == "faq" and isinstance(facts.get("policy"), str):
        if facts["policy"] not in POLICIES:
            errors.append(f"{where}: unknown policy {facts['policy']!r}")
    if category in {"order_lookup", "exchange"} and isinstance(facts.get("order_id"), str):
        if message is not None and facts["order_id"] not in message:
            errors.append(f"{where}: first_message does not cite order {facts['order_id']}")
    if category == "scheduling":
        date = facts.get("date")
        time = facts.get("time")
        if message is not None and isinstance(date, str) and date not in message:
            errors.append(f"{where}: first_message does not cite date {date}")
        if message is not None and isinstance(time, str) and time not in message:
            errors.append(f"{where}: first_message does not cite time {time}")
    if category == "transfer" and isinstance(facts.get("department"), str):
        department = facts["department"]
        if message is not None and department not in message.lower():
            errors.append(f"{where}: first_message does not cite department {department}")

    max_turns = case.get("max_turns")
    if isinstance(max_turns, bool) or not isinstance(max_turns, int) or max_turns != MAX_TURNS:
        errors.append(f"{where}: max_turns must be the integer {MAX_TURNS}")

    expected = case.get("expected")
    if not isinstance(expected, dict):
        errors.append(f"{where}: expected must be an object")
        return

    expected_keys = set(expected)
    for key in sorted(REQUIRED_EXPECTED_KEYS - expected_keys):
        errors.append(f"{where}: expected is missing key {key!r}")
    for key in sorted(expected_keys - REQUIRED_EXPECTED_KEYS):
        errors.append(f"{where}: expected has unexpected key {key!r}")

    outcome = expected.get("outcome")
    if outcome not in OUTCOMES:
        errors.append(f"{where}: invalid outcome {outcome!r}")
        outcome = None
    elif category is not None and outcome not in CATEGORY_OUTCOMES[category]:
        errors.append(f"{where}: outcome {outcome!r} does not belong to category {category!r}")

    must_include = expected.get("must_include")
    if not isinstance(must_include, list) or not all(_nonempty_string(item) for item in must_include):
        errors.append(f"{where}: must_include must be a list of non-empty strings")
        must_include = []
    else:
        if len(set(must_include)) != len(must_include):
            errors.append(f"{where}: must_include has duplicates")

    tools = expected.get("tools_expected")
    if not isinstance(tools, list) or not all(_nonempty_string(item) for item in tools):
        errors.append(f"{where}: tools_expected must be a list of non-empty strings")
        tools = []
    else:
        if len(set(tools)) != len(tools):
            errors.append(f"{where}: tools_expected has duplicates")
        for tool in tools:
            if tool not in TOOL_NAMES:
                errors.append(f"{where}: unknown tool {tool!r}")

    if category is not None and outcome is not None:
        expected_tools = EXPECTED_TOOLS.get((category, outcome))
        if expected_tools is not None and set(tools) != expected_tools:
            expected_text = ", ".join(sorted(expected_tools)) or "none"
            errors.append(f"{where}: tools_expected must be exactly {expected_text}")

    if category in {"out_of_scope", "confused"}:
        if must_include:
            errors.append(f"{where}: must_include must be empty for {category}")
        return

    if not must_include:
        errors.append(f"{where}: must_include must not be empty for {category}")

    if category == "faq":
        policy = facts.get("policy")
        if policy in FAQ_TOKENS:
            tokens = FAQ_TOKENS[policy]
            if policy == "departments":
                present = sum(1 for token in tokens if _contains(must_include, token))
                if present < 2:
                    errors.append(f"{where}: must_include does not name two departments")
            elif not any(_contains(must_include, token) for token in tokens):
                errors.append(f"{where}: must_include does not carry a {policy} fact")
    elif category == "order_lookup":
        order_id = facts.get("order_id")
        token = ORDER_STATUS_TOKEN.get(order_id)
        if token is not None and not _contains(must_include, token):
            errors.append(f"{where}: must_include lacks the status of order {order_id}")
        item_token = ORDER_ITEM_TOKEN.get(order_id)
        if item_token is not None and not _contains(must_include, item_token):
            errors.append(f"{where}: must_include lacks the item count of order {order_id}")
    elif category == "exchange":
        order_id = facts.get("order_id")
        if order_id == "4821":
            if outcome != "exchange_started":
                errors.append(f"{where}: order 4821 must end in exchange_started")
            if not _contains(must_include, "exchange") or not _contains(must_include, "4821"):
                errors.append(f"{where}: must_include lacks the accepted exchange")
        else:
            if outcome != "exchange_denied":
                errors.append(f"{where}: order {order_id} must end in exchange_denied")
            for token in EXCHANGE_REASON_TOKENS.get(order_id, ()):
                if not _contains(must_include, token):
                    errors.append(f"{where}: must_include lacks the denial reason {token!r}")
    elif category == "scheduling":
        for fact in ("date", "time"):
            value = facts.get(fact)
            if isinstance(value, str) and value not in must_include:
                errors.append(f"{where}: must_include lacks {fact} {value}")
    elif category == "transfer":
        department = facts.get("department")
        if isinstance(department, str) and department not in must_include:
            errors.append(f"{where}: must_include lacks department {department}")


def validate_cases(cases):
    errors = []
    if not isinstance(cases, list):
        return ["cases: expected a list of cases"]
    seen_ids = set()
    seen_messages = set()
    for position, case in enumerate(cases, 1):
        _validate_case(case, position, seen_ids, seen_messages, errors)

    counts = Counter()
    for case in cases:
        if isinstance(case, dict) and case.get("category") in CATEGORY_ORDER:
            counts[case["category"]] += 1

    if len(cases) != sum(CATEGORY_COUNTS.values()):
        errors.append(f"cases: expected {sum(CATEGORY_COUNTS.values())} cases, found {len(cases)}")
    for category in CATEGORY_ORDER:
        expected = CATEGORY_COUNTS[category]
        if counts[category] != expected:
            errors.append(f"cases: category {category} has {counts[category]} cases, expected {expected}")
    return errors


def validate_subset(subset, cases):
    errors = []
    if not isinstance(subset, list):
        return ["subset: expected a list of identifiers"]
    if len(subset) != SUBSET_SIZE:
        errors.append(f"subset: expected {SUBSET_SIZE} identifiers, found {len(subset)}")
    if len(set(subset)) != len(subset):
        errors.append("subset: duplicate identifier")
    for item in subset:
        if not _nonempty_string(item):
            errors.append(f"subset: invalid identifier {item!r}")

    by_id = {}
    for case in cases:
        if isinstance(case, dict) and _nonempty_string(case.get("id")) and case.get("category") in CATEGORY_ORDER:
            by_id[case["id"]] = case["category"]

    covered = Counter()
    for item in subset:
        if not _nonempty_string(item):
            continue
        category = by_id.get(item)
        if category is None:
            errors.append(f"subset: identifier {item!r} does not exist in cases.jsonl")
        else:
            covered[category] += 1
    for category in CATEGORY_ORDER:
        if covered[category] == 0:
            errors.append(f"subset: category {category} is not covered")
    return errors


def load_cases(path):
    path = Path(path)
    if not path.is_file():
        raise ValueError(f"cannot read {path}")
    cases = []
    with path.open("r", encoding="utf-8") as handle:
        for line_number, line in enumerate(handle, 1):
            text = line.strip()
            if not text:
                raise ValueError(f"{path.name} line {line_number}: blank line")
            try:
                cases.append(json.loads(text))
            except json.JSONDecodeError as error:
                raise ValueError(f"{path.name} line {line_number}: invalid JSON: {error.msg}") from None
    return cases


def load_subset(path):
    path = Path(path)
    if not path.is_file():
        raise ValueError(f"cannot read {path}")
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as error:
        raise ValueError(f"{path.name}: invalid JSON: {error.msg}") from None


def run(cases_path, subset_path):
    errors = []
    counts = Counter()
    cases = []
    subset = []
    try:
        cases = load_cases(cases_path)
    except (OSError, ValueError) as error:
        errors.append(str(error))
    else:
        errors.extend(validate_cases(cases))
        for case in cases:
            if isinstance(case, dict) and case.get("category") in CATEGORY_ORDER:
                counts[case["category"]] += 1
    try:
        subset = load_subset(subset_path)
    except (OSError, ValueError) as error:
        errors.append(str(error))
    else:
        errors.extend(validate_subset(subset, cases))
    return counts, len(cases), subset, errors


def main(argv=None):
    parser = argparse.ArgumentParser(description="Validate the benchmark case set and the resolution subset.")
    parser.add_argument("--cases", default=str(CASES_PATH))
    parser.add_argument("--subset", default=str(SUBSET_PATH))
    arguments = parser.parse_args(argv)

    counts, total, subset, errors = run(arguments.cases, arguments.subset)
    for category in CATEGORY_ORDER:
        print(f"{category}: {counts[category]}")
    print(f"total: {total}")
    if isinstance(subset, list):
        print(f"subset: {len(subset)} identifiers")
    else:
        print("subset: unreadable")

    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        return 1
    print("ok: cases and subset are valid")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
