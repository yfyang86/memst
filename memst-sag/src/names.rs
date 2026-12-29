//! Names: finding them in a passage, and mending a name written without its accents.
//!
//! A name here is two or more capitalised words in a row (`Lionel Messi`, `J. R. R. Tolkien`). It is
//! searched as one phrase, which is what keeps a hop from following `Lionel` alone. This only sees
//! scripts that have capitals; for the rest the words of the tokenizer are all there is.

use crate::index::Index;
use crate::token::{phrase, tokenize};
use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use unicode_normalization::char::canonical_combining_class;
use unicode_normalization::UnicodeNormalization;
use unicode_script::{Script, UnicodeScript};

const NAME_WORD: &str = r"(?:\p{Lu}\.|\p{Lu}[\p{L}\p{M}]*(?:[-’']\p{Lu}[\p{L}\p{M}]*)*)";

fn names_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(&format!(r"(?<![\p{{L}}\p{{N}}]){NAME_WORD}(?:[ \t]+{NAME_WORD})+(?![\p{{L}}\p{{N}}])")).unwrap())
}

fn sentence_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?<!\b[A-Z])[.!?]\s+|[。！？]+\s*|\n+").unwrap())
}

/// The sentences of a passage. A full stop after a single capital (`J. Smith`) does not end one.
pub fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    for found in sentence_pattern().find_iter(text).flatten() {
        out.push(&text[from..found.start()]);
        from = found.end();
    }
    out.push(&text[from..]);
    out
}

/// The names in a sentence, as byte ranges, left to right.
pub fn names_in(text: &str) -> Vec<(usize, usize)> {
    names_pattern().find_iter(text).flatten().map(|m| (m.start(), m.end())).collect()
}

/// Lowercase for comparing names, with the few letters that lowercase alone leaves apart.
pub(crate) fn casefold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.to_lowercase().chars() {
        match c {
            'ß' => out.push_str("ss"),
            'ς' => out.push('σ'),
            'ſ' => out.push('s'),
            other => out.push(other),
        }
    }
    out
}

/// The text with accents taken off Latin letters only.
pub(crate) fn fold_latin_accents(text: &str) -> String {
    let mut out = String::new();
    let mut latin_base = false;
    for c in text.nfkd() {
        if canonical_combining_class(c) != 0 {
            if !latin_base {
                out.push(c);
            }
        } else {
            out.push(c);
            latin_base = c.script() == Script::Latin;
        }
    }
    out.nfkc().collect()
}

/// One pattern that finds any of the accent-less names, longest first, as whole words, in any case.
pub(crate) fn alias_pattern(aliases: &HashMap<String, String>) -> Option<Regex> {
    if aliases.is_empty() {
        return None;
    }
    let mut keys: Vec<&String> = aliases.keys().collect();
    keys.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()).then(a.cmp(b)));
    let any = keys.iter().map(|key| regex::escape(key)).collect::<Vec<_>>().join("|");
    fancy_regex::RegexBuilder::new(&format!(r"(?<![\p{{L}}\p{{N}}])(?i:{any})(?![\p{{L}}\p{{N}}])"))
        .delegate_size_limit(1 << 30)
        .delegate_dfa_size_limit(1 << 28)
        .build()
        .ok()
}

impl Index {
    /// Where the text has a name without its accents (`Jesus Aranguren`) that the index does not hold
    /// but whose accented form it does (`Jesús Aranguren`), put the accented form.
    pub fn repair_names(&self, text: &str, excluded: &HashSet<u32>) -> String {
        let Some(pattern) = self.alias_pattern() else {
            return text.to_string();
        };
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        for found in pattern.find_iter(text).flatten() {
            let source = found.as_str();
            out.push_str(&text[from..found.start()]);
            from = found.end();
            let held = |name: &str| self.has_match(&phrase(&tokenize(name).join(" ")), excluded);
            match self.aliases().get(&casefold(source)) {
                Some(target) if !held(source) && held(target) => out.push_str(target),
                _ => out.push_str(source),
            }
        }
        out.push_str(&text[from..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Builder;

    #[test]
    fn names_are_runs_of_capitalised_words() {
        let text = "In 2000 Lionel Messi met J. R. R. Tolkien and Jean-Paul Sartre in Paris.";
        let found: Vec<&str> = names_in(text).into_iter().map(|(a, b)| &text[a..b]).collect();
        assert_eq!(found, ["Lionel Messi", "J. R. R. Tolkien", "Jean-Paul Sartre"]);
    }

    #[test]
    fn sentences_end_at_stops_but_not_after_an_initial() {
        assert_eq!(sentences("He met J. Smith. Then he left!\nNew line。还有"), ["He met J. Smith", "Then he left", "New line", "还有"]);
    }

    #[test]
    fn accents_come_off_latin_letters_only() {
        assert_eq!(fold_latin_accents("jesús aranguren"), "jesus aranguren");
        assert_eq!(fold_latin_accents("й"), "й");
    }

    #[test]
    fn a_name_without_accents_is_mended_when_only_the_accented_one_is_indexed() {
        let mut builder = Builder::default();
        builder.add("Jesús Aranguren", "Jesús Aranguren was a Spanish footballer.", None, "a");
        builder.add("Paris", "Paris is in France.", None, "b");
        let index = builder.finish();
        assert_eq!(index.repair_names("Where was jesus aranguren born?", &HashSet::new()), "Where was jesús aranguren born?");
        assert_eq!(index.repair_names("Where is Paris?", &HashSet::new()), "Where is Paris?");
    }
}
