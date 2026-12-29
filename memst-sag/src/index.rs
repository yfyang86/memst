//! The passage index: words with their positions, in three fields, and BM25 over them.
//!
//! No model touches it. A passage has a title, a heading and a body; a word found in the title or the
//! heading counts twice. A query is a list of phrases joined by "or"; a phrase is one word of
//! [`crate::token::tokenize`] after folding, so usually one index token and sometimes several in a row.
//!
//! The scoring is the one SAG2 gets from SQLite FTS5 with its own rank function, reproduced so that the
//! two can be compared passage for passage:
//!
//! ```text
//! idf(p)   = ln((N − n(p) + 0.5) / (n(p) + 0.5)), at least 1e-6      n(p): passages with p in any field
//! score(d) = Σ_p idf(p) · f(p,d)·2.2 / (f(p,d) + 1.2·(0.25 + 0.75·|d|/avg))
//! f(p,d)   = 2·(in title) + 2·(in heading) + (in body)               |d|: tokens of d in all fields
//! ```

use crate::chunk::{chunk_document, DEFAULT_CHUNK_CHARS};
use crate::names;
use crate::token::{index_tokens, plain_words, tokenize};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

const FIELD_WEIGHTS: [f64; 3] = [2.0, 2.0, 1.0];
const BODY: usize = 2;
const K1: f64 = 1.2;
const B: f64 = 0.75;

/// One passage as it is stored and returned.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Passage {
    /// The passage's number in the index, from 1.
    pub id: u32,
    /// The number of the document it was cut from, from 1, in the order documents were given.
    pub document: u32,
    /// The caller's own name for the document (a path, a key).
    pub source: String,
    /// The document's title.
    pub title: String,
    /// The headings above the passage, if the document had any.
    pub heading: String,
    /// The text of the passage.
    pub content: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Posting {
    /// The passages the token is in, ascending.
    passages: Vec<u32>,
    /// Where each passage's occurrences start in `places`.
    starts: Vec<u32>,
    /// Each occurrence: the field in the two high bits, the position in the rest. Ascending per passage.
    places: Vec<u32>,
    /// How many passages have the token in the body.
    body: u32,
}

impl Posting {
    fn places_of(&self, at: usize) -> &[u32] {
        let end = self.starts.get(at + 1).map(|&e| e as usize).unwrap_or(self.places.len());
        &self.places[self.starts[at] as usize..end]
    }
}

/// How often a phrase is in one passage, per field.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Found {
    passage: u32,
    counts: [u32; 3],
}

/// A scored passage number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The passage's number.
    pub id: u32,
    /// Its BM25 score under the ranking it came from; higher is better.
    pub score: f64,
}

/// The scores of every passage that matches a list of phrases. Made once by [`Index::rank`] and then
/// cut in different ways: the best overall, or the best among those that hold one more phrase.
pub struct Ranking {
    scores: HashMap<u32, f64>,
}

/// The index. Build it with [`Builder`], keep it with [`Index::save`].
#[derive(Serialize, Deserialize)]
pub struct Index {
    passages: Vec<Passage>,
    lengths: Vec<u32>,
    tokens: u64,
    postings: HashMap<String, Posting>,
    documents: u32,
    rows: u32,
    title_phrases: HashSet<Vec<String>>,
    aliases: HashMap<String, String>,
    plain: HashMap<String, u32>,
    chunk_chars: usize,
    #[serde(skip)]
    frequencies: Mutex<HashMap<String, u32>>,
    #[serde(skip)]
    alias_pattern: std::sync::OnceLock<Option<fancy_regex::Regex>>,
}

/// Takes documents one by one and gives the finished [`Index`].
pub struct Builder {
    index: Index,
    seen: HashSet<(u64, u64)>,
    names: HashMap<String, HashSet<String>>,
}

/// Two independent hashes of a document, to know it again without keeping its text.
fn fingerprint(title: &str, text: &str) -> (u64, u64) {
    use std::hash::{Hash, Hasher};
    let mut a = std::collections::hash_map::DefaultHasher::new();
    (title, text).hash(&mut a);
    let mut b = std::collections::hash_map::DefaultHasher::new();
    (text, title, 0x5a67u16).hash(&mut b);
    (a.finish(), b.finish())
}

impl Default for Builder {
    fn default() -> Self {
        Self::new(DEFAULT_CHUNK_CHARS)
    }
}

impl Builder {
    /// A builder that cuts documents into passages of about `chunk_chars` UTF-16 units.
    pub fn new(chunk_chars: usize) -> Self {
        Builder {
            index: Index {
                passages: Vec::new(),
                lengths: Vec::new(),
                tokens: 0,
                postings: HashMap::new(),
                documents: 0,
                rows: 0,
                title_phrases: HashSet::new(),
                aliases: HashMap::new(),
                plain: HashMap::new(),
                chunk_chars,
                frequencies: Mutex::new(HashMap::new()),
                alias_pattern: std::sync::OnceLock::new(),
            },
            seen: HashSet::new(),
            names: HashMap::new(),
        }
    }

    /// Add one document. `path` only tells how to read it (`.md` by headings, code by lines, anything
    /// else as sentences); `source` is the caller's name for it. A document with the same title and
    /// text as an earlier one is counted but not indexed again; one without a title or text is skipped.
    /// Returns the document's number if it was indexed.
    pub fn add(&mut self, title: &str, text: &str, path: Option<&str>, source: &str) -> Option<u32> {
        let index = &mut self.index;
        index.rows += 1;
        let document = index.rows;
        let title = title.trim();
        if title.is_empty() || text.trim().is_empty() {
            return None;
        }
        let title_words = tokenize(title);
        if title_words.len() >= 2 {
            index.title_phrases.insert(title_words);
        }
        let name = names::casefold(&unicode_normalization::UnicodeNormalization::nfkc(title).collect::<String>());
        self.names.entry(names::fold_latin_accents(&name)).or_default().insert(name);
        for word in plain_words(text).into_iter().collect::<HashSet<_>>() {
            *index.plain.entry(word).or_default() += 1;
        }
        if !self.seen.insert(fingerprint(title, text)) {
            return None;
        }
        index.documents += 1;
        let title_tokens = index_tokens(title);
        for chunk in chunk_document(text, index.chunk_chars, Some(path.unwrap_or("document.txt"))) {
            let id = index.passages.len() as u32 + 1;
            let fields = [title_tokens.clone(), index_tokens(&chunk.heading), index_tokens(&chunk.content)];
            let mut length = 0;
            for (field, tokens) in fields.iter().enumerate() {
                length += tokens.len() as u32;
                let mut in_body = HashSet::new();
                for (position, token) in tokens.iter().enumerate() {
                    let posting = index.postings.entry(token.clone()).or_default();
                    if posting.passages.last() != Some(&id) {
                        posting.passages.push(id);
                        posting.starts.push(posting.places.len() as u32);
                    }
                    posting.places.push((field as u32) << 30 | position as u32);
                    if field == BODY && in_body.insert(token.as_str()) {
                        posting.body += 1;
                    }
                }
            }
            index.lengths.push(length);
            index.tokens += length as u64;
            index.passages.push(Passage {
                id,
                document,
                source: source.to_string(),
                title: title.to_string(),
                heading: chunk.heading,
                content: chunk.content,
            });
        }
        Some(document)
    }

    /// The finished index.
    pub fn finish(mut self) -> Index {
        self.index.aliases = self
            .names
            .into_iter()
            .filter(|(alias, values)| values.len() == 1 && !values.contains(alias))
            .map(|(alias, values)| (alias, values.into_iter().next().unwrap()))
            .collect();
        self.index
    }
}

impl Index {
    /// Write the index to one file.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::File::create(path).with_context(|| format!("cannot write {}", path.display()))?;
        let mut out = zstd::Encoder::new(std::io::BufWriter::new(file), 3)?.auto_finish();
        bincode::serialize_into(&mut out, self)?;
        Ok(())
    }

    /// Read an index written by [`Index::save`].
    pub fn open(path: &Path) -> Result<Index> {
        let file = std::fs::File::open(path).with_context(|| format!("cannot read {}", path.display()))?;
        Ok(bincode::deserialize_from(zstd::Decoder::new(std::io::BufReader::new(file))?)?)
    }

    /// How many passages there are.
    pub fn len(&self) -> usize {
        self.passages.len()
    }

    /// True if nothing was indexed.
    pub fn is_empty(&self) -> bool {
        self.passages.is_empty()
    }

    /// How many distinct documents were indexed.
    pub fn documents(&self) -> usize {
        self.documents as usize
    }

    /// The passage with this number.
    pub fn passage(&self, id: u32) -> &Passage {
        &self.passages[id as usize - 1]
    }

    /// Every passage, in order.
    pub fn passages(&self) -> &[Passage] {
        &self.passages
    }

    pub(crate) fn aliases(&self) -> &HashMap<String, String> {
        &self.aliases
    }

    pub(crate) fn alias_pattern(&self) -> Option<&fancy_regex::Regex> {
        self.alias_pattern.get_or_init(|| names::alias_pattern(&self.aliases)).as_ref()
    }

    pub(crate) fn is_title_phrase(&self, words: &[String]) -> bool {
        self.title_phrases.contains(words)
    }

    /// The weight of a plain word when two passages are compared for the final order: rare words count
    /// more. `None` for a word no document has.
    pub(crate) fn plain_weight(&self, word: &str) -> Option<f64> {
        self.plain.get(word).map(|&n| ((1.0 + self.rows as f64) / (1.0 + n as f64)).ln() + 1.0)
    }

    /// The passages a phrase is in, with how often per field. A phrase of several tokens needs them in
    /// a row in one field.
    fn find(&self, phrase: &[String]) -> Vec<Found> {
        let Some(postings) = phrase.iter().map(|t| self.postings.get(t)).collect::<Option<Vec<_>>>() else {
            return Vec::new();
        };
        let Some(first) = postings.first() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        'passages: for (at, &passage) in first.passages.iter().enumerate() {
            let mut counts = [0u32; 3];
            if postings.len() == 1 {
                for &place in first.places_of(at) {
                    counts[(place >> 30) as usize] += 1;
                }
            } else {
                let mut others = Vec::with_capacity(postings.len() - 1);
                for posting in &postings[1..] {
                    match posting.passages.binary_search(&passage) {
                        Ok(found) => others.push(posting.places_of(found)),
                        Err(_) => continue 'passages,
                    }
                }
                for &place in first.places_of(at) {
                    if others.iter().enumerate().all(|(k, places)| {
                        let next = place + k as u32 + 1;
                        next >> 30 == place >> 30 && places.binary_search(&next).is_ok()
                    }) {
                        counts[(place >> 30) as usize] += 1;
                    }
                }
                if counts == [0, 0, 0] {
                    continue;
                }
            }
            out.push(Found { passage, counts });
        }
        out
    }

    /// True if some passage outside `excluded` holds the phrase.
    pub fn has_match(&self, phrase: &[String], excluded: &HashSet<u32>) -> bool {
        self.find(phrase).iter().any(|found| !excluded.contains(&found.passage))
    }

    /// In how many passages the term (one word, or words joined by blanks) is in the body.
    pub fn frequency(&self, term: &str) -> u32 {
        if let Some(&known) = self.frequencies.lock().unwrap().get(term) {
            return known;
        }
        let phrase = crate::token::phrase(term);
        let count = match phrase.as_slice() {
            [] => 0,
            [one] => self.postings.get(one).map(|p| p.body).unwrap_or(0),
            _ => self.find(&phrase).iter().filter(|found| found.counts[BODY] > 0).count() as u32,
        };
        self.frequencies.lock().unwrap().insert(term.to_string(), count);
        count
    }

    /// The weight of a term among the search terms of a hop: `ln(1 + (N − df + 0.5)/(df + 0.5))`, with
    /// `df` counted in bodies only.
    pub fn term_idf(&self, term: &str) -> f64 {
        let df = self.frequency(term) as f64;
        (1.0 + (self.len() as f64 - df + 0.5) / (df + 0.5)).ln()
    }

    /// Score every passage that holds at least one of the phrases.
    pub fn rank(&self, phrases: &[Vec<String>]) -> Ranking {
        let total = self.len() as f64;
        let average = if self.is_empty() { 1.0 } else { self.tokens as f64 / total };
        let mut scores: HashMap<u32, f64> = HashMap::new();
        for phrase in phrases {
            let found = self.find(phrase);
            let hits = found.len() as f64;
            let mut idf = ((total - hits + 0.5) / (hits + 0.5)).ln();
            if idf <= 0.0 {
                idf = 1e-6;
            }
            for one in found {
                let frequency: f64 = (0..3).map(|f| one.counts[f] as f64 * FIELD_WEIGHTS[f]).sum();
                let length = self.lengths[one.passage as usize - 1] as f64;
                *scores.entry(one.passage).or_insert(0.0) += idf * (frequency * (K1 + 1.0)) / (frequency + K1 * (1.0 - B + B * length / average));
            }
        }
        Ranking { scores }
    }

    /// The best `limit` passages of a ranking that are not in `excluded` and, if `holding` is given,
    /// hold that phrase. Best first; equal scores by passage number.
    pub fn top(&self, ranking: &Ranking, holding: Option<&[String]>, excluded: &HashSet<u32>, limit: usize) -> Vec<Hit> {
        let mut hits: Vec<Hit> = match holding {
            Some(phrase) => self
                .find(phrase)
                .into_iter()
                .filter(|found| !excluded.contains(&found.passage))
                .filter_map(|found| ranking.scores.get(&found.passage).map(|&score| Hit { id: found.passage, score }))
                .collect(),
            None => ranking.scores.iter().filter(|(id, _)| !excluded.contains(id)).map(|(&id, &score)| Hit { id, score }).collect(),
        };
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
        hits.truncate(limit);
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::phrase;

    fn small() -> Index {
        let mut builder = Builder::default();
        builder.add("Lionel Messi", "Lionel Messi signed for Barcelona in 2000. He scored many goals.", None, "a");
        builder.add("Copa del Rey", "The Copa del Rey is a Spanish cup. Messi scored in the final.", None, "b");
        builder.add("Half-ounce", "A half-ounce coin. Nothing about football.", None, "c");
        builder.add("Lionel Messi", "Lionel Messi signed for Barcelona in 2000. He scored many goals.", None, "again");
        builder.finish()
    }

    fn ids(hits: &[Hit]) -> Vec<u32> {
        hits.iter().map(|h| h.id).collect()
    }

    #[test]
    fn a_repeated_document_is_indexed_once_and_numbers_follow_the_input() {
        let index = small();
        assert_eq!((index.len(), index.documents()), (3, 3));
        assert_eq!(index.passage(3).document, 3);
        assert_eq!(index.passage(1).source, "a");
    }

    #[test]
    fn a_word_in_the_title_counts_for_more_than_in_the_body() {
        let index = small();
        let ranking = index.rank(&[phrase("messi")]);
        assert_eq!(ids(&index.top(&ranking, None, &HashSet::new(), 10)), [1, 2]);
    }

    #[test]
    fn a_phrase_needs_its_words_in_a_row_in_one_field() {
        let index = small();
        assert!(index.has_match(&phrase("lionel messi"), &HashSet::new()));
        assert!(!index.has_match(&phrase("messi lionel"), &HashSet::new()));
        assert!(index.has_match(&phrase("half-ounce"), &HashSet::new()));
        assert!(!index.has_match(&phrase("coin ounce"), &HashSet::new()));
        // "copa del rey" is in the title of 2 and, with the function word gone, in its body.
        assert_eq!(index.frequency("copa del rey"), 1);
        assert_eq!(index.frequency("messi"), 2);
        assert_eq!(index.frequency("nowhere"), 0);
    }

    #[test]
    fn the_best_can_be_asked_among_passages_holding_one_more_phrase_or_without_some() {
        let index = small();
        let ranking = index.rank(&[phrase("messi"), phrase("scored"), phrase("coin")]);
        assert_eq!(ids(&index.top(&ranking, Some(&phrase("coin")), &HashSet::new(), 10)), [3]);
        let without: HashSet<u32> = [1].into();
        assert_eq!(ids(&index.top(&ranking, None, &without, 10)).len(), 2);
        assert_eq!(index.top(&ranking, None, &HashSet::new(), 1).len(), 1);
    }

    #[test]
    fn the_index_comes_back_from_a_file_as_it_was() {
        let index = small();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.sag");
        index.save(&path).unwrap();
        let back = Index::open(&path).unwrap();
        assert_eq!(back.passages(), index.passages());
        let ranking = back.rank(&[phrase("barcelona")]);
        assert_eq!(ids(&back.top(&ranking, None, &HashSet::new(), 10)), [1]);
    }
}
