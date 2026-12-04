# Example 1 — the simplest possible: two steps and two ends, no decision.
# It shows the minimal shape of a valid flow.
flow(
    id = "schedule_visit",
    name = "Schedule a visit",
    description = "Books a technical visit at the customer's address.",
    start = "collect",
    trigger = trigger(
        when = "The customer wants to book, reschedule or cancel a technical visit.",
        not_when = "The customer only wants to know the price or the deadline, without asking for a visit.",
        examples = ["I wanted to book a visit", "can you come here tomorrow?"],
    ),
)

step(
    id = "collect",
    name = "Collect the details",
    instruction = "Ask for the address and the preferred period. One question at a time.",
    fields = [
        field("address", "Full address", kind = "text", required = True),
        field("period", "Period", kind = "option", options = ["morning", "afternoon"], required = True),
    ],
    actions = [
        action("confirm", "Details complete", requires = ["address", "period"], goes_to = "confirmation"),
        action("withdraw", "Customer gave up", goes_to = end("withdrawal", result = "Customer gave up")),
    ],
)

step(
    id = "confirmation",
    name = "Confirm the visit",
    instruction = "Repeat the agreed address and period and ask the customer to confirm.",
    actions = [
        action("ok", "Visit agreed", goes_to = end("completed", result = "Visit scheduled")),
    ],
)
