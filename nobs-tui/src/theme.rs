use ratatui::style::{Color, Modifier, Style};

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Theme {
    depth: Depth,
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
        Theme { depth }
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

    pub fn surface(self) -> Option<Color> {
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
        }
    }

    #[test]
    fn a_focused_border_differs_from_a_border_in_every_depth() {
        for depth in DEPTHS {
            let theme = Theme::new(depth);
            assert_ne!(theme.focused_border(), theme.border(), "{depth:?}");
        }
    }
}
