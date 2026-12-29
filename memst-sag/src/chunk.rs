//! Cutting a document into passages without cutting a sentence.
//!
//! Markdown is cut at headings, blank lines and code fences first, and a passage carries the headings
//! above it. Sentences are then packed up to a target size counted in UTF-16 units, a passage under the
//! same heading starts with the last sentence or so of the one before it, and a sentence longer than the
//! target stays whole. The rules are SAG2's (`chunking.py`, policy `desktop-sentences-v1`).

use regex::Regex;
use std::sync::OnceLock;

/// The default target size of a passage, in UTF-16 units.
pub const DEFAULT_CHUNK_CHARS: usize = 2200;

const CODE_SUFFIXES: &str = "rs py js jsx ts tsx mjs cjs go java c h cpp hpp cc cs rb php swift kt kts scala sh bash zsh ps1 sql html htm css scss vue svelte r lua dart json jsonc yaml yml toml ini cfg conf xml";
const CODE_NAMES: [&str; 4] = ["Dockerfile", "Containerfile", "Makefile", "CMakeLists.txt"];
const CLOSERS: &str = "\"'”’）)]}";
const ENDS: &str = "。！？!?";

/// One passage of a document.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    /// The headings above the passage, outermost first, joined by ` / `.
    pub heading: String,
    /// Where the passage is in the document, as ranges of characters (not bytes).
    pub spans: Vec<(usize, usize)>,
    /// The text of the passage: the ranges, joined by a blank line where they do not touch.
    pub content: String,
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

fn units(source: &[char], start: usize, end: usize) -> usize {
    source[start..end].iter().map(|c| c.len_utf16()).sum()
}

fn text(source: &[char], start: usize, end: usize) -> String {
    source[start..end].iter().collect()
}

fn sentence_ranges(source: &[char], start: usize, end: usize, code: bool) -> Vec<(usize, usize)> {
    let (mut cursor, mut position) = (start, start);
    let mut result = Vec::new();
    while position < end {
        let c = source[position];
        let boundary = if code {
            c == '\n'
        } else {
            ENDS.contains(c) || c == '.' && (position + 1 == end || is_space(source[position + 1]) || CLOSERS.contains(source[position + 1]))
        };
        position += 1;
        if !boundary {
            continue;
        }
        if !code {
            while position < end && (is_space(source[position]) || ENDS.contains(source[position]) || CLOSERS.contains(source[position])) {
                position += 1;
            }
        }
        result.push((cursor, position));
        cursor = position;
    }
    if cursor < end {
        result.push((cursor, end));
    }
    result
}

fn content_of(source: &[char], spans: &[(usize, usize)]) -> String {
    let mut result = String::new();
    for &(start, end) in spans {
        let part = text(source, start, end);
        if !result.is_empty() && !result.ends_with('\n') && !part.starts_with('\n') {
            result.push_str("\n\n");
        }
        result.push_str(&part);
    }
    result
}

fn trimmed(source: &[char], start: usize, end: usize) -> String {
    text(source, start, end).trim_matches(is_space).to_string()
}

/// Cut `source` into passages of about `target` UTF-16 units. `path` decides how the text is read: a
/// `.md` file by its headings, a code file line by line, anything else as plain sentences.
pub fn chunk_document(source: &str, target: usize, path: Option<&str>) -> Vec<Chunk> {
    static HEADING: OnceLock<Regex> = OnceLock::new();
    static FENCE: OnceLock<Regex> = OnceLock::new();
    let heading_re = HEADING.get_or_init(|| Regex::new(r"^\s{0,3}(#{1,6})\s+(.+?)\s*#*\s*$").unwrap());
    let fence_re = FENCE.get_or_init(|| Regex::new(r"^\s{0,3}(`{3,}|~{3,})").unwrap());
    let target = target.max(2);
    let path = std::path::Path::new(path.unwrap_or("document.md"));
    let suffix = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let markdown = suffix == "md" || suffix == "markdown";
    let code = CODE_SUFFIXES.split(' ').any(|s| s == suffix) || CODE_NAMES.contains(&name);
    let chars: Vec<char> = source.chars().collect();
    let source = &chars[..];

    let mut lines = Vec::new();
    let (mut start, mut i) = (0, 0);
    while i < source.len() {
        if source[i] == '\r' || source[i] == '\n' {
            lines.push((start, i));
            if source[i] == '\r' && source.get(i + 1) == Some(&'\n') {
                i += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    lines.push((start, source.len()));

    // (heading, start, end, is code)
    let mut blocks: Vec<(String, usize, usize, bool)> = Vec::new();
    if !markdown {
        if !trimmed(source, 0, source.len()).is_empty() {
            blocks.push((String::new(), 0, source.len(), code));
        }
    } else {
        let mut headings: Vec<String> = Vec::new();
        let mut first: Option<usize> = None;
        let mut fence: Option<String> = None;
        let mut front = trimmed(source, lines[0].0, lines[0].1) == "---";
        let flush = |first: &mut Option<usize>, last: usize, is_code: bool, headings: &[String], blocks: &mut Vec<(String, usize, usize, bool)>| {
            if let Some(from) = first.take() {
                let (start, end) = (lines[from].0, lines[last].1);
                if !trimmed(source, start, end).is_empty() {
                    let heading = headings.iter().filter(|h| !h.is_empty()).cloned().collect::<Vec<_>>().join(" / ");
                    blocks.push((heading, start, end, is_code));
                }
            }
        };
        for (i, &(start, end)) in lines.iter().enumerate() {
            let line = text(source, start, end);
            if front {
                let body = line.trim_matches(is_space);
                if i > 0 && (body == "---" || body == "...") {
                    front = false;
                }
                continue;
            }
            if let Some(found) = fence_re.captures(&line) {
                let marker = found[1].to_string();
                match &fence {
                    None => {
                        if i > 0 {
                            flush(&mut first, i - 1, false, &headings, &mut blocks);
                        }
                        first = Some(i);
                        fence = Some(marker);
                    }
                    Some(open) if open.starts_with(&marker[..1]) && marker.len() >= open.len() => {
                        fence = None;
                        flush(&mut first, i, true, &headings, &mut blocks);
                    }
                    Some(_) => {}
                }
                continue;
            }
            if fence.is_some() {
                continue;
            }
            if let Some(found) = heading_re.captures(&line) {
                if i > 0 {
                    flush(&mut first, i - 1, false, &headings, &mut blocks);
                }
                let level = found[1].len();
                headings.resize(level, String::new());
                headings[level - 1] = found[2].to_string();
            } else if line.trim_matches(is_space).is_empty() {
                if i > 0 {
                    flush(&mut first, i - 1, false, &headings, &mut blocks);
                }
            } else if first.is_none() {
                first = Some(i);
            }
        }
        flush(&mut first, lines.len() - 1, fence.is_some(), &headings, &mut blocks);
    }

    let overlap = if target >= 160 { 80 } else { 0 };
    let limit = target - if overlap > 0 { overlap + 2 } else { 0 };
    let mut chunks: Vec<(String, Vec<(usize, usize)>)> = Vec::new();
    let mut sentences_of: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut length = 0;
    for (heading, start, end, code) in &blocks {
        let (start, end, code) = (*start, *end, *code);
        let mut groups = Vec::new();
        let (mut cursor, mut used) = (start, 0);
        for (s, e) in sentence_ranges(source, start, end, code) {
            let size = units(source, s, e);
            if used > 0 && used + size > limit {
                groups.push((cursor, s));
                cursor = s;
                used = 0;
            }
            used += size;
        }
        if cursor < end {
            groups.push((cursor, end));
        }
        for (s, e) in groups {
            let size = units(source, s, e);
            let group_sentences = sentence_ranges(source, s, e, code);
            let fresh = match chunks.last() {
                Some((last_heading, _)) => last_heading != heading || length + 2 + size > limit,
                None => true,
            };
            if fresh {
                chunks.push((heading.clone(), vec![(s, e)]));
                sentences_of.push(group_sentences);
                length = size;
            } else {
                chunks.last_mut().unwrap().1.push((s, e));
                sentences_of.last_mut().unwrap().extend(group_sentences);
                length += 2 + size;
            }
        }
    }
    for i in (1..chunks.len()).rev() {
        if overlap == 0 || chunks[i - 1].0 != chunks[i].0 {
            continue;
        }
        let mut prefix = Vec::new();
        let mut used = 0;
        for &(start, end) in sentences_of[i - 1].iter().rev() {
            let size = units(source, start, end);
            if !prefix.is_empty() && used + size > overlap {
                break;
            }
            prefix.push((start, end));
            used += size;
            if used >= overlap {
                break;
            }
        }
        prefix.reverse();
        prefix.extend(chunks[i].1.iter().copied());
        chunks[i].1 = prefix;
    }
    chunks
        .into_iter()
        .map(|(heading, spans)| {
            let mut merged: Vec<(usize, usize)> = Vec::new();
            for (start, end) in spans {
                match merged.last_mut() {
                    Some(last) if start <= last.1 => last.1 = last.1.max(end),
                    _ => merged.push((start, end)),
                }
            }
            let content = content_of(source, &merged);
            Chunk { heading, spans: merged, content }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_plain_text_is_one_passage_with_its_text_unchanged() {
        let chunks = chunk_document(" One sentence. Another one!  ", DEFAULT_CHUNK_CHARS, Some("document.txt"));
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].content, " One sentence. Another one!  ");
        assert_eq!(chunks[0].heading, "");
    }

    #[test]
    fn a_long_text_is_cut_between_sentences_and_passages_overlap() {
        let sentence = "This sentence is exactly forty units long. ";
        let source = sentence.repeat(20);
        let chunks = chunk_document(&source, 200, Some("document.txt"));
        assert!(chunks.len() > 5);
        for chunk in &chunks {
            assert!(chunk.content.starts_with("This sentence") && chunk.content.trim_end().ends_with("long."), "{:?}", chunk.content);
        }
        // The second passage starts with the end of the first.
        assert!(chunks[1].spans[0].0 < chunks[0].spans.last().unwrap().1);
    }

    #[test]
    fn markdown_passages_carry_their_headings_and_keep_code_fences_whole() {
        let source = "---\ntitle: x\n---\n# Guide\n\nIntro text.\n\n## Install\n\nRun this:\n\n```sh\ncargo build\n\ncargo test\n```\n\n## Use\n\nCall it.\n";
        let chunks = chunk_document(source, DEFAULT_CHUNK_CHARS, Some("guide.md"));
        let seen: Vec<(&str, &str)> = chunks.iter().map(|c| (c.heading.as_str(), c.content.as_str())).collect();
        assert_eq!(
            seen,
            [
                ("Guide", "Intro text."),
                ("Guide / Install", "Run this:\n\n```sh\ncargo build\n\ncargo test\n```"),
                ("Guide / Use", "Call it."),
            ]
        );
    }

    #[test]
    fn a_sentence_longer_than_the_target_stays_whole() {
        let long = "word ".repeat(100);
        let chunks = chunk_document(&format!("Short one. {long}. Short two."), 160, Some("document.txt"));
        assert!(chunks.iter().any(|c| c.content.contains(long.trim_end())));
    }
}
