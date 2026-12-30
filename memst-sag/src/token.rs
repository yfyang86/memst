//! Words for the index and for queries.
//!
//! Two steps, kept apart because SAG2 keeps them apart. [`tokenize`] gives the words a text is made of:
//! Unicode-normalised, lowercased, cut by jieba in search mode (so Chinese is cut into words, and a
//! joined Latin token such as `half-ounce` also gives `half` and `ounce`), without function words.
//! [`fold`] is what the index then does to each word: split it where it is not a letter or a digit and
//! take the accent off Latin letters, as SQLite's `unicode61` does. A word can so be several index
//! tokens, and it is then looked up as a phrase.

use crate::fold_table::{DROPPED, FOLDED};
use jieba_rs::Jieba;
use std::collections::HashSet;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

/// Function words that are neither indexed nor searched. The list is SAG2's.
pub const STOPWORDS: &str = "的 了 是 在 和 与 或 哪 什么 哪个 哪些 如何 怎么 为什么 是否 这 那 一个 一种 请 我 你 他 它 吗 呢 吧 地 得 \
    the a an of in on at to for and or is are was were be by with from which what who how when \
    where does do did that this it as";

fn jieba() -> &'static Jieba {
    static JIEBA: OnceLock<Jieba> = OnceLock::new();
    JIEBA.get_or_init(Jieba::new)
}

fn stopwords() -> &'static HashSet<&'static str> {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    WORDS.get_or_init(|| STOPWORDS.split_whitespace().collect())
}

/// True for a letter, a digit or another number sign: what a word has to contain to be kept.
pub fn is_content(c: char) -> bool {
    c.is_alphabetic() && !is_mark(c) || c.is_numeric()
}

/// Combining marks count as alphabetic in Rust when they are vowel signs; a word is not made of them.
fn is_mark(c: char) -> bool {
    use unicode_normalization::char::is_combining_mark;
    is_combining_mark(c)
}

/// The words of `text`, in order, with the shorter dictionary words inside a long one before it.
pub fn tokenize(text: &str) -> Vec<String> {
    let normal: String = text.nfkc().collect::<String>().to_lowercase();
    jieba()
        .cut_for_search(&normal, true)
        .into_iter()
        .map(|token| token.word)
        .filter(|word| word.chars().any(is_content) && !stopwords().contains(word))
        .map(str::to_string)
        .collect()
}

/// The index tokens of one word: split at anything that is not a letter or digit, accents off.
pub fn fold(word: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in word.chars() {
        if DROPPED.contains(&c) {
            continue;
        }
        if is_content(c) || is_private(c) {
            current.push(match FOLDED.binary_search_by_key(&c, |pair| pair.0) {
                Ok(at) => FOLDED[at].1,
                Err(_) => c,
            });
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn is_private(c: char) -> bool {
    matches!(c as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

/// The index tokens of a whole text: every word of [`tokenize`], folded.
pub fn index_tokens(text: &str) -> Vec<String> {
    tokenize(text).iter().flat_map(|word| fold(word)).collect()
}

/// The index tokens of a term that is already words joined by blanks (as a name phrase is).
pub fn phrase(term: &str) -> Vec<String> {
    fold(term)
}

/// The distinct words of a question, at most eighty, in the order they come.
pub fn query_terms(question: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    tokenize(question).into_iter().filter(|word| seen.insert(word.clone())).take(80).collect()
}

/// Lowercase runs of letters and digits, for the vectors the final ordering compares passages by.
pub fn plain_words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    let mut current = String::new();
    for c in lower.chars() {
        if c.is_alphabetic() && !is_mark(c) || c.is_numeric() {
            current.push(c);
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_words_lose_function_words_and_keep_joined_tokens() {
        assert_eq!(
            tokenize("When was the person who Messi's goals in Copa del Rey compared to get signed by Barcelona?"),
            ["person", "messi", "s", "goals", "copa", "del", "rey", "compared", "get", "signed", "barcelona"]
        );
        assert_eq!(tokenize("a half-ounce of A.H.G. v2.1"), ["half", "ounce", "half-ounce", "a.h.g", "v2", "v2.1"]);
    }

    #[test]
    fn chinese_is_cut_into_words_with_the_words_inside_them() {
        let words = tokenize("小明硕士毕业于中国科学院计算所");
        assert!(words.contains(&"中国科学院".to_string()) && words.contains(&"科学院".to_string()), "{words:?}");
        assert!(words.contains(&"小明".to_string()) && words.contains(&"硕士".to_string()), "{words:?}");
    }

    #[test]
    fn folding_splits_at_signs_and_takes_latin_accents_off() {
        assert_eq!(fold("half-ounce"), ["half", "ounce"]);
        assert_eq!(fold("a.h.g"), ["a", "h", "g"]);
        assert_eq!(fold("é"), ["e"]);
        assert_eq!(fold("ньютон"), ["ньютон"]);
        assert_eq!(phrase("lionel messi"), ["lionel", "messi"]);
    }

    #[test]
    fn a_question_gives_each_word_once() {
        assert_eq!(query_terms("the cat and the other cat"), ["cat", "other"]);
    }
}
