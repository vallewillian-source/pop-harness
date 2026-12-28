flow(
    id = "send_document",
    name = "Send document",
    description = "Collects the data and sends the filled proposal.",
    start = "collect",
    trigger = trigger(
        when = "The customer asks for the proposal.",
        not_when = "The customer only wants to know the price.",
        examples = ["send me the proposal"],
    ),
)

step(
    id = "collect",
    name = "Collect the data",
    instruction = "Ask for the name and choose the plan. One question at a time.",
    fields = [
        field("name", "Name", kind = "text", required = True),
        field("plan", "Plan", kind = "option", options = ["annual", "monthly"], required = True),
    ],
    actions = [
        action("next", "Next", requires = ["name", "plan"], goes_to = "send_proposal"),
    ],
)

step(
    id = "confirm",
    name = "Confirm",
    instruction = "Confirm that the proposal was sent.",
    actions = [
        action("done", "Done", goes_to = end("sent", result = "Proposal sent")),
    ],
)

send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "file_proposal",
    message = "Here is your proposal.",
    values = [
        document_value("name", source = "collect.name"),
        document_value("plan", source = "collect.plan", equals = "annual"),
        document_value("validity", fixed = "30 days"),
        document_value("accepted", fixed = True),
        document_value("notes", blank = True),
    ],
    goes_to = "confirm",
)
