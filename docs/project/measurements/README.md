# Measurements

Measured reports: numbers with the environment and commit that produced them, kept so later changes can
be compared against them.

- [Matrix memory](matrix-memory.md) — how much memory the Matrix module costs `poph serve` and how many
  messages it mirrors per second.
- [Matrix resilience](matrix-resilience.md) — what was measured and proven about the Matrix module not
  delaying the customer's service and the queue recovering.
- [Server footprint](server-footprint.md) — idle memory with and without the search model, binary
  sizes and time to `/healthz`, measured by `scripts/measure-server.sh`.

Related measurements elsewhere in the repository: the [benchmark report](../../../bench/report/REPORT.md)
and §8 of [Memory and concurrency](../../concepts/memory-and-concurrency.md#8-measured-numbers-x86_64-12-cores-debug-build).
