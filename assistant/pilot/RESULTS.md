# Pilot results

Model: deepseek-v4.1-flash
Mode: real
Scenarios: 10

| Scenario | Screen | Outcome | Input tokens | Output tokens | Portrait tokens | Latency (ms) |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| instructions-current-tone | agents.instructions | completed | 1868 | 171 | 262 | 3338 |
| instructions-current-scope | agents.instructions | corrected | 9536 | 1734 | 294 | 51305 |
| instructions-change-tone | agents.instructions | failed | 24231 | 1340 | 295 | 79507 |
| instructions-change-scope | agents.instructions | failed | 28272 | 1738 | 297 | 86389 |
| instructions-refresh-preview | agents.instructions | failed | 19564 | 831 | 297 | 31800 |
| knowledge-list-groups | agents.knowledge | completed | 5521 | 106 | 216 | 2611 |
| knowledge-read-snippet | agents.knowledge | completed | 5814 | 119 | 214 | 2855 |
| knowledge-unlink-group | agents.knowledge | failed | 37500 | 1245 | 218 | 66585 |
| inbox-draft-reply | inbox.conversation | failed | 27599 | 1228 | 102 | 36627 |
| inbox-send-reply | inbox.conversation | failed | 21198 | 1344 | 102 | 24823 |

Completed: 3/10
Portrait median: 218 tokens
