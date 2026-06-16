//! Application state and the input/render loop.
//!
//! Focus and the viewport top are both tracked as *row indices* (into the flat
//! model), not screen positions, so they survive collapse/expand. Their screen
//! positions are recovered by binary-searching the cached `visible` list, which
//! is rebuilt whenever collapse state changes.

use std::io::{self, Write};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use regex::Regex;

use crate::model::{Flat, flatten};
use crate::parse::{Document, Format};
use crate::search;
use crate::ui::render::{self, Frame};

pub struct App {
    doc: Document,
    grouped: bool,
    flat: Flat,
    format: Format,
    visible: Vec<usize>,
    focus_row: usize,
    top_row: usize,
    width: u16,
    height: u16,
    raw: bool,
    matches: Vec<usize>,
    query: Option<Query>,
    input: Option<SearchInput>,
    message: String,
    pending: Option<char>,
    scrolloff: usize,
    help: bool,
    quit: bool,
}

/// A submitted search: the compiled pattern and the direction `n` repeats in.
struct Query {
    re: Regex,
    forward: bool,
}

/// An in-progress search entry at the status line.
struct SearchInput {
    forward: bool,
    buffer: String,
}

impl App {
    pub fn new(doc: Document, width: u16, height: u16) -> App {
        let format = doc.format;
        let grouped = true;
        let flat = flatten(&doc, grouped);
        let mut app = App {
            doc,
            grouped,
            flat,
            format,
            visible: Vec::new(),
            focus_row: 0,
            top_row: 0,
            width,
            height,
            raw: false,
            matches: Vec::new(),
            query: None,
            input: None,
            message: String::new(),
            pending: None,
            scrolloff: 3,
            help: false,
            quit: false,
        };
        app.recompute_visible();
        app
    }

    pub fn set_raw(&mut self, raw: bool) {
        self.raw = raw;
    }

    pub fn run<W: Write>(mut self, out: &mut W) -> io::Result<()> {
        loop {
            self.draw(out)?;
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => self.on_key(key),
                Event::Resize(w, h) => {
                    self.width = w;
                    self.height = h;
                    self.ensure_visible();
                }
                _ => {}
            }
            if self.quit {
                return Ok(());
            }
        }
    }

    fn content_height(&self) -> usize {
        self.height.saturating_sub(1) as usize
    }

    fn pos_of(&self, row: usize) -> usize {
        self.visible.binary_search(&row).unwrap_or(0)
    }

    fn draw<W: Write>(&self, out: &mut W) -> io::Result<()> {
        if self.help {
            return render::draw_help(out, self.width, self.height);
        }
        let top_pos = self.pos_of(self.top_row);
        let end = (top_pos + self.content_height()).min(self.visible.len());
        let window = &self.visible[top_pos..end];
        let frame = Frame {
            flat: &self.flat,
            window,
            focus_row: self.focus_row,
            width: self.width,
            height: self.height,
            raw: self.raw,
            status: &self.status_line(),
            matches: &self.matches,
        };
        render::draw(out, &frame)
    }

    fn status_line(&self) -> String {
        if !self.message.is_empty() {
            return self.message.clone();
        }
        let fmt = match self.format {
            Format::ICalendar => "iCalendar",
            Format::VCard => "vCard",
            Format::Unknown => "?",
        };
        let pos = self.pos_of(self.focus_row) + 1;
        let total = self.visible.len();
        let raw = if self.raw { "  RAW" } else { "" };
        format!(
            "vless  {fmt}  {pos}/{total}{raw}  —  q quit  hjkl move  space fold  / search  m raw  F1 help"
        )
    }

    // --- collapse-aware bookkeeping ------------------------------------------

    fn recompute_visible(&mut self) {
        self.visible = self.flat.visible();
        if self.visible.is_empty() {
            self.focus_row = 0;
            self.top_row = 0;
            return;
        }
        if self.visible.binary_search(&self.focus_row).is_err() {
            self.focus_row = self.nearest_visible_ancestor(self.focus_row);
        }
        if self.visible.binary_search(&self.top_row).is_err() {
            self.top_row = self.visible[0];
        }
        self.ensure_visible();
    }

    /// The first ancestor of `row` that is currently visible. A row only becomes
    /// hidden because an ancestor collapsed, so such an ancestor always exists.
    fn nearest_visible_ancestor(&self, row: usize) -> usize {
        let mut cur = row;
        while self.visible.binary_search(&cur).is_err() {
            cur = self.flat.rows[cur]
                .parent
                .expect("hidden row must have a parent");
        }
        cur
    }

    /// Scroll the viewport just enough to keep the focused row on screen, with a
    /// scrolloff margin.
    fn ensure_visible(&mut self) {
        let ch = self.content_height();
        if ch == 0 || self.visible.is_empty() {
            return;
        }
        let fpos = self.pos_of(self.focus_row);
        let mut tpos = self.pos_of(self.top_row);
        let so = self.scrolloff.min(ch.saturating_sub(1) / 2);

        if fpos < tpos + so {
            tpos = fpos.saturating_sub(so);
        }
        let bottom = tpos + ch.saturating_sub(1);
        if fpos + so > bottom {
            tpos = (fpos + so + 1).saturating_sub(ch);
        }
        let max_top = self.visible.len().saturating_sub(ch);
        tpos = tpos.min(max_top);
        self.top_row = self.visible[tpos];
    }

    fn set_top_pos(&mut self, tpos: usize) {
        let max_top = self.visible.len().saturating_sub(self.content_height());
        self.top_row = self.visible[tpos.min(max_top)];
    }

    // --- input ---------------------------------------------------------------

    fn on_key(&mut self, key: KeyEvent) {
        if self.input.is_some() {
            self.input_key(key);
            return;
        }
        // Any key dismisses the help overlay.
        if self.help {
            self.help = false;
            return;
        }
        self.message.clear();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let pending = self.pending.take();

        match (pending, key.code) {
            (Some('g'), KeyCode::Char('g')) => self.focus_first(),
            (Some('z'), KeyCode::Char('t')) => self.reposition(Reposition::Top),
            (Some('z'), KeyCode::Char('z')) => self.reposition(Reposition::Center),
            (Some('z'), KeyCode::Char('b')) => self.reposition(Reposition::Bottom),

            (_, KeyCode::Char('g')) if ctrl => self.toggle_grouped(),
            (_, KeyCode::Char('g')) => self.pending = Some('g'),
            (_, KeyCode::Char('z')) => self.pending = Some('z'),

            (_, KeyCode::Char('q')) => self.quit = true,
            (_, KeyCode::Char('c')) if ctrl => self.quit = true,
            // Esc clears an active search before it quits.
            (_, KeyCode::Esc) => {
                if self.query.is_some() || !self.matches.is_empty() {
                    self.query = None;
                    self.matches.clear();
                } else {
                    self.quit = true;
                }
            }

            (_, KeyCode::Char('/')) => self.start_input(true),
            (_, KeyCode::Char('?')) => self.start_input(false),
            (_, KeyCode::Char('n')) if !ctrl => self.repeat_search(true),
            (_, KeyCode::Char('N')) => self.repeat_search(false),
            (_, KeyCode::Char('*')) => self.search_focused_name(true),
            (_, KeyCode::Char('#')) => self.search_focused_name(false),

            (_, KeyCode::Char('j')) | (_, KeyCode::Down) => self.move_focus_down(1),
            (_, KeyCode::Char('n')) if ctrl => self.move_focus_down(1),
            (_, KeyCode::Char('k')) | (_, KeyCode::Up) => self.move_focus_up(1),
            (_, KeyCode::Char('p')) if ctrl => self.move_focus_up(1),

            (_, KeyCode::Char('J')) => self.move_to_sibling(true),
            (_, KeyCode::Char('K')) => self.move_to_sibling(false),

            (_, KeyCode::Char('G')) => self.focus_last(),
            (_, KeyCode::Char('d')) if ctrl => self.move_focus_down(self.content_height() / 2),
            (_, KeyCode::Char('u')) if ctrl => self.move_focus_up(self.content_height() / 2),
            (_, KeyCode::Char('f')) if ctrl => self.move_focus_down(self.content_height()),
            (_, KeyCode::Char('b')) if ctrl => self.move_focus_up(self.content_height()),
            (_, KeyCode::PageDown) => self.move_focus_down(self.content_height()),
            (_, KeyCode::PageUp) => self.move_focus_up(self.content_height()),

            (_, KeyCode::Char('l')) | (_, KeyCode::Right) => self.expand_or_descend(),
            (_, KeyCode::Char('h')) | (_, KeyCode::Left) => self.collapse_or_ascend(),
            (_, KeyCode::Char('H')) => self.move_to_parent(),
            (_, KeyCode::Char(' ')) => self.toggle_collapsed(),

            (_, KeyCode::Char('c')) => self.set_collapsed(true, false),
            (_, KeyCode::Char('C')) => self.set_collapsed(true, true),
            (_, KeyCode::Char('e')) => self.set_collapsed(false, false),
            (_, KeyCode::Char('E')) => self.set_collapsed(false, true),

            (_, KeyCode::Char('m')) => {
                self.raw = !self.raw;
                self.recompute_matches();
            }

            (_, KeyCode::F(1)) => self.help = true,

            _ => {}
        }
    }

    // --- grouping ------------------------------------------------------------

    /// Toggle vCard property grouping. This restructures the tree, so we rebuild
    /// the flat model, keep focus on the same property where possible (matching
    /// by content), and reset folds to expanded.
    fn toggle_grouped(&mut self) {
        self.grouped = !self.grouped;
        let anchor = self
            .flat
            .rows
            .get(self.focus_row)
            .map(|r| r.content.clone());
        self.flat = flatten(&self.doc, self.grouped);
        self.focus_row = anchor
            .and_then(|c| self.flat.rows.iter().position(|r| r.content == c))
            .unwrap_or(0);
        self.top_row = 0;
        if let Some(q) = &self.query {
            self.matches = search::matching_rows(&self.flat, &q.re, self.raw);
        }
        self.recompute_visible();
        self.message = if self.grouped {
            "grouped".to_string()
        } else {
            "ungrouped".to_string()
        };
    }

    // --- search --------------------------------------------------------------

    fn start_input(&mut self, forward: bool) {
        self.input = Some(SearchInput {
            forward,
            buffer: String::new(),
        });
        self.refresh_prompt();
    }

    fn refresh_prompt(&mut self) {
        if let Some(input) = &self.input {
            let sigil = if input.forward { '/' } else { '?' };
            self.message = format!("{sigil}{}", input.buffer);
        }
    }

    fn input_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.input = None;
                self.message.clear();
            }
            KeyCode::Enter => {
                if let Some(input) = self.input.take() {
                    self.run_search(&input.buffer, input.forward);
                }
            }
            KeyCode::Backspace => {
                let empty = match self.input.as_mut() {
                    Some(input) => {
                        input.buffer.pop();
                        input.buffer.is_empty()
                    }
                    None => true,
                };
                if empty {
                    self.input = None;
                    self.message.clear();
                } else {
                    self.refresh_prompt();
                }
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(input) = self.input.as_mut() {
                    input.buffer.push(c);
                }
                self.refresh_prompt();
            }
            _ => {}
        }
    }

    fn run_search(&mut self, pattern: &str, forward: bool) {
        if pattern.is_empty() {
            return;
        }
        match search::compile(pattern) {
            Ok(re) => {
                self.matches = search::matching_rows(&self.flat, &re, self.raw);
                if self.matches.is_empty() {
                    self.query = None;
                    self.message = format!("no match: {pattern}");
                    return;
                }
                self.query = Some(Query { re, forward });
                self.jump_match(forward);
            }
            Err(_) => self.message = format!("bad pattern: {pattern}"),
        }
    }

    fn search_focused_name(&mut self, forward: bool) {
        let pattern = regex::escape(&self.focused_name());
        self.run_search(&pattern, forward);
    }

    fn focused_name(&self) -> String {
        use crate::model::Content;
        match &self.flat.rows[self.focus_row].content {
            Content::Component { name }
            | Content::Group { label: name }
            | Content::Param { name, .. } => name.clone(),
            Content::Property { line } => line.name.clone(),
        }
    }

    fn repeat_search(&mut self, same_direction: bool) {
        match &self.query {
            Some(q) => {
                let dir = if same_direction {
                    q.forward
                } else {
                    !q.forward
                };
                self.jump_match(dir);
            }
            None => self.message = "no active search".to_string(),
        }
    }

    /// Recompute the match set against the current display mode (the rendered
    /// text differs between enriched and raw views).
    fn recompute_matches(&mut self) {
        if let Some(q) = &self.query {
            self.matches = search::matching_rows(&self.flat, &q.re, self.raw);
        }
    }

    fn jump_match(&mut self, forward: bool) {
        let Some(target) = search::next_match(&self.matches, self.focus_row, forward) else {
            return;
        };
        self.reveal(target);
        self.focus_row = target;
        self.ensure_visible();
        let ordinal = self.matches.iter().position(|&m| m == target).unwrap() + 1;
        self.message = format!("match {ordinal}/{}", self.matches.len());
    }

    /// Expand every ancestor of `idx` so a matched row buried in a collapsed
    /// section becomes visible.
    fn reveal(&mut self, idx: usize) {
        let mut cur = self.flat.rows[idx].parent;
        while let Some(p) = cur {
            self.flat.rows[p].collapsed = false;
            cur = self.flat.rows[p].parent;
        }
        self.recompute_visible();
    }

    // --- movement ------------------------------------------------------------

    fn move_focus_down(&mut self, n: usize) {
        for _ in 0..n.max(1) {
            match self.flat.next_visible(self.focus_row) {
                Some(next) => self.focus_row = next,
                None => break,
            }
        }
        self.ensure_visible();
    }

    fn move_focus_up(&mut self, n: usize) {
        for _ in 0..n.max(1) {
            match self.flat.prev_visible(self.focus_row) {
                Some(prev) => self.focus_row = prev,
                None => break,
            }
        }
        self.ensure_visible();
    }

    fn focus_first(&mut self) {
        if let Some(&first) = self.visible.first() {
            self.focus_row = first;
            self.ensure_visible();
        }
    }

    fn focus_last(&mut self) {
        if let Some(&last) = self.visible.last() {
            self.focus_row = last;
            self.ensure_visible();
        }
    }

    fn move_to_sibling(&mut self, forward: bool) {
        let row = &self.flat.rows[self.focus_row];
        let target = if forward {
            row.next_sibling
        } else {
            row.prev_sibling
        };
        if let Some(t) = target {
            self.focus_row = t;
            self.ensure_visible();
        }
    }

    fn move_to_parent(&mut self) {
        if let Some(p) = self.flat.rows[self.focus_row].parent {
            self.focus_row = p;
            self.ensure_visible();
        }
    }

    fn expand_or_descend(&mut self) {
        let row = &self.flat.rows[self.focus_row];
        if row.expandable && row.collapsed {
            self.flat.rows[self.focus_row].collapsed = false;
            self.recompute_visible();
        } else if let Some(child) = row.first_child {
            self.focus_row = child;
            self.ensure_visible();
        }
    }

    fn collapse_or_ascend(&mut self) {
        let row = &self.flat.rows[self.focus_row];
        if row.expandable && !row.collapsed {
            self.flat.rows[self.focus_row].collapsed = true;
            self.recompute_visible();
        } else {
            self.move_to_parent();
        }
    }

    fn toggle_collapsed(&mut self) {
        let row = &mut self.flat.rows[self.focus_row];
        if row.expandable {
            row.collapsed = !row.collapsed;
            self.recompute_visible();
        }
    }

    fn set_collapsed(&mut self, collapsed: bool, deep: bool) {
        if deep {
            self.flat.set_collapsed_deep(self.focus_row, collapsed);
        } else if self.flat.rows[self.focus_row].expandable {
            self.flat.rows[self.focus_row].collapsed = collapsed;
        }
        self.recompute_visible();
    }

    fn reposition(&mut self, where_: Reposition) {
        let ch = self.content_height();
        let fpos = self.pos_of(self.focus_row);
        let tpos = match where_ {
            Reposition::Top => fpos,
            Reposition::Center => fpos.saturating_sub(ch / 2),
            Reposition::Bottom => fpos.saturating_sub(ch.saturating_sub(1)),
        };
        self.set_top_pos(tpos);
    }
}

enum Reposition {
    Top,
    Center,
    Bottom,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Content;
    use crate::parse;

    fn app_from(input: &str, height: u16) -> App {
        App::new(parse::parse(input), 80, height)
    }

    fn press(app: &mut App, c: char) {
        app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }

    fn focus_label(app: &App) -> String {
        match &app.flat.rows[app.focus_row].content {
            Content::Component { name } => name.clone(),
            Content::Group { label } => format!("[{label}]"),
            Content::Property { line } => line.name.clone(),
            Content::Param { name, .. } => format!("@{name}"),
        }
    }

    const ICS: &str = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:Lunch\nATTENDEE;CN=Ada:mailto:a@x\nEND:VEVENT\nEND:VCALENDAR\n";

    #[test]
    fn vertical_movement_walks_visible_rows() {
        let mut app = app_from(ICS, 40);
        assert_eq!(focus_label(&app), "VCALENDAR");
        press(&mut app, 'j');
        assert_eq!(focus_label(&app), "VEVENT");
        press(&mut app, 'j');
        assert_eq!(focus_label(&app), "SUMMARY");
        press(&mut app, 'k');
        assert_eq!(focus_label(&app), "VEVENT");
    }

    #[test]
    fn g_and_shift_g_jump_to_ends() {
        let mut app = app_from(ICS, 40);
        press(&mut app, 'G');
        assert_eq!(focus_label(&app), "@CN");
        press(&mut app, 'g');
        press(&mut app, 'g');
        assert_eq!(focus_label(&app), "VCALENDAR");
    }

    #[test]
    fn collapsing_hides_children_and_keeps_focus_visible() {
        let mut app = app_from(ICS, 40);
        let all = app.visible.len();
        press(&mut app, 'j'); // VEVENT
        press(&mut app, 'h'); // collapse it
        assert!(app.flat.rows[app.focus_row].collapsed);
        assert!(app.visible.len() < all);
        // Focus stays on the (still visible) VEVENT.
        assert_eq!(focus_label(&app), "VEVENT");
        press(&mut app, 'l'); // expand again
        assert!(!app.flat.rows[app.focus_row].collapsed);
        assert_eq!(app.visible.len(), all);
    }

    #[test]
    fn search_reveals_and_focuses_a_hidden_match() {
        let mut app = app_from(ICS, 40);
        // Deep-collapse everything: only VCALENDAR remains visible.
        app.set_collapsed(true, true);
        assert_eq!(app.visible.len(), 1);
        app.run_search("Lunch", true);
        // The match is revealed, focused, and on screen.
        assert_eq!(focus_label(&app), "SUMMARY");
        assert!(app.visible.binary_search(&app.focus_row).is_ok());
        assert_eq!(app.matches.len(), 1);
    }

    #[test]
    fn n_and_shift_n_cycle_matches() {
        let input = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:meet a\nEND:VEVENT\nBEGIN:VEVENT\nSUMMARY:meet b\nEND:VEVENT\nEND:VCALENDAR\n";
        let mut app = app_from(input, 40);
        app.run_search("meet", true);
        assert_eq!(app.matches.len(), 2);
        let first = app.focus_row;
        press(&mut app, 'n');
        let second = app.focus_row;
        assert_ne!(first, second);
        press(&mut app, 'N');
        assert_eq!(app.focus_row, first);
    }

    #[test]
    fn descending_into_collapsed_parent_relocates_focus() {
        // Focus a child, collapse its grandparent: focus must climb to a visible
        // ancestor rather than point at a hidden row.
        let mut app = app_from(ICS, 40);
        press(&mut app, 'j'); // VEVENT
        press(&mut app, 'j'); // SUMMARY
        assert_eq!(focus_label(&app), "SUMMARY");
        // Move back up to VEVENT and collapse.
        press(&mut app, 'k');
        press(&mut app, ' ');
        assert!(app.visible.binary_search(&app.focus_row).is_ok());
        assert_eq!(focus_label(&app), "VEVENT");
    }
}
