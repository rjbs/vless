//! Color and style choices, plus the property → category mapping that drives
//! the value-skimming colors.

use crossterm::style::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub fg: Option<Color>,
    pub bold: bool,
    pub dim: bool,
}

impl Style {
    pub const PLAIN: Style = Style {
        fg: None,
        bold: false,
        dim: false,
    };

    pub const fn fg(color: Color) -> Style {
        Style {
            fg: Some(color),
            bold: false,
            dim: false,
        }
    }

    pub const fn bold(mut self) -> Style {
        self.bold = true;
        self
    }
}

/// Broad property categories, each given a distinct hue so a glance down the
/// screen separates "when" from "who" from "what".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Temporal,
    Identity,
    Communication,
    Descriptive,
    Other,
}

impl Category {
    pub fn color(self) -> Color {
        match self {
            Category::Temporal => Color::Yellow,
            Category::Identity => Color::Magenta,
            Category::Communication => Color::Green,
            Category::Descriptive => Color::Blue,
            Category::Other => Color::Cyan,
        }
    }
}

/// Classify a property name (case-insensitively). Covers the common vCard and
/// iCalendar properties; everything else falls through to `Other`.
pub fn category(name: &str) -> Category {
    let upper = name.to_ascii_uppercase();
    match upper.as_str() {
        "DTSTART" | "DTEND" | "DUE" | "DTSTAMP" | "CREATED" | "LAST-MODIFIED" | "COMPLETED"
        | "RRULE" | "RDATE" | "EXDATE" | "EXRULE" | "DURATION" | "TRIGGER" | "FREEBUSY"
        | "TZOFFSETFROM" | "TZOFFSETTO" | "BDAY" | "ANNIVERSARY" => Category::Temporal,

        "FN" | "N" | "NICKNAME" | "ORG" | "TITLE" | "ROLE" | "UID" | "KIND" | "PRODID"
        | "VERSION" | "ORGANIZER" | "ATTENDEE" | "PHOTO" | "LOGO" => Category::Identity,

        "EMAIL" | "TEL" | "ADR" | "URL" | "IMPP" | "GEO" | "CONTACT" | "RELATED" => {
            Category::Communication
        }

        "SUMMARY" | "DESCRIPTION" | "NOTE" | "COMMENT" | "CATEGORIES" | "LOCATION" | "STATUS"
        | "CLASS" | "PRIORITY" | "TRANSP" | "RESOURCES" => Category::Descriptive,

        _ => Category::Other,
    }
}

pub const COMPONENT: Style = Style::fg(Color::Cyan).bold();
pub const GROUP: Style = Style::fg(Color::Grey);
pub const PREVIEW: Style = Style::fg(Color::DarkGrey);
pub const PARAM_NAME: Style = Style::fg(Color::DarkGrey);
pub const PARAM_VALUE: Style = Style::fg(Color::Grey);
pub const VALUE: Style = Style::PLAIN;
pub const PUNCT: Style = Style::fg(Color::DarkGrey);
pub const INDICATOR: Style = Style::fg(Color::DarkGrey);
pub const ELLIPSIS: Style = Style::fg(Color::DarkGrey);

/// Background applied across the focused row.
pub const FOCUS_BG: Color = Color::AnsiValue(237);
pub const STATUS_BG: Color = Color::AnsiValue(250);
