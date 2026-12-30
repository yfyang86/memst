//! The search: a BM25 pool, a judge, and up to two more pools made from what the judge accepted.
//!
//! ```text
//! hop 0   the question's words → best 100 passages by BM25 → judge scores all of them
//! hop 1,2 the 10 best not yet used as seeds → their rare words and names, weighted by how close they
//!         stand to the question's words and by the seed's score → 20 search terms → for each term the
//!         best passages holding it → taken in turn, 100 new passages
//!         → judged together with the seeds and the first five of hop 0, with the seeds as context
//! end     the last round's scores order the list; the first ten are reordered so that passages saying
//!         the same thing do not crowd each other
//! ```
//!
//! The judge is the only place a model can be. Everything else is counted from the index. The steps and
//! the constants are SAG2's (`sag2.py` at commit `bb7f827`); what each hop did is kept in a [`Trace`].

use crate::index::{Hit, Index, Passage};
use crate::names::{names_in, sentences};
use crate::token::{phrase, plain_words, query_terms, tokenize};
use anyhow::Result;
use std::collections::{HashMap, HashSet};

/// The sizes of the search. The defaults are the ones the published figures were made with.
#[derive(Debug, Clone)]
pub struct Config {
    /// How many passages a hop brings in (B).
    pub pool: usize,
    /// How many of the best passages become seeds for the next hop (K).
    pub seeds: usize,
    /// How many hops after the first pool (H), at most 2.
    pub hops: usize,
    /// How many search terms a hop takes from its seeds (L).
    pub terms: usize,
    /// How many of the first BM25 hits are judged again in every later round.
    pub kept_first: usize,
    /// How many new passages the last round judges; the rest of its places go to passages judged before.
    pub last_new: usize,
    /// How many of the final passages are reordered against repetition.
    pub spread: usize,
    /// Let the judge choose the terms of a hop: this many candidates are taken from the seeds
    /// by weight, the judge says of each whether it leads on ([`Judge::follow`]), and the best
    /// `terms` by its answer are searched. `None` is the search as published: the first
    /// `terms` by weight.
    pub chosen_from: Option<usize>,
    /// Ask the judge after each round whether what was found is enough, and act on it.
    /// `None` is the search as published: every hop is made and nothing is said of the result.
    pub gate: Option<Gate>,
}

/// When to stop early and when to say that the result is probably incomplete.
///
/// After each round the judge is asked one more question: do the ten best passages together
/// hold everything the question needs ([`Judge::enough`])? The defaults were fixed on half of
/// MuSiQue's questions with Jev 1.13 as judge and tested on the other half and on
/// 2WikiMultiHopQA (`benchmarks/sag/README.md`, sprint 34). The answer is a number that means
/// something different after each round and with each judge, so thresholds do not carry over
/// to another judge: fit them again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gate {
    /// Stop when the judge's answer is at least this; no further hop is made.
    pub stop: f64,
    /// When the search ends with an answer below this, the result is marked [`Verdict::Lacking`].
    pub flag: f64,
}

impl Default for Gate {
    fn default() -> Self {
        Gate { stop: 0.7, flag: 0.2 }
    }
}

/// What the search says of its own result. Only a search with a [`Gate`] says anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Verdict {
    /// Not asked, or the judge cannot say.
    #[default]
    Unknown,
    /// The judge's answer reached [`Gate::stop`].
    Enough,
    /// Between the two thresholds: all hops were made and nothing says the result falls short.
    Likely,
    /// Below [`Gate::flag`]: something the question needs was probably not found. A caller
    /// should say so, search another way, or decline to answer, and not present the passages
    /// as the whole of the evidence.
    Lacking,
}

impl Default for Config {
    fn default() -> Self {
        Config { pool: 100, seeds: 10, hops: 2, terms: 20, kept_first: 5, last_new: 20, spread: 10, chosen_from: None, gate: None }
    }
}

/// A passage shown to the judge as context: one accepted in an earlier round.
#[derive(Debug, Clone)]
pub struct Evidence<'a> {
    /// The passage.
    pub passage: &'a Passage,
    /// Its score in the round before, when the judge is asked to look at it again.
    pub earlier: Option<f64>,
}

/// Scores passages for a question. A score is in `[0, 1]`: how sure the judge is that the passage is
/// itself needed to answer the question, given the evidence.
pub trait Judge {
    /// One score per candidate, in the candidates' order.
    fn score(&mut self, question: &str, candidates: &[&Passage], evidence: &[Evidence]) -> Result<Vec<f64>>;

    /// For each search term taken from `evidence`: how likely a passage found by it is needed
    /// next, 0 to 1. `None` from a judge that cannot say.
    fn follow(&mut self, _question: &str, _terms: &[&str], _evidence: &[Evidence]) -> Result<Option<Vec<f64>>> {
        Ok(None)
    }

    /// How likely it is that `passages` together hold everything the question needs, 0 to 1;
    /// `None` from a judge that cannot say.
    fn enough(&mut self, _question: &str, _passages: &[&Passage]) -> Result<Option<f64>> {
        Ok(None)
    }
}

impl<F: FnMut(&str, &[&Passage], &[Evidence]) -> Result<Vec<f64>>> Judge for F {
    fn score(&mut self, question: &str, candidates: &[&Passage], evidence: &[Evidence]) -> Result<Vec<f64>> {
        self(question, candidates, evidence)
    }
}

/// A search term of a hop and why it was taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Term {
    /// The term as it is searched: a word, or the words of a name joined by blanks.
    pub term: String,
    /// The name as it stood in the seed, if the term is a name.
    pub name: Option<String>,
    /// Its weight among the terms of the hop.
    pub score: f64,
    /// How often the seed has it.
    pub seed_count: u32,
    /// How many passages have it in the body.
    pub frequency: u32,
    /// How much question wording stands in a sentence with it: the summed weights of those words.
    pub context: f64,
    /// The seed that gave it its weight.
    pub seed: u32,
}

/// One passage of the result.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scored {
    /// The passage's number.
    pub id: u32,
    /// The judge's score in the last round that judged it.
    pub score: f64,
    /// The hop that brought it in.
    pub hop: usize,
    /// The search term that brought it in, for hops after the first.
    pub term: Option<String>,
    /// Its BM25 score in the pool it came in with.
    pub bm25: f64,
    rank_in_pool: usize,
}

/// What one hop did.
#[derive(Debug, Clone, Default)]
pub struct HopTrace {
    /// The search terms as the seeds gave them (none for the first pool).
    pub terms: Vec<Term>,
    /// The same terms as they were searched: a name nothing holds is mended or cut down to a title.
    pub searched: Vec<String>,
    /// The passages the hop brought in, in order.
    pub pool: Vec<u32>,
    /// The passages the judge scored in this round, with their scores, best first.
    pub scored: Vec<(u32, f64)>,
    /// The passages shown to the judge as context.
    pub evidence: Vec<u32>,
    /// The seeds chosen for the next hop.
    pub seeds: Vec<u32>,
    /// With a gate: the judge's answer to whether the ten best passages of this round are enough.
    pub enough: Option<f64>,
}

/// What the whole search did.
#[derive(Debug, Clone, Default)]
pub struct Trace {
    /// The question's words as they were searched.
    pub words: Vec<String>,
    /// One entry per hop that ran.
    pub hops: Vec<HopTrace>,
    /// How many scores the judge gave.
    pub judgments: usize,
    /// How many search terms the judge was asked about.
    pub term_judgments: usize,
    /// Why the search ended before its last hop, if it did.
    pub ended: Option<&'static str>,
}

/// The result of a search.
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The passages, best first.
    pub passages: Vec<Scored>,
    /// The first pool as BM25 ordered it, before any judgment.
    pub first_pool: Vec<Hit>,
    /// What happened on the way.
    pub trace: Trace,
    /// What the search says of its own result.
    pub verdict: Verdict,
}

fn better(a: &Scored, b: &Scored) -> std::cmp::Ordering {
    b.score.total_cmp(&a.score).then(a.rank_in_pool.cmp(&b.rank_in_pool)).then(a.id.cmp(&b.id))
}

impl Index {
    /// The search terms a hop takes from its seeds: at most `limit`, heaviest first.
    ///
    /// A term's weight is `(1 + ln count) · idf · (1 + context) · (0.5 + 0.5 · seed score / best seed
    /// score)`. Terms made only of the question's own words are left out, as are terms no body holds.
    pub fn expansion_terms(&self, question: &str, seeds: &[(u32, f64)], limit: usize) -> Vec<Term> {
        let original: HashSet<String> = tokenize(question).into_iter().collect();
        let best = seeds.iter().map(|s| s.1).fold(0.0, f64::max);
        let mut ranked: HashMap<String, Term> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for &(seed, seed_score) in seeds {
            let content = &self.passage(seed).content;
            let mut names: HashMap<String, String> = HashMap::new();
            let mut counts: HashMap<String, u32> = HashMap::new();
            let mut seen_order: Vec<String> = Vec::new();
            let mut contexts: HashMap<String, f64> = HashMap::new();
            for text in sentences(content) {
                let mut plain = String::new();
                let mut words = Vec::new();
                let mut end = 0;
                for (from, to) in names_in(text) {
                    let name = &text[from..to];
                    let term = tokenize(name).join(" ");
                    names.entry(term.clone()).or_insert_with(|| name.to_string());
                    words.push(term);
                    plain.push_str(&text[end..from]);
                    plain.push(' ');
                    end = to;
                }
                plain.push_str(&text[end..]);
                let mut all = tokenize(&plain);
                all.append(&mut words);
                let mut context = 0.0;
                let mut counted = HashSet::new();
                for word in tokenize(text) {
                    if original.contains(&word) && counted.insert(word.clone()) {
                        context += self.term_idf(&word);
                    }
                }
                for word in all {
                    let entry = contexts.entry(word.clone()).or_insert(0.0);
                    if context > *entry {
                        *entry = context;
                    }
                    let count = counts.entry(word.clone()).or_insert(0);
                    if *count == 0 {
                        seen_order.push(word);
                    }
                    *count += 1;
                }
            }
            let weight = 0.5 + 0.5 * if best > 0.0 { seed_score / best } else { 0.0 };
            for term in seen_order {
                let count = counts[&term];
                let frequency = self.frequency(&term);
                if frequency == 0 || tokenize(&term).iter().all(|word| original.contains(word)) {
                    continue;
                }
                let context = contexts[&term];
                let score = (1.0 + (count as f64).ln()) * self.term_idf(&term) * (1.0 + context) * weight;
                if ranked.get(&term).map(|known| score > known.score).unwrap_or(true) {
                    if !ranked.contains_key(&term) {
                        order.push(term.clone());
                    }
                    ranked.insert(term.clone(), Term { name: names.get(&term).cloned(), term, score, seed_count: count, frequency, context, seed });
                }
            }
        }
        let mut terms: Vec<Term> = order.into_iter().map(|term| ranked.remove(&term).unwrap()).collect();
        let mut collator = feruca::Collator::new(feruca::Tailoring::Ducet, false, false);
        terms.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| collator.collate(a.term.as_str(), b.term.as_str())));
        terms.truncate(limit);
        terms
    }

    /// The pool of a later hop: for each term the best passages that hold it, scored by the terms and
    /// the question together, then taken one from each term in turn until there are `limit`.
    /// Returns the passages with the term that brought each, and the terms as they were searched.
    pub fn retrieve_expansion(&self, words: &[String], terms: &[Term], excluded: &HashSet<u32>, limit: usize) -> (Vec<(Hit, String)>, Vec<Term>) {
        let mut resolved: Vec<Term> = Vec::with_capacity(terms.len());
        for given in terms {
            let mut term = given.clone();
            if !self.has_match(&phrase(&term.term), excluded) {
                let written = given.name.as_deref().unwrap_or(&given.term);
                let repaired = self.repair_names(written, excluded);
                if repaired != written {
                    term.term = tokenize(&repaired).join(" ");
                }
            }
            if term.name.is_some() && !self.has_match(&phrase(&term.term), excluded) {
                // A name nothing holds in full: fall back to the longest part of it that is a title.
                let parts: Vec<String> = term.term.split_whitespace().map(str::to_string).collect();
                let mut best: Option<&[String]> = None;
                for a in 0..parts.len() {
                    for b in a + 2..=parts.len() {
                        let part = &parts[a..b];
                        if self.is_title_phrase(part) && best.map(|known| part.len() > known.len() || part.len() == known.len() && part < known).unwrap_or(true) {
                            best = Some(part);
                        }
                    }
                }
                if let Some(part) = best {
                    let grounded = part.join(" ");
                    if self.has_match(&phrase(&grounded), excluded) {
                        term.term = grounded;
                    }
                }
            }
            resolved.push(term);
        }
        let mut phrases: Vec<Vec<String>> = resolved.iter().map(|term| phrase(&term.term)).collect();
        phrases.extend(words.iter().map(|word| phrase(word)));
        let ranking = self.rank(&phrases);
        let lists: Vec<Vec<Hit>> = resolved.iter().map(|term| self.top(&ranking, Some(&phrase(&term.term)), excluded, limit)).collect();
        let mut hits = Vec::new();
        let mut seen = HashSet::new();
        'ranks: for rank in 0..limit {
            for (i, list) in lists.iter().enumerate() {
                if rank >= list.len() || !seen.insert(list[rank].id) {
                    continue;
                }
                hits.push((list[rank], resolved[i].term.clone()));
                if hits.len() == limit {
                    break 'ranks;
                }
            }
        }
        (hits, resolved)
    }

    /// Search the index for the passages needed to answer `question`.
    pub fn search(&self, question: &str, judge: &mut dyn Judge, config: &Config) -> Result<Found> {
        let hops = config.hops.min(2);
        let words = query_terms(&self.repair_names(question, &HashSet::new()));
        let phrases: Vec<Vec<String>> = words.iter().map(|word| phrase(word)).collect();
        let mut found = Found { trace: Trace { words: words.clone(), ..Trace::default() }, ..Found::default() };
        // The passages of the last round, by number; the latest score of every passage ever judged.
        let mut retained: HashMap<u32, Scored> = HashMap::new();
        let mut latest: HashMap<u32, Scored> = HashMap::new();
        let mut latest_order: Vec<u32> = Vec::new();
        let (mut carried, mut protected): (Vec<Scored>, Vec<Scored>) = (Vec::new(), Vec::new());
        let (mut expanded, mut seen): (HashSet<u32>, HashSet<u32>) = (HashSet::new(), HashSet::new());
        let mut frontier: Vec<Scored> = Vec::new();
        let ranked = |retained: &HashMap<u32, Scored>| {
            let mut all: Vec<Scored> = retained.values().cloned().collect();
            all.sort_by(better);
            all
        };

        for hop in 0..=hops {
            if words.is_empty() {
                found.trace.ended = Some("the question has no searchable word");
                break;
            }
            if hop > 0 && frontier.is_empty() {
                found.trace.ended = Some("no passage left to use as a seed");
                break;
            }
            let mut step = HopTrace::default();
            let candidates: Vec<Scored> = if hop == 0 {
                let hits = self.top(&self.rank(&phrases), None, &seen, config.pool);
                found.first_pool = hits.clone();
                hits.iter().enumerate().map(|(i, hit)| Scored { id: hit.id, score: 0.0, hop, term: None, bm25: hit.score, rank_in_pool: i }).collect()
            } else {
                let seeds: Vec<(u32, f64)> = frontier.iter().map(|c| (c.id, c.score)).collect();
                let mut terms = self.expansion_terms(question, &seeds, config.chosen_from.map_or(config.terms, |from| from.max(config.terms)));
                if config.chosen_from.is_some() && terms.len() > config.terms {
                    let shown: Vec<Evidence> = frontier.iter().map(|c| Evidence { passage: self.passage(c.id), earlier: None }).collect();
                    let asked: Vec<&str> = terms.iter().map(|term| term.name.as_deref().unwrap_or(&term.term)).collect();
                    if let Some(answers) = judge.follow(question, &asked, &shown)? {
                        anyhow::ensure!(answers.len() == terms.len(), "the judge answered for {} of {} terms", answers.len(), terms.len());
                        found.trace.term_judgments += answers.len();
                        // By the judge's answer; the order by weight decides between equals.
                        let mut order: Vec<usize> = (0..terms.len()).collect();
                        order.sort_by(|a, b| answers[*b].total_cmp(&answers[*a]).then(a.cmp(b)));
                        let mut slots: Vec<Option<Term>> = terms.into_iter().map(Some).collect();
                        terms = order.into_iter().filter_map(|i| slots[i].take()).collect();
                    }
                    terms.truncate(config.terms);
                }
                if terms.is_empty() {
                    found.trace.ended = Some("the seeds gave no new search term");
                    break;
                }
                let (hits, resolved) = self.retrieve_expansion(&words, &terms, &seen, config.pool);
                step.searched = resolved.into_iter().map(|term| term.term).collect();
                step.terms = terms;
                hits.into_iter().enumerate().map(|(i, (hit, term))| Scored { id: hit.id, score: 0.0, hop, term: Some(term), bm25: hit.score, rank_in_pool: i }).collect()
            };
            step.pool = candidates.iter().map(|c| c.id).collect();
            if candidates.is_empty() {
                found.trace.ended = Some(if hop == 0 { "nothing holds any word of the question" } else { "the search terms brought nothing new" });
                found.trace.hops.push(step);
                break;
            }
            if hop == 0 {
                protected = candidates.iter().take(config.kept_first).cloned().collect();
            }
            for seed in &frontier {
                if !carried.iter().any(|c| c.id == seed.id) {
                    carried.push(seed.clone());
                }
            }
            let distinct = |lists: &[&[Scored]]| {
                let mut out: Vec<Scored> = Vec::new();
                let mut at: HashMap<u32, usize> = HashMap::new();
                for list in lists {
                    for one in *list {
                        match at.get(&one.id) {
                            Some(&i) => out[i] = one.clone(),
                            None => {
                                at.insert(one.id, out.len());
                                out.push(one.clone());
                            }
                        }
                    }
                }
                out
            };
            let mut pool = if hop == 0 { candidates.clone() } else { distinct(&[&protected, &carried, &candidates]) };
            let mut evidence: Vec<(Scored, Option<f64>)> = if hop == 0 {
                Vec::new()
            } else {
                distinct(&[&carried, &candidates[..candidates.len().min(config.seeds)]]).into_iter().map(|c| (c, None)).collect()
            };
            if hop == 2 {
                // The last round looks again at what was judged before, and at only a few new passages.
                let known: Vec<Scored> = pool.iter().filter(|c| latest.contains_key(&c.id)).cloned().collect();
                let incoming: Vec<Scored> = pool.iter().filter(|c| !latest.contains_key(&c.id)).take(config.last_new).cloned().collect();
                let mut previous: Vec<Scored> = latest_order.iter().map(|id| latest[id].clone()).collect();
                previous.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
                let mut history = distinct(&[&known, &previous]);
                history.truncate(pool.len() - incoming.len());
                history.extend(incoming);
                pool = history;
                evidence = ranked(&retained).into_iter().take(10).map(|c| { let score = c.score; (c, Some(score)) }).collect();
            }
            let passages: Vec<&Passage> = pool.iter().map(|c| self.passage(c.id)).collect();
            let shown: Vec<Evidence> = evidence.iter().map(|(c, earlier)| Evidence { passage: self.passage(c.id), earlier: *earlier }).collect();
            let scores = judge.score(question, &passages, &shown)?;
            anyhow::ensure!(scores.len() == pool.len(), "the judge gave {} scores for {} passages", scores.len(), pool.len());
            found.trace.judgments += scores.len();
            retained.clear();
            for (mut one, score) in pool.into_iter().zip(scores) {
                anyhow::ensure!((0.0..=1.0).contains(&score), "the judge gave a score outside 0..1: {score}");
                one.score = score;
                if !latest.contains_key(&one.id) {
                    latest_order.push(one.id);
                }
                latest.insert(one.id, one.clone());
                seen.insert(one.id);
                retained.insert(one.id, one);
            }
            let order = ranked(&retained);
            step.scored = order.iter().map(|c| (c.id, c.score)).collect();
            step.evidence = evidence.iter().map(|(c, _)| c.id).collect();
            frontier = order.into_iter().filter(|c| !expanded.contains(&c.id)).take(config.seeds).collect();
            expanded.extend(frontier.iter().map(|c| c.id));
            step.seeds = frontier.iter().map(|c| c.id).collect();
            let mut stop = false;
            if let Some(gate) = &config.gate {
                let top: Vec<&Passage> = step.scored.iter().take(10).map(|(id, _)| self.passage(*id)).collect();
                step.enough = judge.enough(question, &top)?;
                if let Some(enough) = step.enough {
                    anyhow::ensure!((0.0..=1.0).contains(&enough), "the judge gave an answer outside 0..1: {enough}");
                    found.trace.judgments += 1;
                    found.verdict = if enough >= gate.stop {
                        Verdict::Enough
                    } else if enough < gate.flag {
                        Verdict::Lacking
                    } else {
                        Verdict::Likely
                    };
                    stop = enough >= gate.stop && hop < hops;
                }
            }
            found.trace.hops.push(step);
            if stop {
                found.trace.ended = Some("the judge found the passages enough");
                break;
            }
        }
        let mut last = ranked(&retained);
        last.truncate(config.pool);
        let rest = last.split_off(last.len().min(config.spread));
        found.passages = self.spread(last);
        found.passages.extend(rest);
        Ok(found)
    }

    /// Reorder a few top passages so that each next one is good and unlike those before it: a greedy
    /// determinantal ordering over `score_i · score_j · cosine(i, j)`, with tf-idf vectors of plain words.
    fn spread(&self, candidates: Vec<Scored>) -> Vec<Scored> {
        if candidates.is_empty() {
            return candidates;
        }
        // Each vector keeps its words in the order they came, so that sums are made in one fixed order.
        let vectors: Vec<Vec<(String, f64)>> = candidates
            .iter()
            .map(|candidate| {
                let mut counts: HashMap<String, f64> = HashMap::new();
                let mut order = Vec::new();
                for word in plain_words(&self.passage(candidate.id).content) {
                    let count = counts.entry(word.clone()).or_insert(0.0);
                    if *count == 0.0 {
                        order.push(word);
                    }
                    *count += 1.0;
                }
                let mut vector: Vec<(String, f64)> = Vec::with_capacity(order.len());
                for word in order {
                    let value = (1.0 + counts[&word].ln()) * self.plain_weight(&word).unwrap_or(1.0);
                    vector.push((word, value));
                }
                let norm = vector.iter().map(|(_, v)| v * v).sum::<f64>().sqrt();
                for (_, value) in &mut vector {
                    *value /= norm;
                }
                vector
            })
            .collect();
        let lookup: Vec<HashMap<&str, f64>> = vectors.iter().map(|v| v.iter().map(|(w, x)| (w.as_str(), *x)).collect()).collect();
        let n = candidates.len();
        let scores: Vec<f64> = candidates.iter().map(|c| c.score).collect();
        let mut kernel = vec![vec![0.0; n]; n];
        for i in 0..n {
            for j in 0..n {
                let dot: f64 = vectors[i].iter().map(|(word, value)| value * lookup[j].get(word.as_str()).copied().unwrap_or(0.0)).sum();
                kernel[i][j] = scores[i] * scores[j] * dot;
            }
        }
        let mut residuals: Vec<f64> = scores.iter().map(|s| s * s).collect();
        let largest = residuals.iter().copied().fold(0.0, f64::max);
        let tolerance = n as f64 * (f64::from_bits(largest.to_bits() + 1) - largest);
        let mut coefficients: Vec<Vec<f64>> = vec![Vec::new(); n];
        let mut remaining: Vec<usize> = (0..n).collect();
        let mut order = Vec::with_capacity(n);
        while !remaining.is_empty() {
            let mut winner = remaining[0];
            for &i in &remaining {
                if residuals[i] > residuals[winner] {
                    winner = i;
                }
            }
            if residuals[winner] <= tolerance {
                order.extend(remaining.iter().copied());
                break;
            }
            order.push(winner);
            remaining.retain(|&i| i != winner);
            let denominator = residuals[winner].sqrt();
            for &i in &remaining {
                let overlap: f64 = coefficients[winner].iter().zip(&coefficients[i]).map(|(a, b)| a * b).sum();
                let projection = (kernel[winner][i] - overlap) / denominator;
                coefficients[i].push(projection);
                residuals[i] = (residuals[i] - projection * projection).max(0.0);
            }
        }
        order.into_iter().map(|i| candidates[i].clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Builder;

    /// A small world with a two-step question: who directed the film → where that person was born.
    fn world() -> Index {
        let mut builder = Builder::default();
        builder.add("The Long Road", "The Long Road is a 1999 film directed by Maria Keller. It won two prizes.", None, "film");
        builder.add("Maria Keller", "Maria Keller is a director. She was born in the town of Brixen.", None, "person");
        builder.add("Brixen", "Brixen is a town in South Tyrol with a cathedral.", None, "town");
        for i in 0..30 {
            builder.add(&format!("Road {i}"), &format!("Road number {i} is a long road. A film was once shot near it."), None, "noise");
        }
        builder.finish()
    }

    /// A judge that accepts the passages whose source is in a list.
    fn accept(sources: &'static [&'static str]) -> impl FnMut(&str, &[&Passage], &[Evidence]) -> Result<Vec<f64>> {
        move |_, candidates, _| Ok(candidates.iter().map(|p| if sources.contains(&p.source.as_str()) { 1.0 } else { 0.0 }).collect())
    }

    #[test]
    fn a_second_hop_finds_what_shares_no_word_with_the_question() {
        let index = world();
        let question = "Where was the director of the film The Long Road born?";
        let mut judge = accept(&["film", "person"]);
        // Without a hop the person's page can be found (it has "director", "born"); make it harder:
        let alone = index.search(question, &mut judge, &Config { hops: 0, pool: 3, ..Config::default() }).unwrap();
        let with_hops = index.search(question, &mut judge, &Config { pool: 3, ..Config::default() }).unwrap();
        let sources = |found: &Found| found.passages.iter().filter(|p| p.score > 0.5).map(|p| index.passage(p.id).source.clone()).collect::<Vec<_>>();
        assert!(sources(&with_hops).contains(&"person".to_string()), "{:?}", with_hops.trace);
        assert!(sources(&with_hops).contains(&"film".to_string()));
        assert!(with_hops.trace.hops.len() >= 2 && alone.trace.hops.len() == 1);
        let terms: Vec<&str> = with_hops.trace.hops[1].terms.iter().map(|t| t.term.as_str()).collect();
        assert!(terms.contains(&"maria keller"), "{terms:?}");
    }

    #[test]
    fn terms_leave_out_the_questions_own_words_and_prefer_what_stands_near_them() {
        let index = world();
        let terms = index.expansion_terms("Who directed The Long Road?", &[(1, 1.0)], 20);
        let names: Vec<&str> = terms.iter().map(|t| t.term.as_str()).collect();
        assert!(!names.contains(&"long") && !names.contains(&"road"), "{names:?}");
        let keller = terms.iter().find(|t| t.term == "maria keller").unwrap();
        let prizes = terms.iter().find(|t| t.term == "prizes").unwrap();
        assert!(keller.context > prizes.context && keller.name.as_deref() == Some("Maria Keller"));
    }

    #[test]
    fn the_search_says_why_it_stopped_and_counts_the_judgments() {
        let index = world();
        let mut nothing = accept(&[]);
        let empty = index.search("的 the of", &mut nothing, &Config::default()).unwrap();
        assert_eq!(empty.trace.ended, Some("the question has no searchable word"));
        assert!(empty.passages.is_empty());
        let unknown = index.search("zebra quartz", &mut nothing, &Config::default()).unwrap();
        assert_eq!(unknown.trace.ended, Some("nothing holds any word of the question"));
        let found = index.search("long road film", &mut nothing, &Config { hops: 0, ..Config::default() }).unwrap();
        assert_eq!(found.trace.judgments, found.first_pool.len());
    }

    #[test]
    fn a_judge_that_miscounts_or_leaves_the_range_is_an_error() {
        let index = world();
        let mut short = |_: &str, _: &[&Passage], _: &[Evidence]| Ok(vec![0.5]);
        assert!(index.search("long road film", &mut short, &Config::default()).is_err());
        let mut wild = |_: &str, c: &[&Passage], _: &[Evidence]| Ok(vec![1.5; c.len()]);
        assert!(index.search("long road film", &mut wild, &Config::default()).is_err());
    }

    #[test]
    fn equal_passages_do_not_fill_the_top() {
        let mut builder = Builder::default();
        for i in 0..4 {
            builder.add(&format!("Copy {i}"), "The comet was seen over the harbour in March.", None, "copy");
        }
        builder.add("Other", "The comet has a period of seventy years, astronomers say.", None, "other");
        let index = builder.finish();
        let mut judge = |_: &str, c: &[&Passage], _: &[Evidence]| Ok(c.iter().map(|p| if p.source == "other" { 0.8 } else { 0.9 }).collect());
        let found = index.search("comet", &mut judge, &Config { hops: 0, ..Config::default() }).unwrap();
        // A copy is best, and the different passage comes before the other copies.
        assert_eq!(index.passage(found.passages[1].id).source, "other");
    }

    /// Accepts by source, and answers "enough" from how many accepted passages it is shown.
    struct Counting(&'static [&'static str], usize, Vec<usize>);
    impl Judge for Counting {
        fn score(&mut self, _: &str, candidates: &[&Passage], _: &[Evidence]) -> Result<Vec<f64>> {
            Ok(candidates.iter().map(|p| if self.0.contains(&p.source.as_str()) { 0.9 } else { 0.02 }).collect())
        }
        fn enough(&mut self, _: &str, passages: &[&Passage]) -> Result<Option<f64>> {
            let have = passages.iter().filter(|p| self.0.contains(&p.source.as_str())).count();
            self.2.push(have);
            Ok(Some(if have >= self.1 { 0.95 } else { 0.05 }))
        }
    }

    #[test]
    fn a_gate_stops_when_the_judge_has_enough_and_says_so() {
        let index = world();
        let config = Config { gate: Some(Gate::default()), ..Config::default() };
        let question = "Where was the director of The Long Road born?";
        // The film alone is enough: the search stops after the first round.
        let mut judge = Counting(&["film"], 1, Vec::new());
        let found = index.search(question, &mut judge, &config).unwrap();
        assert_eq!(found.trace.hops.len(), 1);
        assert_eq!(found.verdict, Verdict::Enough);
        assert_eq!(found.trace.ended, Some("the judge found the passages enough"));
        assert!(found.trace.hops[0].enough.unwrap() > 0.9);
        // Film and town are wanted: one hop brings the town, and the search stops there.
        let mut judge = Counting(&["film", "town"], 2, Vec::new());
        let found = index.search(question, &mut judge, &config).unwrap();
        assert_eq!((found.trace.hops.len(), found.verdict), (2, Verdict::Enough));
        assert_eq!(judge.2, [1, 2]);
        // Three are wanted and one is never accepted: every hop is made and the result is marked.
        let mut judge = Counting(&["film", "town"], 3, Vec::new());
        let found = index.search(question, &mut judge, &config).unwrap();
        assert_eq!(found.verdict, Verdict::Lacking);
        // A round is asked about once, if it judged anything.
        let judged = found.trace.hops.iter().filter(|hop| !hop.scored.is_empty()).count();
        assert_eq!(judge.2.len(), judged);
        assert_eq!(found.trace.judgments, found.trace.hops.iter().map(|hop| hop.scored.len()).sum::<usize>() + judged);
    }

    #[test]
    fn without_a_gate_or_with_a_judge_that_cannot_say_nothing_changes() {
        let index = world();
        let question = "Where was the director of The Long Road born?";
        let mut plain = accept(&[]);
        let a = index.search(question, &mut plain, &Config::default()).unwrap();
        let mut plain = accept(&[]);
        let b = index.search(question, &mut plain, &Config { gate: Some(Gate::default()), ..Config::default() }).unwrap();
        assert_eq!(a.passages.iter().map(|p| p.id).collect::<Vec<_>>(), b.passages.iter().map(|p| p.id).collect::<Vec<_>>());
        assert_eq!((a.trace.judgments, a.verdict), (b.trace.judgments, Verdict::Unknown));
    }
}

#[cfg(test)]
mod follow_tests {
    use super::*;
    use crate::index::Builder;

    /// Accepts everything, and says which term to follow.
    struct Picky(&'static str, Vec<String>);
    impl Judge for Picky {
        fn score(&mut self, _: &str, candidates: &[&Passage], _: &[Evidence]) -> Result<Vec<f64>> {
            Ok(candidates.iter().map(|p| if p.source == "noise" { 0.02 } else { 0.9 }).collect())
        }
        fn follow(&mut self, _: &str, terms: &[&str], _: &[Evidence]) -> Result<Option<Vec<f64>>> {
            self.1.extend(terms.iter().map(|t| t.to_string()));
            Ok(Some(terms.iter().map(|t| if t.to_lowercase().contains(self.0) { 0.9 } else { 0.1 }).collect()))
        }
    }

    #[test]
    fn the_judge_chooses_which_terms_are_searched() {
        let mut builder = Builder::default();
        builder.add("The Long Road", "The Long Road is a 1999 film directed by Maria Keller. It was shot in Oslo, Lisbon, Vienna and Madrid.", None, "film");
        builder.add("Maria Keller", "Keller grew up in the town of Brixen.", None, "person");
        for city in ["Oslo", "Lisbon", "Vienna", "Madrid"] {
            builder.add(city, &format!("{city} is a capital city."), None, "city");
        }
        for i in 0..20 {
            builder.add(&format!("Road {i}"), &format!("Road number {i} is a long road. A film was once shot near it."), None, "noise");
        }
        let index = builder.finish();
        let question = "Where did the director of The Long Road grow up?";
        // One term a hop: by weight alone some city or other is searched; the judge picks the director.
        let config = Config { terms: 1, chosen_from: Some(8), hops: 1, ..Config::default() };
        let mut judge = Picky("keller", Vec::new());
        let found = index.search(question, &mut judge, &config).unwrap();
        assert_eq!(found.trace.hops[1].terms.len(), 1);
        assert!(found.trace.hops[1].terms[0].term.contains("keller"), "{:?}", found.trace.hops[1].terms);
        assert!(found.passages.iter().any(|p| index.passage(p.id).source == "person"));
        assert!(found.trace.term_judgments > 1 && judge.1.len() == found.trace.term_judgments);
        // A judge that cannot say leaves the order by weight, and nothing is counted.
        let mut plain = |_: &str, c: &[&Passage], _: &[Evidence]| Ok(vec![0.5; c.len()]);
        let found = index.search(question, &mut plain, &config).unwrap();
        assert_eq!((found.trace.hops[1].terms.len(), found.trace.term_judgments), (1, 0));
    }
}
