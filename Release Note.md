# MemSt Release Notes

## v1.4.0 - A search that goes on from what it finds

*Release Date: 2026-12-30*

MemSt can now search in several hops: by word first, then a judge says
which of the passages found are needed for the question, and their rare
words and names are searched in turn. It finds what shares no word with
the question when another passage leads to it. The method is
[SAG2](https://github.com/Zleap-AI/SAG-Benchmark) (arXiv:2610.22588, MIT;
see `NOTICE`), written anew in Rust as the crate `memst-sag`, and checked
against the original step by step.

It is off unless you turn it on, because the judge is a model that is
sent the passages it is asked about.

### The search

- **`memst-sag`**: an index built with no model (a second for ten
  thousand passages), the loop of at most two hops, and judges. On the
  three benchmarks of the paper the first pools, the terms of every hop
  and the final ten are the same as the original's for all 3,000
  questions when both are given the same judge.
- **The published figures hold.** With the hosted decision model the
  paper used (Jev 1.13 through OpenRouter): recall@10 86.27 on MuSiQue
  (paper 86.62) and 97.67 on 2WikiMultiHopQA (97.42), 1,000 questions
  each. The requests are byte for byte the original's; the model itself
  varies between calls by about as much as the gap.
- **Any chat model can be the judge.** Asked for a number per passage,
  `deepseek-flash` reached 86.33 where Jev reached 87.17 on the same 100
  questions, at many times the tokens and the wait.
- **Every answer of a judge can be journaled** and a run replayed from
  the journal with no key and no cost. A spending limit stops new
  requests.

### In memory, and for documents

- **`memst mcp --search hops --judge jev|chat-number|chat-order`** ranks
  notes, pages and transcript entries this way. Nothing of the search is
  kept: entries are indexed in memory at each search, so what was
  forgotten cannot be found or shown to the judge, and `memory_as_of`
  searches the past the same way. If the judge fails or the budget is
  used up, the search is made plainly and the audit log says so.
- **On sixty LongMemEval-S questions** an agent with these tools was
  right on 85.0%, against 71.7% by keyword and 83.3% with embeddings, at
  about a cent a question and with no vectors to make. With the judge and
  no hops (`--search-hops 0`) it was right on 83.3% at a quarter of a
  cent: on conversations the gain is the judge choosing among what the
  words found.
- **`memst corpus index <folder> --out <file>`** and
  **`memst corpus search <file> "<question>"`** do the same for a folder
  of documents. Without `--judge` the order is by keyword and nothing
  leaves the machine. Indexing again takes up what changed.

### What the search knows about its result

- **`--search-gate` / `--gate`**: after each round the judge is asked
  whether what was found is enough. If so, no further hop is made; if the
  search ends without, the result is marked and the memory tools say so
  in their reply. On questions it had not seen this kept recall within
  half a point with 89% (MuSiQue) and 67% (2Wiki) of the judgments, and a
  marked result was incomplete 1.8 and 4.6 times as often as any. The
  mark is still wrong two times in three where little is missed.
- **On conversations the gate did not help** (80.0% against 85.0%, no
  saving), so it is an option and off.
- **Why passages are missed** can be measured with an answer key
  (`memst_sag::assess`). On MuSiQue 60% and on 2Wiki 97% of the misses
  are broken bridges: a needed passage was found, and the terms taken
  from it did not reach the next.
- **`--search-follow` / `--follow`**: the judge chooses which terms a hop
  searches. On unseen questions: recall@10 +1.46 points on MuSiQue
  (95% interval −0.38 to +3.42) and +1.12 on 2Wiki (+0.25 to +2.12), with
  a third and a half fewer broken bridges, for a third more money.

### What it does not do

- The judge's scores order passages very well and are not probabilities:
  the same number means something else in another round and on another
  corpus. Thresholds fitted with one judge do not carry to another.
- No local judge: a reranker and the open-weight decision models need a
  machine to host them and were not tried.
- Misses that share no word with anything found (a sixth of the broken
  bridges) are out of reach of any choice of terms.
- The sizes of the search (pool, seeds, terms, hops) are the published
  ones; they were not tuned.
- The measurements are on English encyclopedia questions and on sixty
  conversation questions, with one hosted judge.

### Upgrading

Nothing changes unless `--search hops` is given. New options of
`memst mcp`: `--search`, `--judge`, `--judge-url`, `--judge-model`,
`--search-hops`, `--search-gate`, `--search-follow`; environment:
`MEMST_SEARCH`, `MEMST_JUDGE`, `MEMST_JUDGE_KEY`, `MEMST_JUDGE_BUDGET`.
New command: `memst corpus`. `docs/mcp.md`, "Search in several hops".

## v1.3.0 - A long session that fits its context window

*Release Date: 2026-12-23*

An agent's session can now be kept inside its context window without
losing what was in it. The technique is that of
[Penro Loop](https://github.com/muzhi-xie/penro-loop) (Xiangjin Xie,
arXiv:2612.27532, Apache-2.0; see `NOTICE`), built on MemSt's own storage
so that the transcript stays the one record and forgetting reaches all of
it.

### Folding a session

- **Every message of a session is archived**, under
  `memory/<owner>/context/<session>/`. What the user and the assistant
  said is stored once, in the transcript.
- **The model replaces finished work with a summary of its own**
  (a fold). The summary is shown in place of the messages it stands for,
  marked as a record and not an instruction. A tool call stays with its
  result, work in progress cannot be folded, the user's latest message
  stays, and a summary that reads like an instruction is refused. Folds
  can be folded again.
- **Nothing is lost by folding.** `recover` returns the originals behind a
  fold, a message or a range. Given words, it returns only the lines that
  contain them, which is the cheap way to look up one detail.
- **Large tool output is put aside** (over 2,500 tokens by default) and a
  preview with its beginning and end is shown instead; the rest is read
  back the same way.
- **Forgetting reaches all of it**: the archive, tool-call arguments, the
  summaries and the output put aside. Forgetting a session removes its
  archive.
- **For hosts**, six calls over MCP that are not offered to the model:
  `context_sync`, `context_find`, `context_replace`, `context_recover`,
  `context_offload`, `context_status`; and `context_advise`, below. See
  "Keeping a long session inside its window" in `docs/mcp.md`.

### Plugins

- **Pi** (`integrations/pi`, now 0.2.0): the extension folds as well as
  remembers. The model gets a `context_fold` tool (find, replace,
  recover); `/memory context` and the footer show what is archived and
  shown. Off with `MEMST_FOLD=0`, for a reader, or when no transcript is
  kept.
- **DeepSeek Harness** (`integrations/dsh`, new, 0.1.0): the memory tools,
  the index at the start of a session, `context_fold`, tool output put
  aside, reminders and `/memory`. No web client. dsh builds each request
  from its session log, so a fold is written to that log in place of what
  it replaces.

### When to fold

- **By share of the window** (the default): the model is reminded at half
  the window once per turn and at four fifths on every request
  (`MEMST_FOLD_AT`, `MEMST_FOLD_URGENT_AT`).
- **By cost** (`MEMST_FOLD_POLICY=cost`): finished work is read from the
  provider's cache again on every request; a fold costs a request, the
  summary's output and a rewrite of what follows it in the cache. The
  model is reminded once the first has added up to the second
  (`context_advise`). This is the core rule of Penro Loop's controller
  without its learned estimates.
- **Measured** (`benchmarks/folding`, criteria committed before the first
  run; report in `benchmarks/results/folding/REPORT.md`): with Pi and
  `deepseek-flash`, four arms, three runs each, two rounds. No answer was
  lost: every arm answered 18 of 18 questions in both rounds, and all 33
  questions answered from the archive were right. Folding did not cost
  less at that model's listed prices (1.12 to 1.74 times the cost of not
  folding), which is why the share of the window stays the default. In
  the second round, after `recover` by words was added, the cost policy
  told that cached input is a tenth of input cost 0.93 of not folding;
  that is one round, measured after a change.

### Other changes

- The release workflow builds for Linux x86-64 only. On a Mac, build with
  `cargo build --release -p memst-cli`.
- CI runs the dsh plugin's tests beside the Pi extension's.

### Known limits

- The cost policy leaves out the cost of reading folded work back and the
  chance that a session ends before a fold has paid for itself.
- A session that does not fit its window without folding has not been
  measured; the plugins' live tests show the mechanics only.
- Forgetting does not reach dsh's own session log, which a plugin cannot
  rewrite. dsh also uploads that log to DeepSeek by default; the plugin's
  README says how to turn that off.
- dsh was tested at 0.3.0-rc.4 on Node 22, older than it asks for.

### Upgrading

Nothing to migrate. A store written by 1.2.0 is read as it is; the
`context/` folders appear when a host first folds.

## v1.2.0 - Memory that is read well, searched by meaning, and can forget

*Release Date: 2026-11-21*

The first tagged release since 1.0.0. Version 1.1.0 below was written up
and never tagged; everything in it is in this release.

### Reading and searching

- **`memory_read` with scope `all`** returns up to forty transcript entries
  that bear on a question, in the order they were said and with their
  dates, and says how to work through them. On sixty LongMemEval-S
  questions an agent went from 61.7% to 71.7% with it.
- **Search by meaning.** `--embedder local` (the BGE-M3 model on your
  machine, 2.2 GB, downloaded on first use), `http` or `auto`; or set
  `MEMST_EMBEDDER`. Search then joins the keyword order with nearness of
  meaning: 71.7% to 83.3% on the same questions. `memst mcp embed` makes
  the vectors up front; `memst mcp nearness` prints how near two texts
  are. Vectors are removed when their text is forgotten. The default is
  still keyword only.
- **A note says whom it is about**, and search uses it: a question about
  "our" something ranks the user's own notes above look-alikes about other
  teams.
- **`memory_as_of`** reads the notes as they stood at an earlier time.

### Keeping notes right

- **A note is shown with what the user said on its subject since it was
  written**, and marked in the index; the later statement holds. With an
  embedder this is by meaning as well as by shared words.
- **The offline pass works on a large memory.** It was shown every note; it
  is shown at most 80, chosen for each thing the user said.
- **`memst mcp merge`** joins two copies of an owner's memory. Changes on
  one side are kept, conflicting changes are both kept, and what either
  copy forgot stays forgotten.

### Forgetting and deleting

- **Forgetting reaches what was said**, not only the note: by words, by
  single transcript entry, and, with an embedder, what says it in other
  words is offered for removal.
- **`memst message delete`** removes one message, its search entry, the
  knowledge-graph facts taken from it, and the memory items and summaries
  made from it. `memst session delete` removes the session's facts from
  the graph too. `memst message list` shows ids.
- **Deleting from the search index removes the text from disk.** With
  tantivy a deleted document was only marked, and its text stayed in the
  index file.

### Running it

- **The store is locked per operation.** A long-running process no longer
  blocks every other one. The memory directory's lock can be taken again
  by the thread that holds it.
- **Memory operations read each note once**: at 5,000 notes a write takes
  about 130 ms and a search about 50 ms.
- **The native search index journals additions**; it used to be rewritten
  on every use.
- **`memst mcp record`** records one message from outside the
  conversation, for a client that can run a command on each message.

### What we found

- Tested over sessions, with criteria fixed before each run
  (`benchmarks/sessions/README.md`, thirteen rounds): recall, updates,
  stale notes, forgetting, planted instructions and abstention hold with
  the Pi extension, at 5,000 notes and over long histories of things said
  in passing.
- **A client without the Pi extension records no sessions**, so its memory
  holds only the notes its model chose to write. Asking the model to
  record does not work: it recorded none of eighty facts.
- An agent with these tools is still about eight points below the best
  one-shot read path of the evaluation harness on LongMemEval-S questions.

### Future work

- **A second client.** Everything here was tested with Pi and with a plain
  MCP client we wrote. A client written by someone else (Claude Code over
  MCP is the obvious one) has not been tried; that is also where recording
  through a client's hooks with `memst mcp record` would be tested.
- Deleting from the history of the session store; merging within a note;
  the cost of memory operations, which is still linear in the number of
  notes.

---

## v1.1.0 - Agent memory

*Release Date: 2026-11-19*

### What's new

- **Memory for agents, over MCP.** `memst mcp --owner <name> serve` is a real
  Model Context Protocol server (it was a mock-up in 1.0.0). An owner's
  memory has four layers: session transcripts, notes as Markdown files with
  full history, pages of sourced facts, and a short index for the prompt.
  See `docs/mcp.md`.
- **An extension for the Pi coding agent** (`integrations/pi`): the index at
  the start of a session, the session recorded, memory tools for the model,
  and `/memory` for you.
- **An offline pass** (`memst mcp --owner <name> dream`) that corrects and
  adds notes from what was said, checks every quotation against its source,
  and can be undone with one `restore`.
- **Safeguards**: one owner per server, notes that read like instructions
  set aside for review, labelled and fenced reads, an audit log without
  content, a read-only mode.
- **Forgetting**: a note goes with every earlier version of it, and the
  words can be removed from the transcripts as well.
- **An evaluation harness** (`benchmarks/harness`) with configurable
  retrieval pipelines and traces, and a cross-session test of memory in use
  (`benchmarks/sessions`).
- **Knowledge graph**: an embedded HelixDB backend; a fact's date is now the
  date it became true, kept apart from the date it was said.

### What we found

- On LoCoMo and LongMemEval-S, the knowledge graph does not answer questions
  better than retrieval over the conversation's own turns. Letting the
  reader reason over what was retrieved helps most. See the manuscript.

### Changed behaviour

- A process that opens a store another process holds now waits 30 seconds
  (`MEMST_LOCK_TIMEOUT_SECS`) and reports that the store is in use, where it
  used to wait without end.
- Deleting a session also removes it from the search index.
- `memst --version` and `memst.__version__` report the workspace version.

### Known limits

- Three-way merge, and deletion of single messages from the session store
  and its history, are not implemented.
- Forgetting from transcripts matches words; a paraphrase stays.
- An agent with a shell can reach the memory files directly.

---

## v1.0.0 - Formal Release

*Release Date: 2026-03-06*

---

## Overview

MemSt v1.0.0 is the first formal release of the hybrid, searchable session memory system for LLM applications. This release marks the completion of the full semantic memory architecture with KG Extraction v2, Web UI, and comprehensive Python bindings.

---

## What's New in v1.0.0

### KG Extraction v2 (Phase 16)
- **Multi-backend storage**: SQLite (default) or DuckDB for production analytics
- **Ontology management**: 80+ intelligence domains with schema-based loading
- **LLM-powered extraction**: Chain-of-thought entity and relationship extraction
- **Entity linking**: Automatic disambiguation and canonicalization
- **Python bindings**: Full PyO3 integration for `KgStorage`, `ExtractionService`, `OntologyManager`
- **REST API**: Complete API endpoints for KG operations (`/kg/status`, `/kg/ontologies/load`, `/kg/extract`, `/kg/search`)
- **Web UI**: React-based KG Extraction panel with ontology management and entity search

### Server & Web UI
- **FastAPI backend**: Full REST API with CORS support for frontend
- **React/TypeScript frontend**: Modern UI with session management, chat, and KG visualization
- **Nanobot integration**: AI agent framework integration via git submodule
- **Server management script**: `./server.sh` for easy start/stop/status operations
- **Configuration**: TOML-based config with environment variable fallbacks

### Python Bindings Enhancement
- **KG Extraction v2 support**: `memst.KgStorage`, `memst.ExtractionService`
- **Ontology operations**: `load_ontologies()`, `extract_entities()`, `search_entities()`
- **Compatibility**: Python 3.13 support (PyO3)

### Documentation
- **API documentation**: Complete REST API docs in `memst-server-api.md`
- **User manual**: Comprehensive guide covering all features
- **Setup instructions**: Detailed server and frontend setup with `uv`

---

## Component Versions

| Component | Version | Description |
|-----------|---------|-------------|
| memst-core | 1.0.0 | Core Rust library |
| memst-cli | 1.0.0 | Command-line interface |
| memst-py | 1.0.0 | Python bindings (PyO3) |
| memst-lib | 1.0.0 | FFI/shared library |
| memst-server | 1.0.0 | FastAPI backend |
| memst-ui | 1.0.0 | React + TypeScript frontend |

### Key Dependencies
- **serde**: 1.0+ (serialization)
- **bincode**: 1.3 (binary encoding)
- **zstd**: 0.13 (compression)
- **tantivy**: 0.25 (optional, full-text search)
- **pyo3**: 0.23 (Python bindings)
- **reqwest**: 0.12 (HTTP client)
- **fastapi**: 0.115+ (REST API)
- **duckdb**: 1.4.4+ (analytics backend)

---

## Migration from v0.1.0 RC1

### Configuration Updates
1. Add KG Extraction v2 configuration to `config.toml`:
```toml
[kg_extraction]
enabled = true
# db_path = "./memst-store/kg.db"  # Optional: persistent storage
default_ontology = "lingyuqingbao-lei-kejiqingbao-rengongzhineng"
```

2. Update CORS origins for frontend access:
```toml
[server]
cors_origins = ["http://localhost:3000", "http://127.0.0.1:3000"]
```

### Setup Changes
1. **Python version**: Now requires Python 3.13 (PyO3 limitation)
2. **Dependencies**: Additional `python-multipart` for FastAPI file uploads
3. **Nanobot**: Must initialize submodule with `git submodule update --init --recursive`

---

## Known Limitations

### Not Implemented
- **Git-backed version control**: Library primitives available, CLI commands deferred
- **Cross-session search analytics**: Basic search works, advanced analytics deferred
- **CRDT synchronization**: Multi-device sync planned for future release
- **Packfiles & GC**: Storage optimization deferred

### Known Issues
- Python 3.14 not supported (PyO3 limitation); use Python 3.13
- Large stores may benefit from DuckDB backend for analytics workloads

---

## v0.1.0 - Initial Release Candidate (RC1)

*Release Date: 2026-03-02*

---

## Overview

MemSt v0.1.0 RC1 is the first release candidate for a hybrid, searchable session memory system designed for LLM applications. This release provides core functionality for persistent session storage, full-text search, and memory tier management with support for multiple interfaces (CLI, Python, REST API, Web UI).

---

## What's New in This Release

### Core Features

#### Session Management
- **Persistent Session Store**: Create and manage chat sessions with metadata (name, model, tags)
- **Message Storage**: Binary storage with bincode + zstd compression for efficient message persistence
- **Three-Tier Memory System**: Working, Short-Term, and Long-Term memory organization
- **Operations Logging**: Append-only trace log for auditing and debugging

#### Search Capabilities
- **Native Backend**: Custom Rust inverted index with BM25 scoring (k1=1.2, b=0.75)
- **Tantivy Backend**: Optional advanced full-text search with phrase search, fuzzy matching, and regex support
- **Semantic Search**: HNSW-based vector similarity search (requires embedding API configuration)
- **Hybrid Search**: Combines keyword and semantic search using Reciprocal Rank Fusion (RRF)

#### Storage Architecture
- **Content-Addressable Storage**: Git-like object primitives (Blob, Tree, Commit, Tag) at library level
- **Grep-Friendly Index Files**: Human-readable message.idx for easy debugging
- **Reference System**: Branch and tag operations with merge support

### Interfaces

#### CLI (`memst-cli`)
```
memst init ./data                    # Initialize store
memst session new --name "Chat"     # Create session
memst session list                   # List sessions
memst message add <id> --role user --content "Hello"  # Add message
memst search "query" --limit 20      # Full-text search
memst memory add <id> --tier working --content "Fact" # Add memory
memst trace <id>                     # View operation history
memst stats                          # Storage statistics
```

#### Python Bindings (`memst-py`)
```python
import memst

store = memst.SessionStore("./data")
session = store.create_session("My Chat", "gpt-4")
store.add_message(session.id, memst.Role.User, "Hello")
messages = store.get_session_messages(session.id)
results = store.search("hello", limit=10)
```

#### REST API (`memst-server`)
- Full CRUD for sessions and messages
- Streaming chat endpoints for LLM integration
- Search API with multiple backends
- Agent session support with autonomous capabilities

#### Web UI (`memst-ui`)
- React-based graphical interface
- Session management and chat view
- Knowledge graph visualization
- Real-time search with multiple modes (Text, Semantic, Regex, Hybrid)

---

## Architecture Highlights

### Directory Structure
```
store/
├── manifest.json              # Global session index
├── schema_version             # Format version
├── sessions/
│   └── {session_id}/
│       ├── metadata.json      # Session config
│       ├── messages.bin       # Compressed messages
│       ├── messages.idx       # Message index
│       └── operations.log     # Operations trace
├── search_index/
│   ├── native/                # Native inverted index
│   └── tantivy/              # Tantivy full-text index
└── memories/
    ├── working.bin            # Active memories
    ├── short.bin              # Short-term memories
    └── long.bin               # Long-term memories
```

### Supported Configurations
- **LLM Providers**: OpenAI, Claude, LM Studio, Ollama (OpenAI-compatible APIs)
- **Embedding Models**: Any OpenAI-compatible embedding endpoint (e.g., bge-m3)
- **Python Version**: 3.9+ (3.13 required for Python bindings)
- **Rust Version**: 1.93+ (1.88+ for Tantivy backend)

---

## Component Versions

| Component | Version | Description |
|-----------|---------|-------------|
| memst-core | 1.0.0 | Core Rust library |
| memst-cli | 1.0.0 | Command-line interface |
| memst-py | 1.0.0 | Python bindings (PyO3) |
| memst-lib | 1.0.0 | FFI/shared library |
| memst-server | 1.0.0 | FastAPI backend |
| memst-ui | 1.0.0 | React + TypeScript frontend |

### Key Dependencies
- **serde**: 1.0+ (serialization)
- **bincode**: 1.3 (binary encoding)
- **zstd**: 0.13 (compression)
- **tantivy**: 0.25 (optional, full-text search)
- **pyo3**: 0.23 (Python bindings)
- **reqwest**: 0.11 (HTTP client)

---

## Known Limitations

### Not Implemented in This Release
- **Git-backed version control**: Git-like primitives available at library level, but CLI commands for branch/merge not shipped
- **Search across sessions**: Basic multi-session search works; advanced cross-session analytics deferred
- **Message pagination**: Limited offset-based pagination
- **CRDT synchronization**: Multi-device sync deferred to future release
- **Packfiles & GC**: Storage optimization features deferred

### Known Issues
- Python 3.14 not supported; use Python 3.13 for Python bindings
- Large stores may experience slower search performance without Tantivy backend
- Semantic search requires external embedding API configuration

---

## Upgrading from Pre-RC Versions

If you were using a pre-release version:

1. **Backup your data**: Copy your store directory before upgrading
2. **Rebuild Python bindings**: `cd memst-py && maturin build --release`
3. **Update configuration**: Ensure `config.toml` follows the current format
4. **Test search**: Run a few searches to verify index compatibility

---

## Getting Started

### Quick Install
```bash
# Clone repository
git clone https://github.com/yfyang86/memst.git
cd memst

# Build workspace
cargo build --release

# Install CLI
cargo install --path memst-cli

# Initialize a store
memst init ./my-store
```

### Python Setup
```bash
cd memst-server
uv venv --python 3.13
uv pip install fastapi uvicorn duckdb python-dotenv pydantic pydantic-settings httpx toml python-multipart
uv pip install -e ../third/nanobot

cd ../memst-py
unset CONDA_PREFIX
uv run maturin build --release
cd ../memst-server
uv pip install ../target/wheels/memst_py-1.0.0-cp313-cp313-*.whl
```

### Web UI Setup
```bash
# Backend
cd memst-server
./server.sh --start

# Frontend (separate terminal)
cd memst-ui
npm run dev
```

---

## Changelog (Since Initial Commit)

### Core Development
- `704501d` - DOC: add API document
- `21d804a` - Add: Server maintenance script
- `d88893a` - Add future work
- `f7d1502` - Bug fix: nanobot patch with environment fix
- `c502fda` - Search Skill example
- `7222d0e` - Frontend
- `6b072f8` - Memst: Python wrapper Backend
- `881551c` - Memst: Core RUST Backend

### Features Added
- Session-based message storage with binary compression
- Native and Tantivy full-text search backends
- HNSW vector index for semantic search
- Hybrid search with RRF fusion
- Three-tier memory system (Working/ShortTerm/LongTerm)
- Python bindings via PyO3
- FastAPI REST server
- React web UI with knowledge graph
- Git-like object primitives (Blob, Tree, Commit, Tag)
- Branch and merge operations
- Operation tracing and audit logs

---

## What's Next (Preview)

Future releases (v0.2.0+) will focus on:
- Full Git-like CLI with branch/merge commands
- Cross-session search analytics
- CRDT-based multi-device synchronization
- Packfiles and garbage collection for storage optimization
- Enhanced pagination and filtering
- Performance improvements for large-scale deployments

---

## Support & Feedback

- **Issues**: https://github.com/yfyang86/memst/issues
- **Discussions**: https://github.com/yfyang86/memst/discussions
- **License**: Apache 2.0

---

*Thank you for trying MemSt RC1! We welcome your feedback to help shape the 1.0 release.*
