//! Parsing of a single (already unfolded) content line.
//!
//! vCard and iCalendar share one content-line grammar (RFC 5545 §3.1, RFC 6350
//! §3.3):
//!
//! ```text
//! [ group "." ] name *(";" param-name "=" param-value *("," param-value)) ":" value
//! ```
//!
//! Parameter values may be DQUOTE-wrapped, in which case `;`, `:`, and `,` are
//! literal inside them. Parameter values additionally use the RFC 6868 caret
//! escaping (`^n`, `^^`, `^'`) which we decode here. The property value itself
//! is kept verbatim — value-level backslash unescaping is a presentation
//! concern handled later by the enrichment layer, and the raw form is needed
//! for the raw-line view.

/// A single property parameter, e.g. `TYPE=work,home`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub values: Vec<String>,
}

/// A parsed content line: a property (or a structural `BEGIN`/`END`, which the
/// document builder recognizes by name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentLine {
    pub group: Option<String>,
    pub name: String,
    pub params: Vec<Param>,
    pub value: String,
    /// The unfolded line exactly as it appeared, for the raw-line view.
    pub raw: String,
}

/// Parse one unfolded logical line. This is deliberately lenient: malformed
/// lines yield a best-effort `ContentLine` rather than an error, because a
/// viewer should always show *something*.
pub fn parse_content_line(line: &str) -> ContentLine {
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut i = 0;

    let mut name_part = String::new();
    while i < n && chars[i] != ';' && chars[i] != ':' {
        name_part.push(chars[i]);
        i += 1;
    }
    let (group, name) = match name_part.find('.') {
        Some(idx) => (
            Some(name_part[..idx].to_string()),
            name_part[idx + 1..].to_string(),
        ),
        None => (None, name_part),
    };

    let mut params = Vec::new();
    while i < n && chars[i] == ';' {
        i += 1;

        let mut pname = String::new();
        while i < n && chars[i] != '=' && chars[i] != ';' && chars[i] != ':' {
            pname.push(chars[i]);
            i += 1;
        }

        let mut values = Vec::new();
        if i < n && chars[i] == '=' {
            i += 1;
            loop {
                let mut val = String::new();
                if i < n && chars[i] == '"' {
                    i += 1;
                    while i < n && chars[i] != '"' {
                        val.push(chars[i]);
                        i += 1;
                    }
                    if i < n {
                        i += 1; // closing quote
                    }
                } else {
                    while i < n && chars[i] != ',' && chars[i] != ';' && chars[i] != ':' {
                        val.push(chars[i]);
                        i += 1;
                    }
                }
                values.push(unescape_param_value(&val));
                if i < n && chars[i] == ',' {
                    i += 1;
                    continue;
                }
                break;
            }
        }
        params.push(Param {
            name: pname,
            values,
        });
    }

    let mut value = String::new();
    if i < n && chars[i] == ':' {
        i += 1;
        value.extend(&chars[i..]);
    }

    ContentLine {
        group,
        name,
        params,
        value,
        raw: line.to_string(),
    }
}

/// Decode RFC 6868 caret escaping used in parameter values.
fn unescape_param_value(s: &str) -> String {
    if !s.contains('^') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '^' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => out.push('\n'),
            Some('\'') => out.push('"'),
            Some('^') => out.push('^'),
            Some(other) => {
                out.push('^');
                out.push(other);
            }
            None => out.push('^'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(name: &str, values: &[&str]) -> Param {
        Param {
            name: name.to_string(),
            values: values.iter().map(|v| v.to_string()).collect(),
        }
    }

    fn parses(line: &str, group: Option<&str>, name: &str, params: &[Param], value: &str) {
        let cl = parse_content_line(line);
        assert_eq!(cl.group.as_deref(), group, "group of {line:?}");
        assert_eq!(cl.name, name, "name of {line:?}");
        assert_eq!(cl.params, params, "params of {line:?}");
        assert_eq!(cl.value, value, "value of {line:?}");
    }

    #[test]
    fn simple_property() {
        parses("SUMMARY:Lunch", None, "SUMMARY", &[], "Lunch");
    }

    #[test]
    fn value_may_contain_colons() {
        parses(
            "DTSTART:20260616T120000Z",
            None,
            "DTSTART",
            &[],
            "20260616T120000Z",
        );
        parses("URL:http://x/y", None, "URL", &[], "http://x/y");
    }

    #[test]
    fn single_param() {
        parses(
            "EMAIL;TYPE=work:a@b.com",
            None,
            "EMAIL",
            &[param("TYPE", &["work"])],
            "a@b.com",
        );
    }

    #[test]
    fn multi_valued_and_multi_param() {
        parses(
            "TEL;TYPE=work,voice;PREF=1:+1-555",
            None,
            "TEL",
            &[param("TYPE", &["work", "voice"]), param("PREF", &["1"])],
            "+1-555",
        );
    }

    #[test]
    fn quoted_param_value_keeps_delimiters() {
        parses(
            r#"X;ALT="a;b,c:d":val"#,
            None,
            "X",
            &[param("ALT", &["a;b,c:d"])],
            "val",
        );
    }

    #[test]
    fn rfc6868_param_escaping() {
        parses(
            r#"X;CN="A ^'quote^' and ^^ and ^nnl":v"#,
            None,
            "X",
            &[param("CN", &["A \"quote\" and ^ and \nnl"])],
            "v",
        );
    }

    #[test]
    fn vcard_group_prefix() {
        parses("item1.TEL:+1-555", Some("item1"), "TEL", &[], "+1-555");
    }

    #[test]
    fn begin_end_are_ordinary_lines() {
        parses("BEGIN:VEVENT", None, "BEGIN", &[], "VEVENT");
        parses("END:VCARD", None, "END", &[], "VCARD");
    }
}
