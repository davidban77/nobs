use nobs_core::look::{self, Named, Shade, ACCENT, BACKGROUND, BORDER, SURFACE, TEXT};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

pub use nobs_core::look::{depth, emoji_on, state, utf8, Depth, Emoji, Mark, Role, State};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Theme {
    depth: Depth,
    ascii: bool,
    emoji: bool,
}

impl Theme {
    pub fn new(depth: Depth) -> Theme {
        Theme {
            depth,
            ascii: false,
            emoji: false,
        }
    }

    pub fn with_ascii(self, ascii: bool) -> Theme {
        Theme { ascii, ..self }
    }

    pub fn with_emoji(self, emoji: bool) -> Theme {
        Theme { emoji, ..self }
    }

    pub fn emoji(self, which: Emoji) -> Option<&'static str> {
        (self.emoji && !self.ascii).then(|| look::emoji(which))
    }

    pub fn ascii(self) -> bool {
        self.ascii
    }

    pub fn glyph(self, mark: Mark) -> &'static str {
        look::glyph(mark, self.ascii)
    }

    pub fn role(self, role: Role) -> Style {
        match role {
            Role::Dim => self.fg_or_dim(look::shade(role)),
            _ => self.fg(look::shade(role)),
        }
    }

    pub fn marked(self, word: &str, text: impl Into<String>) -> Vec<Span<'static>> {
        let text = text.into();
        if text == "—" {
            return vec![Span::styled(text, self.dim())];
        }
        let State { mark, role } = state(word);
        let style = self.role(role);
        vec![
            Span::styled(format!("{} ", self.glyph(mark)), style),
            Span::styled(text, style),
        ]
    }

    fn color(self, shade: &Shade) -> Option<Color> {
        match self.depth {
            Depth::TrueColor => Some(Color::from_u32(shade.rgb)),
            Depth::Ansi256 => Some(Color::Indexed(shade.indexed)),
            Depth::Ansi16 => shade.named.map(named),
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
        self.role(Role::Dim)
    }

    pub fn border(self) -> Style {
        self.fg_or_dim(&BORDER)
    }

    pub fn accent(self) -> Style {
        self.fg(&ACCENT)
    }

    pub fn good(self) -> Style {
        self.role(Role::Good)
    }

    pub fn warning(self) -> Style {
        self.role(Role::Warning)
    }

    pub fn bad(self) -> Style {
        self.role(Role::Bad)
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
        self.accent()
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
    }

    pub fn filled(self) -> Style {
        match self.color(&ACCENT) {
            Some(accent) => self.fg(&BACKGROUND).bg(accent).add_modifier(Modifier::BOLD),
            None => Style::new().add_modifier(Modifier::REVERSED),
        }
    }

    pub fn chip(self, role: Role) -> Style {
        let tint = self
            .color(look::tint(role))
            .filter(|_| self.depth != Depth::Ansi16);
        match (self.color(look::shade(role)), tint) {
            (Some(color), Some(tint)) => Style::new().fg(color).bg(tint),
            (Some(color), None) => self.fg(&BACKGROUND).bg(color),
            (None, _) => Style::new().add_modifier(Modifier::REVERSED),
        }
    }

    pub fn attention(self, role: Role) -> Style {
        self.color(look::tint(role))
            .map_or(self.chip(role), |tint| Style::new().bg(tint))
    }

    pub fn heading(self) -> Style {
        self.title().add_modifier(Modifier::BOLD)
    }

    pub fn block(self) -> Style {
        self.surface()
            .map_or(Style::new(), |surface| Style::new().bg(surface))
    }

    pub fn open_tab(self) -> Style {
        self.filled()
    }

    pub fn open_tab_ends(self) -> (&'static str, &'static str) {
        if self.ascii || self.depth == Depth::NoColor {
            ("[", "]")
        } else {
            (" ", " ")
        }
    }

    pub fn count(self) -> Style {
        self.accent()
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

fn named(named: Named) -> Color {
    match named {
        Named::Cyan => Color::Cyan,
        Named::Green => Color::Green,
        Named::Yellow => Color::Yellow,
        Named::Red => Color::Red,
        Named::DarkGray => Color::DarkGray,
    }
}

pub fn text_width(text: &str) -> usize {
    Span::raw(text).width()
}

pub fn fitting(text: &str, width: usize) -> &str {
    let mut used = 0;
    let end = text
        .char_indices()
        .find_map(|(at, letter)| {
            used += text_width(letter.encode_utf8(&mut [0; 4]));
            (used > width).then_some(at)
        })
        .unwrap_or(text.len());
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_character_is_two_cells_and_is_never_split_by_fitting() {
        assert_eq!(text_width("🔥 ab"), 5);
        assert_eq!(text_width("日本"), 4);
        assert_eq!(fitting("日本語", 5), "日本");
        assert_eq!(fitting("日本語", 1), "");
        assert_eq!(fitting("abc", 9), "abc");
    }

    const DEPTHS: [Depth; 4] = [
        Depth::TrueColor,
        Depth::Ansi256,
        Depth::Ansi16,
        Depth::NoColor,
    ];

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
            assert_eq!(
                theme.open_workbench(),
                theme.accent().add_modifier(bold | Modifier::UNDERLINED)
            );
            assert_eq!(theme.open_tab(), theme.filled());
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
            for other in [row, bench, theme.block()] {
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
    fn a_chip_is_its_role_on_its_tint_solid_in_16_colours_or_reversed_without_colour() {
        let full = Theme::new(Depth::TrueColor);
        assert_eq!(full.chip(Role::Bad).fg, Some(Color::Rgb(0xf3, 0x8b, 0xa8)));
        assert_eq!(full.chip(Role::Bad).bg, Some(Color::Rgb(0x3b, 0x23, 0x30)));
        assert_eq!(
            Theme::new(Depth::Ansi256).chip(Role::Warning).bg,
            Some(Color::Indexed(58))
        );
        assert_eq!(
            Theme::new(Depth::Ansi16).chip(Role::Warning).bg,
            Some(Color::Yellow)
        );
        assert_eq!(
            Theme::new(Depth::NoColor).chip(Role::Bad),
            Style::new().add_modifier(Modifier::REVERSED)
        );
    }

    #[test]
    fn an_attention_row_is_the_dark_tint_of_its_role_or_its_chip_without_one() {
        let full = Theme::new(Depth::TrueColor);
        assert_eq!(
            full.attention(Role::Bad),
            Style::new().bg(Color::Rgb(0x3b, 0x23, 0x30))
        );
        assert_eq!(
            full.attention(Role::Warning),
            Style::new().bg(Color::Rgb(0x3d, 0x36, 0x26))
        );
        let sixteen = Theme::new(Depth::Ansi16);
        assert_eq!(sixteen.attention(Role::Bad), sixteen.chip(Role::Bad));
    }

    #[test]
    fn a_heading_is_bold_text() {
        for depth in DEPTHS {
            let theme = Theme::new(depth);
            assert_eq!(theme.heading(), theme.title().add_modifier(Modifier::BOLD));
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
