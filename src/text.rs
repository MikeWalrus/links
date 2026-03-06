use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::types::{SelectionLineColumns, SentenceRange, TokenInfo};

pub fn group_tokens_into_sentences(tokens: &[TokenInfo]) -> Vec<SentenceRange> {
    let mut ordered = tokens.to_vec();
    ordered.sort_by_key(|t| t.token_index);

    let mut out = Vec::new();
    let mut sentence_start = None;
    let mut last_non_empty_idx = None;

    for token in &ordered {
        let trimmed = token.text.trim();
        if trimmed.is_empty() {
            continue;
        }

        if sentence_start.is_none() {
            sentence_start = Some(token.token_index);
        }
        last_non_empty_idx = Some(token.token_index);

        if ends_sentence(trimmed) || has_mid_sentence_boundary(trimmed) {
            if let Some(start) = sentence_start.take() {
                out.push(SentenceRange {
                    start,
                    end: token.token_index.saturating_add(1),
                });
            }
            last_non_empty_idx = None;
        }
    }

    if let (Some(start), Some(last_idx)) = (sentence_start, last_non_empty_idx) {
        out.push(SentenceRange {
            start,
            end: last_idx.saturating_add(1),
        });
    }

    out
}

fn ends_sentence(text: &str) -> bool {
    text.ends_with('.') || text.ends_with('!') || text.ends_with('?')
}

fn has_mid_sentence_boundary(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        let c = chars[i];
        if c != '.' && c != '!' && c != '?' {
            continue;
        }

        let mut j = i + 1;
        while j < chars.len()
            && (chars[j].is_whitespace() || matches!(chars[j], '"' | '\'' | ')' | ']'))
        {
            j += 1;
        }

        if j < chars.len() && chars[j].is_uppercase() {
            return true;
        }
    }
    false
}

pub fn token_signature(tokens: &[TokenInfo]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for token in tokens {
        token.id.hash(&mut hasher);
        token.text.hash(&mut hasher);
        token.source_index.hash(&mut hasher);
        token.token_index.hash(&mut hasher);
    }
    hasher.finish()
}

pub fn sentence_text_from_range(tokens: &[TokenInfo], range: &SentenceRange) -> String {
    let mut selected: Vec<&TokenInfo> = tokens
        .iter()
        .filter(|t| t.token_index >= range.start && t.token_index < range.end)
        .collect();
    selected.sort_by_key(|t| t.token_index);

    let mut out = String::new();
    let mut prev = "";
    for token in selected {
        let current = token.text.trim();
        if current.is_empty() {
            continue;
        }
        if !out.is_empty() && needs_space(prev, current) {
            out.push(' ');
        }
        out.push_str(current);
        prev = current;
    }
    out
}

fn needs_space(prev: &str, current: &str) -> bool {
    let starts_with_no_space = [".", ",", ";", ":", "!", "?", ")", "]", "}", "'"];
    let ends_with_no_space = ["(", "[", "{", "\"", "'"];
    !starts_with_no_space.iter().any(|p| current.starts_with(p))
        && !ends_with_no_space.iter().any(|p| prev.ends_with(p))
}

pub fn sentence_char_range(tokens: &[TokenInfo], range: &SentenceRange) -> (usize, usize) {
    let mut selected: Vec<&TokenInfo> = tokens
        .iter()
        .filter(|t| t.token_index >= range.start && t.token_index < range.end)
        .collect();
    selected.sort_by_key(|t| t.token_index);
    if let (Some(first), Some(last)) = (selected.first(), selected.last()) {
        (first.char_start, last.char_end)
    } else {
        (0, 0)
    }
}

pub fn build_selection_instruction(
    task_type: &str,
    origin_kind: &str,
    origin_ref: &str,
    selection: Option<&SelectionLineColumns>,
    sentence_text: &str,
) -> String {
    let location = if let Some(s) = selection {
        format!(
            "- line_start={}\n- col_start={}\n- line_end={}\n- col_end={}",
            s.line_start, s.col_start, s.line_end, s.col_end
        )
    } else {
        "- line_start=(unavailable)\n- col_start=(unavailable)\n- line_end=(unavailable)\n- col_end=(unavailable)".to_string()
    };
    let origin_line = if origin_ref.is_empty() {
        format!("Origin: {origin_kind}")
    } else {
        format!("Origin: {origin_kind}\n{origin_ref}")
    };
    format!(
        "Handle a {task_type} task.\n\
{origin_line}\n\
Selection:\n\
{location}\n\
- selected_text=\"{sentence_text}\""
    )
}

pub fn render_result_filename(template: &str) -> String {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        "paper.txt".to_string()
    } else {
        trimmed.to_string()
    }
}
