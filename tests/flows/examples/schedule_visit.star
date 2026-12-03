# Example 1: the simplest possible, two steps and two ends, without a decision.
# It checks the minimal shape of a valid flow.
flow(
    id = "schedule_visit",
    name = "Schedule visit",
    description = "Schedules a technical visit at the client address.",
    start = "collect",
    trigger = trigger(
        when = "The client wants to schedule, reschedule or cancel a technical visit.",
        not_when = "They only want to know the price or deadline, without asking for a visit.",
        examples = ["I wanted to schedule a visit", "can you come here tomorrow?"],
    ),
)

step(
    id = "collect",
    name = "Collect data",
    instruction = "Ask for the address and the preferred period. One question at a time.",
    fields = [
        field("address", "Full address", kind = "texto", required = True),
        field("period", "Period", kind = "opcao", options = ["morning", "afternoon"], required = True),
    ],
    actions = [
        action("confirm", "Complete data", requires = ["address", "period"], goes_to = "confirmation"),
        action("give_up", "Client gave up", goes_to = end("gave_up", result = "Client gave up")),
    ],
)

step(
    id = "confirmation",
    name = "Confirm visit",
    instruction = "Repeat the agreed address and period and ask the client to confirm.",
    actions = [
        action("ok", "Visit arranged", goes_to = end("done", result = "Visit scheduled")),
    ],
)
