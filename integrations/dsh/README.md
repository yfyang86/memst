# MemSt for DeepSeek Harness (dsh)

A dsh plugin that gives the agent two things:

- **A memory that outlives the session.** Notes about you and your work,
  with history, and a searchable record of what was said in earlier
  sessions. The model reads and writes it with the `memory_` tools; the
  index of what is stored is shown to it at the start of each session.
- **A session that fits its context window without losing what was said.**
  Every message is archived, the model folds finished stretches of the
  conversation into summaries of its own, and a large tool output is put
  aside with a preview. Whatever was folded or put aside can be read back.

It is the same memory and the same archive as the [Pi extension](../pi)
uses, so a store can be shared between the two. The plugin adds tools, a
section of the system prompt, a `/memory` command and, in dsh's web client,
a **Memory** view beside Chat and Trajectory.

The folding technique is Penro Loop's (Xiangjin Xie, arXiv:2612.27532,
<https://github.com/muzhi-xie/penro-loop>, Apache-2.0), implemented on
MemSt's storage; see [docs/mcp.md](../../docs/mcp.md), "Keeping a long
session inside its window". Penro Loop's controller, which works out from
cache prices when folding pays, is not here: the model is reminded by share
of the window only.

## Install

Build or install `memst` first, so that `memst --version` runs. Then, from
a checkout of this repository:

```bash
dsh plugin --profile web add /path/to/memst/integrations/dsh
```

Use the profile you start dsh with (`web`, `tui`, `headless`). The plugin
needs dsh 0.3.0-rc.4 or later and has no dependencies of its own.

## Settings

In the profile's `cordis.patch.yml`, or as environment variables; the file
wins. All are optional.

```yaml
- id: memst
  config:
    store: ~/.memst
    owner: me
```

| Config | Variable | Meaning | Default |
|---|---|---|---|
| `bin` | `MEMST_BIN` | The memst program | `memst` |
| `store` | `MEMST_STORE` | The store directory | `~/.memst` |
| `owner` | `MEMST_OWNER` | Whose memory this is | your user name |
| `readOnly` | `MEMST_READ_ONLY` | Read memory, never change it, record nothing | off |
| `screening` | `MEMST_SCREENING` | What happens to a note that reads like an instruction: `quarantine`, `reject` or `off` | `quarantine` |
| `embedder` | `MEMST_EMBEDDER` | Search by meaning: `none`, `local`, `http` or `auto` | `none` |
| `record` | `MEMST_RECORD` | Keep a transcript of what is said | on |
| `fold` | `MEMST_FOLD` | Fold the session (below) | on |
| `offloadTokens` | `MEMST_OFFLOAD_TOKENS` | Tool output over this many tokens is put aside; `0` for never | `2500` |
| `foldAt`, `foldUrgentAt` | `MEMST_FOLD_AT`, `MEMST_FOLD_URGENT_AT` | Shares of the window at which the model is reminded to fold | `0.5`, `0.8` |
| `foldPolicy` | `MEMST_FOLD_POLICY` | When to remind: `share`, `cost` (when carrying the finished work has cost more than folding it would), `never` | `share` |
| `foldRates`, `foldCaution` | `MEMST_FOLD_RATES`, `MEMST_FOLD_CAUTION` | For `cost`: the prices of input, cached input and output (`a,b,c`; default 10,1,50), and how many times its estimated price a fold must have saved | none, `1` |
| `window` | `MEMST_WINDOW` | The window to measure those shares against, in tokens, when it should not be the model's own | the model's |

`window` matters with a model whose window is very large: half of a
million tokens is a long and costly conversation before the first
reminder. Set it to the size you want the session kept within.

In the web client's **Memory** view, recording, folding, the folding policy,
both reminder thresholds, the output threshold and the window override can
also be tuned for one live session. Changes apply from the next agent step
and are stored as `memst/settings` events in that session's log, so they
survive a reload. **Use profile defaults** removes the session's overrides.
The view refreshes its token, archive and memory counts every five seconds;
**Sync archive now** writes the current conversation immediately. An **Offload
efficiency** table shows each output's original, preview and recovered tokens,
recovery calls and net saving. Negative net values identify repeated recovery
that cost more context than it saved; a dash marks recovery history that
predates tracking. A session that is not currently live opens as a read-only
**Stored session** with the same archive and profile defaults; resume it to
sync or change settings. The HTTP API accepts loopback requests only, with an
additional same-origin marker for writes. Memory requests time out after 15
seconds and show a retryable error rather than leaving the view loading
indefinitely.

The **Agent fleet** view shows the root session and every known subagent as a
network. Summary cards and per-agent views expose model volume, peak requests,
archive size, offload originals/previews/recoveries, net savings, negative
outputs, folds, collapsed previews, shared-memory reads/writes and trace
errors. It reads session history through DSH's `sessionQuery`, so stored
subagents appear alongside live ones.

## What it does in a session

- **System prompt.** A section explains the memory and, with folding on,
  `context_fold`. Its text does not change during a session.
- **The index.** At the first step of a session the index of stored notes
  enters the conversation once, marked as records and not instructions.
- **Tools.** `memory_search`, `memory_read`, `memory_get`, `memory_as_of`,
  `memory_history`, and unless read-only `memory_write`, `memory_update`,
  `memory_forget`; with folding on, `context_fold`.
- **Archiving.** Before each step and at the end of each turn the
  conversation is archived in the store. What you and the assistant said
  goes to the session's transcript, where later sessions can search it.
- **Folding.** `context_fold` with `find` lists finished stretches with
  their ids; with `replace` it puts a summary in place of a range. dsh
  derives each request from its session log, so the summary is written to
  that log as a replacement of the messages it stands for, at the next
  step. dsh's log is append-only and keeps the originals; so does MemSt's
  archive, and `context_fold` with `recover` reads them back. Messages dsh
  manages itself (its instructions and runtime context) and the memory
  index stay where they are, and a short first prompt ahead of them is left
  as it is, so that the start of each request does not change.
- **Tool output.** Output over `offloadTokens` is put aside and the model is
  sent its first and last lines with the id to read the rest. Output dsh
  has already spilled is left to dsh. Recovery is guided toward targeted
  queries: an offset past the end is refused with the output's size, and a
  repeated non-query range carries an overlap warning. Once the recovered
  ranges cover the whole output, dsh replaces the preview with a short marker
  and MemSt removes its token cost, so a full recovery does not charge both
  preview and original.
- **Reminders.** Past `foldAt` of the window the model is reminded, at the
  start of a turn, that it can fold; past `foldUrgentAt`, at each step.
  Unlike in Pi, a reminder stays in dsh's log until a fold takes it in.
- **`/memory`.** For you, not the model: `index`, `context` (what this
  session has archived, folded and put aside), `notes`, `review`,
  `approve <id>`, `pin <id>`, `forget <id>`, `history`,
  `restore <revision>`, `dream`.
- **The memory files** are kept out of reach of the file tools and of shell
  commands that name the store's memory directory. A shell command that
  reaches them some other way is not stopped.

## What to know

- **Forgetting.** What you ask to have forgotten is removed from notes,
  transcripts, the archive, summaries and output put aside, in MemSt's
  store. It is **not** removed from dsh's own session log, which this
  plugin cannot rewrite; delete the session in dsh for that.
- **dsh sends its session log to DeepSeek by default.** The
  `session-log-deepseek` plugin, on in dsh's shipped profiles, adds the
  session's events to requests to the official DeepSeek API. That includes
  what this plugin writes to the session (the index of your notes,
  summaries, reminders). It is dsh's behaviour and not this plugin's; to
  turn it off, add to the profile's `cordis.patch.yml`:

  ```yaml
  - id: session-log-deepseek
    config:
      enabled: false
  ```

- **dsh's own compaction still runs** if the window fills anyway. Its
  summary is archived like any other message.
- **Exit.** Remove the plugin with `dsh plugin --profile <profile> remove
  memst-dsh`. Summaries already written to a session's log stay valid; new
  turns go through untouched. The store keeps everything.
- Folding is off when memory is read-only and when no transcript is kept,
  since the archive is a record of what was said.

### Whether folding pays

Measured once, with the Pi plugin (not this one) and `deepseek-flash`
([report](../../benchmarks/results/folding/REPORT.md)): a folded session
lost no answers, and every detail asked for from folded work was read back
correctly. It did not cost less. Where cached input is very cheap, as with
that model, carrying a session of fifty thousand tokens costs less than
the folds do, so by default the model is reminded to fold only by share of
the window. `foldPolicy: cost` reminds by cost; told that cached
input is a tenth of input, it came out slightly ahead of not folding in
one round of three runs. To read a detail back, `recover` with `queries`
returns the matching lines only; reading back a whole fold costs as much
as it saved.

## Tests

```bash
cd integrations/dsh && MEMST_BIN=../../target/debug/memst npm test
```

drives the plugin with a stand-in for dsh against the real `memst`
program: no dsh and no model are needed. With dsh installed and a model
configured,

```bash
MEMST_BIN=target/debug/memst integrations/dsh/test/live-fold.sh
```

runs one real session of four tasks: a program that prints a 900-line log,
a request to fold the finished work, and a question about a line of the log
that the summary left out. With dsh 0.3.0-rc.4 (on Node 22, which is older
than dsh asks for) and `deepseek-flash` it passed three runs of three: each
time the output was put aside, the model folded the work into dsh's session
log, and it answered the last question by recovering the fold. In two of
the three the model also read the middle of the put-aside output with
`recover` in the first task. These are runs in which the model was told to
fold; whether a model folds well unprompted has not been measured. The
script needs a model and is not part of CI.
