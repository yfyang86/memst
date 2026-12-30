//! Multi-hop lexical search with a judge, after SAG2.
//!
//! A question whose answer needs two or three passages often shares words with the first of them only.
//! This crate finds the others without embeddings and without a graph built beforehand: it searches by
//! BM25, lets a [`Judge`] say which passages are needed, takes rare words and names from those, and
//! searches again with them. At most two such hops.
//!
//! ```
//! use memst_sag::{Builder, Config, Evidence, Passage};
//!
//! let mut builder = Builder::default();
//! builder.add("The Long Road", "The Long Road is a film directed by Maria Keller.", None, "film");
//! builder.add("Maria Keller", "Maria Keller was born in Brixen.", None, "person");
//! let index = builder.finish();
//!
//! // Any model, or none: here a rule that accepts every passage.
//! let mut judge = |_: &str, candidates: &[&Passage], _: &[Evidence]| Ok(vec![1.0; candidates.len()]);
//! let found = index.search("Where was the director of The Long Road born?", &mut judge, &Config::default()).unwrap();
//! assert_eq!(found.passages.len(), 2);
//! ```
//!
//! The method and its constants are those of SAG2 (Wu, Liang and Li, "SAG2: Embedding-Free Multi-Hop
//! Retrieval with BM25 and Decision Models", arXiv:2610.22588; code at `Zleap-AI/SAG-Benchmark`, MIT).
//! This is a reimplementation checked against that code step by step; see `benchmarks/sag`.

mod fold_table;

pub mod assess;
pub mod chunk;
pub mod index;
#[cfg(feature = "judges")]
pub mod judge;
pub mod names;
pub mod search;
pub mod token;

pub use index::{Builder, Hit, Index, Passage};
pub use search::{Config, Evidence, Found, Gate, HopTrace, Judge, Scored, Term, Trace, Verdict};
