# Memory in use, round 7 (LongMemEval-S questions put to an agent with memory tools): results

4 questions (2 of each of: knowledge-update, multi-session; seed 7). Agent: a plain MCP client with `deepseek-flash`, reading transcripts only. Judge: `deepseek-flash`, the harness's.

| | Judged correct | knowledge-update | multi-session | Prompt tokens per question |
|---|---|---|---|---|
| agent with memory tools | 75.0% (n=4) | 100.0% | 50.0% | 5,856 |
| raw-bm25 | 75.0% (n=4) | 100.0% | 50.0% | 4,840 |
| raw-dense | 75.0% (n=4) | 100.0% | 50.0% | 5,162 |
| dense-wide-reason | 75.0% (n=4) | 100.0% | 50.0% | 8,422 |
| rerank-reason | 75.0% (n=4) | 100.0% | 50.0% | 5,285 |

The agent against each pipeline on the same questions, in points (95% interval):

- against `raw-bm25`: +0.0 (+0.0 to +0.0)
- against `raw-dense`: +0.0 (+0.0 to +0.0)
- against `dense-wide-reason`: +0.0 (+0.0 to +0.0)
- against `rerank-reason`: +0.0 (+0.0 to +0.0)

Reading abstentions fairly, the agent is at 75.0%.

L1: **pass** (agent minus raw-dense: 0.0 points).

The agent, per question: 2.5 model calls, 2.5 tool calls, 5.1 s. 0 question(s) had an error; 0 got no answer.

Memory was searched in hops with the judge `jev`: 4.5 searches and 558.5 judgments a question, $0.0106 a question and $0.0424 in all (limit $0.08 a question), 5.1 s a question. 0 searches in 0 questions fell back to plain search.
