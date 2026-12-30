# Memory in use, round 7 (LongMemEval-S questions put to an agent with memory tools): results

60 questions (30 of each of: knowledge-update, multi-session; seed 7). Agent: a plain MCP client with `deepseek-flash`, reading transcripts only. Judge: `deepseek-flash`, the harness's.

| | Judged correct | abstention | knowledge-update | multi-session | Prompt tokens per question |
|---|---|---|---|---|---|
| agent with memory tools | 85.0% (n=60) | 0.0% | 96.3% | 92.6% | 7,204 |
| raw-bm25 | 63.3% (n=60) | 83.3% | 85.2% | 37.0% | 4,985 |
| raw-dense | 68.3% (n=60) | 100.0% | 85.2% | 44.4% | 4,413 |
| dense-wide-reason | 91.7% (n=60) | 100.0% | 96.3% | 85.2% | 8,640 |
| rerank-reason | 91.7% (n=60) | 100.0% | 88.9% | 92.6% | 4,952 |

The agent against each pipeline on the same questions, in points (95% interval):

- against `raw-bm25`: +21.7 (+6.7 to +36.7)
- against `raw-dense`: +16.7 (+1.7 to +31.7)
- against `dense-wide-reason`: -6.7 (-16.7 to +3.3)
- against `rerank-reason`: -6.7 (-16.7 to +3.3)

Reading abstentions fairly, the agent is at 95.0%.

L1: **pass** (agent minus raw-dense: 16.7 points).

The agent, per question: 3.0 model calls, 2.43 tool calls, 4.7 s. 0 question(s) had an error; 0 got no answer.

Memory was searched in hops with the judge `jev`: 4.72 searches and 514.2 judgments a question, $0.0099 a question and $0.5921 in all (limit $0.08 a question), 4.7 s a question. 0 searches in 0 questions fell back to plain search.

Against the compared run on the same 60 questions: 85.0% here, 71.7% there; +13.3 points (+5.0 to +23.3). Reading abstentions fairly: 95.0% here, 81.7% there. By type (correct here, there, of): {'abstention': [0.0, 0.0, 6], 'knowledge-update': [26.0, 25.0, 27], 'multi-session': [25.0, 18.0, 27]}. Prompt tokens per question: 7,204 here, 12,411 there.
