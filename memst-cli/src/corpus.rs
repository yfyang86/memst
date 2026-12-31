//! `memst corpus`: a folder of documents, searched in several hops.
//!
//! The index is built with no model. A search can then use a judge, which reads the passages
//! it is shown: a hosted decision model, any chat model, or none (BM25 order only).

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use memst_sag::judge::{Chat, Decision, Form, Service};
use memst_sag::{Builder, Config, Index, Judge};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Subcommand, Debug)]
pub enum CorpusCommand {
    #[command(about = "Index the text files under a folder (no model is used)")]
    Index {
        /// The folder to read. Markdown is cut at its headings, code by lines, other text by
        /// sentences. Files that are not text, hidden files and files over 2 MB are skipped.
        dir: PathBuf,
        /// Where to write the index.
        #[arg(long)]
        out: PathBuf,
        /// About how long a passage is, in UTF-16 units.
        #[arg(long, default_value_t = memst_sag::chunk::DEFAULT_CHUNK_CHARS)]
        chunk_chars: usize,
    },
    #[command(about = "Search an index for the passages needed to answer a question")]
    Search {
        /// An index written by `memst corpus index`.
        index: PathBuf,
        /// The question.
        question: String,
        #[command(flatten)]
        judge: JudgeOptions,
        /// How many passages to print.
        #[arg(long, default_value_t = 10)]
        top: usize,
        /// How many hops after the first search: 0, 1 or 2.
        #[arg(long, default_value_t = 2)]
        hops: usize,
        /// Ask the judge after each round whether what was found is enough: stop early if
        /// so, and say when the search ended without enough.
        #[arg(long)]
        gate: bool,
        /// Let the judge choose which terms each hop searches, from the sixty weightiest.
        #[arg(long)]
        follow: bool,
        /// Say what each hop did: its search terms and how many passages it brought.
        #[arg(long)]
        trace: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

/// Which judge reads the passages, and where it is.
#[derive(clap::Args, Debug, Clone)]
pub struct JudgeOptions {
    /// Who says which passages are needed: `none` (BM25 order, nothing leaves this machine),
    /// `jev` (the hosted decision model SAG2 was measured with, at OpenRouter), `chat-number`
    /// or `chat-order` (a chat model, asked for a number per passage or for an order), `embed`
    /// (an embedding model: an order by nearness of meaning, not a judgment).
    /// A judge other than `none` sends the passages it is shown to that service.
    #[arg(long = "judge", env = "MEMST_JUDGE", default_value = "none")]
    pub kind: String,
    /// The judge's address, if not the default for its kind.
    #[arg(long = "judge-url", env = "MEMST_JUDGE_URL")]
    pub url: Option<String>,
    /// The judge's model name, if not the default for its kind.
    #[arg(long = "judge-model", env = "MEMST_JUDGE_MODEL")]
    pub model: Option<String>,
    /// How a chat judge is told to reply: `json-object` (DeepSeek, OpenAI), `json-schema`
    /// (LM Studio and other servers that hold a local model to a schema) or `text`.
    #[arg(long = "judge-reply", env = "MEMST_JUDGE_REPLY", default_value = "json-object")]
    pub reply: String,
    /// Text added to the end of a chat judge's instructions, e.g. `/no_think` for Qwen3.
    #[arg(long = "judge-suffix", env = "MEMST_JUDGE_SUFFIX", default_value = "")]
    pub suffix: String,
    /// How many passages a chat judge is shown in one request when it gives a number for each.
    /// A small model judges better with few.
    #[arg(long = "judge-per-request", env = "MEMST_JUDGE_PER_REQUEST", default_value_t = 25)]
    pub per_request: usize,
}

/// Something that makes a judge for one search, or `None` for "none".
pub type MakeJudge = Arc<dyn Fn() -> Box<dyn Judge> + Send + Sync>;

/// The judge the options name. The key is read from `MEMST_JUDGE_KEY`; where a proxy puts the
/// key in, any placeholder does. `MEMST_JUDGE_BUDGET` (dollars) stops new requests once a judge
/// that reports its cost has cost that much in this process.
pub fn select_judge(options: &JudgeOptions) -> Result<Option<MakeJudge>> {
    Ok(select_judge_and_cost(options)?.map(|(make, _)| make))
}

/// As [`select_judge`], with a way to ask what the judge has cost so far.
#[allow(clippy::type_complexity)]
pub fn select_judge_and_cost(options: &JudgeOptions) -> Result<Option<(MakeJudge, Arc<dyn Fn() -> f64 + Send + Sync>)>> {
    let key = std::env::var("MEMST_JUDGE_KEY").unwrap_or_else(|_| "none".to_string());
    let mut service = Service::new(None)?;
    // A bound on what this process may spend on a judge that reports its cost.
    if let Some(dollars) = std::env::var("MEMST_JUDGE_BUDGET").ok().and_then(|v| v.parse::<f64>().ok()) {
        service = service.with_budget(dollars);
    }
    let reply = memst_sag::judge::Reply::named(&options.reply)?;
    let chat = |form: Form| -> MakeJudge {
        let url = options.url.clone().unwrap_or_else(|| "https://api.deepseek.com/chat/completions".to_string());
        let model = options.model.clone().unwrap_or_else(|| "deepseek-chat".to_string());
        let mut judge = Chat::new(service.clone(), &url, &model, &key, form).with_reply(reply).with_suffix(&options.suffix);
        judge.per_request = options.per_request.max(1);
        Arc::new(move || Box::new(judge.clone()))
    };
    let counted = service.clone();
    let made: Option<MakeJudge> = match options.kind.as_str() {
        "none" => None,
        "jev" => {
            let judge = match (&options.url, &options.model) {
                (None, None) => Decision::jev(service.clone(), &key),
                (url, model) => Decision::new(service.clone(), url.as_deref().unwrap_or("https://openrouter.ai/api/alpha/decisions"), model.as_deref().unwrap_or("typesafe/jev-1.13"), &key),
            };
            Some(Arc::new(move || Box::new(judge.clone())))
        }
        "chat-number" => Some(chat(Form::Number)),
        "chat-order" => Some(chat(Form::Order)),
        // An embedding model ranks by nearness of meaning; it needs its address and model named.
        "embed" => {
            let (Some(url), Some(model)) = (&options.url, &options.model) else { bail!("--judge embed needs --judge-url (an /embeddings address) and --judge-model") };
            let judge = memst_sag::judge::Embedding::new(service.clone(), url, model, &key);
            Some(Arc::new(move || Box::new(judge.clone())))
        }
        other => bail!("unknown judge '{other}' (expected none, jev, embed, chat-number or chat-order)"),
    };
    Ok(made.map(|make| (make, Arc::new(move || counted.usage().cost) as Arc<dyn Fn() -> f64 + Send + Sync>)))
}

fn is_hidden(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).map(|n| n.starts_with('.')).unwrap_or(false)
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for path in entries {
        if is_hidden(&path) {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if !matches!(name, "target" | "node_modules") {
                files_under(&path, out)?;
            }
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// A document's title: its first Markdown heading, else its file name without the ending.
fn title_of(path: &Path, text: &str) -> String {
    let markdown = matches!(path.extension().and_then(|e| e.to_str()), Some("md" | "markdown"));
    if markdown {
        if let Some(line) = text.lines().find(|line| line.trim_start().starts_with('#')) {
            let title = line.trim_start().trim_start_matches('#').trim().trim_end_matches('#').trim();
            if !title.is_empty() {
                return title.to_string();
            }
        }
    }
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("document").replace(['_', '-'], " ")
}

/// Each file's passages, joined, to tell what changed between two indexes.
fn by_source(index: &Index) -> std::collections::HashMap<String, String> {
    let mut texts = std::collections::HashMap::<String, String>::new();
    for passage in index.passages() {
        let text = texts.entry(passage.source.clone()).or_default();
        text.push_str(&passage.content);
        text.push('\n');
    }
    texts
}

pub fn run(command: &CorpusCommand) -> Result<()> {
    match command {
        CorpusCommand::Index { dir, out, chunk_chars } => {
            let mut files = Vec::new();
            files_under(dir, &mut files)?;
            let mut builder = Builder::new(*chunk_chars);
            let (mut read, mut skipped) = (0, 0);
            for path in &files {
                let small = std::fs::metadata(path).map(|m| m.len() <= 2 * 1024 * 1024).unwrap_or(false);
                let Some(text) = small.then(|| std::fs::read_to_string(path).ok()).flatten() else {
                    skipped += 1;
                    continue;
                };
                let relative = path.strip_prefix(dir).unwrap_or(path).to_string_lossy().to_string();
                match builder.add(&title_of(path, &text), &text, Some(&relative), &relative) {
                    Some(_) => read += 1,
                    None => skipped += 1,
                }
            }
            let index = builder.finish();
            // Indexing again is how a changed folder is taken up: the index is made anew
            // from what is there now (about a second for ten thousand passages), so nothing
            // of a file that was removed or changed stays in it.
            let before = out.exists().then(|| Index::open(out).ok()).flatten().map(|old| by_source(&old));
            index.save(out)?;
            println!("{read} files, {} passages -> {} ({skipped} skipped)", index.len(), out.display());
            if let Some(before) = before {
                let now = by_source(&index);
                let added = now.keys().filter(|source| !before.contains_key(*source)).count();
                let removed = before.keys().filter(|source| !now.contains_key(*source)).count();
                let changed = now.iter().filter(|(source, text)| before.get(*source).is_some_and(|old| old != *text)).count();
                println!("since the last index: {added} added, {removed} removed, {changed} changed");
            }
        }
        CorpusCommand::Search { index, question, judge, top, hops, gate, follow, trace, json } => {
            let index = Index::open(index)?;
            let config = Config { hops: (*hops).min(2), gate: gate.then(memst_sag::Gate::default), chosen_from: follow.then_some(60), ..Config::default() };
            let found = match select_judge(judge)? {
                Some(make) => index.search(question, make().as_mut(), &config)?,
                None => {
                    // No judge: the first pool in BM25 order, scores scaled into 0..1.
                    let mut by_rank = |_: &str, candidates: &[&memst_sag::Passage], _: &[memst_sag::Evidence]| Ok((0..candidates.len()).map(|i| 1.0 - i as f64 / candidates.len().max(1) as f64).collect());
                    index.search(question, &mut by_rank, &Config { hops: 0, spread: 0, ..config })?
                }
            };
            let shown: Vec<_> = found.passages.iter().take(*top).collect();
            if *json {
                let passages: Vec<_> = shown
                    .iter()
                    .map(|p| {
                        let passage = index.passage(p.id);
                        json!({"score": p.score, "hop": p.hop, "term": p.term, "source": passage.source, "title": passage.title, "heading": passage.heading, "content": passage.content})
                    })
                    .collect();
                let hops: Vec<_> = found.trace.hops.iter().map(|hop| json!({"terms": hop.searched, "brought": hop.pool.len(), "judged": hop.scored.len()})).collect();
                println!("{}", serde_json::to_string_pretty(&json!({"passages": passages, "hops": hops, "judgments": found.trace.judgments, "ended": found.trace.ended, "verdict": format!("{:?}", found.verdict).to_lowercase()}))?);
                return Ok(());
            }
            if *trace {
                for (number, hop) in found.trace.hops.iter().enumerate() {
                    let terms = if hop.searched.is_empty() { "the question's words".to_string() } else { hop.searched.join(", ") };
                    println!("hop {number}: {} passages by {terms}", hop.pool.len());
                }
                println!("{} judgments{}\n", found.trace.judgments, found.trace.ended.map(|why| format!("; ended early: {why}")).unwrap_or_default());
            }
            if found.verdict == memst_sag::Verdict::Lacking {
                println!("The judge did not find these passages enough for the question: something it needs was probably not found.\n");
            }
            for p in shown {
                let passage = index.passage(p.id);
                let place = if passage.heading.is_empty() { passage.source.clone() } else { format!("{} § {}", passage.source, passage.heading) };
                let via = p.term.as_ref().map(|term| format!(", by \"{term}\"")).unwrap_or_default();
                println!("[{:.2}] {place} (hop {}{via})", p.score, p.hop);
                let text: String = passage.content.split_whitespace().collect::<Vec<_>>().join(" ");
                let cut: String = text.chars().take(300).collect();
                println!("    {cut}{}\n", if cut.len() < text.len() { "…" } else { "" });
            }
        }
    }
    Ok(())
}
