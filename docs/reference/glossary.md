# Glossary: the domain terms of POP Harness

This file defines the words the code, the Console and the documentation use for the product's domain. It is
the reference for prose and for names: one concept, one English word, the same word wherever it appears. The
language policy itself is stated in [`AGENTS.md`](../../AGENTS.md).

## Terms

| Term | Definition |
|---|---|
| **Case** | The record of one conversation. It accumulates the messages, turns, flow executions and events of that conversation and closes with it; a closed Case never changes, and the next customer message opens another conversation with another Case. |
| **Flow** | A service script the org writes in Starlark, with steps, fields, actions and decisions. The script describes the service; its state lives in the database, in immutable revisions. An agent starts a flow only after it is granted that flow. |
| **Flow revision** | One published, immutable version of a flow. Publishing creates revision `n+1`, and each execution stays pinned to the revision it started with. |
| **Flow execution** | One run of a flow revision inside a Case, from the first step to an end. |
| **Turn** | One cycle of the agent, from an incoming customer message to the reply. See [`turn.md`](../concepts/turn.md). |
| **Org** | A tenant. Its agents, knowledge base, products, files, integrations and tokens belong to it, and no data or setting crosses from one org to another. |
| **Handoff** | Passing a conversation from the agent to a person, who answers in Element (Matrix) and whose replies reach the customer on the original channel. |
| **Knowledge base** | The documents and excerpts an agent searches before answering, indexed locally and retrieved by hybrid search. |
| **Channel contact** | One person as seen by one channel: the entry that channel's observations built, with the name each source gave it. See [`contacts.md`](../concepts/contacts.md). |
| **Org contact** | One person across the organization's company channels. It exists only after that person sent an individual message to a company channel, and it lists every channel it was seen on as an origin. |
| **Saved name** | The name the user gave a person in their own address book (`address_book_name`). It is not a cache: no search recreates it, so it travels in backups and is erased only by the deliberate actions listed in [`contacts.md`](../concepts/contacts.md). |
| **Personal line** | A channel owned by one member (`owner_actor_id`). Its contacts and contact events are visible only to that owner — not to managers or administrators. |

## Names in the code and on the outside

Each term is also the name the repository publishes, spelled the same way: the tables are `cases`,
`flow_revisions` and `flow_executions`, and the CLI spells the commands `poph case` and `poph flow`. When a
text points at a name, write it in code formatting and keep its exact spelling. There is no second column and
no translated variant: a Case is a Case in prose, in the table and in the command, and *ticket* and *file* are
not names for it.

## The one-way break

The repository renamed its identifiers and its published names to English in one direction. There is no alias,
no dual field and no compatibility shim: a database created before the rename is not migrated and a flow
script (`.star`) written before it is not migrated. Both are rebuilt against the current names — a new database
from `poph migrate`, and flow scripts against the language in [`flow-language.md`](flow-language.md). The
release note is in [`CHANGELOG.md`](../../CHANGELOG.md).
