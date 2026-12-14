//! Six-tier search matching, normalization, highlighting spans, and window relevance scoring.

use std::collections::HashSet;
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchResult {
    pub score: i32,
    pub tier: u8,
    /// Span in Unicode scalar indices over the original text (`char` count offsets, suitable for display slicing & tests).
    pub span: Range<usize>,
    pub subspans: Vec<Range<usize>>,
}

#[derive(Debug, Clone)]
pub struct Normalized {
    pub text: String,
    pub chars: Vec<char>,
    pub to_original: Vec<usize>,
    pub is_word_start: Vec<bool>,
    pub is_hard_word_start: Vec<bool>,
}

pub struct SearchEngine;

impl SearchEngine {
    pub const TIER_EXACT_BASE: i32 = 1000;
    pub const TIER_PREFIX_BASE: i32 = 800;
    pub const TIER_WORD_PREFIX_BASE: i32 = 600;
    pub const TIER_SUBSTRING_BASE: i32 = 400;
    pub const TIER_ACRONYM_BASE: i32 = 200;
    pub const TIER_FUZZY_BASE: i32 = 100;

    pub fn normalized_query(query: &str) -> String {
        if query.is_empty() {
            String::new()
        } else {
            Self::normalize(query).text
        }
    }

    /// Evaluate a query against a window's app name and title, returning `(best_relevance, app_span, title_span)`.
    pub fn score_window(
        query: &str,
        app_name: &str,
        window_title: &str,
    ) -> (f64, Option<Range<usize>>, Option<Range<usize>>) {
        let normalized = Self::normalized_query(query);
        if normalized.is_empty() {
            return (0.0, None, None);
        }
        let app_result = Self::tier_match(query, app_name);
        let title_result = Self::tier_match(query, window_title);
        let app_score = f64::from(app_result.as_ref().map_or(0, |r| r.score));
        let title_score = f64::from(title_result.as_ref().map_or(0, |r| r.score));
        let best = (app_score * 1.02).max(title_score);
        (
            best,
            app_result.map(|r| r.span),
            title_result.map(|r| r.span),
        )
    }

    pub fn normalize(text: &str) -> Normalized {
        let original: Vec<&str> = text.graphemes(true).collect();
        let mut chars = Vec::with_capacity(original.len());
        let mut to_original = Vec::with_capacity(original.len());
        let mut is_word_start = Vec::with_capacity(original.len());
        let mut is_hard_word_start = Vec::with_capacity(original.len());

        for (i, &g) in original.iter().enumerate() {
            if is_grapheme_whitespace(g) {
                continue;
            }
            let start = Self::compute_is_word_start(&original, i);
            let hard_start = Self::compute_is_hard_word_start(&original, i);
            let mut first = true;
            for fc in Self::fold_grapheme(g) {
                chars.push(fc);
                to_original.push(i);
                is_word_start.push(if first { start } else { false });
                is_hard_word_start.push(if first { hard_start } else { false });
                first = false;
            }
        }
        let text = chars.iter().collect();
        Normalized {
            text,
            chars,
            to_original,
            is_word_start,
            is_hard_word_start,
        }
    }

    pub fn tier_match(query: &str, text: &str) -> Option<MatchResult> {
        let q_norm = Self::normalize(query);
        let t_norm = Self::normalize(text);
        if q_norm.chars.is_empty() || t_norm.chars.is_empty() {
            return None;
        }
        let q = &q_norm.chars;
        let t = &t_norm.chars;
        let q_len = q.len();
        let t_len = t.len();
        let words = Self::word_spans(&t_norm);
        let query_has_upper = query.chars().any(char::is_uppercase);

        // Tier 1: exact
        if q_len == t_len && q == t {
            return Some(Self::make_result(
                Self::TIER_EXACT_BASE,
                1,
                0..t_len,
                None,
                &q_norm,
                &t_norm,
                query,
                text,
                query_has_upper,
                &words,
            ));
        }

        // Tier 2: text prefix
        if q_len < t_len && &t[..q_len] == q.as_slice() {
            return Some(Self::make_result(
                Self::TIER_PREFIX_BASE,
                2,
                0..q_len,
                None,
                &q_norm,
                &t_norm,
                query,
                text,
                query_has_upper,
                &words,
            ));
        }

        // Tier 3: word prefix
        for word in &words {
            let w_len = word.end - word.start;
            if w_len < q_len || word.start == 0 {
                continue;
            }
            if &t[word.start..word.start + q_len] == q.as_slice() {
                let span = word.start..(word.start + q_len);
                return Some(Self::make_result(
                    Self::TIER_WORD_PREFIX_BASE,
                    3,
                    span,
                    None,
                    &q_norm,
                    &t_norm,
                    query,
                    text,
                    query_has_upper,
                    &words,
                ));
            }
        }

        // Tier 4: contiguous substring
        if let Some(span) = Self::find_subarray(t, q) {
            return Some(Self::make_result(
                Self::TIER_SUBSTRING_BASE,
                4,
                span,
                None,
                &q_norm,
                &t_norm,
                query,
                text,
                query_has_upper,
                &words,
            ));
        }

        // Tier 5: acronym (subsequence of word starts)
        if let Some((span, subspans)) = Self::match_acronym(q, t, &words) {
            return Some(Self::make_result(
                Self::TIER_ACRONYM_BASE,
                5,
                span,
                Some(subspans),
                &q_norm,
                &t_norm,
                query,
                text,
                query_has_upper,
                &words,
            ));
        }

        // Tier 6: fuzzy prefix-of-word match
        if q_len >= 3 {
            let max_edits = if q_len <= 9 { 1 } else { 2 };
            let mut best: Option<MatchResult> = None;
            let fuzzy_words = Self::whole_word_spans(&t_norm);
            for word in fuzzy_words {
                let w_len = word.end - word.start;
                let m_lo = 1usize.max(q_len.saturating_sub(max_edits));
                let m_hi = w_len.min(q_len + max_edits);
                if m_lo > m_hi {
                    continue;
                }
                let word_chars = &t[word.start..word.end];
                for m in m_lo..=m_hi {
                    let prefix = &word_chars[..m];
                    let Some(dist) = Self::damerau_levenshtein(q, prefix, max_edits) else {
                        continue;
                    };
                    let unmatched = (w_len - m) as i32;
                    let partial_penalty = 30.min(5 * unmatched);
                    let base_score = Self::TIER_FUZZY_BASE - 25 * (dist as i32) - partial_penalty;
                    let span = word.start..(word.start + m);
                    let candidate = Self::make_result(
                        base_score,
                        6,
                        span,
                        None,
                        &q_norm,
                        &t_norm,
                        query,
                        text,
                        query_has_upper,
                        &words,
                    );
                    if best.as_ref().is_none_or(|b| candidate.score > b.score) {
                        best = Some(candidate);
                    }
                }
            }
            if best.is_some() {
                return best;
            }
        }

        None
    }

    pub fn whole_word_spans(normalized: &Normalized) -> Vec<Range<usize>> {
        Self::collect_spans(&normalized.chars, &normalized.is_hard_word_start)
    }

    pub fn word_spans(normalized: &Normalized) -> Vec<Range<usize>> {
        Self::collect_spans(&normalized.chars, &normalized.is_word_start)
    }

    fn collect_spans(chars: &[char], starts: &[bool]) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        let mut start: Option<usize> = None;
        for (i, &c) in chars.iter().enumerate() {
            if starts[i] {
                if let Some(s) = start {
                    spans.push(s..i);
                }
                start = Some(i);
            } else if !c.is_alphanumeric()
                && let Some(s) = start.take() {
                    spans.push(s..i);
                }
        }
        if let Some(s) = start {
            spans.push(s..chars.len());
        }
        spans
    }

    pub fn damerau_levenshtein(a: &[char], b: &[char], k: usize) -> Option<usize> {
        let n = a.len();
        let m = b.len();
        if n.abs_diff(m) > k {
            return None;
        }
        let inf = usize::MAX / 2;
        let mut dp = vec![vec![inf; m + 1]; n + 1];
        for (i, row) in dp.iter_mut().enumerate().take(n + 1) {
            row[0] = i;
        }
        for (j, cell) in dp[0].iter_mut().enumerate().take(m + 1) {
            *cell = j;
        }
        for i in 1..=n {
            let lo = 1usize.max(i.saturating_sub(k));
            let hi = m.min(i + k);
            if lo > hi {
                continue;
            }
            let mut row_min = inf;
            for j in lo..=hi {
                let cost_sub = usize::from(a[i - 1] != b[j - 1]);
                let mut v = dp[i - 1][j - 1].saturating_add(cost_sub);
                if dp[i - 1][j] != inf {
                    v = v.min(dp[i - 1][j] + 1);
                }
                if dp[i][j - 1] != inf {
                    v = v.min(dp[i][j - 1] + 1);
                }
                if i >= 2 && j >= 2 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] && dp[i - 2][j - 2] != inf {
                    v = v.min(dp[i - 2][j - 2] + 1);
                }
                dp[i][j] = v;
                row_min = row_min.min(v);
            }
            if row_min > k {
                return None;
            }
        }
        let result = dp[n][m];
        (result <= k).then_some(result)
    }

    fn fold_grapheme(g: &str) -> Vec<char> {
        // NFD + drop combining marks + Unicode lowercase gives case- and diacritic-insensitive matching.
        g.nfd()
            .filter(|ch| !is_combining_mark(*ch))
            .flat_map(char::to_lowercase)
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn make_result(
        tier_base: i32,
        tier: u8,
        norm_span: Range<usize>,
        subspans: Option<Vec<Range<usize>>>,
        q_norm: &Normalized,
        t_norm: &Normalized,
        query: &str,
        text: &str,
        query_has_upper: bool,
        words: &[Range<usize>],
    ) -> MatchResult {
        let bonus = Self::compute_bonuses(
            &norm_span,
            tier,
            q_norm,
            t_norm,
            query,
            text,
            query_has_upper,
            words,
        );
        let next_tier_base = match tier {
            1 => tier_base + 1000,
            2 => Self::TIER_EXACT_BASE,
            3 => Self::TIER_PREFIX_BASE,
            4 => Self::TIER_WORD_PREFIX_BASE,
            5 => Self::TIER_SUBSTRING_BASE,
            6 => Self::TIER_ACRONYM_BASE,
            _ => tier_base + 100,
        };
        let cap = next_tier_base - 1;
        let score = (tier_base + bonus).min(cap);
        let original_span = Self::map_span(&norm_span, t_norm);
        let original_subspans = if let Some(subs) = subspans {
            subs.into_iter()
                .filter_map(|s| Self::map_span(&s, t_norm))
                .collect()
        } else {
            original_span.clone().into_iter().collect()
        };
        MatchResult {
            score,
            tier,
            span: original_span.unwrap_or(0..0),
            subspans: original_subspans,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_bonuses(
        norm_span: &Range<usize>,
        tier: u8,
        q_norm: &Normalized,
        t_norm: &Normalized,
        query: &str,
        text: &str,
        query_has_upper: bool,
        words: &[Range<usize>],
    ) -> i32 {
        let mut bonus = 0i32;
        let start_idx = norm_span.start;
        bonus += 60i32.saturating_sub(start_idx as i32).max(0);

        let is_start_at_boundary =
            start_idx == 0 || t_norm.is_word_start.get(start_idx).copied().unwrap_or(false);
        if is_start_at_boundary {
            bonus += 15;
        }
        if (1..=4).contains(&tier) {
            let end_idx = norm_span.end;
            let is_end_at_boundary = end_idx >= t_norm.chars.len()
                || !t_norm.chars[end_idx].is_alphanumeric()
                || t_norm.is_word_start[end_idx];
            if is_start_at_boundary && is_end_at_boundary {
                bonus += 10;
            }
        }
        let q_len = q_norm.chars.len();
        let t_len = t_norm.chars.len();
        if t_len > 0 {
            let ratio = ((30 * q_len) as f64 / (t_len as f64)).round() as i32;
            bonus += ratio.clamp(0, 30);
        }
        if query_has_upper && (1..=5).contains(&tier) {
            let case_exact = Self::count_case_exact_matches(
                norm_span, tier, q_norm, t_norm, query, text, words,
            );
            bonus += 30.min(5 * (case_exact as i32));
        }
        bonus
    }

    fn count_case_exact_matches(
        norm_span: &Range<usize>,
        tier: u8,
        q_norm: &Normalized,
        t_norm: &Normalized,
        query: &str,
        text: &str,
        words: &[Range<usize>],
    ) -> usize {
        let original_query: Vec<&str> = query.graphemes(true).collect();
        let original_text: Vec<&str> = text.graphemes(true).collect();
        let mut count = 0usize;
        if tier == 5 {
            let mut qi = 0usize;
            for word in words {
                if qi >= q_norm.chars.len() {
                    break;
                }
                if word.start >= t_norm.chars.len() {
                    continue;
                }
                if t_norm.chars[word.start] == q_norm.chars[qi] {
                    let q_orig = q_norm.to_original[qi];
                    let t_orig = t_norm.to_original[word.start];
                    if q_orig < original_query.len()
                        && t_orig < original_text.len()
                        && original_query[q_orig] == original_text[t_orig]
                    {
                        count += 1;
                    }
                    qi += 1;
                }
            }
            return count;
        }
        let mut seen_q_orig = HashSet::new();
        for k in 0..q_norm.chars.len() {
            let n_idx = norm_span.start + k;
            if n_idx >= t_norm.to_original.len() || k >= q_norm.to_original.len() {
                break;
            }
            let q_orig = q_norm.to_original[k];
            let t_orig = t_norm.to_original[n_idx];
            if !seen_q_orig.insert(q_orig) {
                continue;
            }
            if q_orig < original_query.len()
                && t_orig < original_text.len()
                && original_query[q_orig] == original_text[t_orig]
            {
                count += 1;
            }
        }
        count
    }

    fn match_acronym(
        query: &[char],
        text: &[char],
        words: &[Range<usize>],
    ) -> Option<(Range<usize>, Vec<Range<usize>>)> {
        if query.is_empty() || words.is_empty() {
            return None;
        }
        let mut qi = 0usize;
        let mut matches = Vec::new();
        for word in words {
            if qi >= query.len() {
                break;
            }
            if word.start < text.len() && text[word.start] == query[qi] {
                matches.push(word.start);
                qi += 1;
            }
        }
        if qi != query.len() {
            return None;
        }
        let first_start = *matches.first()?;
        let last_end = *matches.last()? + 1;
        let subspans = matches.into_iter().map(|i| i..(i + 1)).collect();
        Some((first_start..last_end, subspans))
    }

    fn find_subarray(haystack: &[char], sub: &[char]) -> Option<Range<usize>> {
        if sub.is_empty() || haystack.len() < sub.len() {
            return None;
        }
        haystack
            .windows(sub.len())
            .position(|w| w == sub)
            .map(|i| i..(i + sub.len()))
    }

    fn map_span(norm_span: &Range<usize>, t_norm: &Normalized) -> Option<Range<usize>> {
        if norm_span.is_empty() || norm_span.end > t_norm.to_original.len() {
            return None;
        }
        let start = t_norm.to_original[norm_span.start];
        let end = t_norm.to_original[norm_span.end - 1] + 1;
        Some(start..end)
    }

    fn compute_is_word_start(chars: &[&str], idx: usize) -> bool {
        let c = chars[idx];
        if !is_grapheme_alphanum(c) {
            return false;
        }
        if idx == 0 {
            return true;
        }
        let prev = chars[idx - 1];
        if !is_grapheme_alphanum(prev) {
            return true;
        }
        is_grapheme_lowercase(prev) && is_grapheme_uppercase(c)
    }

    fn compute_is_hard_word_start(chars: &[&str], idx: usize) -> bool {
        let c = chars[idx];
        if !is_grapheme_alphanum(c) {
            return false;
        }
        if idx == 0 {
            return true;
        }
        !is_grapheme_alphanum(chars[idx - 1])
    }
}

fn is_grapheme_alphanum(g: &str) -> bool {
    !g.is_empty() && g.chars().all(|c| c.is_alphanumeric() || is_combining_mark(c)) && g.chars().any(char::is_alphanumeric)
}

fn is_grapheme_lowercase(g: &str) -> bool {
    !g.is_empty() && g.chars().any(char::is_lowercase) && !g.chars().any(char::is_uppercase)
}

fn is_grapheme_uppercase(g: &str) -> bool {
    !g.is_empty() && g.chars().any(char::is_uppercase)
}

fn is_grapheme_whitespace(g: &str) -> bool {
    !g.is_empty() && g.chars().all(char::is_whitespace)
}

fn is_combining_mark(c: char) -> bool {
    let cp = c as u32;
    (0x0300..=0x036F).contains(&cp)
        || (0x1AB0..=0x1AFF).contains(&cp)
        || (0x1DC0..=0x1DFF).contains(&cp)
        || (0x20D0..=0x20FF).contains(&cp)
        || (0xFE20..=0xFE2F).contains(&cp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_tiers_rank_in_strict_order() {
        let exact = SearchEngine::tier_match("Safari", "Safari").unwrap();
        let prefix = SearchEngine::tier_match("Saf", "Safari").unwrap();
        let word_prefix = SearchEngine::tier_match("Code", "Visual Studio Code").unwrap();
        let substr = SearchEngine::tier_match("dio", "Visual Studio Code").unwrap();
        let acronym = SearchEngine::tier_match("vsc", "Visual Studio Code").unwrap();
        let fuzzy = SearchEngine::tier_match("gthub", "GitHub").unwrap();

        assert_eq!(exact.tier, 1);
        assert_eq!(prefix.tier, 2);
        assert_eq!(word_prefix.tier, 3);
        assert_eq!(substr.tier, 4);
        assert_eq!(acronym.tier, 5);
        assert_eq!(fuzzy.tier, 6);
        assert!(exact.score > prefix.score);
        assert!(prefix.score > word_prefix.score);
        assert!(word_prefix.score > substr.score);
        assert!(substr.score > acronym.score);
        assert!(acronym.score > fuzzy.score);
    }

    #[test]
    fn diacritics_and_spaces_are_normalized_preserving_original_span() {
        let m = SearchEngine::tier_match("cafe", "Café Latte").unwrap();
        assert_eq!(m.tier, 2);
        assert_eq!(m.span, 0..4);
    }

    #[test]
    fn app_name_beats_identical_window_title_match() {
        let (s_app, _, _) = SearchEngine::score_window("notes", "Notes", "Inbox");
        let (s_title, _, _) = SearchEngine::score_window("notes", "Mail", "Notes");
        assert!(s_app > s_title);
    }
}
