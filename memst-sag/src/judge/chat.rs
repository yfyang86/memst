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

/// How the model is asked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Form {
    /// A number from 0 to 1 for every passage, a few passages per request.
    Number,
    /// The needed passages, best first, all passages in one request.
    Order,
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
}

impl Chat {
    /// A chat judge. `url` is the full address of the completions endpoint.
    pub fn new(service: Service, url: &str, model: &str, key: &str, form: Form) -> Chat {
        Chat { service, url: url.to_string(), model: model.to_string(), key: key.to_string(), form, per_request: 25 }
    }

    fn ask(&self, question: &str, candidates: &[&Passage], evidence: &[Evidence]) -> Result<Value> {
        let listed: Vec<Value> = candidates.iter().map(|p| if p.heading.is_empty() { json!({"id": p.id, "title": p.title, "passage": p.content}) } else { json!({"id": p.id, "title": p.title, "heading": p.heading, "passage": p.content}) }).collect();
        let wanted = match self.form {
            Form::Number => "Answer with one JSON object: {\"scores\": {\"<id>\": <number from 0 to 1>, ...}} with every candidate id. \
1 means the first description certainly holds, 0 that the second certainly does.",
            Form::Order => "Answer with one JSON object: {\"needed\": [<id>, ...]} listing only the candidates for which the first description holds, \
the most certainly needed first. Leave out every candidate for which the second holds. The list may be empty.",
        };
        let system = format!("You judge passages as evidence for a question.\n\n{CRITERION}\n\nFirst description (needed): {TRUE}\nSecond description (not needed): {FALSE}\n\n{wanted}");
        let user = format!("state: {}\n\ncandidates: {}", state(question, evidence), serde_json::to_string(&listed)?);
        let body = json!({"model": self.model, "temperature": 0, "response_format": {"type": "json_object"}, "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]});
        let answer = self.service.post(&self.url, &self.key, &serde_json::to_string(&body)?)?;
        let text = answer["choices"][0]["message"]["content"].as_str().context("the chat model gave no text")?;
        let from = text.find('{').unwrap_or(0);
        let to = text.rfind('}').map(|at| at + 1).unwrap_or(text.len());
        Ok(serde_json::from_str(&text[from..to.max(from)]).unwrap_or(Value::Null))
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
