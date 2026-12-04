# Example 2 — a decision in both forms: the declarative combinator and a `def` function.
# The "classify" step is not a step: it is a decision. It reads the data already
# recorded and goes to a step or to an end.
flow(
    id = "triage_support",
    name = "Support triage",
    description = "Finds out the problem, classifies the urgency and forwards the service.",
    start = "report",
    trigger = trigger(
        when = "The customer reports a technical problem and needs help to solve it.",
        not_when = "The customer wants to buy, schedule a visit or talk about billing.",
        examples = ["my system does not open", "it failed when issuing the invoice"],
    ),
)

step(
    id = "report",
    name = "Hear the report",
    instruction = "Ask what happened and whether the work is stopped right now. One question at a time.",
    fields = [
        field("summary", "What happened", kind = "text", required = True),
        field("affects_now", "Is it stopped now?", kind = "option", options = ["yes", "no"], required = True),
    ],
    actions = [
        action("recorded", "Report recorded", requires = ["summary", "affects_now"], goes_to = "classify"),
        action("not_support", "Not support", goes_to = end("out_of_scope", result = "Out of support")),
    ],
)

decision(
    id = "classify",
    condition = all_of(
        equal("report.affects_now", "yes"),
        function("serious_problem"),
    ),
    then = "urgent",
    otherwise = "normal",
)

step(
    id = "urgent",
    name = "Urgent service",
    instruction = "Say the team has been called and that we answer within 30 minutes.",
    actions = [
        action("forwarded", "Forwarded to the team", goes_to = end("urgent_done", result = "Urgent")),
    ],
)

step(
    id = "normal",
    name = "Normal queue",
    instruction = "Give the one business day deadline and record the customer's contact.",
    actions = [
        action("forwarded", "Forwarded to the team", goes_to = end("normal_done", result = "Normal")),
    ],
)

def serious_problem(data):
    # Advanced rule: receives the flow data and returns True or False.
    # It only reads what is in the case; there is no clock, network, file or random.
    summary = data.get("report", {}).get("summary", "").lower()
    for word in ["stopped", "does not open", "will not open", "lost", "urgent"]:
        if word in summary:
            return True
    return len(summary) > 200
