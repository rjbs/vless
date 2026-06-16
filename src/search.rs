//! Regex search over the rendered text of rows.
//!
//! Matching runs against the same enriched (or raw) one-line text the user
//! sees, so what they search is what they read. Case sensitivity is "smart",
//! like vim and jless: a pattern with any uppercase letter is case-sensitive;
//! an all-lowercase pattern is case-insensitive.

use regex::{Regex, RegexBuilder};

use crate::model::Flat;
use crate::ui::line::row_text;

pub fn compile(pattern: &str) -> Result<Regex, regex::Error> {
    let case_sensitive = pattern.chars().any(|c| c.is_uppercase());
    RegexBuilder::new(pattern)
        .case_insensitive(!case_sensitive)
        .build()
}

/// Row indices whose text matches `re`, in ascending (display) order. Includes
/// rows currently hidden inside collapsed parents; the caller reveals them when
/// jumping.
pub fn matching_rows(flat: &Flat, re: &Regex, raw: bool) -> Vec<usize> {
    (0..flat.len())
        .filter(|&i| re.is_match(&row_text(flat, i, raw)))
        .collect()
}

/// The next match relative to `from`, wrapping around the ends. `from` need not
/// itself be a match. Returns `None` only when there are no matches.
pub fn next_match(matches: &[usize], from: usize, forward: bool) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let found = matches.binary_search(&from);
    Some(match (forward, found) {
        // Forward: smallest match strictly greater than `from`, else wrap.
        (true, Ok(i)) => matches.get(i + 1).copied().unwrap_or(matches[0]),
        (true, Err(i)) => matches.get(i).copied().unwrap_or(matches[0]),
        // Backward: largest match strictly less than `from`, else wrap.
        (false, Ok(i)) | (false, Err(i)) => {
            if i == 0 {
                *matches.last().unwrap()
            } else {
                matches[i - 1]
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_case() {
        assert!(compile("ada").unwrap().is_match("ADA LOVELACE"));
        assert!(!compile("Ada").unwrap().is_match("ADA LOVELACE"));
        assert!(compile("Ada").unwrap().is_match("Ada Lovelace"));
    }

    #[test]
    fn forward_wraps_past_the_end() {
        let m = vec![2, 5, 9];
        assert_eq!(next_match(&m, 0, true), Some(2));
        assert_eq!(next_match(&m, 2, true), Some(5));
        assert_eq!(next_match(&m, 5, true), Some(9));
        assert_eq!(next_match(&m, 9, true), Some(2));
        assert_eq!(next_match(&m, 6, true), Some(9));
    }

    #[test]
    fn backward_wraps_past_the_start() {
        let m = vec![2, 5, 9];
        assert_eq!(next_match(&m, 9, false), Some(5));
        assert_eq!(next_match(&m, 5, false), Some(2));
        assert_eq!(next_match(&m, 2, false), Some(9));
        assert_eq!(next_match(&m, 6, false), Some(5));
        assert_eq!(next_match(&m, 0, false), Some(9));
    }

    #[test]
    fn no_matches_returns_none() {
        assert_eq!(next_match(&[], 3, true), None);
    }
}
