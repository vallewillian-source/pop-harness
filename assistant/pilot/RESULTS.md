# Pilot results

Model: deepseek-v4.1-flash
Mode: real
Scenarios: 10

| Scenario | Screen | Outcome | Input tokens | Output tokens | Portrait tokens | Latency (ms) |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| instructions-current-tone | agents.instructions | completed | 1869 | 158 | 262 | 3985 |
| instructions-current-scope | agents.instructions | completed | 7103 | 626 | 294 | 39758 |
| instructions-change-tone | agents.instructions | failed | 22441 | 1496 | 295 | 46186 |
| instructions-change-scope | agents.instructions | failed | 14480 | 1394 | 297 | 28899 |
| instructions-refresh-preview | agents.instructions | completed | 8439 | 487 | 297 | 8171 |
| knowledge-list-groups | agents.knowledge | completed | 9233 | 330 | 216 | 16093 |
| knowledge-read-snippet | agents.knowledge | completed | 9817 | 274 | 214 | 15446 |
| knowledge-unlink-group | agents.knowledge | corrected | 32274 | 1756 | 218 | 37044 |
| inbox-draft-reply | inbox.conversation | failed | 23342 | 650 | 102 | 13017 |
| inbox-send-reply | inbox.conversation | failed | 25045 | 1096 | 102 | 15769 |

Completed: 5/10
Portrait median: 218 tokens
