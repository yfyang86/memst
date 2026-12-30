//! One place every request goes through: the journal, the retries, and the count of what was spent.

use anyhow::{bail, Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the requests of a run cost.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    /// Requests answered by the network.
    pub requests: usize,
    /// Requests answered from the journal.
    pub replayed: usize,
    /// Input tokens the services reported, replayed answers included.
    pub input_tokens: u64,
    /// Output tokens the services reported, replayed answers included.
    pub output_tokens: u64,
    /// The cost the services reported, in dollars, for requests answered by the network.
    pub cost: f64,
    /// The cost of the answers taken from the journal, as it was when they were first paid for.
    pub replayed_cost: f64,
}

struct Inner {
    client: reqwest::blocking::Client,
    journal: Option<PathBuf>,
    usage: Mutex<Usage>,
    budget: Option<f64>,
    offline: bool,
}

/// Sends requests, keeps the answers, counts the cost. Cheap to clone; clones share everything.
#[derive(Clone)]
pub struct Service(Arc<Inner>);

impl Service {
    /// A service that keeps answers under `journal` (or nowhere, for `None`).
    pub fn new(journal: Option<PathBuf>) -> Result<Service> {
        let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(300)).build()?;
        Ok(Service(Arc::new(Inner { client, journal, usage: Mutex::new(Usage::default()), budget: None, offline: false })))
    }

    /// Refuse new network requests once the reported cost reaches `dollars`. Replays stay free.
    pub fn with_budget(self, dollars: f64) -> Service {
        self.rebuild(|inner| inner.budget = Some(dollars))
    }

    /// Answer from the journal only; a request that is not in it is an error.
    pub fn offline(self) -> Service {
        self.rebuild(|inner| inner.offline = true)
    }

    fn rebuild(self, change: impl FnOnce(&mut Inner)) -> Service {
        let old = &self.0;
        let mut inner = Inner { client: old.client.clone(), journal: old.journal.clone(), usage: Mutex::new(old.usage.lock().unwrap().clone()), budget: old.budget, offline: old.offline };
        change(&mut inner);
        Service(Arc::new(inner))
    }

    /// What was spent so far.
    pub fn usage(&self) -> Usage {
        self.0.usage.lock().unwrap().clone()
    }

    /// True once the budget is used up.
    pub fn spent(&self) -> bool {
        self.0.budget.map(|limit| self.0.usage.lock().unwrap().cost >= limit).unwrap_or(false)
    }

    /// Post `body` (JSON text) to `url` and give the JSON answer. `key` goes in the `Authorization`
    /// header; where a proxy puts the real one in, any placeholder does.
    pub fn post(&self, url: &str, key: &str, body: &str) -> Result<Value> {
        let name = format!("{:x}", Sha256::digest(format!("{url}\n{body}").as_bytes()));
        let file = self.0.journal.as_ref().map(|dir| dir.join(&name[..2]).join(format!("{name}.json")));
        if let Some(text) = file.as_ref().and_then(|file| std::fs::read_to_string(file).ok()) {
            let answer: Value = serde_json::from_str(&text).with_context(|| format!("a damaged journal entry: {name}"))?;
            self.count(&answer, true);
            return Ok(answer);
        }
        if self.0.offline {
            bail!("offline, and the journal has no answer for this request ({name})");
        }
        if self.spent() {
            bail!("the budget for model requests is used up");
        }
        let mut wait = 1;
        let mut failures = 0;
        let answer: Value = loop {
            let sent = self.0.client.post(url).header("Authorization", format!("Bearer {key}")).header("Content-Type", "application/json").body(body.to_string()).send();
            let problem = match sent {
                Ok(response) if response.status().is_success() => match response.json::<Value>() {
                    Ok(value) if value.get("error").is_none() => break value,
                    Ok(value) => format!("the service answered with an error: {}", value["error"]),
                    Err(error) => format!("an answer that is not JSON: {error}"),
                },
                Ok(response) => {
                    let status = response.status().as_u16();
                    let text: String = response.text().unwrap_or_default().chars().take(300).collect();
                    if !matches!(status, 408 | 429 | 499 | 500 | 502 | 503 | 504) {
                        bail!("{url} answered {status}: {text}");
                    }
                    format!("{status}: {text}")
                }
                Err(error) => error.to_string(),
            };
            failures += 1;
            if failures > 4 {
                bail!("{url} failed {failures} times, last: {problem}");
            }
            std::thread::sleep(Duration::from_secs(wait));
            wait = (wait * 2).min(30);
        };
        self.count(&answer, false);
        if let Some(file) = file {
            std::fs::create_dir_all(file.parent().unwrap())?;
            let partial = file.with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&partial, serde_json::to_string(&answer)?)?;
            std::fs::rename(&partial, &file)?;
        }
        Ok(answer)
    }

    fn count(&self, answer: &Value, replayed: bool) {
        let usage = &answer["usage"];
        let read = |names: [&str; 2]| names.iter().find_map(|name| usage[*name].as_u64()).unwrap_or(0);
        let mut total = self.0.usage.lock().unwrap();
        total.input_tokens += read(["input_tokens", "prompt_tokens"]);
        total.output_tokens += read(["output_tokens", "completion_tokens"]);
        let cost = usage["cost"].as_f64().unwrap_or(0.0);
        if replayed {
            total.replayed += 1;
            total.replayed_cost += cost;
        } else {
            total.requests += 1;
            total.cost += cost;
        }
    }
}
