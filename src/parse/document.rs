//! Build a component/property tree from a stream of content lines.
//!
//! iCalendar nests components with `BEGIN:X` / `END:X`; vCard wraps each record
//! in `BEGIN:VCARD` / `END:VCARD` but is otherwise flat. Both reduce to the same
//! shape: a forest of components, each holding an ordered list of child
//! components and properties. A single input may hold many top-level records
//! (concatenated `.ics` or `.vcf`), so we return a forest rather than one root.

use crate::parse::content_line::{ContentLine, parse_content_line};
use crate::parse::unfold::unfold;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Component(Component),
    Property(ContentLine),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    ICalendar,
    VCard,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub roots: Vec<Node>,
    pub format: Format,
}

pub fn parse(input: &str) -> Document {
    let mut stack: Vec<Component> = Vec::new();
    let mut roots: Vec<Node> = Vec::new();
    let mut format = Format::Unknown;

    for line in unfold(input) {
        let cl = parse_content_line(&line);
        match cl.name.to_ascii_uppercase().as_str() {
            "BEGIN" => {
                let name = cl.value.trim().to_string();
                if format == Format::Unknown {
                    format = match name.to_ascii_uppercase().as_str() {
                        "VCALENDAR" => Format::ICalendar,
                        "VCARD" => Format::VCard,
                        _ => Format::Unknown,
                    };
                }
                stack.push(Component {
                    name,
                    children: Vec::new(),
                });
            }
            "END" => {
                if let Some(comp) = stack.pop() {
                    attach(&mut stack, &mut roots, Node::Component(comp));
                }
                // An unmatched END is ignored — better to show the rest than bail.
            }
            _ => attach(&mut stack, &mut roots, Node::Property(cl)),
        }
    }

    // Close any components left open at EOF, innermost first, so partial input
    // still renders. -- claude, 2026-06-16
    while let Some(comp) = stack.pop() {
        attach(&mut stack, &mut roots, Node::Component(comp));
    }

    Document { roots, format }
}

fn attach(stack: &mut [Component], roots: &mut Vec<Node>, node: Node) {
    match stack.last_mut() {
        Some(top) => top.children.push(node),
        None => roots.push(node),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Render the tree as an indented outline of names, one entry per line, so a
    /// test case reads as a compact picture of the expected structure.
    fn outline_into(nodes: &[Node], depth: usize, out: &mut Vec<String>) {
        for node in nodes {
            match node {
                Node::Component(c) => {
                    out.push(format!("{}{}", "  ".repeat(depth), c.name));
                    outline_into(&c.children, depth + 1, out);
                }
                Node::Property(p) => {
                    out.push(format!("{}{}", "  ".repeat(depth), p.name));
                }
            }
        }
    }

    fn builds(input: &str, format: Format, outline: &[&str]) {
        let doc = parse(input);
        assert_eq!(doc.format, format, "format of {input:?}");
        let mut got = Vec::new();
        outline_into(&doc.roots, 0, &mut got);
        assert_eq!(got, outline, "outline of {input:?}");
    }

    #[test]
    fn flat_vcard() {
        builds(
            "BEGIN:VCARD\nFN:Ada\nEMAIL:ada@x\nEND:VCARD\n",
            Format::VCard,
            &["VCARD", "  FN", "  EMAIL"],
        );
    }

    #[test]
    fn nested_ical_components() {
        builds(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:Lunch\nBEGIN:VALARM\nACTION:DISPLAY\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n",
            Format::ICalendar,
            &[
                "VCALENDAR",
                "  VEVENT",
                "    SUMMARY",
                "    VALARM",
                "      ACTION",
            ],
        );
    }

    #[test]
    fn multiple_top_level_records() {
        builds(
            "BEGIN:VCARD\nFN:A\nEND:VCARD\nBEGIN:VCARD\nFN:B\nEND:VCARD\n",
            Format::VCard,
            &["VCARD", "  FN", "VCARD", "  FN"],
        );
    }

    #[test]
    fn unclosed_component_still_renders() {
        builds(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:x\n",
            Format::ICalendar,
            &["VCALENDAR", "  VEVENT", "    SUMMARY"],
        );
    }
}
