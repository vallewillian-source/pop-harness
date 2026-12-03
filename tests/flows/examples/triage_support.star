# Example 2: a decision in both forms, the declarative combinator and a `def` function.
# The "classify" node is not a step, it is a decision. It reads the data already
# recorded and goes to a step or to an end.
flow(
    id = "support_triage",
    name = "Support triage",
    description = "Finds the problem, classifies the urgency and forwards the service.",
    start = "report",
    trigger = trigger(
        when = "The client reports a technical problem and needs help to solve it.",
        not_when = "The client wants to buy, schedule a visit or talk about a charge.",
        examples = ["my system does not open", "it failed when issuing the invoice"],
    ),
)

step(
    id = "report",
    name = "Hear the report",
    instruction = "Ask what happened and whether the work is stopped right now. One question at a time.",
    fields = [
        field("summary", "What happened", kind = "texto", required = True),
        field("affects_now", "Is it stopped right now?", kind = "opcao", options = ["yes", "no"], required = True),
    ],
    actions = [
        action("recorded", "Report recorded", requires = ["summary", "affects_now"], goes_to = "classify"),
        action("not_support", "Not support", goes_to = end("out_of_scope", result = "Outside support")),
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
    instruction = "Say that the team has been called and that we answer within 30 minutes.",
    actions = [
        action("forwarded", "Forwarded to the team", goes_to = end("finished_urgent", result = "Urgent")),
    ],
)

step(
    id = "normal",
    name = "Normal queue",
    instruction = "State the deadline of one business day and record the client contact.",
    actions = [
        action("forwarded", "Forwarded to the team", goes_to = end("finished_normal", result = "Normal")),
    ],
)

def serious_problem(dados):
    # Advanced rule: receives the flow data and returns True or False.
    # It only reads what is in the case; it has no clock, network, file or randomness.
    summary = dados.get("report", {}).get("summary", "").lower()
    for word in ["stopped", "not opening", "lost", "urgent"]:
        if word in summary:
            return True
    return len(summary) > 200
