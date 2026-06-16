//! Draw a frame: a window of visible rows plus a status line. Only the rows in
//! `window` are emitted, so rendering cost tracks the viewport, not the
//! document — the same approach `jless` takes.

use std::io::{self, Write};

use crossterm::style::{
    Attribute, Color, Print, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor,
};
use crossterm::{cursor::MoveTo, queue, terminal::Clear, terminal::ClearType};
use unicode_width::UnicodeWidthChar;

use crate::model::Flat;
use crate::ui::line::row_spans;
use crate::ui::theme::{self, Style};

pub struct Frame<'a> {
    pub flat: &'a Flat,
    /// Row indices to draw, top to bottom.
    pub window: &'a [usize],
    pub focus_row: usize,
    pub width: u16,
    pub height: u16,
    pub raw: bool,
    pub status: &'a str,
    /// Rows containing a search match (highlighted unless focused).
    pub matches: &'a [usize],
}

const INDENT: usize = 2;
const MATCH_BG: Color = Color::AnsiValue(58);

pub fn draw<W: Write>(out: &mut W, f: &Frame) -> io::Result<()> {
    let width = f.width as usize;

    for (y, &idx) in f.window.iter().enumerate() {
        let focused = idx == f.focus_row;
        let matched = !focused && f.matches.binary_search(&idx).is_ok();
        let bg = if focused {
            Some(theme::FOCUS_BG)
        } else if matched {
            Some(MATCH_BG)
        } else {
            None
        };

        queue!(out, MoveTo(0, y as u16), ResetColor)?;
        if let Some(bg) = bg {
            queue!(out, SetBackgroundColor(bg))?;
        }

        let depth = f.flat.rows[idx].depth;
        let mut used = 0usize;
        let indent = (depth * INDENT).min(width);
        queue!(out, Print(" ".repeat(indent)))?;
        used += indent;

        for span in row_spans(f.flat, idx, f.raw) {
            if used >= width {
                break;
            }
            let remaining = width - used;
            let (text, truncated) = fit(&span.text, remaining);
            apply(out, span.style, bg)?;
            queue!(out, Print(&text))?;
            used += display_width(&text);
            if truncated {
                apply(out, theme::ELLIPSIS, bg)?;
                queue!(out, Print("…"))?;
                used += 1;
                break;
            }
        }

        match bg {
            Some(_) if used < width => queue!(out, Print(" ".repeat(width - used)))?,
            None => queue!(out, Clear(ClearType::UntilNewLine))?,
            _ => {}
        }
    }

    // Blank any rows below the document (e.g. after a deep collapse).
    for y in f.window.len()..(f.height.saturating_sub(1) as usize) {
        queue!(
            out,
            MoveTo(0, y as u16),
            ResetColor,
            Clear(ClearType::UntilNewLine)
        )?;
    }

    draw_status(out, f)?;
    out.flush()
}

const HELP: &[(&str, &str)] = &[
    ("j / k  ↓ ↑", "move down / up"),
    ("J / K", "next / previous sibling"),
    ("h / l  ← →", "collapse-or-parent / expand-or-child"),
    ("H", "jump to parent"),
    ("space", "toggle fold"),
    ("c / C", "collapse (deep with C)"),
    ("e / E", "expand (deep with E)"),
    ("g g / G", "jump to top / bottom"),
    ("ctrl-d / ctrl-u", "half page down / up"),
    ("ctrl-f / ctrl-b", "full page down / up"),
    ("z t / z z / z b", "scroll focus to top / center / bottom"),
    ("/ ?", "search forward / backward"),
    ("n / N", "next / previous match"),
    ("* / #", "search the focused name forward / backward"),
    ("m", "toggle raw (verbatim) view"),
    ("ctrl-g", "toggle vCard group boxing"),
    ("F1", "this help"),
    ("q", "quit"),
];

pub fn draw_help<W: Write>(out: &mut W, width: u16, height: u16) -> io::Result<()> {
    queue!(out, ResetColor, MoveTo(0, 0), Clear(ClearType::All))?;
    let mut y = 0u16;
    let mut line = |out: &mut W, text: &str, style: Style| -> io::Result<()> {
        if y < height {
            let (text, _) = fit(text, width as usize);
            apply(out, style, None)?;
            queue!(
                out,
                MoveTo(0, y),
                Print(text),
                Clear(ClearType::UntilNewLine)
            )?;
            y += 1;
        }
        Ok(())
    };

    line(out, "  vless — keys", theme::COMPONENT)?;
    line(out, "", Style::PLAIN)?;
    for (keys, desc) in HELP {
        line(out, &format!("  {keys:<18}{desc}"), Style::PLAIN)?;
    }
    line(out, "", Style::PLAIN)?;
    line(out, "  press any key to return", theme::ELLIPSIS)?;

    for blank in y..height {
        queue!(
            out,
            MoveTo(0, blank),
            ResetColor,
            Clear(ClearType::UntilNewLine)
        )?;
    }
    out.flush()
}

fn draw_status<W: Write>(out: &mut W, f: &Frame) -> io::Result<()> {
    let y = f.height.saturating_sub(1);
    let (text, _) = fit(f.status, f.width as usize);
    queue!(
        out,
        MoveTo(0, y),
        ResetColor,
        SetBackgroundColor(theme::STATUS_BG),
        SetForegroundColor(Color::Black),
        Print(&text),
        Clear(ClearType::UntilNewLine),
        ResetColor,
    )
}

fn apply<W: Write>(out: &mut W, style: Style, bg: Option<Color>) -> io::Result<()> {
    queue!(out, SetAttribute(Attribute::Reset))?;
    if let Some(bg) = bg {
        queue!(out, SetBackgroundColor(bg))?;
    }
    match style.fg {
        Some(c) => queue!(out, SetForegroundColor(c))?,
        None => queue!(out, SetForegroundColor(Color::Reset))?,
    }
    if style.bold {
        queue!(out, SetAttribute(Attribute::Bold))?;
    }
    if style.dim {
        queue!(out, SetAttribute(Attribute::Dim))?;
    }
    Ok(())
}

fn display_width(s: &str) -> usize {
    s.chars().map(|c| c.width().unwrap_or(0)).sum()
}

/// Fit `s` into `max` display columns. Returns the fitted text and whether it
/// was truncated; when truncated, one column is reserved for the ellipsis the
/// caller appends.
fn fit(s: &str, max: usize) -> (String, bool) {
    if display_width(s) <= max {
        return (s.to_string(), false);
    }
    let budget = max.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > budget {
            break;
        }
        out.push(c);
        used += w;
    }
    (out, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_truncates_and_flags() {
        assert_eq!(fit("hello", 10), ("hello".to_string(), false));
        assert_eq!(fit("hello", 3), ("he".to_string(), true));
    }

    #[test]
    fn fit_respects_wide_chars() {
        // CJK chars are two columns wide; only one fits in a 3-col budget (with
        // a column reserved for the ellipsis).
        let (text, truncated) = fit("世界世界", 3);
        assert!(truncated);
        assert_eq!(display_width(&text), 2);
    }
}
