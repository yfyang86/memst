# Memory in use, round 7 (LongMemEval-S questions put to an agent with memory tools): results

60 questions (30 of each of: knowledge-update, multi-session; seed 7). Agent: a plain MCP client with `deepseek-flash`, reading transcripts only. Judge: `deepseek-flash`, the harness's.

| | Judged correct | abstention | knowledge-update | multi-session | Prompt tokens per question |
|---|---|---|---|---|---|
| agent with memory tools | 80.0% (n=60) | 0.0% | 96.3% | 81.5% | 7,322 |
| raw-bm25 | 63.3% (n=60) | 83.3% | 85.2% | 37.0% | 4,985 |
| raw-dense | 68.3% (n=60) | 100.0% | 85.2% | 44.4% | 4,413 |
| dense-wide-reason | 91.7% (n=60) | 100.0% | 96.3% | 85.2% | 8,640 |
| rerank-reason | 91.7% (n=60) | 100.0% | 88.9% | 92.6% | 4,952 |

The agent against each pipeline on the same questions, in points (95% interval):

- against `raw-bm25`: +16.7 (+1.7 to +31.7)
- against `raw-dense`: +11.7 (-1.7 to +26.7)
- against `dense-wide-reason`: -11.7 (-23.3 to -1.7)
- against `rerank-reason`: -11.7 (-23.3 to -1.7)

Reading abstentions fairly, the agent is at 90.0%.

L1: **pass** (agent minus raw-dense: 11.7 points).

The agent, per question: 2.88 model calls, 2.6 tool calls, 6.0 s. 0 question(s) had an error; 0 got no answer.

Memory was searched in hops with the judge `jev`: 4.83 searches and 482.8 judgments a question, $0.0099 a question and $0.5962 in all (limit $0.08 a question), 6.0 s a question. 0 searches in 0 questions fell back to plain search.

With the gate: of 290 searches, 11 stopped early and 53 ended marked as lacking.

Against the compared run on the same 60 questions: 80.0% here, 85.0% there; -5.0 points (-11.7 to +0.0). Reading abstentions fairly: 90.0% here, 95.0% there. By type (correct here, there, of): {'abstention': [0.0, 0.0, 6], 'knowledge-update': [26.0, 26.0, 27], 'multi-session': [22.0, 25.0, 27]}. Prompt tokens per question: 7,322 here, 7,204 there.
