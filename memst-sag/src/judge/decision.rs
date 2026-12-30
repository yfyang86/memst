//! A decision model: one calibrated number per passage (Jev, through OpenRouter's decisions interface).

use super::{number, state, tokens, Service, CRITERION, ENOUGH, ENOUGH_FALSE, ENOUGH_TRUE, FALSE, FOLLOW, FOLLOW_FALSE, FOLLOW_TRUE, TRUE};
use crate::index::Passage;
use crate::search::{Evidence, Judge};
use anyhow::{bail, Context, Result};

/// A judge backed by a decision model.
#[derive(Clone)]
pub struct Decision {
    service: Service,
    url: String,
    model: String,
    key: String,
    /// Tokens one request may hold; more candidates than fit are sent in several requests at once.
    pub request_tokens: usize,
}

impl Decision {
    /// The hosted model SAG2 was measured with, at OpenRouter.
    pub fn jev(service: Service, key: &str) -> Decision {
        Decision::new(service, "https://openrouter.ai/api/alpha/decisions", "typesafe/jev-1.13", key)
    }

    /// Any model behind the same interface.
    pub fn new(service: Service, url: &str, model: &str, key: &str) -> Decision {
        Decision { service, url: url.to_string(), model: model.to_string(), key: key.to_string(), request_tokens: 64_000 }
    }

    fn ask(&self, state_text: &str, batch: &[(u32, String)]) -> Result<Vec<f64>> {
        let text = |s: &str| serde_json::to_string(s).unwrap();
        let questions: Vec<String> = batch.iter().map(|(id, question)| format!("\"candidate_{id}\":{question}")).collect();
        let body = format!("{{\"model\":{},\"state\":{},\"questions\":{{{}}}}}", text(&self.model), text(state_text), questions.join(","));
        let answer = self.service.post(&self.url, &self.key, &body)?;
        let answers = answer["answers"].as_object().context("the decision model gave no answers")?;
        if answers.len() != batch.len() {
            bail!("the decision model answered {} of {} candidates", answers.len(), batch.len());
        }
        batch
            .iter()
            .map(|(id, _)| {
                let one = &answers.get(&format!("candidate_{id}")).with_context(|| format!("no answer for candidate {id}"))?["noul"];
                let value = one.as_f64().with_context(|| format!("an answer that is not a number: {one}"))?;
                if !(0.0..=1.0).contains(&value) {
                    bail!("a score outside 0..1: {value}");
                }
                Ok(value)
            })
            .collect()
    }
}

impl Judge for Decision {
    fn follow(&mut self, question: &str, terms: &[&str], evidence: &[Evidence]) -> Result<Option<Vec<f64>>> {
        let text = |s: &str| serde_json::to_string(s).unwrap();
        let batch: Vec<(u32, String)> = terms
            .iter()
            .enumerate()
            .map(|(i, term)| (i as u32, format!("{{\"type\":\"noul\",\"instructions\":{{\"question\":{},\"search_term\":{}}},\"criteria\":{{\"true\":{},\"false\":{}}}}}", text(FOLLOW), text(term), text(FOLLOW_TRUE), text(FOLLOW_FALSE))))
            .collect();
        if batch.is_empty() {
            return Ok(Some(Vec::new()));
        }
        Ok(Some(self.ask(&state(question, evidence), &batch)?))
    }

    fn enough(&mut self, question: &str, passages: &[&Passage]) -> Result<Option<f64>> {
        let text = |s: &str| serde_json::to_string(s).unwrap();
        let shown: Vec<Evidence> = passages.iter().map(|passage| Evidence { passage, earlier: None }).collect();
        let one = format!("{{\"type\":\"noul\",\"instructions\":{{\"question\":{}}},\"criteria\":{{\"true\":{},\"false\":{}}}}}", text(ENOUGH), text(ENOUGH_TRUE), text(ENOUGH_FALSE));
        Ok(Some(self.ask(&state(question, &shown), &[(0, one)])?[0]))
    }

    fn score(&mut self, question: &str, candidates: &[&Passage], evidence: &[Evidence]) -> Result<Vec<f64>> {
        let text = |s: &str| serde_json::to_string(s).unwrap();
        let state_text = state(question, evidence);
        let fixed = tokens(&state_text) + 1024;
        let mut batches: Vec<Vec<(u32, String)>> = vec![Vec::new()];
        let mut used = fixed;
        for p in candidates {
            let mut instructions = format!("{{\"question\":{},\"candidate_title\":{},\"candidate_passage\":{}", text(CRITERION), text(&p.title), text(&p.content));
            if !p.heading.is_empty() {
                instructions.push_str(&format!(",\"candidate_heading\":{}", text(&p.heading)));
            }
            let one = format!("{{\"type\":\"noul\",\"instructions\":{instructions}}},\"criteria\":{{\"true\":{},\"false\":{}}}}}", text(TRUE), text(FALSE));
            let size = tokens(&one) + 64;
            if fixed + size > self.request_tokens / 2 {
                bail!("passage {} with its context is too long for the decision model ({} tokens); it is not cut", p.id, fixed + size);
            }
            if used + size > self.request_tokens && !batches.last().unwrap().is_empty() {
                batches.push(Vec::new());
                used = fixed;
            }
            batches.last_mut().unwrap().push((p.id, one));
            used += size;
        }
        let _ = number;
        let results: Vec<Result<Vec<f64>>> = if batches.len() == 1 {
            vec![self.ask(&state_text, &batches[0])]
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = batches.iter().map(|batch| scope.spawn(|| self.ask(&state_text, batch))).collect();
                handles.into_iter().map(|handle| handle.join().unwrap_or_else(|_| Err(anyhow::anyhow!("a request thread failed")))).collect()
            })
        };
        let mut scores = Vec::with_capacity(candidates.len());
        for result in results {
            scores.extend(result?);
        }
        Ok(scores)
    }
}
