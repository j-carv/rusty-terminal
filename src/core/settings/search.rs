//! Fuzzy search over the schema: accent- and case-insensitive, every word of the query must
//! match, in order, as a subsequence of the label, category, key or description.

use super::schema::{Setting, SETTINGS};

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// Index into [`SETTINGS`].
    pub index: usize,
    /// Char positions of the label matched by the query, for highlighting.
    pub label_marks: Vec<usize>,
}

/// Lowercases and strips the diacritics used in Portuguese.
pub fn fold(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        other => other,
    }
}

fn folded(text: &str) -> Vec<char> {
    text.chars().map(fold).collect()
}

/// Matches `word` in `text`: as a substring, or (unless `exact`) as a subsequence. Returns the
/// score and the matched positions.
fn match_word(word: &[char], text: &[char], exact: bool) -> Option<(i32, Vec<usize>)> {
    if word.is_empty() {
        return Some((0, Vec::new()));
    }
    if let Some(start) = (0..=text.len().saturating_sub(word.len()))
        .find(|&i| text.get(i..i + word.len()) == Some(word))
    {
        let at_boundary = start == 0 || !text[start - 1].is_alphanumeric();
        let bonus = if at_boundary { 40 } else { 20 };
        let score = 100 + bonus - start as i32;
        return Some((score, (start..start + word.len()).collect()));
    }
    if exact {
        return None;
    }
    let mut positions = Vec::with_capacity(word.len());
    let mut from = 0;
    for &c in word {
        let found = text[from..].iter().position(|&t| t == c)? + from;
        positions.push(found);
        from = found + 1;
    }
    let span = positions[positions.len() - 1] - positions[0];
    Some((50 - span as i32, positions))
}

/// Score of `query` against one field: the sum over its words, or `None` if a word fails.
fn match_field(words: &[Vec<char>], text: &str, exact: bool) -> Option<(i32, Vec<usize>)> {
    let text = folded(text);
    let mut total = 0;
    let mut marks = Vec::new();
    for word in words {
        let (score, positions) = match_word(word, &text, exact)?;
        total += score;
        marks.extend(positions);
    }
    marks.sort_unstable();
    marks.dedup();
    Some((total, marks))
}

fn score_setting(words: &[Vec<char>], setting: &Setting) -> Option<(i32, Vec<usize>)> {
    let path = if setting.is_chord() {
        setting.action().unwrap_or_default().to_string()
    } else {
        format!("{} {}", setting.section, setting.key)
    };
    let fields: [(&str, i32); 4] = [
        (setting.label, 3),
        (setting.category.label(), 2),
        (&path, 2),
        (setting.help, 1),
    ];
    let mut best: Option<i32> = None;
    let mut label_marks = Vec::new();
    for (i, (text, weight)) in fields.iter().enumerate() {
        let Some((score, marks)) = match_field(words, text, i == 3) else {
            continue;
        };
        if i == 0 {
            label_marks = marks;
        }
        let weighted = score * weight;
        best = Some(best.map_or(weighted, |b| b.max(weighted)));
    }
    best.map(|score| (score, label_marks))
}

/// How well `query` matches one piece of text, for filtering plain lists (fonts, themes).
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let words: Vec<Vec<char>> = query.split_whitespace().map(folded).collect();
    match_field(&words, text, false).map(|(score, _)| score)
}

/// Settings matching `query`, best first (ties keep schema order). An empty query lists all.
pub fn search(query: &str) -> Vec<SearchHit> {
    let words: Vec<Vec<char>> = query.split_whitespace().map(folded).collect();
    let mut scored: Vec<(i32, SearchHit)> = SETTINGS
        .iter()
        .enumerate()
        .filter_map(|(index, setting)| {
            let (score, label_marks) = score_setting(&words, setting)?;
            Some((score, SearchHit { index, label_marks }))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.index.cmp(&b.1.index)));
    scored.into_iter().map(|(_, hit)| hit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(query: &str) -> Vec<&'static str> {
        search(query)
            .iter()
            .map(|h| SETTINGS[h.index].label)
            .collect()
    }

    #[test]
    fn empty_query_lists_everything_in_schema_order() {
        let hits = search("");
        assert_eq!(hits.len(), SETTINGS.len());
        assert!(hits.iter().enumerate().all(|(i, h)| h.index == i));
    }

    #[test]
    fn matching_ignores_case_and_accents() {
        assert_eq!(labels("SELECTION")[0], "Selection color");
        assert_eq!(labels("selection")[0], "Selection color");
        assert!(labels("next").contains(&"Next tab"));
    }

    #[test]
    fn exact_label_beats_scattered_matches() {
        assert_eq!(labels("size")[0], "Size");
        assert_eq!(labels("blink")[0], "Blink");
    }

    #[test]
    fn every_word_must_match() {
        let hits = labels("font increase");
        assert_eq!(hits[0], "Increase font");
        assert!(labels("zzzzqq").is_empty());
    }

    #[test]
    fn subsequence_matches_and_marks_the_label() {
        let hit = &search("hst")[0];
        assert_eq!(SETTINGS[hit.index].label, "History");
        assert_eq!(hit.label_marks, [0, 2, 3]);
    }

    #[test]
    fn plain_text_scores_for_list_filters() {
        assert!(fuzzy_score("fira", "Fira Code") > fuzzy_score("fira", "Source Code Pro"));
        assert!(fuzzy_score("jb", "JetBrains Mono").is_some());
        assert_eq!(fuzzy_score("zzz", "Consolas"), None);
        assert_eq!(fuzzy_score("", "Consolas"), Some(0));
    }

    #[test]
    fn key_names_are_searchable() {
        assert_eq!(labels("scrollback lines")[0], "History");
        assert_eq!(labels("new_tab")[0], "New tab");
    }
}
