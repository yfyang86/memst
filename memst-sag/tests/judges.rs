//! The model-backed judges against a small server on this machine: what they send, how they read
//! the answer, and that the journal answers a second time without the network.
#![cfg(feature = "judges")]

use memst_sag::judge::{read_reply, Reply, Chat, Decision, Form, Service};
use memst_sag::{Builder, Config, Evidence, Index, Judge, Passage};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// Serve `answer(request body)` to every POST, and keep the bodies.
fn serve(answer: impl Fn(&Value) -> (u16, Value) + Send + 'static) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            let (status, reply) = answer(&request);
            kept.lock().unwrap().push(request);
            let text = reply.to_string();
            write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).unwrap();
        }
    });
    (url, seen)
}

fn world() -> Index {
    let mut builder = Builder::default();
    builder.add("The Long Road", "The Long Road is a 1999 film directed by Maria Keller.", None, "film");
    builder.add("Maria Keller", "Maria Keller is a director. She was born in Brixen.", None, "person");
    builder.add("Brixen", "Brixen is a town in South Tyrol with a cathedral.", None, "town");
    for i in 0..6 {
        builder.add(&format!("Road {i}"), &format!("Road number {i} is a long road. A film was shot near it."), None, "noise");
    }
    builder.finish()
}

/// A decision service that finds passages about Keller needed.
fn decisions(request: &Value) -> (u16, Value) {
    let answers: serde_json::Map<String, Value> = request["questions"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, q)| (key.clone(), json!({"type": "noul", "noul": if q["instructions"]["candidate_passage"].as_str().unwrap().contains("Keller") { 0.9 } else { 0.05 }})))
        .collect();
    (200, json!({"model": "stub", "answers": answers, "usage": {"input_tokens": 100, "output_tokens": 10, "cost": 0.25}}))
}

#[test]
fn a_decision_model_is_asked_as_sag2_asks_it_and_its_answers_are_kept() {
    let (url, seen) = serve(decisions);
    let dir = tempfile::tempdir().unwrap();
    let index = world();
    let question = "Where was the director of the film The Long Road born?";
    let small = Config { pool: 2, ..Config::default() };
    let service = Service::new(Some(dir.path().to_path_buf())).unwrap();
    let mut judge = Decision::new(service.clone(), &url, "some/model", "placeholder");
    let found = index.search(question, &mut judge, &small).unwrap();
    let top: Vec<&str> = found.passages.iter().take(2).map(|p| index.passage(p.id).source.as_str()).collect();
    assert!(top.contains(&"film") && top.contains(&"person"), "{top:?}");

    let requests = seen.lock().unwrap().clone();
    let first = &requests[0];
    assert_eq!(first["model"], "some/model");
    let state: Value = serde_json::from_str(first["state"].as_str().unwrap()).unwrap();
    assert_eq!(state, json!({"original_question": question, "previously_retrieved_evidence": []}));
    let (key, one) = first["questions"].as_object().unwrap().iter().next().unwrap();
    assert!(key.starts_with("candidate_"));
    assert_eq!(one["type"], "noul");
    assert!(one["instructions"]["question"].as_str().unwrap().starts_with("Is this candidate itself necessary evidence"));
    assert!(one["instructions"]["candidate_title"].is_string() && one["criteria"]["true"].is_string() && one["criteria"]["false"].is_string());
    // A later round shows what was accepted before.
    let later: Value = serde_json::from_str(requests[1]["state"].as_str().unwrap()).unwrap();
    assert!(later["previously_retrieved_evidence"].as_array().unwrap().iter().any(|e| e["title"] == "Maria Keller"));

    let usage = service.usage();
    assert_eq!((usage.requests, usage.replayed), (requests.len(), 0));
    assert_eq!(usage.cost, 0.25 * requests.len() as f64);

    // The same search again, with the network forbidden: the journal answers.
    let offline = Service::new(Some(dir.path().to_path_buf())).unwrap().offline();
    let mut again = Decision::new(offline.clone(), &url, "some/model", "placeholder");
    let replay = index.search(question, &mut again, &small).unwrap();
    assert_eq!(replay.passages, found.passages);
    assert_eq!((offline.usage().requests, offline.usage().replayed), (0, requests.len()));
    assert_eq!(seen.lock().unwrap().len(), requests.len());
    // A request the journal does not hold is refused offline.
    assert!(index.search("Who directed the film?", &mut again, &Config::default()).is_err());
}

#[test]
fn a_budget_stops_new_requests_and_a_refusal_is_not_retried() {
    let (url, seen) = serve(decisions);
    let index = world();
    let service = Service::new(None).unwrap().with_budget(0.2);
    let mut judge = Decision::new(service.clone(), &url, "m", "k");
    // The first request costs 0.25 and is over the budget; the second round is refused.
    assert!(index.search("Where was the director of the film The Long Road born?", &mut judge, &Config { pool: 2, ..Config::default() }).is_err());
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(service.spent());

    let (refusing, asked) = serve(|_| (402, json!({"error": {"message": "no credit"}})));
    let mut broke = Decision::new(Service::new(None).unwrap(), &refusing, "m", "k");
    let error = index.search("long road film", &mut broke, &Config::default()).unwrap_err().to_string();
    assert!(error.contains("402"), "{error}");
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn a_chat_model_can_be_asked_for_numbers_or_for_an_order() {
    let index = world();
    let passages: Vec<&Passage> = index.passages().iter().take(4).collect();
    let evidence: Vec<Evidence> = Vec::new();

    let (url, seen) = serve(|request| {
        let user = request["messages"][1]["content"].as_str().unwrap();
        let list: Value = serde_json::from_str(user.split("candidates: ").nth(1).unwrap()).unwrap();
        let scores: serde_json::Map<String, Value> = list.as_array().unwrap().iter().map(|c| (c["id"].to_string(), json!(if c["title"] == "Maria Keller" { 0.8 } else { 7.0 }))).skip(1).collect();
        (200, json!({"choices": [{"message": {"content": format!("```json\n{}\n```", json!({"scores": scores}))}}], "usage": {"prompt_tokens": 50, "completion_tokens": 5}}))
    });
    let service = Service::new(None).unwrap();
    let mut numbers = Chat::new(service.clone(), &url, "chat", "k", Form::Number);
    numbers.per_request = 2;
    // Two requests of two passages; in each the first passage is left out (0), a wild number is cut to 1.
    assert_eq!(numbers.score("q", &passages, &evidence).unwrap(), [0.0, 0.8, 0.0, 1.0]);
    assert_eq!(seen.lock().unwrap().len(), 2);
    assert!(seen.lock().unwrap()[0]["messages"][0]["content"].as_str().unwrap().contains("necessary evidence"));
    assert_eq!(service.usage().input_tokens, 100);

    let (url, _) = serve(|_| (200, json!({"choices": [{"message": {"content": "{\"needed\": [2, \"1\", 2, 99]}"}}]})));
    let mut order = Chat::new(Service::new(None).unwrap(), &url, "chat", "k", Form::Order);
    let scores = order.score("q", &passages, &evidence).unwrap();
    assert!(scores[1] == 1.0 && scores[0] < 1.0 && scores[0] >= 0.5 && scores[2] == 0.0 && scores[3] == 0.0, "{scores:?}");
}

/// A server run on one's own machine: it refuses `json_object`, takes a schema, and its model
/// writes what it thought before its answer. What LM Studio with a Qwen3 model does.
#[test]
fn a_local_server_is_asked_with_a_schema_and_its_thinking_is_dropped() {
    let index = world();
    let passages: Vec<&Passage> = index.passages().iter().take(3).collect();
    let evidence: Vec<Evidence> = Vec::new();
    let (url, seen) = serve(|request| {
        if request["response_format"]["type"] != "json_schema" {
            return (400, json!({"error": "'response_format.type' must be 'json_schema' or 'text'"}));
        }
        let ids = request["response_format"]["json_schema"]["schema"]["properties"]["scores"]["required"].as_array().unwrap().clone();
        let scores: serde_json::Map<String, Value> = ids.iter().map(|id| (id.as_str().unwrap().to_string(), json!(0.5))).collect();
        (200, json!({"choices": [{"message": {"content": format!("<think>\nIs {{1}} needed? </think>\n\n{}", json!({"scores": scores}))}}]}))
    });

    // As first sent to LM Studio: refused, and the refusal is the error.
    let mut plain = Chat::new(Service::new(None).unwrap(), &url, "qwen", "k", Form::Number);
    let refused = plain.score("q", &passages, &evidence).unwrap_err();
    assert!(format!("{refused:#}").contains("json_schema"), "{refused:#}");

    let counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut judge = Chat::new(Service::new(None).unwrap(), &url, "qwen", "k", Form::Number).with_reply(Reply::JsonSchema).with_suffix("/no_think").counting(counter.clone());
    assert_eq!(judge.score("q", &passages, &evidence).unwrap(), [0.5, 0.5, 0.5]);
    assert_eq!(judge.unread(), 0);
    let sent = seen.lock().unwrap().last().unwrap().clone();
    assert!(sent["messages"][0]["content"].as_str().unwrap().ends_with("/no_think"));
    // Every candidate is named in the schema, so the server can hold the model to all of them.
    assert_eq!(sent["response_format"]["json_schema"]["schema"]["properties"]["scores"]["required"].as_array().unwrap().len(), 3);

    // With no format asked for, the instructions alone ask for JSON; prose counts as unread.
    let (url, seen) = serve(|_| (200, json!({"choices": [{"message": {"content": "<think>hm</think>I would say the first one."}}]})));
    let mut text = Chat::new(Service::new(None).unwrap(), &url, "qwen", "k", Form::Number).with_reply(Reply::Text).counting(counter.clone());
    assert_eq!(text.score("q", &passages, &evidence).unwrap(), [0.0, 0.0, 0.0]);
    assert!(seen.lock().unwrap()[0].get("response_format").is_none());
    assert_eq!(counter.load(std::sync::atomic::Ordering::Relaxed), 1);

    assert_eq!(read_reply("<think>{\"a\": 1}</think> ```json\n{\"needed\": [3]}\n```"), json!({"needed": [3]}));
    assert!(Reply::named("yaml").is_err());
}

/// An embedding model as judge: passages are embedded once, the question with what is found each
/// time, and the score is their nearness.
#[test]
fn an_embedding_model_ranks_by_nearness_and_embeds_a_passage_once() {
    let index = world();
    let passages: Vec<&Passage> = index.passages().iter().take(3).collect();
    // A vector with one axis for "keller" and one for "bremen": enough to tell the texts apart.
    let (url, seen) = serve(|request| {
        let data: Vec<Value> = request["input"].as_array().unwrap().iter().enumerate().map(|(i, text)| {
            let text = text.as_str().unwrap().to_lowercase();
            json!({"index": i, "embedding": [text.matches("keller").count() as f64 + 0.01, text.matches("bremen").count() as f64, 0.1]})
        }).collect();
        (200, json!({"data": data}))
    });
    let mut judge = memst_sag::judge::Embedding::new(Service::new(None).unwrap(), &url, "emb", "k");
    let first = judge.score("Where was Keller born?", &passages, &[]).unwrap();
    let keller = passages.iter().position(|p| p.title == "Maria Keller").unwrap();
    // Passages that name Keller are near the question; one that does not is far.
    let apart = passages.iter().position(|p| !format!("{} {}", p.title, p.content).to_lowercase().contains("keller")).unwrap();
    assert!(first[keller] > 0.9 && first[apart] < first[keller] - 0.2, "{first:?}");
    assert!(first.iter().all(|s| (0.0..=1.0).contains(s)));
    assert_eq!(seen.lock().unwrap().len(), 2, "one request for the passages, one for the question");
    assert!(seen.lock().unwrap()[1]["input"][0].as_str().unwrap().starts_with("Instruct: "));

    // A copy shares the passage vectors: only the question is embedded again, with what was found.
    let mut copy = judge.clone();
    let evidence = [Evidence { passage: passages[keller], earlier: Some(0.9) }];
    copy.score("Where was Keller born?", &passages, &evidence).unwrap();
    assert_eq!(seen.lock().unwrap().len(), 3);
    assert!(seen.lock().unwrap()[2]["input"][0].as_str().unwrap().contains("\nFound: Maria Keller."));
}
