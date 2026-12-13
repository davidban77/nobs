use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Depth {
    TrueColor,
    Ansi256,
    Ansi16,
    NoColor,
}

pub fn depth(no_color: Option<&str>, colorterm: Option<&str>, term: Option<&str>) -> Depth {
    if no_color.is_some_and(|value| !value.is_empty()) {
        Depth::NoColor
    } else if matches!(colorterm, Some("truecolor" | "24bit")) {
        Depth::TrueColor
    } else if term.is_some_and(|term| term.contains("256color")) {
        Depth::Ansi256
    } else {
        Depth::Ansi16
    }
}

pub fn utf8(lc_all: Option<&str>, lc_ctype: Option<&str>, lang: Option<&str>) -> bool {
    [lc_all, lc_ctype, lang]
        .into_iter()
        .flatten()
        .find(|value| !value.is_empty())
        .is_some_and(|locale| {
            let locale = locale.to_lowercase();
            locale.contains("utf-8") || locale.contains("utf8")
        })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Good,
    Warning,
    Bad,
    Dim,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Dot,
    Hollow,
    Triangle,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    pub mark: Mark,
    pub role: Role,
}

const UNKNOWN: State = State {
    mark: Mark::Hollow,
    role: Role::Dim,
};

const STATES: [(&str, Mark, Role); 31] = [
    ("ok", Mark::Dot, Role::Good),
    ("up", Mark::Dot, Role::Good),
    ("running", Mark::Dot, Role::Good),
    ("established", Mark::Dot, Role::Good),
    ("in sync", Mark::Dot, Role::Good),
    ("warn", Mark::Dot, Role::Warning),
    ("degraded", Mark::Dot, Role::Warning),
    ("missing", Mark::Dot, Role::Warning),
    ("maintenance", Mark::Dot, Role::Warning),
    ("starting", Mark::Dot, Role::Warning),
    ("pending", Mark::Dot, Role::Warning),
    ("paused", Mark::Dot, Role::Warning),
    ("waiting", Mark::Dot, Role::Warning),
    ("restarting", Mark::Dot, Role::Warning),
    ("active", Mark::Dot, Role::Warning),
    ("idle", Mark::Dot, Role::Warning),
    ("connect", Mark::Dot, Role::Warning),
    ("removing", Mark::Dot, Role::Warning),
    ("down", Mark::Dot, Role::Bad),
    ("failed", Mark::Dot, Role::Bad),
    ("exited", Mark::Dot, Role::Bad),
    ("dead", Mark::Dot, Role::Bad),
    ("firing", Mark::Triangle, Role::Bad),
    ("critical", Mark::Triangle, Role::Bad),
    ("warning", Mark::Triangle, Role::Warning),
    ("unprocessed", Mark::Triangle, Role::Warning),
    ("silenced", Mark::Triangle, Role::Dim),
    ("inhibited", Mark::Triangle, Role::Dim),
    ("finished", Mark::Hollow, Role::Dim),
    ("stopped", Mark::Hollow, Role::Dim),
    ("created", Mark::Hollow, Role::Dim),
];

pub fn state(word: &str) -> State {
    STATES
        .iter()
        .find(|(name, ..)| *name == word)
        .map(|&(_, mark, role)| State { mark, role })
        .unwrap_or(if word.starts_with("http ") {
            State {
                mark: Mark::Dot,
                role: Role::Warning,
            }
        } else {
            UNKNOWN
        })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Theme {
    depth: Depth,
    ascii: bool,
}

struct Shade {
    rgb: u32,
    indexed: u8,
    named: Option<Color>,
}

const BACKGROUND: Shade = Shade {
    rgb: 0x1e1e2e,
    indexed: 235,
    named: None,
};
const TEXT: Shade = Shade {
    rgb: 0xcdd6f4,
    indexed: 189,
    named: None,
};
const DIM: Shade = Shade {
    rgb: 0x7f849c,
    indexed: 103,
    named: None,
};
const BORDER: Shade = Shade {
    rgb: 0x45475a,
    indexed: 239,
    named: None,
};
const ACCENT: Shade = Shade {
    rgb: 0x89b4fa,
    indexed: 111,
    named: Some(Color::Cyan),
};
const GOOD: Shade = Shade {
    rgb: 0xa6e3a1,
    indexed: 151,
    named: Some(Color::Green),
};
const WARNING: Shade = Shade {
    rgb: 0xf9e2af,
    indexed: 223,
    named: Some(Color::Yellow),
};
const BAD: Shade = Shade {
    rgb: 0xf38ba8,
    indexed: 211,
    named: Some(Color::Red),
};
const SURFACE: Shade = Shade {
    rgb: 0x313244,
    indexed: 237,
    named: Some(Color::DarkGray),
};

impl Theme {
    pub fn new(depth: Depth) -> Theme {
        Theme {
            depth,
            ascii: false,
        }
    }

    pub fn with_ascii(self, ascii: bool) -> Theme {
        Theme { ascii, ..self }
    }

    pub fn glyph(self, mark: Mark) -> &'static str {
        match (mark, self.ascii) {
            (Mark::Dot, false) => "●",
            (Mark::Hollow, false) => "○",
            (Mark::Triangle, false) => "▲",
            (Mark::Dot, true) => "*",
            (Mark::Hollow, true) => "o",
            (Mark::Triangle, true) => "^",
        }
    }

    pub fn role(self, role: Role) -> Style {
        match role {
            Role::Good => self.good(),
            Role::Warning => self.warning(),
            Role::Bad => self.bad(),
            Role::Dim => self.dim(),
        }
    }

    pub fn marked(self, word: &str, text: impl Into<String>) -> Vec<Span<'static>> {
        let State { mark, role } = state(word);
        let style = self.role(role);
        vec![
            Span::styled(format!("{} ", self.glyph(mark)), style),
            Span::styled(text.into(), style),
        ]
    }

    fn color(self, shade: &Shade) -> Option<Color> {
        match self.depth {
            Depth::TrueColor => Some(Color::from_u32(shade.rgb)),
            Depth::Ansi256 => Some(Color::Indexed(shade.indexed)),
            Depth::Ansi16 => shade.named,
            Depth::NoColor => None,
        }
    }

    fn fg(self, shade: &Shade) -> Style {
        self.color(shade)
            .map_or(Style::new(), |color| Style::new().fg(color))
    }

    fn fg_or_dim(self, shade: &Shade) -> Style {
        self.color(shade)
            .map_or(Style::new().add_modifier(Modifier::DIM), |color| {
                Style::new().fg(color)
            })
    }

    pub fn background(self) -> Style {
        self.color(&BACKGROUND)
            .map_or(Style::new(), |color| Style::new().bg(color))
    }

    pub fn text(self) -> Style {
        self.fg(&TEXT)
    }

    pub fn base(self) -> Style {
        self.text().patch(self.background())
    }

    pub fn dim(self) -> Style {
        self.fg_or_dim(&DIM)
    }

    pub fn border(self) -> Style {
        self.fg_or_dim(&BORDER)
    }

    pub fn accent(self) -> Style {
        self.fg(&ACCENT)
    }

    pub fn good(self) -> Style {
        self.fg(&GOOD)
    }

    pub fn warning(self) -> Style {
        self.fg(&WARNING)
    }

    pub fn bad(self) -> Style {
        self.fg(&BAD)
    }

    fn surface(self) -> Option<Color> {
        self.color(&SURFACE)
    }

    pub fn selected_row(self) -> Style {
        let bold = Style::new().add_modifier(Modifier::BOLD);
        match self.surface() {
            Some(surface) => bold.bg(surface),
            None => bold.add_modifier(Modifier::REVERSED),
        }
    }

    pub fn open_workbench(self) -> Style {
        self.accent().add_modifier(Modifier::BOLD)
    }

    pub fn filled(self) -> Style {
        match self.color(&ACCENT) {
            Some(accent) => self.fg(&BACKGROUND).bg(accent).add_modifier(Modifier::BOLD),
            None => Style::new().add_modifier(Modifier::REVERSED),
        }
    }

    pub fn block(self) -> Style {
        self.surface()
            .map_or(Style::new(), |surface| Style::new().bg(surface))
    }

    pub fn open_tab(self) -> Style {
        self.open_workbench().add_modifier(Modifier::UNDERLINED)
    }

    pub fn focused_border(self) -> Style {
        self.focused_title()
    }

    pub fn focused_title(self) -> Style {
        self.accent()
            .add_modifier(Modifier::BOLD)
            .remove_modifier(Modifier::DIM)
    }

    pub fn title(self) -> Style {
        self.text().remove_modifier(Modifier::DIM)
    }

    pub fn table_header(self) -> Style {
        self.dim().add_modifier(Modifier::BOLD)
    }

    pub fn key(self) -> Style {
        self.accent().add_modifier(Modifier::BOLD)
    }

    pub fn key_label(self) -> Style {
        self.dim()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEPTHS: [Depth; 4] = [
        Depth::TrueColor,
        Depth::Ansi256,
        Depth::Ansi16,
        Depth::NoColor,
    ];

    #[test]
    fn a_set_no_color_wins_over_every_other_variable() {
        assert_eq!(
            depth(Some("1"), Some("truecolor"), Some("xterm-256color")),
            Depth::NoColor
        );
    }

    #[test]
    fn an_empty_no_color_is_not_set() {
        assert_eq!(depth(Some(""), Some("truecolor"), None), Depth::TrueColor);
    }

    #[test]
    fn colorterm_truecolor_or_24bit_gives_full_colour_before_term() {
        for colorterm in ["truecolor", "24bit"] {
            assert_eq!(
                depth(None, Some(colorterm), Some("xterm-256color")),
                Depth::TrueColor
            );
        }
    }

    #[test]
    fn a_term_with_256color_gives_256_colours() {
        assert_eq!(
            depth(None, Some("yes"), Some("xterm-256color")),
            Depth::Ansi256
        );
        assert_eq!(depth(None, None, Some("screen-256color")), Depth::Ansi256);
    }

    #[test]
    fn anything_else_gives_16_colours() {
        assert_eq!(depth(None, None, None), Depth::Ansi16);
        assert_eq!(depth(None, None, Some("xterm")), Depth::Ansi16);
    }

    fn fg(color: Color) -> Style {
        Style::new().fg(color)
    }

    #[test]
    fn full_colour_gives_the_values_of_look_a() {
        let theme = Theme::new(Depth::TrueColor);
        assert_eq!(
            theme.background(),
            Style::new().bg(Color::Rgb(0x1e, 0x1e, 0x2e))
        );
        assert_eq!(theme.text(), fg(Color::Rgb(0xcd, 0xd6, 0xf4)));
        assert_eq!(theme.dim(), fg(Color::Rgb(0x7f, 0x84, 0x9c)));
        assert_eq!(theme.border(), fg(Color::Rgb(0x45, 0x47, 0x5a)));
        assert_eq!(theme.accent(), fg(Color::Rgb(0x89, 0xb4, 0xfa)));
        assert_eq!(theme.good(), fg(Color::Rgb(0xa6, 0xe3, 0xa1)));
        assert_eq!(theme.warning(), fg(Color::Rgb(0xf9, 0xe2, 0xaf)));
        assert_eq!(theme.bad(), fg(Color::Rgb(0xf3, 0x8b, 0xa8)));
        assert_eq!(theme.surface(), Some(Color::Rgb(0x31, 0x32, 0x44)));
    }

    #[test]
    fn colours_256_give_the_nearest_indexed_colours() {
        let theme = Theme::new(Depth::Ansi256);
        assert_eq!(theme.background(), Style::new().bg(Color::Indexed(235)));
        assert_eq!(theme.text(), fg(Color::Indexed(189)));
        assert_eq!(theme.dim(), fg(Color::Indexed(103)));
        assert_eq!(theme.border(), fg(Color::Indexed(239)));
        assert_eq!(theme.accent(), fg(Color::Indexed(111)));
        assert_eq!(theme.good(), fg(Color::Indexed(151)));
        assert_eq!(theme.warning(), fg(Color::Indexed(223)));
        assert_eq!(theme.bad(), fg(Color::Indexed(211)));
        assert_eq!(theme.surface(), Some(Color::Indexed(237)));
    }

    #[test]
    fn colours_16_keep_the_terminal_background_and_text_and_dim_by_the_modifier() {
        let theme = Theme::new(Depth::Ansi16);
        let dim = Style::new().add_modifier(Modifier::DIM);
        assert_eq!(theme.background(), Style::new());
        assert_eq!(theme.text(), Style::new());
        assert_eq!(theme.dim(), dim);
        assert_eq!(theme.border(), dim);
        assert_eq!(theme.accent(), fg(Color::Cyan));
        assert_eq!(theme.good(), fg(Color::Green));
        assert_eq!(theme.warning(), fg(Color::Yellow));
        assert_eq!(theme.bad(), fg(Color::Red));
        assert_eq!(theme.surface(), Some(Color::DarkGray));
    }

    #[test]
    fn no_colour_names_no_colour_and_dims_by_the_modifier() {
        let theme = Theme::new(Depth::NoColor);
        let dim = Style::new().add_modifier(Modifier::DIM);
        for plain in [
            theme.background(),
            theme.text(),
            theme.accent(),
            theme.good(),
            theme.warning(),
            theme.bad(),
        ] {
            assert_eq!(plain, Style::new());
        }
        assert_eq!(theme.dim(), dim);
        assert_eq!(theme.border(), dim);
        assert_eq!(theme.surface(), None);
    }

    #[test]
    fn the_composed_styles_follow_the_contract_in_every_depth() {
        let bold = Modifier::BOLD;
        for depth in DEPTHS {
            let theme = Theme::new(depth);
            let focused = theme
                .accent()
                .add_modifier(bold)
                .remove_modifier(Modifier::DIM);
            assert_eq!(theme.focused_border(), focused);
            assert_eq!(theme.focused_title(), focused);
            assert_eq!(theme.title(), theme.text().remove_modifier(Modifier::DIM));
            assert_eq!(theme.open_workbench(), theme.accent().add_modifier(bold));
            assert_eq!(
                theme.open_tab(),
                theme.accent().add_modifier(bold | Modifier::UNDERLINED)
            );
            assert_eq!(theme.table_header(), theme.dim().add_modifier(bold));
            assert_eq!(theme.key(), theme.accent().add_modifier(bold));
            assert_eq!(theme.key_label(), theme.dim());
            let selected = theme.selected_row();
            assert!(selected.add_modifier.contains(bold), "{depth:?}");
            match theme.surface() {
                Some(surface) => assert_eq!(selected.bg, Some(surface), "{depth:?}"),
                None => assert!(selected.add_modifier.contains(Modifier::REVERSED)),
            }
        }
    }

    #[test]
    fn a_selected_row_the_open_tab_and_the_open_workbench_differ_in_every_depth() {
        for depth in DEPTHS {
            let theme = Theme::new(depth);
            let (row, tab, bench) = (
                theme.selected_row(),
                theme.open_tab(),
                theme.open_workbench(),
            );
            assert_ne!(row, tab, "{depth:?}");
            assert_ne!(row, bench, "{depth:?}");
            assert_ne!(tab, bench, "{depth:?}");
            for other in [row, tab, bench, theme.block()] {
                assert_ne!(theme.filled(), other, "{depth:?}");
            }
        }
    }

    #[test]
    fn filled_is_the_accent_behind_the_text_or_reversed_without_colour() {
        let full = Theme::new(Depth::TrueColor);
        assert_eq!(full.filled().bg, Some(Color::Rgb(0x89, 0xb4, 0xfa)));
        assert_eq!(full.filled().fg, Some(Color::Rgb(0x1e, 0x1e, 0x2e)));
        assert_eq!(Theme::new(Depth::Ansi16).filled().bg, Some(Color::Cyan));
        assert_eq!(
            Theme::new(Depth::NoColor).filled(),
            Style::new().add_modifier(Modifier::REVERSED)
        );
        assert_eq!(full.block(), Style::new().bg(Color::Rgb(0x31, 0x32, 0x44)));
        assert_eq!(Theme::new(Depth::NoColor).block(), Style::new());
    }

    #[test]
    fn the_first_set_locale_variable_decides_utf8() {
        assert!(utf8(None, None, Some("en_US.UTF-8")));
        assert!(utf8(None, Some("C.utf8"), Some("C")));
        assert!(!utf8(Some("C"), Some("en_US.UTF-8"), None));
        assert!(utf8(Some(""), None, Some("de_DE.UTF-8")));
        assert!(!utf8(None, None, Some("POSIX")));
        assert!(!utf8(None, None, None));
    }

    #[test]
    fn good_warning_and_bad_are_filled_dots_unknown_is_hollow_and_an_alert_a_triangle() {
        let of = |word| {
            let State { mark, role } = state(word);
            (mark, role)
        };
        assert_eq!(of("ok"), (Mark::Dot, Role::Good));
        assert_eq!(of("established"), (Mark::Dot, Role::Good));
        assert_eq!(of("degraded"), (Mark::Dot, Role::Warning));
        assert_eq!(of("http 503"), (Mark::Dot, Role::Warning));
        assert_eq!(of("down"), (Mark::Dot, Role::Bad));
        assert_eq!(of("firing"), (Mark::Triangle, Role::Bad));
        assert_eq!(of("critical"), (Mark::Triangle, Role::Bad));
        assert_eq!(of("warning"), (Mark::Triangle, Role::Warning));
        assert_eq!(of("silenced"), (Mark::Triangle, Role::Dim));
        for unknown in ["?", "—", "something new", ""] {
            assert_eq!(of(unknown), (Mark::Hollow, Role::Dim), "{unknown:?}");
        }
    }

    #[test]
    fn every_word_of_the_table_is_written_once() {
        let mut words: Vec<&str> = STATES.iter().map(|(word, ..)| *word).collect();
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), STATES.len());
    }

    #[test]
    fn a_marked_state_is_its_mark_and_its_text_in_the_role_style() {
        let theme = Theme::new(Depth::Ansi16);
        assert_eq!(
            theme.marked("down", "down"),
            [
                Span::styled("● ", fg(Color::Red)),
                Span::styled("down", fg(Color::Red))
            ]
        );
        let dim = Style::new().add_modifier(Modifier::DIM);
        assert_eq!(
            theme.with_ascii(true).marked("?", "?"),
            [Span::styled("o ", dim), Span::styled("?", dim)]
        );
    }

    #[test]
    fn ascii_marks_are_plain_ascii_and_differ_from_each_other() {
        let theme = Theme::new(Depth::Ansi16).with_ascii(true);
        let marks = [Mark::Dot, Mark::Hollow, Mark::Triangle].map(|mark| theme.glyph(mark));
        assert!(marks.iter().all(|mark| mark.is_ascii()), "{marks:?}");
        assert_eq!(marks, ["*", "o", "^"]);
        let utf8 = Theme::new(Depth::Ansi16);
        assert_eq!(
            [Mark::Dot, Mark::Hollow, Mark::Triangle].map(|mark| utf8.glyph(mark)),
            ["●", "○", "▲"]
        );
    }

    #[test]
    fn each_role_is_its_theme_style() {
        let theme = Theme::new(Depth::TrueColor);
        assert_eq!(theme.role(Role::Good), theme.good());
        assert_eq!(theme.role(Role::Warning), theme.warning());
        assert_eq!(theme.role(Role::Bad), theme.bad());
        assert_eq!(theme.role(Role::Dim), theme.dim());
    }

    #[test]
    fn a_focused_border_differs_from_a_border_in_every_depth() {
        for depth in DEPTHS {
            let theme = Theme::new(depth);
            assert_ne!(theme.focused_border(), theme.border(), "{depth:?}");
        }
    }
}
