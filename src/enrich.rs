//! Light, non-destructive value enrichment for the enriched view.
//!
//! The aim is to make a value easier to *skim*, never to reinterpret it: a
//! date-time becomes `2026-06-16 12:00:00 UTC`, a duration becomes
//! `15 minutes before`, an `RRULE` gets a one-line gloss, and a base64 blob
//! collapses to `<binary, N bytes>`. Anything we can't confidently parse falls
//! back to the plain decoded preview, and the raw view (`m`) always shows the
//! verbatim line. -- claude, 2026-06-16

use crate::parse::Param;

/// The string to show for a property value in the enriched view.
pub fn value_display(name: &str, params: &[Param], value: &str) -> String {
    if let Some(bytes) = binary_size(params, value) {
        return format!("<binary, {bytes} bytes>");
    }

    let upper = name.to_ascii_uppercase();
    let enriched = match upper.as_str() {
        "RRULE" | "EXRULE" => summarize_rrule(value),
        "DURATION" | "TRIGGER" => humanize_duration(value),
        "DTSTART" | "DTEND" | "DUE" | "DTSTAMP" | "CREATED" | "LAST-MODIFIED" | "COMPLETED"
        | "RECURRENCE-ID" | "BDAY" | "ANNIVERSARY" => humanize_datetime(value),
        _ => None,
    };

    enriched.unwrap_or_else(|| generic_preview(value))
}

/// Decode value backslash escapes and flatten line breaks to spaces, so a
/// multi-line `NOTE` previews as one tidy line.
pub fn generic_preview(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') | Some('N') => out.push(' '),
                Some('\\') => out.push('\\'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some(other) => out.push(other),
                None => {}
            },
            '\r' | '\n' | '\t' => out.push(' '),
            _ => out.push(c),
        }
    }
    out.trim().to_string()
}

fn binary_size(params: &[Param], value: &str) -> Option<usize> {
    let inline_encoded = params.iter().any(|p| {
        p.name.eq_ignore_ascii_case("ENCODING")
            && p.values
                .iter()
                .any(|v| matches!(v.to_ascii_uppercase().as_str(), "B" | "BASE64"))
    });
    if inline_encoded {
        return Some(base64_bytes(value));
    }
    if let Some(rest) = value.strip_prefix("data:")
        && let Some((_, b64)) = rest.split_once(";base64,")
    {
        return Some(base64_bytes(b64));
    }
    None
}

fn base64_bytes(b64: &str) -> usize {
    let len = b64.chars().filter(|c| !c.is_whitespace()).count();
    len / 4 * 3
}

/// Format an iCalendar/vCard DATE or DATE-TIME (`YYYYMMDD` optionally followed
/// by `THHMMSS` and a `Z`). Returns `None` for anything that isn't exactly that
/// shape, so partial dates and other value types fall through untouched.
fn humanize_datetime(value: &str) -> Option<String> {
    let (body, utc) = match value.strip_suffix('Z') {
        Some(b) => (b, true),
        None => (value, false),
    };

    let (date, time) = match body.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (body, None),
    };

    if date.len() != 8 || !date.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut out = format!("{}-{}-{}", &date[0..4], &date[4..6], &date[6..8]);

    if let Some(time) = time {
        if time.len() != 6 || !time.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        out.push_str(&format!(" {}:{}:{}", &time[0..2], &time[2..4], &time[4..6]));
        if utc {
            out.push_str(" UTC");
        }
    }
    Some(out)
}

/// Summarize an ISO-8601 duration (`-PT15M`, `P1DT2H`, `P2W`). A leading minus —
/// used by `TRIGGER` to mean "before the event" — becomes a trailing
/// `" before"`.
fn humanize_duration(value: &str) -> Option<String> {
    let (negative, rest) = match value.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let rest = rest.strip_prefix('P')?;

    let mut parts: Vec<String> = Vec::new();
    let mut num = String::new();
    let mut in_time = false;
    for c in rest.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            unit => {
                let n: u64 = num.parse().ok()?;
                num.clear();
                let label = match (unit, in_time) {
                    ('W', _) => "week",
                    ('D', _) => "day",
                    ('H', true) => "hour",
                    ('M', true) => "minute",
                    ('S', true) => "second",
                    _ => return None,
                };
                parts.push(pluralize(n, label));
            }
        }
    }
    if !num.is_empty() || parts.is_empty() {
        return None;
    }

    let mut out = parts.join(" ");
    if negative {
        out.push_str(" before");
    }
    Some(out)
}

fn pluralize(n: u64, unit: &str) -> String {
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

/// Gloss the common parts of an `RRULE` into a phrase like
/// `weekly on Tue, 6 times`. Unknown parts are simply omitted from the gloss.
fn summarize_rrule(value: &str) -> Option<String> {
    let mut freq = None;
    let mut interval = 1u64;
    let mut byday = None;
    let mut count = None;
    let mut until = None;

    for part in value.split(';') {
        let (key, val) = part.split_once('=')?;
        match key.to_ascii_uppercase().as_str() {
            "FREQ" => freq = Some(val.to_ascii_uppercase()),
            "INTERVAL" => interval = val.parse().unwrap_or(1),
            "BYDAY" => byday = Some(val.to_string()),
            "COUNT" => count = Some(val.to_string()),
            "UNTIL" => until = humanize_datetime(val).or_else(|| Some(val.to_string())),
            _ => {}
        }
    }

    let freq = freq?;
    let unit = match freq.as_str() {
        "DAILY" => "day",
        "WEEKLY" => "week",
        "MONTHLY" => "month",
        "YEARLY" => "year",
        "HOURLY" => "hour",
        "MINUTELY" => "minute",
        "SECONDLY" => "second",
        _ => return None,
    };

    let mut out = if interval == 1 {
        match freq.as_str() {
            "DAILY" => "daily".to_string(),
            "WEEKLY" => "weekly".to_string(),
            "MONTHLY" => "monthly".to_string(),
            "YEARLY" => "yearly".to_string(),
            _ => format!("every {unit}"),
        }
    } else {
        format!("every {}", pluralize(interval, unit))
    };

    if let Some(days) = byday {
        out.push_str(&format!(" on {}", pretty_days(&days)));
    }
    if let Some(count) = count {
        out.push_str(&format!(", {count} times"));
    } else if let Some(until) = until {
        out.push_str(&format!(", until {until}"));
    }
    Some(out)
}

fn pretty_days(byday: &str) -> String {
    byday
        .split(',')
        .map(|day| match day.to_ascii_uppercase().as_str() {
            "MO" => "Mon",
            "TU" => "Tue",
            "WE" => "Wed",
            "TH" => "Thu",
            "FR" => "Fri",
            "SA" => "Sat",
            "SU" => "Sun",
            _ => day,
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(name: &str, value: &str) -> Param {
        Param {
            name: name.to_string(),
            values: vec![value.to_string()],
        }
    }

    fn shows(name: &str, value: &str, expected: &str) {
        assert_eq!(value_display(name, &[], value), expected, "{name}:{value}");
    }

    #[test]
    fn datetimes() {
        shows("DTSTART", "20260616T120000Z", "2026-06-16 12:00:00 UTC");
        shows("DTSTART", "20260616T120000", "2026-06-16 12:00:00");
        shows("DUE", "20260616", "2026-06-16");
        shows("BDAY", "18151210", "1815-12-10");
        // Not a clean date-time: left as-is.
        shows("DTSTART", "next tuesday", "next tuesday");
    }

    #[test]
    fn durations() {
        shows("TRIGGER", "-PT15M", "15 minutes before");
        shows("DURATION", "PT1H30M", "1 hour 30 minutes");
        shows("DURATION", "P2W", "2 weeks");
        shows("DURATION", "P1DT2H", "1 day 2 hours");
    }

    #[test]
    fn rrules() {
        shows(
            "RRULE",
            "FREQ=WEEKLY;BYDAY=TU;COUNT=6",
            "weekly on Tue, 6 times",
        );
        shows("RRULE", "FREQ=DAILY;INTERVAL=2", "every 2 days");
        shows(
            "RRULE",
            "FREQ=MONTHLY;UNTIL=20261231",
            "monthly, until 2026-12-31",
        );
    }

    #[test]
    fn binary_values_collapse() {
        assert_eq!(
            value_display("PHOTO", &[param("ENCODING", "b")], "AAAABBBBCCCC"),
            "<binary, 9 bytes>"
        );
        assert_eq!(
            value_display("PHOTO", &[], "data:image/png;base64,AAAABBBB"),
            "<binary, 6 bytes>"
        );
    }

    #[test]
    fn plain_text_is_unescaped() {
        shows("SUMMARY", "Lunch\\, then\\na walk", "Lunch, then a walk");
    }
}
