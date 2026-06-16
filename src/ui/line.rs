//! Turn a single row into a sequence of styled spans, independent of where it
//! lands on screen. The renderer handles indentation, truncation, and the
//! focus highlight; this module decides *what* text and color each row carries.

use crate::enrich;
use crate::model::{Content, Flat};
use crate::ui::theme::{self, Style};

pub struct Span {
    pub text: String,
    pub style: Style,
}

impl Span {
    fn new(text: impl Into<String>, style: Style) -> Span {
        Span {
            text: text.into(),
            style,
        }
    }
}

/// The collapse/expand glyph (or a blank gutter for leaf rows).
pub fn indicator(flat: &Flat, idx: usize) -> &'static str {
    let row = &flat.rows[idx];
    if !row.expandable {
        " "
    } else if row.collapsed {
        "▶"
    } else {
        "▼"
    }
}

/// Build the styled spans for row `idx`. In `raw` mode, properties render as
/// their verbatim unfolded content line instead of the enriched form.
pub fn row_spans(flat: &Flat, idx: usize, raw: bool) -> Vec<Span> {
    let row = &flat.rows[idx];
    let mut spans = vec![Span::new(
        format!("{} ", indicator(flat, idx)),
        theme::INDICATOR,
    )];

    match &row.content {
        Content::Component { name } => {
            spans.push(Span::new(name.clone(), theme::COMPONENT));
            if row.collapsed {
                let n = direct_child_count(flat, idx);
                spans.push(Span::new(format!("  ({n})"), theme::PARAM_NAME));
                if let Some((pname, pval)) = component_summary(flat, idx) {
                    spans.push(Span::new(format!("  [{pname}: {pval}]"), theme::PREVIEW));
                }
            }
        }

        Content::Group { label } => {
            // Bracketed and dim, with no `: value` — the cues that separate a
            // group box from a component (bare, bold) and a property (has a
            // value). The label itself is an arbitrary vCard token.
            spans.push(Span::new(format!("[{label}]"), theme::GROUP));
            if row.collapsed {
                let n = direct_child_count(flat, idx);
                spans.push(Span::new(format!("  ({n})"), theme::PARAM_NAME));
            }
        }

        Content::Property { line } => {
            if raw {
                spans.push(Span::new(line.raw.clone(), theme::VALUE));
            } else {
                let color = theme::category(&line.name).color();
                // Inside a group box the label is shown on the box header, so
                // suppress the now-redundant `group.` prefix here.
                let in_group = matches!(
                    row.parent.map(|p| &flat.rows[p].content),
                    Some(Content::Group { .. })
                );
                if let Some(group) = &line.group
                    && !in_group
                {
                    spans.push(Span::new(format!("{group}."), theme::PARAM_NAME));
                }
                spans.push(Span::new(line.name.clone(), Style::fg(color)));
                // When expanded, parameters appear as their own child rows, so
                // showing them inline too would be redundant.
                if !row.expandable || row.collapsed {
                    for param in &line.params {
                        spans.push(Span::new(format!(";{}", param.name), theme::PARAM_NAME));
                        if !param.values.is_empty() {
                            spans.push(Span::new(
                                format!("={}", param.values.join(",")),
                                theme::PARAM_VALUE,
                            ));
                        }
                    }
                }
                spans.push(Span::new(": ", theme::PUNCT));
                spans.push(Span::new(
                    enrich::value_display(&line.name, &line.params, &line.value),
                    theme::VALUE,
                ));
            }
        }

        Content::Param { name, values } => {
            spans.push(Span::new(name.clone(), theme::PARAM_NAME));
            spans.push(Span::new(" = ", theme::PUNCT));
            spans.push(Span::new(values.join(", "), theme::PARAM_VALUE));
        }
    }

    spans
}

/// The plain text of a row, for search. Components and groups reduce to just
/// their name/label: the child count and the collapsed-component preview are
/// display chrome (and the preview merely echoes a child that already matches on
/// its own row), so matching them would create confusing duplicate hits.
pub fn row_text(flat: &Flat, idx: usize, raw: bool) -> String {
    match &flat.rows[idx].content {
        Content::Component { name } => name.clone(),
        Content::Group { label } => label.clone(),
        _ => row_spans(flat, idx, raw)
            .iter()
            .skip(1) // drop the indicator gutter
            .map(|s| s.text.as_str())
            .collect(),
    }
}

/// A one-line preview shown beside a *collapsed* component: a representative
/// property's name and value (e.g. a vCard's `FN`, an event's `SUMMARY`), so you
/// can tell records apart without expanding them. Returns `None` when no
/// candidate property with a non-empty value is present.
///
/// Candidates are searched in priority order across the component's whole
/// subtree, so grouping doesn't hide a card's `FN`. Candidate lists are kept
/// specific enough that a parent (e.g. `VCALENDAR`) won't borrow a nested child's
/// value. -- claude, 2026-06-16
fn component_summary(flat: &Flat, idx: usize) -> Option<(String, String)> {
    let Content::Component { name } = &flat.rows[idx].content else {
        return None;
    };
    let candidates: &[&str] = match name.to_ascii_uppercase().as_str() {
        "VCARD" => &["FN", "N", "ORG", "EMAIL"],
        "VEVENT" | "VTODO" | "VJOURNAL" => &["SUMMARY", "DESCRIPTION", "UID"],
        "VALARM" => &["DESCRIPTION", "ACTION", "TRIGGER"],
        "VTIMEZONE" => &["TZID"],
        "VFREEBUSY" => &["ORGANIZER", "UID"],
        "VCALENDAR" => &["X-WR-CALNAME", "PRODID"],
        _ => return None,
    };

    let end = flat.rows[idx].last_descendant;
    for cand in candidates {
        for row in &flat.rows[idx + 1..=end] {
            if let Content::Property { line } = &row.content
                && line.name.eq_ignore_ascii_case(cand)
            {
                let value = enrich::value_display(&line.name, &line.params, &line.value);
                if !value.is_empty() {
                    return Some((line.name.clone(), value));
                }
            }
        }
    }
    None
}

fn direct_child_count(flat: &Flat, idx: usize) -> usize {
    let mut count = 0;
    let mut cur = flat.rows[idx].first_child;
    while let Some(i) = cur {
        count += 1;
        cur = flat.rows[i].next_sibling;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model, parse};

    fn text_of(input: &str, name: &str, raw: bool) -> String {
        let flat = model::flatten(&parse::parse(input), false);
        let idx = find(&flat, name);
        row_text(&flat, idx, raw)
    }

    fn find(flat: &Flat, name: &str) -> usize {
        flat.rows
            .iter()
            .position(|r| matches!(&r.content, Content::Property { line } if line.name == name))
            .unwrap()
    }

    #[test]
    fn enriched_property_shows_decoded_value() {
        assert_eq!(
            text_of(
                "BEGIN:VEVENT\nDESCRIPTION:a\\nb\\, c\nEND:VEVENT\n",
                "DESCRIPTION",
                false
            ),
            "DESCRIPTION: a b, c"
        );
    }

    #[test]
    fn params_move_between_inline_and_children_with_collapse() {
        let input = "BEGIN:VCARD\nEMAIL;TYPE=work:a@x\nEND:VCARD\n";
        let mut flat = model::flatten(&parse::parse(input), false);
        let idx = find(&flat, "EMAIL");
        // Expanded: params show as child rows, so the line omits them.
        assert_eq!(row_text(&flat, idx, false), "EMAIL: a@x");
        // Collapsed: params fold back inline.
        flat.rows[idx].collapsed = true;
        assert_eq!(row_text(&flat, idx, false), "EMAIL;TYPE=work: a@x");
    }

    /// Rendered display text (from the styled spans, minus the gutter), which —
    /// unlike `row_text` — includes the collapsed-component count and preview.
    fn collapsed_component_text(input: &str, component: &str) -> String {
        let mut flat = model::flatten(&parse::parse(input), true);
        let idx = flat
            .rows
            .iter()
            .position(|r| matches!(&r.content, Content::Component { name } if name == component))
            .unwrap();
        flat.rows[idx].collapsed = true;
        row_spans(&flat, idx, false)
            .iter()
            .skip(1)
            .map(|s| s.text.as_str())
            .collect()
    }

    #[test]
    fn collapsed_component_previews_a_representative_property() {
        let vcard = collapsed_component_text(
            "BEGIN:VCARD\nN:Smith;John;;;\nFN:John Smith\nEMAIL:j@x\nEND:VCARD\n",
            "VCARD",
        );
        assert!(vcard.contains("(3)"), "count still shown: {vcard}");
        assert!(vcard.contains("[FN: John Smith]"), "FN preview: {vcard}");

        let vevent = collapsed_component_text(
            "BEGIN:VEVENT\nUID:x\nSUMMARY:Lunch with Ada\nEND:VEVENT\n",
            "VEVENT",
        );
        assert!(
            vevent.contains("[SUMMARY: Lunch with Ada]"),
            "SUMMARY preview: {vevent}"
        );
    }

    #[test]
    fn collapsed_component_falls_back_when_primary_is_absent() {
        // No FN: falls through to ORG.
        let vcard = collapsed_component_text(
            "BEGIN:VCARD\nORG:Analytical Engine Society\nEND:VCARD\n",
            "VCARD",
        );
        assert!(
            vcard.contains("[ORG: Analytical Engine Society]"),
            "{vcard}"
        );
    }

    #[test]
    fn raw_mode_shows_verbatim_line() {
        assert_eq!(
            text_of(
                "BEGIN:VCARD\nEMAIL;TYPE=work:a@x\nEND:VCARD\n",
                "EMAIL",
                true
            ),
            "EMAIL;TYPE=work:a@x"
        );
    }
}
