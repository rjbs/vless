//! Line unfolding for vCard / iCalendar.
//!
//! Both formats wrap long content lines by inserting a line break followed by a
//! single space or tab (RFC 5545 §3.1, RFC 6350 §3.2). Unfolding reverses that:
//! a physical line beginning with whitespace is a continuation of the line
//! before it, and the leading whitespace octet is dropped. We accept CRLF, CR,
//! and bare LF endings, since real-world files are not always conformant.

/// Split `input` into unfolded logical lines, discarding blank lines (which act
/// only as record separators in these formats).
pub fn unfold(input: &str) -> Vec<String> {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut logical: Vec<String> = Vec::new();

    for line in normalized.split('\n') {
        let continuation = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t'));
        match continuation {
            Some(rest) if !logical.is_empty() => {
                logical.last_mut().unwrap().push_str(rest);
            }
            _ => logical.push(line.to_string()),
        }
    }

    logical.retain(|l| !l.is_empty());
    logical
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unfolds(input: &str, expected: &[&str]) {
        assert_eq!(unfold(input), expected, "unfolding {input:?}");
    }

    #[test]
    fn unfolding() {
        unfolds("SUMMARY:Hello", &["SUMMARY:Hello"]);
        unfolds("A:one\r\nB:two\r\n", &["A:one", "B:two"]);
        unfolds("NOTE:long\r\n line", &["NOTE:longline"]);
        unfolds("NOTE:long\n\ttabbed", &["NOTE:longtabbed"]);
        unfolds("A:1\r\n\r\nB:2", &["A:1", "B:2"]);
        unfolds("NOTE:a\n b\n c", &["NOTE:abc"]);
        unfolds("A:1\rB:2", &["A:1", "B:2"]);
    }
}
