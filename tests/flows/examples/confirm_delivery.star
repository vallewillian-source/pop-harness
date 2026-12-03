# Example 3: effects, a message to the client, a notification to the team and
# forwarding to another department. The first end closes the service;
# the second only finishes the flow and leaves the conversation with the target department.
flow(
    id = "confirm_delivery",
    name = "Confirm delivery",
    description = "Confirms the delivery of an order and closes the service.",
    start = "identification",
    trigger = trigger(
        when = "The client asks where the order is or wants to confirm the delivery.",
        not_when = "The client wants to exchange, return or buy another product.",
        examples = ["has my order arrived?", "when does the delivery of order 1234 arrive?"],
    ),
)

step(
    id = "identification",
    name = "Identify the order",
    instruction = "Ask for the order number and confirm that this is the right service.",
    fields = [
        field("order", "Order number", kind = "texto", required = True),
    ],
    actions = [
        action("found", "Order found", requires = ["order"], goes_to = "confirmation"),
    ],
)

step(
    id = "confirmation",
    name = "Confirm the delivery",
    instruction = "Ask whether the delivery was received. Do not promise a new deadline.",
    fields = [
        field("received", "Delivery received", kind = "opcao", options = ["yes", "no"], required = True),
    ],
    on_enter = [
        message_to_customer("I will confirm the delivery of order {identification.order} with you."),
    ],
    actions = [
        action(
            "confirmed",
            "Delivery confirmed",
            requires = ["received"],
            goes_to = end("done", result = "Delivery confirmed", ends_service = True),
            effects = [
                notify_whatsapp(
                    to = "5521999990000",
                    message = "Order {identification.order} delivered (case {case.id}).",
                ),
            ],
        ),
        action("not_received", "Client did not receive", requires = ["received"], goes_to = "misdelivery"),
    ],
)

step(
    id = "misdelivery",
    name = "Record the misdelivery",
    instruction = "Write down what the client said and say that logistics will investigate.",
    actions = [
        action(
            "recorded",
            "Misdelivery recorded",
            goes_to = end("misdelivery_recorded", result = "Misdelivery recorded"),
            effects = [forward("Logistics")],
        ),
    ],
)
