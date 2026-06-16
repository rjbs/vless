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

/// The plain text of a row (no styling), used for search.
pub fn row_text(flat: &Flat, idx: usize, raw: bool) -> String {
    row_spans(flat, idx, raw)
        .iter()
        .skip(1) // drop the indicator gutter
        .map(|s| s.text.as_str())
        .collect()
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
