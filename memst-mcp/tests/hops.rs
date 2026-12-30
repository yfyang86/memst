//! Search in several hops, behind the memory tools.

use memst_mcp::service::{Found, Hops, Layer, MemoryService};
use memst_mcp::{Scope, WritePolicy};
use memst_sag::{Config, Evidence, Passage};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn open(path: &Path) -> MemoryService {
    MemoryService::open(path, Scope::new("alice", false).unwrap(), WritePolicy::default()).unwrap()
}

/// A judge that accepts the entries holding any of `words`, and counts what it was shown.
fn accepting(words: &'static [&'static str], seen: Arc<AtomicUsize>) -> Hops {
    Hops {
        judge: Arc::new(move || {
            let seen = seen.clone();
            Box::new(move |_: &str, candidates: &[&Passage], _: &[Evidence]| {
                seen.fetch_add(candidates.len(), Ordering::SeqCst);
                Ok(candidates.iter().map(|p| if words.iter().any(|w| p.content.contains(w)) { 0.9 } else { 0.02 }).collect())
            })
        }),
        config: Config { pool: 4, seeds: 2, ..Config::default() },
        floor: 0.1,
        spent: None,
    }
}

fn said(memory: &MemoryService) {
    memory.record("s1", "user", "My sister Odalys is moving in with her partner Thibault next month.").unwrap();
    memory.record("s1", "assistant", "That sounds like a big step for Odalys.").unwrap();
    for i in 0..12 {
        memory.record("s2", "user", &format!("Reminder {i}: my sister called about dinner and the garden fence.")).unwrap();
    }
    memory.record("s3", "user", "Thibault repairs violins in Cremona; he trained as luthier there.").unwrap();
}

fn texts(memory: &MemoryService, query: &str) -> Vec<String> {
    memory.search(query, 10, Layer::Transcripts).unwrap().into_iter().filter_map(|hit| match hit.found { Found::Turn(turn) => Some(turn.text), _ => None }).collect()
}

#[test]
fn an_entry_that_shares_no_word_with_the_question_is_found_through_another() {
    let dir = tempfile::tempdir().unwrap();
    let question = "What does the partner of my sister do for a living?";
    let plain = open(dir.path());
    said(&plain);
    // By word alone the entry about the luthier cannot be found: it has none of the question's words.
    assert!(!texts(&plain, question).iter().any(|t| t.contains("luthier")));

    let seen = Arc::new(AtomicUsize::new(0));
    let memory = open(dir.path()).with_hops(accepting(&["Thibault"], seen.clone()));
    let found = texts(&memory, question);
    assert!(found.iter().any(|t| t.contains("luthier")), "{found:?}");
    assert!(found.iter().any(|t| t.contains("moving in")));
    // What the judge refused is left out.
    assert!(!found.iter().any(|t| t.contains("Reminder")), "{found:?}");
    assert!(seen.load(Ordering::SeqCst) > 0);

    // The audit log has the counts of the search and none of its words.
    let log = std::fs::read_to_string(memory.audit_path()).unwrap();
    let line = log.lines().rev().find(|l| l.contains("search_hops")).unwrap();
    assert!(line.contains("rounds") && line.contains("judgments"), "{line}");
    assert!(!line.to_lowercase().contains("thibault") && !line.contains("luthier"), "{line}");
}

#[test]
fn what_was_forgotten_is_not_found_and_not_shown_to_the_judge() {
    let dir = tempfile::tempdir().unwrap();
    let shown = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let kept = shown.clone();
    let hops = Hops {
        judge: Arc::new(move || {
            let kept = kept.clone();
            Box::new(move |_: &str, candidates: &[&Passage], _: &[Evidence]| {
                kept.lock().unwrap().extend(candidates.iter().map(|p| p.content.clone()));
                Ok(vec![0.9; candidates.len()])
            })
        }),
        config: Config::default(),
        floor: 0.1,
        spent: None,
    };
    let memory = open(dir.path()).with_hops(hops);
    said(&memory);
    assert!(texts(&memory, "Where does Thibault work?").iter().any(|t| t.contains("Cremona")));
    memory.forget_said(&["Cremona".to_string()]).unwrap();
    shown.lock().unwrap().clear();
    let after = texts(&memory, "Where does Thibault work?");
    assert!(!after.iter().any(|t| t.contains("Cremona")), "{after:?}");
    assert!(!shown.lock().unwrap().iter().any(|t| t.contains("Cremona")));
}

#[test]
fn a_judge_that_fails_leaves_plain_search_and_a_line_in_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let hops = Hops {
        judge: Arc::new(|| Box::new(|_: &str, _: &[&Passage], _: &[Evidence]| -> anyhow::Result<Vec<f64>> { anyhow::bail!("the judge is away") })),
        config: Config::default(),
        floor: 0.1,
        spent: None,
    };
    let memory = open(dir.path()).with_hops(hops);
    said(&memory);
    let found = texts(&memory, "Where does Thibault work as a luthier?");
    assert!(found.iter().any(|t| t.contains("Cremona")), "{found:?}");
    let log = std::fs::read_to_string(memory.audit_path()).unwrap();
    assert!(log.contains("fell back to plain search: the judge is away"), "{log}");
}

#[test]
fn when_the_judge_accepts_nothing_a_few_entries_still_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let memory = open(dir.path()).with_hops(accepting(&["nothing has this"], Arc::new(AtomicUsize::new(0))));
    said(&memory);
    assert_eq!(texts(&memory, "my sister and the garden fence").len(), 3);
}

#[test]
fn the_past_is_searched_as_it_stood_and_without_what_was_forgotten_since() {
    let dir = tempfile::tempdir().unwrap();
    let shown = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let kept = shown.clone();
    let hops = Hops {
        judge: Arc::new(move || {
            let kept = kept.clone();
            Box::new(move |_: &str, candidates: &[&Passage], _: &[Evidence]| {
                kept.lock().unwrap().extend(candidates.iter().map(|p| p.content.clone()));
                Ok(vec![0.9; candidates.len()])
            })
        }),
        config: Config::default(),
        floor: 0.1,
        spent: None,
    };
    let memory = open(dir.path()).with_hops(hops);
    let pause = || std::thread::sleep(std::time::Duration::from_millis(1100));
    let deploys = memory.write("The team deploys on Thursdays.", "semantic", &[]).unwrap().id;
    let door = memory.write("The door code for the team room is 48151.", "semantic", &[]).unwrap().id;
    pause();
    let then = chrono::Utc::now();
    pause();
    memory.update(deploys, "The team deploys on Mondays.").unwrap();
    memory.forget(door).unwrap();

    let past = memory.search_as_of("When does the team deploy?", then, 10).unwrap().unwrap();
    let bodies: Vec<_> = past.notes.iter().map(|n| n.body.as_str()).collect();
    assert_eq!(bodies, ["The team deploys on Thursdays."]);
    let seen = shown.lock().unwrap();
    assert!(seen.iter().any(|t| t.contains("Thursdays")) && !seen.iter().any(|t| t.contains("Mondays")));
    // Forgetting reaches the past: the judge is not shown what was forgotten since.
    assert!(!seen.iter().any(|t| t.contains("48151")), "{seen:?}");
}

/// A judge with a say on the whole result.
struct Sure(f64);
impl memst_sag::Judge for Sure {
    fn score(&mut self, _: &str, candidates: &[&Passage], _: &[Evidence]) -> anyhow::Result<Vec<f64>> {
        Ok(vec![0.6; candidates.len()])
    }
    fn enough(&mut self, _: &str, _: &[&Passage]) -> anyhow::Result<Option<f64>> {
        Ok(Some(self.0))
    }
}

#[tokio::test]
async fn a_result_the_judge_did_not_find_enough_is_given_with_a_warning() {
    use memst_mcp::{McpAdapter, McpContent, McpToolCall};
    async fn call(adapter: &McpAdapter, name: &str, arguments: serde_json::Value) -> String {
        let result = adapter.handle_tool_call(McpToolCall { name: name.to_string(), arguments }).await;
        let McpContent::Text { text } = &result.content[0] else { panic!("expected text") };
        text.clone()
    }
    let ask = |sure: f64| async move {
        let dir = tempfile::tempdir().unwrap();
        let hops = Hops { judge: Arc::new(move || Box::new(Sure(sure))), config: Config { gate: Some(memst_sag::Gate::default()), ..Config::default() }, floor: 0.1, spent: None };
        let memory = Arc::new(open(dir.path()).with_hops(hops));
        said(&memory);
        let adapter = McpAdapter::connected(memory.clone());
        let found = call(&adapter, "memory_search", serde_json::json!({"query": "Where does Thibault work?", "scope": "transcripts"})).await;
        let read = call(&adapter, "memory_read", serde_json::json!({"query": "Where does Thibault work?", "scope": "transcripts"})).await;
        let log = std::fs::read_to_string(memory.audit_path()).unwrap();
        (found, read, log)
    };
    let (found, read, log) = ask(0.05).await;
    assert!(found.contains("could not confirm") && read.contains("could not confirm"), "{found}");
    assert!(log.contains("verdict: lacking"));
    let (found, read, log) = ask(0.95).await;
    assert!(!found.contains("could not confirm") && !read.contains("could not confirm"));
    assert!(log.contains("verdict: enough") && log.contains("ended early: the judge found the passages enough"), "{log}");
}
