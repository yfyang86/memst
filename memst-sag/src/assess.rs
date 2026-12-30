//! Why a search missed a passage it should have found, given the passages that were needed.
//!
//! This needs the answer key, so it is for measuring and not for a search in use; a search in
//! use has [`Verdict`](crate::Verdict). Every needed passage that is not among the first
//! `top` of the result is put in one of four classes, by what the trace shows happened to it.

use crate::search::Found;
use std::collections::{HashMap, HashSet};

/// What went wrong for one needed passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Failure {
    /// It was never brought in, and no needed passage was in the first pool: the question's
    /// own words led nowhere, so there was nothing to go on from.
    FirstHopMiss,
    /// It was never brought in, though a needed passage was found and used as a seed: the
    /// terms taken from the seeds did not reach it.
    BridgeBroke,
    /// The judge had the means and said no: it scored this passage below the floor, or a
    /// needed passage stood in the first pool and none was chosen as a seed.
    FalseNegative,
    /// The judge scored it at or above the floor, and still put `top` others before it.
    FalsePositive,
}

impl Failure {
    /// A few words for a report.
    pub fn name(self) -> &'static str {
        match self {
            Failure::FirstHopMiss => "first-hop miss",
            Failure::BridgeBroke => "bridge broke",
            Failure::FalseNegative => "judged not needed",
            Failure::FalsePositive => "outranked by others",
        }
    }
}

/// The needed passages missing from the first `top` of `found`, each with its class. `floor`
/// is the score below which the judge is taken to have said no (0.1 in the measurements).
pub fn failures(found: &Found, needed: &[u32], top: usize, floor: f64) -> Vec<(u32, Failure)> {
    let needed_set: HashSet<u32> = needed.iter().copied().collect();
    let got: HashSet<u32> = found.passages.iter().take(top).map(|p| p.id).collect();
    let hops = &found.trace.hops;
    // The score each passage had the last time it was judged.
    let mut last: HashMap<u32, f64> = HashMap::new();
    for hop in hops {
        last.extend(hop.scored.iter().copied());
    }
    let in_first = hops.first().is_some_and(|hop| hop.pool.iter().any(|id| needed_set.contains(id)));
    let followed = hops.iter().any(|hop| hop.seeds.iter().any(|id| needed_set.contains(id)));
    needed
        .iter()
        .filter(|id| !got.contains(id))
        .map(|id| {
            let class = match last.get(id) {
                Some(score) if *score < floor => Failure::FalseNegative,
                Some(_) => Failure::FalsePositive,
                None if !in_first => Failure::FirstHopMiss,
                None if !followed => Failure::FalseNegative,
                None => Failure::BridgeBroke,
            };
            (*id, class)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{HopTrace, Scored, Trace};

    fn found(top: &[u32], hops: Vec<HopTrace>) -> Found {
        let passages = top.iter().map(|id| { let mut one = Scored::default(); one.id = *id; one }).collect();
        Found { passages, trace: Trace { hops, ..Trace::default() }, ..Found::default() }
    }

    fn hop(pool: &[u32], scored: &[(u32, f64)], seeds: &[u32]) -> HopTrace {
        HopTrace { pool: pool.to_vec(), scored: scored.to_vec(), seeds: seeds.to_vec(), ..HopTrace::default() }
    }

    #[test]
    fn each_missing_passage_gets_the_class_its_history_shows() {
        // 1 is found. 2 was judged low. 3 was judged well and outranked. 4 never came in.
        let search = found(&[1, 9], vec![hop(&[1, 2, 3, 9], &[(1, 0.9), (9, 0.6), (3, 0.4), (2, 0.01)], &[1, 9])]);
        assert_eq!(failures(&search, &[1, 2, 3, 4], 2, 0.1), [(2, Failure::FalseNegative), (3, Failure::FalsePositive), (4, Failure::BridgeBroke)]);
    }

    #[test]
    fn nothing_needed_in_the_first_pool_is_a_first_hop_miss() {
        let search = found(&[9], vec![hop(&[9, 8], &[(9, 0.5), (8, 0.2)], &[9])]);
        assert_eq!(failures(&search, &[4, 5], 10, 0.1), [(4, Failure::FirstHopMiss), (5, Failure::FirstHopMiss)]);
    }

    #[test]
    fn a_needed_passage_found_and_not_followed_is_the_judges_no() {
        // 1 is in the first pool but 9 was the seed, so 4 was never looked for from 1.
        let search = found(&[9], vec![hop(&[9, 1], &[(9, 0.5), (1, 0.3)], &[9])]);
        assert_eq!(failures(&search, &[1, 4], 1, 0.1), [(1, Failure::FalsePositive), (4, Failure::FalseNegative)]);
    }

    #[test]
    fn the_latest_score_counts() {
        let search = found(&[9], vec![hop(&[2, 9], &[(2, 0.6), (9, 0.5)], &[2]), hop(&[7], &[(9, 0.8), (2, 0.02)], &[])]);
        assert_eq!(failures(&search, &[2], 1, 0.1), [(2, Failure::FalseNegative)]);
    }
}
