# MemSt in a Deep-Research DSH Session

**Case:** `session-9c3f5665-00c6-49fe-913f-7b28cff5452b`
**Date:** 2026-12-23
**Plugin:** memst-dsh 0.2.0
**Model:** `zai-coding-cn/glm-5.4`
**Window:** 1,000,000 tokens

## Executive summary

MemSt operated reliably and with negligible tool latency in a 43-minute,
multi-agent research run. It archived every root-session assistant message and
tool result, offloaded 58 outputs across the root and ten subagent sessions,
and served 49 recovery calls without a tool error.

Offloading reduced estimated final context by 15.6K tokens in the root session
and 217.2K tokens across all eleven final session contexts. The estimated
timeline-weighted reduction was 927.8K tokens for the root session and 3.08M
tokens across all sessions, or 8.0% and 13.9% of counterfactual model volume.
These estimates use MemSt's character-based accounting, not a second run with
MemSt disabled.

Recovery behavior determined efficiency. Selective recovery preserved the
benefit; full or overlapping recovery removed it and, in some cases, made the
final context larger than retaining the preview alone. No session reached the
50% folding threshold, so this run provides no evidence about fold quality.
The agent used `memory_write` once and did not use `memory_search` or
`memory_read`, so long-term retrieval is also outside this run's evidence.

## Workload and outcome

The user requested a deep-research investigation of the "AI scissors
differential", using `main.tex` as reference material. The root session ran for
43 minutes 33 seconds, with 10 turns, 83 model calls, and 90 tool calls. It
spawned six research threads, two fact-checking threads, a chart designer, and
a graph curator.

The final delivery included:

- a 12-chapter, 35-section review;
- an offline Atlas with 64 nodes, 118 edges, six clusters, and four charts;
- 62 sources in the final delivery;
- 107 strong claims checked, of which 29 were verified and 78 remained
  uncertain.

The research quality state was `limited`, principally because the configured
`web_fetch` endpoint returned HTTP 404 and several official statistics sites
returned HTTP 403. The agent saved this environment limitation as MemSt note
`acbb68d5-ca3d-4346-93eb-d5a01aac1787`.

## Evidence

The analysis used the complete DSH event log and MemSt's session archives:

- DSH trace: `~/.dsh/sessions/--Users-yifanyang-Documents-Pubs-AIScissors--/session-9c3f5665-00c6-49fe-913f-7b28cff5452b/session.v4.jsonl.zstd`
- Root MemSt archive: `~/.memst/memory/yifanyang/context/session-9c3f5665-00c6-49fe-913f-7b28cff5452b/log.jsonl`
- Root archive state: `~/.memst/memory/yifanyang/context/session-9c3f5665-00c6-49fe-913f-7b28cff5452b/state.json`
- Root transcript: `~/.memst/memory/yifanyang/transcripts/session-9c3f5665-00c6-49fe-913f-7b28cff5452b.jsonl`
- Saved note: `~/.memst/memory/yifanyang/notes/acbb68d5-ca3d-4346-93eb-d5a01aac1787.md`
- The ten subagent traces and archives in the corresponding session directories.

The DSH trace contains 618 records. The root MemSt archive contains 186
messages and 115,461 archive-accounting tokens. Derived values are recorded in
[metrics.json](./metrics.json).

## Method

MemSt estimates tokens as `ceil(unicode_characters / 4)`, implemented in
`memst-mcp/src/context.rs:303`. This study applies the same rule consistently
to offloaded source files and recovery results.

For each offloaded output:

```text
net_final_reduction = original_tokens - preview_tokens - recovered_tokens
```

`preview_tokens` comes from the MemSt archive entry. `recovered_tokens`
includes all recovery results for that output, including repeated and
overlapping reads. Recovery-result truncation notices are included, making the
estimate slightly conservative.

For timeline-weighted savings, each offload's `original - preview` reduction
counts toward later model calls, and each recovery subtracts its returned
tokens from later calls:

```text
cumulative_reduction = sum(active_reduction_before_each_model_request)
counterfactual_volume = actual_model_volume + cumulative_reduction
reduction_share = cumulative_reduction / counterfactual_volume
```

This is a replay estimate. It does not measure how different context would
have changed model behavior, latency, or price. Recovery latency is measured
from DSH tool-call to tool-result timestamps. Offload latency is not isolated
because those timestamps also include the original tool's execution time.

## Root-session results

| Metric | Value |
|---|---:|
| Turns / model calls / tool calls | 10 / 83 / 90 |
| Model token volume | 10,717,364 |
| Uncached input tokens | 205,290 |
| Cache-read tokens | 10,441,792 |
| Output tokens | 70,282 |
| Peak request | 203,132 tokens |
| Peak share of one-million-token window | 20.3% |
| Outputs put aside | 10 |
| Recovery calls | 11 |
| Original offloaded tokens | 62,347 |
| Preview tokens retained | 7,430 |
| Tokens recovered | 39,310 |
| Net reduction in final context | **15,607** |
| Estimated cumulative reduction | **927,779** |
| Reduction versus counterfactual volume | **8.0%** |
| Folds | 0 |

The root archive held all 83 assistant messages and all 90 tool results exactly
once, including the final response. No duplicate host IDs were found. Seven
user-role events were intentionally excluded: DSH runtime, skill-catalog and
time snapshots, plus MemSt's own memory index.

The root transcript contains the initial user request and ten assistant
updates. The final memory note was written successfully in 14 ms and remains
`unverified`.

## Aggregate results

| Metric | Root + ten subagents |
|---|---:|
| Model calls | 227 |
| Actual model token volume | 19,036,126 |
| Outputs put aside | 58 |
| Original offloaded tokens | 375,895 |
| Preview tokens retained | 42,952 |
| Recovery calls | 49 |
| Tokens recovered | 115,766 |
| Net reduction across final session contexts | **217,177** |
| Estimated cumulative reduction | **3,083,759** |
| Reduction versus counterfactual volume | **13.9%** |
| Folds | 0 |

All 49 recovery calls completed without tool errors. Latency was:

| Min | Median | Mean | p95 | Max |
|---:|---:|---:|---:|---:|
| 8 ms | 23 ms | 21.9 ms | 33 ms | 35 ms |

The largest root request remained far below the 500,000-token folding reminder.
Subagent peak requests were also below 107,000 tokens. Zero folds is therefore
expected behavior, not a folding failure.

## Per-session detail

Names t1–t6 identify the research threads; fact-check A/B, chart, and graph
identify the other subagents.

| Session | Model calls | Offloads | Recoveries | Net final reduction | Cumulative reduction |
|---|---:|---:|---:|---:|---:|
| Root | 83 | 10 | 11 | 15,607 | 927,779 |
| Research t1 | 11 | 4 | 1 | 15,372 | 156,733 |
| Research t2 | 17 | 5 | 4 | 5,874 | 93,542 |
| Research t3 | 14 | 5 | 3 | 21,452 | 247,074 |
| Research t4 | 14 | 8 | 11 | 57,186 | 448,744 |
| Research t5 | 12 | 3 | 2 | 12,609 | 125,678 |
| Research t6 | 15 | 7 | 9 | 9,030 | 144,520 |
| Fact-check A | 18 | 10 | 2 | 15,393 | 226,014 |
| Fact-check B | 17 | 4 | 5 | 63,456 | 678,427 |
| Chart designer | 18 | 1 | 0 | 1,988 | 33,796 |
| Graph curator | 8 | 1 | 1 | **-790** | 1,452 |

Positive cumulative reduction can coexist with a negative final reduction:
early requests benefited from a smaller context before a later full recovery
removed that advantage.

## Recovery-efficiency findings

### Full recovery can erase the benefit

Root outputs `t000001`, `t000003`, `t000004`, and `t000008` were effectively
recovered in full. Their previews then added overhead without retaining a final
context reduction. The graph curator showed the same pattern at aggregate
level, finishing 790 estimated tokens above the preview-only context.

### Overlapping recovery was the largest root inefficiency

Root output `t000006` contained 40,008 characters. Its recovery calls returned
60,080 characters, approximately 1.5 times the original output. Its estimated
net effect was **-5,682 tokens** after accounting for the preview.

Two avoidable interactions contributed:

1. A query using line labels returned no matches because those labels were
   absent from the offloaded text.
2. A later call used offset 46,000 beyond the 40,008-character output and
   returned an empty successful result. The agent then issued more calls to
   recover the intended content.

The recovery API succeeded mechanically in both cases, but gave the model
little useful feedback for choosing the next action.

### Cached input limits the cost interpretation

Cache-read tokens account for 97.4% of root model token volume. The estimated
context reduction should therefore not be read as an equal reduction in dollar
cost. A cost evaluation needs provider-specific input and cache prices.

## Long-term memory findings

The session began with an empty memory index. Across all 227 model calls, the
agent made no `memory_search` or `memory_read` calls and wrote one note near
the end. That note records a useful environment constraint, is tagged
`deep-research`, `environment`, and `web-fetch`, and remains unverified. Its
subject is `the user`, although the content describes the DSH environment.

This run demonstrates successful note persistence, not retrieval accuracy,
subject classification quality, or the value of recalled memory in a later
session.

## Recommendations

1. **Make recovery boundaries explicit.** Return an informative out-of-range
   error with `total_chars` when an offset exceeds the output size.
2. **Guide selective recovery.** Add no-match guidance and warn when a request
   substantially overlaps earlier recovery ranges.
3. **Expose recovery economics in the Memory UI.** Show original, preview,
   recovered, and net tokens per output so full or repeated recovery is visible.
4. **Evaluate folding separately.** Use a session that exceeds 50% of the
   configured window and inspect summary fidelity and detail recovery.
5. **Evaluate long-term retrieval separately.** In a later session, ask
   questions requiring `memory_search` and `memory_read`, including a subject
   filter that distinguishes environment facts from user facts.
6. **Measure cost with provider prices.** Combine the token timeline with
   uncached-input, cache-read, and output prices before claiming financial
   savings.

## Conclusion

This case study supports MemSt's durability, low tool latency, and ability to
reduce large-session context through output offloading. Its central performance
lesson is that offloading is most valuable when recovery remains selective.
Improving recovery guidance and making net recovery cost visible would address
the main inefficiency observed in this run. Folding and long-term memory
retrieval require separate targeted case studies.
