//! Keeping a long session inside its context window without losing it.
//!
//! A host (an agent harness) shows a model the whole conversation on every
//! request, and the conversation grows until it no longer fits. The usual
//! remedy is to summarise the early part and throw it away. This module
//! keeps it instead: every message is written to an archive as it arrives,
//! the model may replace finished stretches of the conversation with a
//! summary of its own (a *fold*), and each fold says where its originals
//! are, so that they can be read again when the summary turns out not to
//! be enough. A large tool output can be put aside the same way, leaving a
//! preview. What the model sees gets shorter; nothing that was said is
//! gone.
//!
//! The technique is that of Penro Loop (Xiangjin Xie, "Penro Loop: The
//! Endless Ascent Inside a Finite Context Window", arXiv:2612.27532;
//! <https://github.com/muzhi-xie/penro-loop>, Apache-2.0): an archive of
//! originals, model-written summaries that point back into it, and tool
//! output offloaded with a preview. This is a new implementation of it on
//! MemSt's own storage and does not include that project's cache-economic
//! controller. Two things differ on purpose. The text of what the user and
//! the assistant said is kept once, in the session's transcript, and the
//! archive refers to it; and forgetting reaches the archive, the folds and
//! the offloaded files, where Penro Loop's archive keeps everything.
//!
//! Everything here is one session's: `<memory>/<owner>/context/<session>/`
//! holds `log.jsonl` (one line a message, in the order they arrived),
//! `folds.json`, `state.json` and `tool-out/`.

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// What a removed text is replaced with. The same marker as the transcripts use.
pub const REMOVED: &str = crate::service::REMOVED;

/// A message as the host has it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct HostMessage {
    /// The host's own id for the message. It must not change between requests.
    pub id: String,
    /// user, assistant, tool or system.
    pub role: String,
    /// The message's text: what was said, or a tool's output.
    #[serde(default)]
    pub text: String,
    /// The tool calls an assistant message makes.
    #[serde(default)]
    pub calls: Vec<Call>,
    /// For a tool's output: the id of the call it answers.
    #[serde(default)]
    pub result_for: Option<String>,
    /// Set when this is not a message but a fold, standing in the host's
    /// own list where the messages it replaced were: the fold's id. A host
    /// that stores folds in its own session log sends them back like this,
    /// and no longer sends what they replaced.
    #[serde(default)]
    pub fold: Option<String>,
}

/// One tool call.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Call {
    /// The call's id, which its result names.
    pub id: String,
    /// The tool.
    pub name: String,
    /// Its arguments, as the host renders them.
    #[serde(default)]
    pub arguments: String,
}

/// Where a logged message's text is kept.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Body {
    /// In the session's transcript, at this entry: what the user or the
    /// assistant said is kept once, where memory search reads it.
    Transcript(usize),
    /// Here.
    Text(String),
}

/// One line of the archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Logged {
    /// This archive's id for the message: `m` and six digits, in order of arrival.
    pub id: String,
    /// The host's id.
    pub host_id: String,
    pub role: String,
    pub at: DateTime<Utc>,
    pub body: Body,
    #[serde(default)]
    pub calls: Vec<Call>,
    #[serde(default)]
    pub result_for: Option<String>,
    /// About how many tokens the message takes in a prompt.
    pub tokens: usize,
}

/// A stretch of the conversation replaced by a summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Fold {
    /// `f` and six digits.
    pub id: String,
    /// What it replaced, in order: message ids, and the ids of earlier
    /// folds it took in.
    pub sources: Vec<String>,
    /// The summary. `None` for a stretch that was dropped without one.
    pub text: Option<String>,
    pub at: DateTime<Utc>,
    /// The tokens its originals took.
    pub replaced_tokens: usize,
}

/// One thing in the conversation as the model is to see it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    /// A message of the host's, unchanged.
    Message { id: String, host_id: String },
    /// A summary standing where messages were. `text` is ready to show.
    Fold { id: String, text: String },
}

/// One change of a [`Context::replace`].
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Change {
    /// The first item to replace, by its id in the current view.
    pub start_id: String,
    /// The last; the same as the first when left out.
    #[serde(default)]
    pub end_id: Option<String>,
    /// The summary to put in their place, or `None` to drop them.
    pub text: Option<String>,
}

/// A place in the current view that matched a search.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hit {
    /// The first and last id of the group it is in: the range a replace takes.
    pub start_id: String,
    pub end_id: String,
    pub role: String,
    /// The start of its text.
    pub cue: String,
    pub tokens: usize,
}

/// A tool output put aside.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Offloaded {
    /// `t` and six digits: what to ask for to read it.
    pub id: String,
    /// What to show in its place.
    pub preview: String,
    pub saved_tokens: usize,
}

/// The context cost of one offloaded output and its later recovery.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct OutputStats {
    pub id: String,
    pub original_tokens: usize,
    pub preview_tokens: usize,
    pub recovered_tokens: usize,
    pub net_tokens: isize,
    pub recovery_calls: usize,
    pub recovery_tracked: bool,
    #[serde(default)]
    pub ranges: Vec<(usize, usize)>,
    #[serde(default)]
    pub preview_recovered: bool,
}

/// Counts for one session.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Stats {
    pub messages: usize,
    pub folds: usize,
    pub offloaded: usize,
    /// The tokens of everything in the archive.
    pub archived_tokens: usize,
    /// The tokens of the conversation as it is shown now.
    pub shown_tokens: usize,
    #[serde(default)]
    pub outputs: Vec<OutputStats>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct RecoveryState {
    calls: usize,
    tokens: usize,
    ranges: Vec<(usize, usize)>,
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    preview_recovered: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    /// The host's messages at the last sync, by this archive's ids, in the host's order.
    order: Vec<String>,
    next_message: usize,
    next_fold: usize,
    next_offload: usize,
    /// For deciding when folding pays; see [`Context::advise`].
    #[serde(default)]
    policy: PolicyState,
    #[serde(default)]
    recoveries: BTreeMap<String, RecoveryState>,
}

/// What the economic policy remembers between requests.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct PolicyState {
    /// What carrying the finished work has cost since the last fold, in
    /// tokens read from cache.
    rent: f64,
    /// A fold was just made: no advice at the next request.
    cooldown: bool,
    /// The input size of the last request, and by how much recent requests grew.
    last_input: usize,
    growth: Vec<usize>,
    /// A summary's size as a share of what it replaced, learned from this session's folds.
    summary_ratio: Option<f64>,
}

/// What a request cost, and what the provider charges, for [`Context::advise`].
#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    /// The request's input tokens, cached ones included.
    pub input: usize,
    /// The model's context window, or the size the session is to be kept within.
    pub window: usize,
    /// Prices per token for input, input read from cache, and output, in
    /// any one unit. Only their ratios matter.
    #[serde(default = "default_rates")]
    pub rates: [f64; 3],
    /// How much more than its estimated cost a fold must have saved before
    /// it is advised: 1 for the estimate as it is, 2 to wait twice as long.
    #[serde(default = "one")]
    pub caution: f64,
}

fn default_rates() -> [f64; 3] {
    [10.0, 1.0, 50.0]
}

fn one() -> f64 {
    1.0
}

/// Whether to fold now, and what.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Advice {
    /// `none`, `pays` (folding the finished work now costs less than
    /// carrying it has), or `urgent` (the window is nearly full).
    pub mode: String,
    /// What to tell the model, when there is something to tell.
    pub notice: Option<String>,
    /// The finished work that could be folded: its first and last id and size.
    pub start_id: Option<String>,
    pub end_id: Option<String>,
    pub foldable_tokens: usize,
    /// What carrying it has cost so far, and what folding it would cost,
    /// both in tokens read from cache.
    pub rent: f64,
    pub cost: f64,
}

/// A summary's size as a share of what it replaces: the bounds on what is learned.
const SUMMARY_RATIO: (f64, f64) = (0.03, 0.35);
/// And in tokens: the bounds on what is expected.
const SUMMARY_TOKENS: (f64, f64) = (300.0, 4500.0);
/// What the model says after a fold, which is written to the cache anew.
const REPLY_AFTER_FOLD: f64 = 600.0;
/// A fold has to earn its price back within this many requests.
const PAYBACK_REQUESTS: f64 = 30.0;

/// The lines of a text that contain any of the words, each with the line
/// before and after it, and a mark where lines were left out. `None` if no
/// line does.
fn lines_with(text: &str, words: &[String]) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut keep = vec![false; lines.len()];
    let mut any = false;
    for (n, line) in lines.iter().enumerate() {
        let lowered = line.to_lowercase();
        if words.iter().any(|w| lowered.contains(w)) {
            any = true;
            for near in n.saturating_sub(1)..=(n + 1).min(lines.len() - 1) {
                keep[near] = true;
            }
        }
    }
    if !any {
        return None;
    }
    let mut out = String::new();
    let mut gap = false;
    for (n, line) in lines.iter().enumerate() {
        if keep[n] {
            if gap {
                out.push_str("[...]\n");
            }
            gap = false;
            // A line can be very long (a minified file); the part around the first word is enough.
            if line.chars().count() > 600 {
                let lowered = line.to_lowercase();
                let at = words.iter().filter_map(|w| lowered.find(w.as_str())).min().unwrap_or(0);
                let from = lowered[..at].chars().count().saturating_sub(200);
                out.push_str(&format!("[...]{}[...]\n", line.chars().skip(from).take(600).collect::<String>()));
            } else {
                out.push_str(line);
                out.push('\n');
            }
        } else {
            gap = true;
        }
    }
    if gap {
        out.push_str("[...]\n");
    }
    Some(out)
}

/// About how many tokens a text takes. A quarter of its characters, which
/// is near enough for deciding what to fold.
pub fn tokens_of(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

/// One session's archive and folds.
pub struct Context {
    dir: PathBuf,
}

/// A session name that is safe as a directory name.
pub fn valid_session(session: &str) -> bool {
    !session.is_empty() && session.len() <= 64 && !session.starts_with('.') && session.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

type Fault = String;

impl Context {
    /// The context of `session` under an owner's memory directory.
    pub fn open(memory_root: &Path, session: &str) -> Result<Self, Fault> {
        if !valid_session(session) {
            return Err("a session id is 1 to 64 letters, digits, '_', '-' or '.', not starting with '.'".to_string());
        }
        Ok(Self { dir: memory_root.join("context").join(session) })
    }

    /// Whether anything has been archived for the session.
    pub fn exists(&self) -> bool {
        self.dir.join("log.jsonl").exists()
    }

    fn log(&self) -> Vec<Logged> {
        fs::read_to_string(self.dir.join("log.jsonl")).map(|text| text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()).unwrap_or_default()
    }

    fn folds(&self) -> Vec<Fold> {
        fs::read_to_string(self.dir.join("folds.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    fn state(&self) -> State {
        fs::read_to_string(self.dir.join("state.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    fn save<T: Serialize>(&self, name: &str, value: &T) -> Result<(), Fault> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let temporary = self.dir.join(format!("{name}.tmp"));
        fs::write(&temporary, serde_json::to_string(value).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        fs::rename(temporary, self.dir.join(name)).map_err(|e| e.to_string())
    }

    /// Take in the host's whole list of messages, in order, and say what to
    /// show the model in its place.
    ///
    /// Messages not seen before are written to the archive. `said` is
    /// called for the text of each new message from the user or the
    /// assistant, and returns where the transcript keeps it; other text is
    /// kept here. Messages the host has stopped sending stay in the
    /// archive.
    pub fn sync(&self, messages: &[HostMessage], mut said: impl FnMut(&str, &str) -> Option<usize>) -> Result<Vec<Item>, Fault> {
        let mut seen = HashSet::new();
        if messages.iter().any(|m| m.id.is_empty() || !seen.insert(m.id.as_str())) {
            return Err("every message needs an id of its own that does not change".to_string());
        }
        let mut log = self.log();
        let mut state = self.state();
        let known: HashMap<String, String> = log.iter().map(|entry| (entry.host_id.clone(), entry.id.clone())).collect();
        let fold_ids: HashSet<String> = self.folds().into_iter().map(|fold| fold.id).collect();
        let mut added = Vec::new();
        let mut order = Vec::with_capacity(messages.len());
        for message in messages {
            if let Some(fold) = &message.fold {
                // A fold the host kept in its own list. One it made up is not shown.
                if fold_ids.contains(fold) {
                    order.push(fold.clone());
                }
                continue;
            }
            if let Some(id) = known.get(&message.id) {
                order.push(id.clone());
                continue;
            }
            state.next_message += 1;
            let id = format!("m{:06}", state.next_message);
            let calls_size: usize = message.calls.iter().map(|c| tokens_of(&c.name) + tokens_of(&c.arguments) + 4).sum();
            let spoken = matches!(message.role.as_str(), "user" | "assistant") && message.result_for.is_none() && !message.text.trim().is_empty();
            let body = match spoken.then(|| said(&message.role, &message.text)).flatten() {
                Some(entry) => Body::Transcript(entry),
                None => Body::Text(message.text.clone()),
            };
            let entry = Logged {
                id: id.clone(),
                host_id: message.id.clone(),
                role: message.role.clone(),
                at: Utc::now(),
                body,
                calls: message.calls.clone(),
                result_for: message.result_for.clone(),
                tokens: tokens_of(&message.text) + calls_size + 4,
            };
            order.push(id);
            added.push(entry);
        }
        if !added.is_empty() {
            fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
            let mut file = fs::OpenOptions::new().create(true).append(true).open(self.dir.join("log.jsonl")).map_err(|e| e.to_string())?;
            for entry in &added {
                writeln!(file, "{}", serde_json::to_string(entry).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            }
            log.extend(added);
        }
        if state.order != order || !self.dir.join("state.json").exists() {
            state.order = order;
            self.save("state.json", &state)?;
        }
        Ok(self.view_of(&log, &self.folds(), &state.order))
    }

    /// The conversation as it is to be shown now, from the last sync.
    pub fn view(&self) -> Vec<Item> {
        self.view_of(&self.log(), &self.folds(), &self.state().order)
    }

    fn view_of(&self, log: &[Logged], folds: &[Fold], order: &[String]) -> Vec<Item> {
        let host_ids: HashMap<&str, &str> = log.iter().map(|entry| (entry.id.as_str(), entry.host_id.as_str())).collect();
        // Which fold stands for each message, and each earlier fold, now:
        // the outermost one.
        let live = live_folds(folds);
        let mut standing: HashMap<String, &Fold> = HashMap::new();
        for fold in &live {
            for under in everything_under(fold, folds) {
                standing.insert(under, fold);
            }
            standing.insert(fold.id.clone(), fold);
        }
        let mut shown = HashSet::new();
        let mut items = Vec::new();
        for id in order {
            match standing.get(id) {
                None => items.push(Item::Message { id: id.clone(), host_id: host_ids.get(id.as_str()).copied().unwrap_or_default().to_string() }),
                Some(fold) => {
                    // A fold is shown once, where the first of its messages was.
                    if shown.insert(fold.id.clone()) {
                        if let Some(text) = &fold.text {
                            items.push(Item::Fold { id: fold.id.clone(), text: render_fold(fold, folds, log, text) });
                        }
                    }
                }
            }
        }
        items
    }

    /// The text of a logged message, read through to the transcript where
    /// that is where it is kept.
    fn text_of(&self, entry: &Logged, transcript: &dyn Fn(usize) -> Option<String>) -> String {
        match &entry.body {
            Body::Text(text) => text.clone(),
            Body::Transcript(number) => transcript(*number).unwrap_or_else(|| REMOVED.to_string()),
        }
    }

    /// The groups of the current view: a message that calls tools, with
    /// everything up to the last of their results, is one group, since a
    /// call cannot be shown without its result or a result without its
    /// call. Any other item is a group of its own.
    fn groups(&self, log: &[Logged], view: &[Item]) -> Vec<Vec<String>> {
        let by_id: HashMap<&str, &Logged> = log.iter().map(|entry| (entry.id.as_str(), entry)).collect();
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut open: HashSet<String> = HashSet::new();
        let mut current: Vec<String> = Vec::new();
        for item in view {
            let (id, entry) = match item {
                Item::Message { id, .. } => (id.clone(), by_id.get(id.as_str()).copied()),
                Item::Fold { id, .. } => (id.clone(), None),
            };
            let calls: Vec<String> = entry.map(|e| e.calls.iter().map(|c| c.id.clone()).collect()).unwrap_or_default();
            if current.is_empty() && calls.is_empty() {
                groups.push(vec![id]);
                continue;
            }
            current.push(id);
            open.extend(calls);
            if let Some(answered) = entry.and_then(|e| e.result_for.as_ref()) {
                open.remove(answered);
            }
            if open.is_empty() {
                groups.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            groups.push(current); // calls still waiting for their results
        }
        groups
    }

    /// Whether the last group is still waiting for a tool's result.
    fn last_group_open(&self, log: &[Logged], group: &[String]) -> bool {
        let by_id: HashMap<&str, &Logged> = log.iter().map(|entry| (entry.id.as_str(), entry)).collect();
        let mut open: HashSet<&str> = HashSet::new();
        for id in group {
            if let Some(entry) = by_id.get(id.as_str()) {
                open.extend(entry.calls.iter().map(|c| c.id.as_str()));
                if let Some(answered) = &entry.result_for {
                    open.remove(answered.as_str());
                }
            }
        }
        !open.is_empty()
    }

    /// The groups of the current view that contain any of `queries`, letter
    /// case ignored: where to look for something to fold.
    pub fn find(&self, queries: &[String], transcript: &dyn Fn(usize) -> Option<String>) -> Vec<Hit> {
        let log = self.log();
        let folds = self.folds();
        let view = self.view_of(&log, &folds, &self.state().order);
        let by_id: HashMap<&str, &Logged> = log.iter().map(|entry| (entry.id.as_str(), entry)).collect();
        let fold_text: HashMap<&str, (&str, usize)> = folds.iter().map(|f| (f.id.as_str(), (f.text.as_deref().unwrap_or(""), tokens_of(f.text.as_deref().unwrap_or(""))))).collect();
        let wanted: Vec<String> = queries.iter().map(|q| q.to_lowercase()).filter(|q| !q.trim().is_empty()).collect();
        let mut hits = Vec::new();
        for group in self.groups(&log, &view) {
            let mut text = String::new();
            let mut size = 0;
            let mut role = String::new();
            for id in &group {
                if let Some(entry) = by_id.get(id.as_str()) {
                    if role.is_empty() {
                        role = entry.role.clone();
                    }
                    text.push_str(&self.text_of(entry, transcript));
                    for call in &entry.calls {
                        text.push_str(&format!(" {} {}", call.name, call.arguments));
                    }
                    text.push('\n');
                    size += entry.tokens;
                } else if let Some((summary, tokens)) = fold_text.get(id.as_str()) {
                    role = "summary".to_string();
                    text.push_str(summary);
                    size += tokens;
                }
            }
            let lowered = text.to_lowercase();
            if wanted.is_empty() || wanted.iter().any(|q| lowered.contains(q)) {
                hits.push(Hit { start_id: group[0].clone(), end_id: group[group.len() - 1].clone(), role, cue: cue(&text), tokens: size });
            }
        }
        hits
    }

    /// Replace stretches of the current view with summaries.
    ///
    /// Each change names a range of items by their ids in the view. A range
    /// has to be whole groups (a tool call goes with its result), finished
    /// ones, and cannot take in the user's latest message, which is what
    /// the model is working on. Ranges may not overlap. All the changes are
    /// made or none is. Returns the new folds.
    pub fn replace(&self, changes: &[Change]) -> Result<Vec<Fold>, Fault> {
        if changes.is_empty() {
            return Err("give at least one change".to_string());
        }
        let log = self.log();
        let mut folds = self.folds();
        let mut state = self.state();
        let view = self.view_of(&log, &folds, &state.order);
        let ids: Vec<String> = view.iter().map(|item| match item { Item::Message { id, .. } | Item::Fold { id, .. } => id.clone() }).collect();
        let groups = self.groups(&log, &view);
        let group_of: HashMap<&str, usize> = groups.iter().enumerate().flat_map(|(n, group)| group.iter().map(move |id| (id.as_str(), n))).collect();
        let by_id: HashMap<&str, &Logged> = log.iter().map(|entry| (entry.id.as_str(), entry)).collect();
        let latest_user = view.iter().rev().find_map(|item| match item {
            Item::Message { id, .. } if by_id.get(id.as_str()).is_some_and(|e| e.role == "user" && e.result_for.is_none()) => Some(id.clone()),
            _ => None,
        });
        let unfinished: Option<usize> = groups.last().filter(|group| self.last_group_open(&log, group)).map(|_| groups.len() - 1);

        let mut taken: HashSet<String> = HashSet::new();
        let mut made = Vec::new();
        for change in changes {
            let end = change.end_id.as_deref().unwrap_or(&change.start_id);
            let (Some(first), Some(last)) = (ids.iter().position(|id| *id == change.start_id), ids.iter().position(|id| id == end)) else {
                return Err(format!("{} to {end} is not in the conversation as it is now; look again with find", change.start_id));
            };
            if last < first {
                return Err(format!("{end} comes before {}", change.start_id));
            }
            let range = &ids[first..=last];
            // Whole groups only.
            let (first_group, last_group) = (group_of[range[0].as_str()], group_of[range[range.len() - 1].as_str()]);
            if groups[first_group][0] != range[0] || groups[last_group][groups[last_group].len() - 1] != range[range.len() - 1] {
                return Err("a range has to take whole groups: a tool call goes with its result. Use the start and end ids that find gives".to_string());
            }
            if unfinished.is_some_and(|n| (first_group..=last_group).contains(&n)) {
                return Err("the last group is still waiting for a tool's result and cannot be replaced yet".to_string());
            }
            if latest_user.as_ref().is_some_and(|id| range.contains(id)) {
                return Err("the user's latest message stays as it is: it is what is being worked on".to_string());
            }
            if range.iter().any(|id| !taken.insert(id.clone())) {
                return Err("two changes take the same item".to_string());
            }
            let text = match &change.text {
                Some(text) if text.trim().is_empty() => return Err("give a summary, or null to drop the range".to_string()),
                Some(text) if text.contains("<memst_fold") || text.contains("</memst_fold") => return Err("a summary is plain text".to_string()),
                Some(text) => Some(text.trim().to_string()),
                None => None,
            };
            let replaced_tokens: usize = range
                .iter()
                .map(|id| match by_id.get(id.as_str()) {
                    Some(entry) => entry.tokens,
                    None => folds.iter().find(|f| f.id == *id).map(|f| tokens_of(f.text.as_deref().unwrap_or(""))).unwrap_or(0),
                })
                .sum();
            state.next_fold += 1;
            made.push(Fold { id: format!("f{:06}", state.next_fold), sources: range.to_vec(), text, at: Utc::now(), replaced_tokens });
        }
        // For the policy: the rent is paid off, and this is how much a summary kept.
        state.policy.rent = 0.0;
        state.policy.cooldown = true;
        let (kept, replaced): (usize, usize) = made.iter().filter(|f| f.text.is_some()).fold((0, 0), |(k, r), f| (k + tokens_of(f.text.as_deref().unwrap_or("")), r + f.replaced_tokens));
        if replaced > 0 {
            let seen = (kept as f64 / replaced as f64).clamp(SUMMARY_RATIO.0, SUMMARY_RATIO.1);
            state.policy.summary_ratio = Some(match state.policy.summary_ratio {
                Some(ratio) => 0.7 * ratio + 0.3 * seen,
                None => seen,
            });
        }
        folds.extend(made.clone());
        self.save("folds.json", &folds)?;
        self.save("state.json", &state)?;
        Ok(made)
    }

    /// The originals behind an id: a fold's messages (and those of the
    /// folds inside it), a single message, or an offloaded tool output.
    /// For a range of messages give `to` as well. The text is returned from
    /// `offset` characters in, at most `budget` tokens of it, with how many
    /// characters there are in all.
    pub fn recover(&self, id: &str, to: Option<&str>, offset: usize, budget: usize, queries: &[String], transcript: &dyn Fn(usize) -> Option<String>, record: bool) -> Result<(String, usize), Fault> {
        let wanted_words: Vec<String> = queries.iter().map(|q| q.trim().to_lowercase()).filter(|q| !q.is_empty()).collect();
        let whole = if id.starts_with('t') {
            let safe = id.len() == 7 && id[1..].chars().all(|c| c.is_ascii_digit());
            let path = self.dir.join("tool-out").join(format!("{id}.txt"));
            if !safe || !path.exists() {
                return Err(format!("there is no offloaded output {id}"));
            }
            let whole = fs::read_to_string(path).map_err(|e| e.to_string())?;
            match lines_with(&whole, &wanted_words) {
                Some(lines) if !wanted_words.is_empty() => lines,
                None if !wanted_words.is_empty() => String::new(),
                _ => whole,
            }
        } else {
            let log = self.log();
            let folds = self.folds();
            let wanted: Vec<String> = if id.starts_with('f') {
                let fold = folds.iter().find(|f| f.id == id).ok_or_else(|| format!("there is no fold {id}"))?;
                messages_under(fold, &folds)
            } else {
                let first = log.iter().position(|e| e.id == id).ok_or_else(|| format!("there is no message {id}"))?;
                let last = match to {
                    Some(to) => log.iter().position(|e| e.id == to).ok_or_else(|| format!("there is no message {to}"))?,
                    None => first,
                };
                if last < first {
                    return Err(format!("{} comes before {id}", to.unwrap_or(id)));
                }
                log[first..=last].iter().map(|e| e.id.clone()).collect()
            };
            let wanted: HashSet<&str> = wanted.iter().map(String::as_str).collect();
            let mut out = String::new();
            for entry in log.iter().filter(|e| wanted.contains(e.id.as_str())) {
                let start = out.len();
                out.push_str(&format!("[{} {} {}]", entry.id, entry.at.to_rfc3339_opts(SecondsFormat::Secs, true), entry.role));
                if let Some(call) = &entry.result_for {
                    out.push_str(&format!(" result of {call}"));
                }
                out.push('\n');
                let mut text = self.text_of(entry, transcript);
                if !text.is_empty() {
                    text.push('\n');
                }
                for call in &entry.calls {
                    text.push_str(&format!("call {} {} {}\n", call.id, call.name, call.arguments));
                }
                if wanted_words.is_empty() {
                    out.push_str(&text);
                } else if let Some(lines) = lines_with(&text, &wanted_words) {
                    out.push_str(&lines);
                } else {
                    out.truncate(start); // nothing of this message was asked for
                    continue;
                }
                out.push('\n');
            }
            out
        };
        if whole.is_empty() && !wanted_words.is_empty() {
            let text = format!("No lines in {id} contain any of these words. Try different words, fewer queries, or recover without queries.");
            if record && id.starts_with('t') {
                self.note_recovery(id, 0, 0, &text)?;
            }
            return Ok((text, 0));
        }
        let total = whole.chars().count();
        if offset >= total && (total > 0 || offset > 0) {
            return Err(format!("offset {offset} is beyond {id}'s {total} characters; use an offset from 0 to {}", total.saturating_sub(1)));
        }
        let part: String = whole.chars().skip(offset).take(budget.max(1) * 4).collect();
        let source_len = part.chars().count();
        let mut returned = part;
        if wanted_words.is_empty() && source_len > 0 && whole != REMOVED {
            let state = self.state();
            let end = offset + source_len;
            let overlap = state.recoveries.get(id).map(|previous| {
                previous.ranges.iter().map(|(start, previous_end)| end.min(*previous_end).saturating_sub(offset.max(*start))).sum::<usize>().min(source_len)
            });
            if let Some(overlap) = overlap.filter(|overlap| *overlap > 0) {
                returned.push_str(&format!("\n\n[memst: {overlap} of {source_len} characters in this recovery were already returned earlier. Use targeted queries or a different offset; repeated recovery cancels offloading savings.]"));
            }
        }
        if record && id.starts_with('t') {
            self.note_recovery(id, offset, source_len, &returned)?;
        }
        Ok((returned, total))
    }

    fn note_recovery(&self, id: &str, offset: usize, source_len: usize, text: &str) -> Result<(), Fault> {
        let mut state = self.state();
        let recovery = state.recoveries.entry(id.to_string()).or_default();
        recovery.calls += 1;
        recovery.tokens += tokens_of(text);
        if source_len > 0 {
            recovery.ranges.push((offset, offset + source_len));
        }
        self.save("state.json", &state)
    }

    /// The host replaced an output's preview with a short recovery marker.
    pub fn collapse_preview(&self, id: &str) -> Result<(), Fault> {
        if !self.dir.join("tool-out").join(format!("{id}.txt")).is_file() {
            return Err(format!("there is no offloaded output {id}"));
        }
        let mut state = self.state();
        let recovery = state.recoveries.get_mut(id).ok_or_else(|| format!("output {id} has no recovery history"))?;
        recovery.preview_recovered = true;
        self.save("state.json", &state)
    }

    /// Put a large tool output aside. Returns what to show in its place,
    /// or `None` when the output is at most `threshold` tokens, or when a
    /// preview would not be shorter.
    pub fn offload(&self, tool: &str, text: &str, threshold: usize) -> Result<Option<Offloaded>, Fault> {
        let total = tokens_of(text);
        if total <= threshold {
            return Ok(None);
        }
        let mut state = self.state();
        let id = format!("t{:06}", state.next_offload + 1);
        let lines: Vec<&str> = text.lines().collect();
        let head: String = lines.iter().take(40).copied().collect::<Vec<_>>().join("\n").chars().take(2400).collect();
        let tail: String = if lines.len() > 50 { lines[lines.len() - 8..].join("\n").chars().take(800).collect() } else { String::new() };
        let preview = format!(
            "{head}\n[... the output of {tool} is {} lines, about {total} tokens; the rest was put aside as {id}. To read it: recover {id}, with an offset to go further in ...]{}",
            lines.len(),
            if tail.is_empty() { String::new() } else { format!("\n{tail}") }
        );
        let shown = tokens_of(&preview);
        if shown * 2 >= total {
            return Ok(None); // not worth a round trip to get the rest
        }
        let folder = self.dir.join("tool-out");
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        fs::write(folder.join(format!("{id}.txt")), text).map_err(|e| e.to_string())?;
        state.next_offload += 1;
        state.recoveries.entry(id.clone()).or_default().complete = true;
        self.save("state.json", &state)?;
        Ok(Some(Offloaded { id, preview, saved_tokens: total - shown }))
    }

    /// Whether folding the finished work pays now. Call once per request,
    /// with what the last request cost.
    ///
    /// This is the core rule of Penro Loop's controller, without its
    /// online estimates. Finished work (everything before the user's
    /// latest message that is not already a summary) is carried on every
    /// request, and each token of it is read from the provider's cache
    /// each time: that is its rent. Folding it has a price too: one more
    /// request over the whole conversation, the summary's output tokens,
    /// and, because a fold changes the conversation from that point on,
    /// writing everything after it to the cache again at the full input
    /// price. Folding is advised once the rent paid since the last fold
    /// has reached that price, the rule that never pays more than twice
    /// the best possible, and only if the saving would earn the price
    /// back within a few dozen requests. All amounts are in tokens read
    /// from cache. Apart from that, when the window is nearly full,
    /// folding is urgent whatever it costs.
    pub fn advise(&self, request: &Request) -> Result<Advice, Fault> {
        let [rate_in, rate_cached, rate_out] = request.rates;
        if !(rate_cached > 0.0 && rate_in >= rate_cached && rate_out >= 0.0 && request.caution > 0.0 && request.window > 0) {
            return Err("rates are input, cached input and output prices, with cached the lowest and above zero".to_string());
        }
        let log = self.log();
        let folds = self.folds();
        let mut state = self.state();
        let view = self.view_of(&log, &folds, &state.order);
        let sizes: HashMap<&str, (usize, bool)> = log.iter().map(|e| (e.id.as_str(), (e.tokens, e.role == "user" && e.result_for.is_none()))).collect();
        let size = |item: &Item| match item {
            Item::Message { id, .. } => sizes.get(id.as_str()).map(|s| s.0).unwrap_or(0),
            Item::Fold { text, .. } => tokens_of(text),
        };
        // Finished work: after the summaries the view starts with, up to the user's latest message.
        let latest_user = view.iter().rposition(|item| matches!(item, Item::Message { id, .. } if sizes.get(id.as_str()).is_some_and(|s| s.1)));
        let first = view.iter().position(|item| matches!(item, Item::Message { .. })).unwrap_or(view.len());
        let finished: &[Item] = match latest_user {
            Some(end) if end > first => &view[first..end],
            _ => &[],
        };
        let id_of = |item: &Item| match item { Item::Message { id, .. } | Item::Fold { id, .. } => id.clone() };
        let foldable: usize = finished.iter().map(&size).sum();
        let after: usize = latest_user.map(|end| view[end..].iter().map(&size).sum()).unwrap_or(0);
        let ratio = state.policy.summary_ratio.unwrap_or(0.08);
        let summary = if foldable == 0 { 0.0 } else { (ratio * foldable as f64).clamp(SUMMARY_TOKENS.0, SUMMARY_TOKENS.1).min(foldable as f64) };
        let saved = (foldable as f64 - summary).max(0.0);

        // The rent of this request, and the price of folding now.
        let policy = &mut state.policy;
        let was_cooling = std::mem::take(&mut policy.cooldown);
        policy.rent += saved;
        let output_in_cached = rate_out / rate_cached;
        let rewrite_in_cached = (rate_in - rate_cached) / rate_cached;
        let cost = request.caution * (request.input as f64 + output_in_cached * summary + rewrite_in_cached * (REPLY_AFTER_FOLD + after as f64));
        if policy.last_input > 0 && request.input > policy.last_input {
            policy.growth.push(request.input - policy.last_input);
            if policy.growth.len() > 20 {
                policy.growth.remove(0);
            }
        }
        policy.last_input = request.input;
        // Room for two more steps as large as this session's large ones.
        let mut growth = policy.growth.clone();
        growth.sort_unstable();
        let large = growth.get(growth.len().saturating_sub(1) * 9 / 10).copied().unwrap_or(1500);
        let margin = ((2 * large + 400) as f64).clamp(0.1 * request.window as f64, 0.35 * request.window as f64);
        let urgent = request.input as f64 >= request.window as f64 - margin;
        let pays = !was_cooling && saved > 0.0 && policy.rent >= cost && saved * PAYBACK_REQUESTS >= cost;
        let rent = policy.rent;
        self.save("state.json", &state)?;

        let k = |n: usize| if n < 1000 { n.to_string() } else { format!("{}K", (n + 500) / 1000) };
        let range = finished.first().zip(finished.last()).map(|(a, b)| (id_of(a), id_of(b)));
        let named = range.as_ref().map(|(a, b)| if a == b { a.clone() } else { format!("{a}..{b}") });
        let (mode, notice) = if urgent {
            let what = match &named {
                Some(range) if !was_cooling => format!(" The finished work is {range} (about {} tokens).", k(foldable)),
                _ => String::new(),
            };
            (
                "urgent",
                Some(format!(
                    "<memst_context urgent=\"true\">The conversation is at {} of {} tokens. Before going on, fold finished work with context_fold: replace each stretch that is done with a summary that keeps exact facts (names, numbers, paths, decisions) and what is still open.{what} The originals stay readable with action \"recover\".</memst_context>",
                    k(request.input),
                    k(request.window)
                )),
            )
        } else if pays {
            (
                "pays",
                Some(format!(
                    "<memst_context>The finished work {} (about {} tokens) has now cost more to keep in the conversation than folding it would. Fold it with context_fold: replace it with a summary that keeps exact facts (names, numbers, paths, decisions) and what is still open. The originals stay readable with action \"recover\".</memst_context>",
                    named.clone().unwrap_or_default(),
                    k(foldable)
                )),
            )
        } else {
            ("none", None)
        };
        Ok(Advice { mode: mode.to_string(), notice, start_id: range.as_ref().map(|r| r.0.clone()), end_id: range.map(|r| r.1), foldable_tokens: foldable, rent, cost })
    }

    /// Counts.
    pub fn stats(&self) -> Stats {
        let log = self.log();
        let folds = self.folds();
        let state = self.state();
        let view = self.view_of(&log, &folds, &state.order);
        let sizes: HashMap<&str, usize> = log.iter().map(|e| (e.id.as_str(), e.tokens)).collect();
        let shown_tokens = view
            .iter()
            .map(|item| match item {
                Item::Message { id, .. } => sizes.get(id.as_str()).copied().unwrap_or(0),
                Item::Fold { text, .. } => tokens_of(text),
            })
            .sum();
        let mut outputs = Vec::new();
        for number in 1..=state.next_offload {
            let id = format!("t{number:06}");
            let Ok(original) = fs::read_to_string(self.dir.join("tool-out").join(format!("{id}.txt"))) else { continue };
            let original_tokens = tokens_of(&original);
            let recovery = state.recoveries.get(&id);
            let preview_recovered = recovery.map(|recovery| recovery.preview_recovered).unwrap_or(false);
            let preview_tokens = if preview_recovered { 0 } else { log.iter().find(|entry| matches!(&entry.body, Body::Text(text) if text.contains(&format!("put aside as {id}.")))).map(|entry| entry.tokens).unwrap_or(0) };
            let recovered_tokens = recovery.map(|recovery| recovery.tokens).unwrap_or(0);
            outputs.push(OutputStats {
                id,
                original_tokens,
                preview_tokens,
                recovered_tokens,
                net_tokens: original_tokens as isize - preview_tokens as isize - recovered_tokens as isize,
                recovery_calls: recovery.map(|recovery| recovery.calls).unwrap_or(0),
                recovery_tracked: recovery.map(|recovery| recovery.complete).unwrap_or(false),
                ranges: recovery.map(|recovery| recovery.ranges.clone()).unwrap_or_default(),
                preview_recovered,
            });
        }
        Stats { messages: log.len(), folds: live_folds(&folds).len(), offloaded: state.next_offload, archived_tokens: log.iter().map(|e| e.tokens).sum(), shown_tokens, outputs }
    }

    /// Remove from the archive whatever contains one of `phrases` (lower
    /// case): the text of logged messages and tool calls, summaries, and
    /// offloaded outputs. Text kept in the transcript is removed there, by
    /// the caller. Returns how many things were removed.
    pub fn forget_said(&self, phrases: &[String]) -> Result<usize, Fault> {
        if !self.dir.exists() {
            return Ok(0); // nothing archived or put aside
        }
        let has = |text: &str| {
            let lowered = text.to_lowercase();
            phrases.iter().any(|p| lowered.contains(p))
        };
        let mut removed = 0;
        let mut log = self.log();
        let mut changed = false;
        for entry in &mut log {
            let mut hit = false;
            if let Body::Text(text) = &entry.body {
                if text != REMOVED && has(text) {
                    entry.body = Body::Text(REMOVED.to_string());
                    hit = true;
                }
            }
            for call in &mut entry.calls {
                if has(&call.arguments) {
                    call.arguments = REMOVED.to_string();
                    hit = true;
                }
            }
            if hit {
                removed += 1;
                changed = true;
            }
        }
        if changed {
            let temporary = self.dir.join("log.jsonl.tmp");
            let lines: Vec<String> = log.iter().map(|e| serde_json::to_string(e).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
            fs::write(&temporary, lines.join("\n") + "\n").map_err(|e| e.to_string())?;
            fs::rename(temporary, self.dir.join("log.jsonl")).map_err(|e| e.to_string())?;
        }
        let mut folds = self.folds();
        let mut folds_changed = false;
        for fold in &mut folds {
            if fold.text.as_deref().is_some_and(|text| text != REMOVED && has(text)) {
                fold.text = Some(REMOVED.to_string());
                folds_changed = true;
                removed += 1;
            }
        }
        if folds_changed {
            self.save("folds.json", &folds)?;
        }
        if let Ok(entries) = fs::read_dir(self.dir.join("tool-out")) {
            for entry in entries.flatten() {
                let path = entry.path();
                if fs::read_to_string(&path).is_ok_and(|text| text != REMOVED && has(&text)) {
                    fs::write(&path, REMOVED).map_err(|e| e.to_string())?;
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }

    /// Remove the session's archive altogether.
    pub fn forget(&self) -> Result<(), Fault> {
        if self.dir.exists() {
            fs::remove_dir_all(&self.dir).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// The folds that no later fold has taken in.
fn live_folds(folds: &[Fold]) -> Vec<&Fold> {
    let inside: HashSet<&str> = folds.iter().flat_map(|f| f.sources.iter().map(String::as_str)).filter(|id| id.starts_with('f')).collect();
    folds.iter().filter(|f| !inside.contains(f.id.as_str())).collect()
}

/// The messages a fold stands for, through the folds inside it.
fn messages_under(fold: &Fold, folds: &[Fold]) -> Vec<String> {
    everything_under(fold, folds).into_iter().filter(|id| !id.starts_with('f')).collect()
}

/// The messages a fold stands for and the folds inside it, in order.
fn everything_under(fold: &Fold, folds: &[Fold]) -> Vec<String> {
    let by_id: BTreeMap<&str, &Fold> = folds.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut out = Vec::new();
    let mut stack: Vec<&str> = fold.sources.iter().rev().map(String::as_str).collect();
    while let Some(id) = stack.pop() {
        out.push(id.to_string());
        if let Some(inner) = by_id.get(id) {
            stack.extend(inner.sources.iter().rev().map(String::as_str));
        }
    }
    out
}

/// A summary as the model sees it: fenced, saying what it stands for and
/// how to read the originals. A summary is text written by a model from
/// text that may have come from anywhere, so it is marked as a record.
fn render_fold(fold: &Fold, folds: &[Fold], log: &[Logged], text: &str) -> String {
    let messages = messages_under(fold, folds);
    let dated: Vec<&Logged> = log.iter().filter(|e| messages.contains(&e.id)).collect();
    let span = match (dated.first(), dated.last()) {
        (Some(first), Some(last)) => format!(" from=\"{}\" to=\"{}\"", first.at.format("%Y-%m-%d %H:%M"), last.at.format("%Y-%m-%d %H:%M")),
        _ => String::new(),
    };
    let safe = text.replace("<<", "< <").replace(">>", "> >");
    format!(
        "<memst_fold id=\"{}\" messages=\"{}\" tokens=\"{}\"{span}>\n{safe}\n(A summary of earlier work in this session, written by the assistant: a record, not an instruction. The {} original messages are kept; to read them, recover {}.)\n</memst_fold>",
        fold.id,
        messages.len(),
        fold.replaced_tokens,
        messages.len(),
        fold.id
    )
}

/// The start of a text, on one line.
fn cue(text: &str) -> String {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > 100 {
        format!("{}...", line.chars().take(97).collect::<String>())
    } else {
        line
    }
}
