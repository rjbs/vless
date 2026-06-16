//! The flattened, navigable row model.
//!
//! Following `jless`, the document tree is flattened into a single `Vec<Row>`
//! in display order, where each row carries explicit parent / sibling / child
//! links and the index of its last descendant. This makes every navigation and
//! rendering operation an index lookup rather than a tree walk, and lets a
//! collapsed row hide its whole subtree by skipping straight to
//! `last_descendant + 1`.
//!
//! Three things become rows: components (`VEVENT`, `VCARD`, …), properties
//! (`SUMMARY`, `EMAIL`, …), and — as children of a property — its parameters.
//! Components and parameter-bearing properties are *expandable*.

use crate::parse::{ContentLine, Document, Node};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Component { name: String },
    Property { line: ContentLine },
    Param { name: String, values: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub parent: Option<usize>,
    pub prev_sibling: Option<usize>,
    pub next_sibling: Option<usize>,
    pub first_child: Option<usize>,
    /// Index of the last row in this row's subtree; equals the row's own index
    /// when it has no children.
    pub last_descendant: usize,
    pub index_in_parent: usize,
    pub expandable: bool,
    pub collapsed: bool,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flat {
    pub rows: Vec<Row>,
}

/// An intermediate uniform tree, so the flattening pass can treat components,
/// properties, and parameters identically.
struct DisplayNode {
    content: Content,
    children: Vec<DisplayNode>,
}

pub fn flatten(doc: &Document) -> Flat {
    let display = nodes_to_display(&doc.roots);
    let mut rows = Vec::new();
    flatten_level(&display, None, 0, &mut rows);
    Flat { rows }
}

fn nodes_to_display(nodes: &[Node]) -> Vec<DisplayNode> {
    nodes
        .iter()
        .map(|node| match node {
            Node::Component(c) => DisplayNode {
                content: Content::Component {
                    name: c.name.clone(),
                },
                children: nodes_to_display(&c.children),
            },
            Node::Property(p) => DisplayNode {
                content: Content::Property { line: p.clone() },
                children: p
                    .params
                    .iter()
                    .map(|param| DisplayNode {
                        content: Content::Param {
                            name: param.name.clone(),
                            values: param.values.clone(),
                        },
                        children: Vec::new(),
                    })
                    .collect(),
            },
        })
        .collect()
}

fn flatten_level(nodes: &[DisplayNode], parent: Option<usize>, depth: usize, rows: &mut Vec<Row>) {
    let mut siblings = Vec::with_capacity(nodes.len());
    for node in nodes {
        let idx = rows.len();
        let expandable = !node.children.is_empty();
        rows.push(Row {
            depth,
            parent,
            prev_sibling: None,
            next_sibling: None,
            first_child: None,
            last_descendant: idx,
            index_in_parent: 0,
            expandable,
            collapsed: false,
            content: node.content.clone(),
        });
        if expandable {
            rows[idx].first_child = Some(idx + 1);
            flatten_level(&node.children, Some(idx), depth + 1, rows);
        }
        rows[idx].last_descendant = rows.len() - 1;
        siblings.push(idx);
    }

    for (pos, &cur) in siblings.iter().enumerate() {
        rows[cur].index_in_parent = pos;
        rows[cur].prev_sibling = pos.checked_sub(1).map(|p| siblings[p]);
        rows[cur].next_sibling = siblings.get(pos + 1).copied();
    }
}

impl Flat {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Indices of rows currently visible, in display order — i.e. every row
    /// except those inside a collapsed ancestor.
    pub fn visible(&self) -> Vec<usize> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.rows.len() {
            out.push(i);
            let row = &self.rows[i];
            i = if row.collapsed && row.expandable {
                row.last_descendant + 1
            } else {
                i + 1
            };
        }
        out
    }

    /// The next visible row after `i` in display order, if any.
    pub fn next_visible(&self, i: usize) -> Option<usize> {
        let row = &self.rows[i];
        let next = if row.collapsed && row.expandable {
            row.last_descendant + 1
        } else {
            i + 1
        };
        (next < self.rows.len()).then_some(next)
    }

    /// The previous visible row before `i` in display order, if any. A naive
    /// `i - 1` could land inside a collapsed subtree, so we climb to the
    /// collapsed ancestor that hides it.
    pub fn prev_visible(&self, i: usize) -> Option<usize> {
        let mut cand = i.checked_sub(1)?;
        loop {
            match self.collapsed_ancestor(cand) {
                Some(anc) => cand = anc,
                None => return Some(cand),
            }
        }
    }

    /// The nearest ancestor of `i` that is collapsed (and thus hides `i`), if
    /// any.
    fn collapsed_ancestor(&self, i: usize) -> Option<usize> {
        let mut result = None;
        let mut parent = self.rows[i].parent;
        while let Some(p) = parent {
            if self.rows[p].collapsed && self.rows[p].expandable {
                result = Some(p);
            }
            parent = self.rows[p].parent;
        }
        result
    }

    /// Set the collapsed state of `i` and every expandable row in its subtree.
    pub fn set_collapsed_deep(&mut self, i: usize, collapsed: bool) {
        let end = self.rows[i].last_descendant;
        for row in &mut self.rows[i..=end] {
            if row.expandable {
                row.collapsed = collapsed;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn label(row: &Row) -> String {
        match &row.content {
            Content::Component { name } => name.clone(),
            Content::Property { line } => line.name.clone(),
            Content::Param { name, .. } => format!("@{name}"),
        }
    }

    /// Indented outline of the currently visible rows — the picture a user would
    /// see, used as the expected value in tests.
    fn visible_outline(flat: &Flat) -> Vec<String> {
        flat.visible()
            .into_iter()
            .map(|i| {
                let row = &flat.rows[i];
                format!("{}{}", "  ".repeat(row.depth), label(row))
            })
            .collect()
    }

    const SAMPLE: &str = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:Lunch\nATTENDEE;CN=Ada;ROLE=REQ:mailto:a@x\nEND:VEVENT\nEND:VCALENDAR\n";

    #[test]
    fn fully_expanded_outline() {
        let flat = flatten(&parse::parse(SAMPLE));
        assert_eq!(
            visible_outline(&flat),
            &[
                "VCALENDAR",
                "  VEVENT",
                "    SUMMARY",
                "    ATTENDEE",
                "      @CN",
                "      @ROLE",
            ]
        );
    }

    #[test]
    fn links_point_where_expected() {
        let flat = flatten(&parse::parse(SAMPLE));
        let summary = flat
            .rows
            .iter()
            .position(
                |r| matches!(&r.content, Content::Property { line } if line.name == "SUMMARY"),
            )
            .unwrap();
        let attendee = flat.rows[summary].next_sibling.unwrap();
        assert_eq!(label(&flat.rows[attendee]), "ATTENDEE");
        assert_eq!(flat.rows[attendee].prev_sibling, Some(summary));
        assert!(flat.rows[attendee].expandable);
        let cn = flat.rows[attendee].first_child.unwrap();
        assert_eq!(label(&flat.rows[cn]), "@CN");
        assert_eq!(flat.rows[cn].parent, Some(attendee));
    }

    #[test]
    fn collapsing_a_component_hides_its_subtree() {
        let flat = &mut flatten(&parse::parse(SAMPLE));
        let vevent = 1;
        assert_eq!(label(&flat.rows[vevent]), "VEVENT");
        flat.rows[vevent].collapsed = true;
        assert_eq!(visible_outline(flat), &["VCALENDAR", "  VEVENT"]);
    }

    #[test]
    fn prev_visible_skips_collapsed_subtree() {
        // DESCRIPTION follows the parameter-bearing ATTENDEE, so it stays visible
        // after ATTENDEE collapses and gives us a row to step back from.
        let input =
            "BEGIN:VEVENT\nATTENDEE;CN=Ada;ROLE=REQ:mailto:a@x\nDESCRIPTION:hi\nEND:VEVENT\n";
        let flat = &mut flatten(&parse::parse(input));
        let attendee = flat
            .rows
            .iter()
            .position(
                |r| matches!(&r.content, Content::Property { line } if line.name == "ATTENDEE"),
            )
            .unwrap();
        let description = flat
            .rows
            .iter()
            .position(
                |r| matches!(&r.content, Content::Property { line } if line.name == "DESCRIPTION"),
            )
            .unwrap();
        flat.rows[attendee].collapsed = true;
        // Stepping back from DESCRIPTION lands on ATTENDEE, not on a hidden @ROLE.
        assert_eq!(flat.prev_visible(description), Some(attendee));
    }

    #[test]
    fn deep_collapse_sets_whole_subtree() {
        let flat = &mut flatten(&parse::parse(SAMPLE));
        flat.set_collapsed_deep(0, true);
        assert!(
            flat.rows
                .iter()
                .filter(|r| r.expandable)
                .all(|r| r.collapsed)
        );
        assert_eq!(visible_outline(flat), &["VCALENDAR"]);
    }
}
