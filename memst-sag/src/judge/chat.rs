//! A chat model as judge, for where no decision model is at hand.
//!
//! A chat model's stated probabilities are poorly calibrated, so there are two ways to ask.
//! [`Form::Number`] asks for a number per passage. [`Form::Order`] asks only which passages are
//! needed and in what order, and turns the place in that order into a score; it asks less of the
//! model and, in SAG2's own comparison, loses less.

use super::{state, Service, CRITERION, FALSE, TRUE};
use crate::index::Passage;
use crate::search::{Evidence, Judge};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// How the model is asked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Form {
    /// A number from 0 to 1 for every passage, a few passages per request.
    Number,
    /// The needed passages, best first, all passages in one request.
    Order,
}

/// How the model is told to reply. Servers differ in what they accept: DeepSeek and OpenAI take
/// `json_object`; LM Studio refuses it and takes `json_schema`; some take neither.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Reply {
    /// `response_format: {"type": "json_object"}`. The default, and what the committed journals hold.
    #[default]
    JsonObject,
    /// `response_format` with a schema that names every candidate, so the server can hold the
    /// model to it.
    JsonSchema,
    /// No `response_format`: the instructions alone ask for JSON.
    Text,
}

impl Reply {
    /// `json-object`, `json-schema` or `text`.
    pub fn named(name: &str) -> Result<Reply> {
        match name {
            "json-object" | "json_object" => Ok(Reply::JsonObject),
            "json-schema" | "json_schema" => Ok(Reply::JsonSchema),
            "text" | "none" => Ok(Reply::Text),
            other => anyhow::bail!("unknown reply format {other}: json-object, json-schema or text"),
        }
    }
}

/// The JSON object in a model's reply: what a thinking model wrote in `<think>` is dropped, and
/// what stands around the object (a code fence, a sentence) is ignored. `Null` if there is none.
pub fn read_reply(text: &str) -> Value {
    let mut rest = text;
    while let Some(end) = rest.find("</think>") {
        rest = &rest[end + "</think>".len()..];
    }
    let from = rest.find('{').unwrap_or(0);
    let to = rest.rfind('}').map(|at| at + 1).unwrap_or(rest.len());
    serde_json::from_str(&rest[from..to.max(from)]).unwrap_or(Value::Null)
}

/// A judge backed by a chat model behind the OpenAI-style interface.
#[derive(Clone)]
pub struct Chat {
    service: Service,
    url: String,
    model: String,
    key: String,
    form: Form,
    /// How many passages one request holds when a number is asked for each.
    pub per_request: usize,
    reply: Reply,
    /// Added to the end of the instructions, e.g. `/no_think` for a Qwen3 model.
    suffix: String,
    /// Replies that held no JSON object; their passages counted as not needed.
    unread: Arc<AtomicUsize>,
}

impl Chat {
    /// A chat judge. `url` is the full address of the completions endpoint.
    pub fn new(service: Service, url: &str, model: &str, key: &str, form: Form) -> Chat {
        Chat { service, url: url.to_string(), model: model.to_string(), key: key.to_string(), form, per_request: 25, reply: Reply::default(), suffix: String::new(), unread: Arc::default() }
    }

    /// Ask the server for this kind of reply.
    pub fn with_reply(mut self, reply: Reply) -> Chat {
        self.reply = reply;
        self
    }

    /// Add text to the end of the instructions, such as `/no_think`.
    pub fn with_suffix(mut self, suffix: &str) -> Chat {
        self.suffix = suffix.to_string();
        self
    }

    /// Count unreadable replies in `counter`, which copies of this judge share.
    pub fn counting(mut self, counter: Arc<AtomicUsize>) -> Chat {
        self.unread = counter;
        self
    }

    /// How many replies held no JSON object.
    pub fn unread(&self) -> usize {
        self.unread.load(Ordering::Relaxed)
    }

    fn ask(&self, question: &str, candidates: &[&Passage], evidence: &[Evidence]) -> Result<Value> {
        let listed: Vec<Value> = candidates.iter().map(|p| if p.heading.is_empty() { json!({"id": p.id, "title": p.title, "passage": p.content}) } else { json!({"id": p.id, "title": p.title, "heading": p.heading, "passage": p.content}) }).collect();
        let wanted = match self.form {
            Form::Number => "Answer with one JSON object: {\"scores\": {\"<id>\": <number from 0 to 1>, ...}} with every candidate id. \
1 means the first description certainly holds, 0 that the second certainly does.",
            Form::Order => "Answer with one JSON object: {\"needed\": [<id>, ...]} listing only the candidates for which the first description holds, \
the most certainly needed first. Leave out every candidate for which the second holds. The list may be empty.",
        };
        let mut system = format!("You judge passages as evidence for a question.\n\n{CRITERION}\n\nFirst description (needed): {TRUE}\nSecond description (not needed): {FALSE}\n\n{wanted}");
        if !self.suffix.is_empty() {
            system.push_str(&self.suffix);
        }
        let user = format!("state: {}\n\ncandidates: {}", state(question, evidence), serde_json::to_string(&listed)?);
        let mut body = json!({"model": self.model, "temperature": 0, "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]});
        match self.reply {
            Reply::JsonObject => body["response_format"] = json!({"type": "json_object"}),
            Reply::JsonSchema => {
                let schema = match self.form {
                    Form::Number => {
                        let ids: Vec<String> = candidates.iter().map(|p| p.id.to_string()).collect();
                        let each: serde_json::Map<String, Value> = ids.iter().map(|id| (id.clone(), json!({"type": "number"}))).collect();
                        json!({"type": "object", "properties": {"scores": {"type": "object", "properties": each, "required": ids, "additionalProperties": false}}, "required": ["scores"], "additionalProperties": false})
                    }
                    Form::Order => json!({"type": "object", "properties": {"needed": {"type": "array", "items": {"type": "integer"}}}, "required": ["needed"], "additionalProperties": false}),
                };
                body["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "judgment", "strict": true, "schema": schema}});
            }
            Reply::Text => {}
        }
        let answer = self.service.post(&self.url, &self.key, &serde_json::to_string(&body)?)?;
        let text = answer["choices"][0]["message"]["content"].as_str().context("the chat model gave no text")?;
        let read = read_reply(text);
        if !read.is_object() {
            self.unread.fetch_add(1, Ordering::Relaxed);
        }
        Ok(read)
    }
}

impl Judge for Chat {
    fn score(&mut self, question: &str, candidates: &[&Passage], evidence: &[Evidence]) -> Result<Vec<f64>> {
        match self.form {
            Form::Number => {
                let groups: Vec<&[&Passage]> = candidates.chunks(self.per_request.max(1)).collect();
                let answers: Vec<Result<Value>> = std::thread::scope(|scope| {
                    let handles: Vec<_> = groups.iter().map(|group| scope.spawn(|| self.ask(question, group, evidence))).collect();
                    handles.into_iter().map(|handle| handle.join().unwrap_or_else(|_| Err(anyhow::anyhow!("a request thread failed")))).collect()
                });
                let mut scores = Vec::with_capacity(candidates.len());
                for (group, answer) in groups.iter().zip(answers) {
                    let answer = answer?;
                    // A passage the model left out, or gave nonsense for, counts as not needed.
                    scores.extend(group.iter().map(|p| answer["scores"][p.id.to_string()].as_f64().unwrap_or(0.0).clamp(0.0, 1.0)));
                }
                Ok(scores)
            }
            Form::Order => {
                let answer = self.ask(question, candidates, evidence)?;
                let mut order: Vec<u64> = Vec::new();
                for id in answer["needed"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                    if let Some(id) = id.as_u64().or_else(|| id.as_str().and_then(|s| s.parse().ok())) {
                        if !order.contains(&id) {
                            order.push(id);
                        }
                    }
                }
                // Listed passages score from 1 down to 0.5 by their place; the rest score 0.
                let n = order.len().max(1) as f64;
                Ok(candidates.iter().map(|p| order.iter().position(|&id| id == p.id as u64).map(|at| 1.0 - 0.5 * at as f64 / n).unwrap_or(0.0)).collect())
            }
        }
    }
}
