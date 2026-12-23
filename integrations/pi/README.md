# MemSt memory for Pi

Gives the [Pi coding agent](https://pi.dev) a memory that outlives the
session. Pi has no memory of its own between sessions and no built-in MCP;
this is a native Pi extension that talks to the `memst` program directly.

What a session gets:

- **An index in the system prompt.** A short list of the notes in memory, by
  first line, with whether you approved each one. It is fetched once per
  session, so the prompt stays the same from turn to turn.
- **Tools for the model**: `memory_search`, `memory_read`, `memory_get`,
  `memory_as_of`, `memory_history`, `memory_write`, `memory_update`, `memory_forget`.
- **A record of the session.** What you and the assistant say is appended to
  a transcript that later sessions can search. Tool output is not recorded.
- **`/memory` for you**: review and approve notes, pin, forget, see the
  history and go back, without leaving Pi.

The notes are Markdown files with a full history, kept in a MemSt store on
your machine. Nothing is sent anywhere by this extension. How memory is laid
out, and what protects it, is in [docs/mcp.md](../../docs/mcp.md).

## Install

You need `memst` on your `PATH` (build it from this repository with
`cargo build --release -p memst-cli`; the program is `target/release/memst`).

```bash
pi install /path/to/memst/integrations/pi
```

Or try it for one session without installing:

```bash
pi -e /path/to/memst/integrations/pi/extensions/memst.ts
```

## Settings

Environment variables, all optional:

| Variable | Meaning | Default |
|---|---|---|
| `MEMST_BIN` | The memst program | `memst` |
| `MEMST_STORE` | The store directory | `~/.memst` |
| `MEMST_OWNER` | Whose memory this is | your user name |
| `MEMST_READ_ONLY` | `1`: read memory, never change it, record nothing | off |
| `MEMST_SCREENING` | What happens to a note that reads like an instruction: `quarantine`, `reject` or `off` | `quarantine` |
| `MEMST_RECORD` | `0`: keep no transcript | on |
| `MEMST_FOLD` | `0`: do not fold the session (see below) | on |
| `MEMST_OFFLOAD_TOKENS` | Tool output over this many tokens is put aside and a preview sent; `0` for never | `2500` |
| `MEMST_FOLD_AT`, `MEMST_FOLD_URGENT_AT` | Shares of the context window at which the model is reminded to fold: at the start of a turn, and before every request | `0.5`, `0.8` |
| `MEMST_FOLD_POLICY` | When to remind: `share` (the two shares above), `cost` (when carrying the finished work has cost more than folding it would), `never` | `share` |
| `MEMST_FOLD_RATES`, `MEMST_FOLD_CAUTION` | For `cost`: the prices of input, cached input and output as `a,b,c` (Pi's own for the model if it has them, else 10,1,50), and how many times its estimated price a fold must have saved | none, `1` |

Use a different `MEMST_OWNER` or `MEMST_STORE` per project if you do not want
one project's notes in another's sessions.

## Using it

Nothing to do: tell Pi things, and ask about them later. To look at what it
has written:

```text
/memory                 the index, as the model sees it
/memory notes           every note, with its id and whether you approved it
/memory review          notes set aside because they read like instructions
/memory approve <id>    mark a note as checked by you
/memory pin <id>        put an approved note at the top of the index
/memory forget <id>     delete a note and every earlier version of it
/memory forget --said <word>    remove transcript entries containing this word
/memory history         what changed, when, and who changed it
/memory restore <rev>   put the notes back as they were at a revision
/memory dream           review memory against what was said; shows a proposal
/memory dream --apply   apply it (one revision, undone with restore)
```

`/memory dream` needs a model for `memst` itself: set `MEMST_LLM_API_URL`,
`MEMST_LLM_MODEL` and `MEMST_LLM_API_KEY`. See "The offline pass" in
[docs/mcp.md](../../docs/mcp.md).

Everything Pi writes starts as **unverified**, and the model is told so.
Approve the notes you have checked; pin the few that every session should
see first.

## What to know

- **Notes written by the model are claims, not facts.** Screening sets aside
  text that reads like an instruction, but a false statement written as a
  fact is stored. The index and every search result mark unverified notes.
- **Pi's file tools are kept out of the memory files**, so that notes are
  read and changed only through tools that record who did what. A shell
  command is another matter: `bash` is blocked only when the command names
  the memory directory outright, and a determined or confused model can
  reach the files another way. If it does, the next session takes any
  changed file in as unverified and screens it; it cannot grant itself
  approval. Reading another owner's notes that way is not prevented: use
  separate stores, with file permissions, for people who must not read each
  other's memory.
- **If `memst` is not installed**, Pi works as usual without memory and says
  so once.
- The transcript holds what was typed and answered, in plain text, in the
  store. Set `MEMST_RECORD=0` to keep none, or delete a session's file from
  `<store>/memory/<owner>/transcripts/`.

## A session that fits its window

A long session outgrows the model's context window, and Pi's own remedy is
to summarise the early part and drop it. With this extension the session is
kept inside the window without dropping anything:

- Every message is archived in the store as it is sent.
- The model has a tool, `context_fold`. With it the model finds finished
  stretches of the conversation and replaces each with a summary of its
  own; from then on Pi sends the summary in place of those messages.
- A tool output over `MEMST_OFFLOAD_TOKENS` is put aside, and the model is
  sent its first and last lines with the id to read the rest.
- Nothing is lost: `context_fold` with `recover` returns the original
  messages behind a summary, or an output that was put aside.
- When the conversation passes half the window the model is reminded, at
  the start of a turn, that it can fold; past four fifths, before every
  request. The reminder is attached to the request and not stored.

`/memory context` shows what this session has archived, folded and put
aside, and the footer shows the same in one line. Pi's session file is not
changed: it keeps every message, and Pi's own compaction still runs if the
window fills anyway.

What the user asks to have forgotten is removed from the archive, the
summaries and the outputs put aside, as from the transcripts. Folding is
off when memory is read-only and when `MEMST_RECORD=0`, since the archive
is a record of what was said; `MEMST_FOLD=0` turns it off by itself, and
then the extension records the transcript as before.

The technique is Penro Loop's (Xiangjin Xie, arXiv:2612.27532,
<https://github.com/muzhi-xie/penro-loop>), implemented on MemSt's storage;
see `docs/mcp.md`, "Keeping a long session inside its window". Its
controller, which works out from cache prices when folding pays, is not
here: the reminder is by share of the window only.

### Whether folding pays

Measured once, with Pi and `deepseek-flash`
([report](../../benchmarks/results/folding/REPORT.md)): a folded session
lost no answers, and every detail asked for from folded work was read back
correctly. It did not cost less. Where cached input is very cheap, as with
that model, carrying a session of fifty thousand tokens costs less than
the folds do, so by default the model is reminded to fold only by share of
the window. `MEMST_FOLD_POLICY=cost` reminds by cost; told that cached
input is a tenth of input, it came out slightly ahead of not folding in
one round of three runs. To read a detail back, `recover` with `queries`
returns the matching lines only; reading back a whole fold costs as much
as it saved.

## Tests

```bash
cd integrations/pi && npm install && MEMST_BIN=../../target/debug/memst npm test
```

drives the extension with a stand-in for Pi against the real `memst`
program: no model is needed. With Pi installed and a model configured,

```bash
MEMST_BIN=target/debug/memst integrations/pi/test/live-recall.sh --model <provider/model>
```

runs two real sessions and checks that the second recalls what the first was
told. This was run with Pi 0.73.1 and passes; it needs a model and so is not
part of CI.

```bash
MEMST_BIN=target/debug/memst integrations/pi/test/live-fold.sh --model <provider/model>
```

runs one real session of four prompts: work that prints a 900-line log, a
request to fold it, and a question about a line of the log that the summary
left out. Run with Pi 0.73.1 and DeepSeek's `deepseek-flash`, it passes: the
log's output was put aside, the model folded ten messages into one summary,
and it answered the last question by recovering the fold. That is one run
of one session in which the model was told to fold; whether a model folds
well unprompted is sprint 29's question.
