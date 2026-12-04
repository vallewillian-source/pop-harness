# Example 3 — effects: a message to the customer, a notification to the team and
# forwarding to another department. The first end closes the service;
# the second only concludes the flow and leaves the conversation with the destination department.
flow(
    id = "confirm_delivery",
    name = "Confirm the delivery",
    description = "Confirms the delivery of an order and closes the service.",
    start = "identification",
    trigger = trigger(
        when = "The customer asks where the order is or wants to confirm the delivery.",
        not_when = "The customer wants to exchange, return or buy another product.",
        examples = ["did my order arrive?", "when does the delivery of order 1234 arrive?"],
    ),
)

step(
    id = "identification",
    name = "Identify the order",
    instruction = "Ask for the order number and confirm that this is the service.",
    fields = [
        field("order", "Order number", kind = "text", required = True),
    ],
    actions = [
        action("located", "Order located", requires = ["order"], goes_to = "confirmation"),
    ],
)

step(
    id = "confirmation",
    name = "Confirm the delivery",
    instruction = "Ask whether the delivery was received. Do not promise a new deadline.",
    fields = [
        field("received", "Delivery received", kind = "option", options = ["yes", "no"], required = True),
    ],
    on_enter = [
        message_to_customer("I will confirm the delivery of order {identification.order} with you."),
    ],
    actions = [
        action(
            "confirmed",
            "Delivery confirmed",
            requires = ["received"],
            goes_to = end("finished", result = "Delivery confirmed", ends_service = True),
            effects = [
                notify_whatsapp(
                    to = "5521999990000",
                    message = "Order {identification.order} delivered (case {case.id}).",
                ),
            ],
        ),
        action("not_received", "Customer did not receive it", requires = ["received"], goes_to = "loss"),
    ],
)

step(
    id = "loss",
    name = "Record the loss",
    instruction = "Write down what the customer said and say that logistics will investigate.",
    actions = [
        action(
            "recorded",
            "Loss recorded",
            goes_to = end("loss_recorded", result = "Loss recorded"),
            effects = [forward("Logistics")],
        ),
    ],
)
