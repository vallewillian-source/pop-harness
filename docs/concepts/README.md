# Concepts

Explanation pages: how POP Harness is designed and why it behaves the way it does. For the map of every
subject, start at the [overview](overview.md); for contracts, see [Reference](../reference/README.md).

- [Overview](overview.md) — what POP Harness is and where each subject lives.
- [Turn](turn.md) — the path of a turn, from an incoming message to the reply.
- [Input and output](input-and-output.md) — idempotency, the durable queue and resumption.
- [Memory and concurrency](memory-and-concurrency.md) — hot state, one actor per conversation and limits.
- [Conversation summary](conversation-summary.md) — the rolling summary of a conversation.
- [Agents and instructions](agents-and-instructions.md) — agent fields, structured instructions and the composer.
- [Knowledge base](knowledge-base.md) — hybrid search over the org's documents.
- [Products](products.md) — the product catalog, search and the quote cart.
- [Files](files.md) — receiving customer files, the agent file library and sending files back.
- [Jev](jev.md) — the fast-decision client, gates and question batching.
- [Flows and Cases](flows-and-cases.md) — the runtime behaviour of flows and cases.
- [Inbox](inbox.md) — human messaging inside the Harness.
- [Matrix](matrix.md) — the Matrix module's runtime rules.
- [Cluster](cluster.md) — static routing of orgs between instances.
- [Retention](retention.md) — deleting history older than each org's retention period.
- [Contacts](contacts.md) — channel contact lists, the org list, saved names, privacy and starting conversations.
- [Data egress](data-egress.md) — every destination the server can contact, what goes there and how to turn it off.
