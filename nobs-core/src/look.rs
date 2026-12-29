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

pub fn links_on(terminal: bool, no_color: Option<&str>, term: Option<&str>) -> bool {
    terminal && depth(no_color, None, term) != Depth::NoColor && term != Some("dumb")
}

pub fn link(url: &str, text: &str) -> String {
    let clean = |text: &str| -> String { text.chars().filter(|c| !c.is_control()).collect() };
    format!("\x1b]8;;{}\x1b\\{}\x1b]8;;\x1b\\", clean(url), clean(text))
}

pub fn emoji_on(nobs_emoji: Option<&str>) -> bool {
    nobs_emoji != Some("0")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Emoji {
    Firing,
    Maintenance,
}

pub fn emoji(which: Emoji) -> &'static str {
    match which {
        Emoji::Firing => "🔥",
        Emoji::Maintenance => "🔧",
    }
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
    Tick,
    Cross,
    Step,
    Bar,
    Thumb,
    Earlier,
    Failed,
}

pub fn glyph(mark: Mark, ascii: bool) -> &'static str {
    match (mark, ascii) {
        (Mark::Dot, false) => "●",
        (Mark::Hollow, false) => "○",
        (Mark::Triangle, false) => "▲",
        (Mark::Tick, false) => "✓",
        (Mark::Cross, false) => "✗",
        (Mark::Dot, true) => "*",
        (Mark::Hollow, true) => "o",
        (Mark::Triangle, true) => "^",
        (Mark::Tick, true) => "+",
        (Mark::Cross, true) => "x",
        (Mark::Step, false) => "›",
        (Mark::Step, true) => ">",
        (Mark::Bar, false) => "▌",
        (Mark::Bar, true) => ">",
        (Mark::Thumb, false) => "█",
        (Mark::Thumb, true) => "#",
        (Mark::Earlier, false) => "‹",
        (Mark::Earlier, true) => "<",
        (Mark::Failed, _) => "!",
    }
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

const STATES: [(&str, Mark, Role); 34] = [
    ("ok", Mark::Dot, Role::Good),
    ("up", Mark::Dot, Role::Good),
    ("running", Mark::Dot, Role::Good),
    ("established", Mark::Dot, Role::Good),
    ("in sync", Mark::Dot, Role::Good),
    ("warn", Mark::Dot, Role::Warning),
    ("degraded", Mark::Dot, Role::Warning),
    ("drift", Mark::Dot, Role::Warning),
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
    ("refused", Mark::Dot, Role::Bad),
    ("firing", Mark::Triangle, Role::Bad),
    ("critical", Mark::Triangle, Role::Bad),
    ("warning", Mark::Triangle, Role::Warning),
    ("unprocessed", Mark::Triangle, Role::Warning),
    ("silenced", Mark::Triangle, Role::Dim),
    ("inhibited", Mark::Triangle, Role::Dim),
    ("finished", Mark::Hollow, Role::Dim),
    ("stopped", Mark::Hollow, Role::Dim),
    ("created", Mark::Hollow, Role::Dim),
    ("unknown", Mark::Hollow, Role::Dim),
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
pub enum Named {
    Cyan,
    Green,
    Yellow,
    Red,
    DarkGray,
}

impl Named {
    fn sgr(self) -> u8 {
        match self {
            Named::Red => 31,
            Named::Green => 32,
            Named::Yellow => 33,
            Named::Cyan => 36,
            Named::DarkGray => 90,
        }
    }
}

pub struct Shade {
    pub rgb: u32,
    pub indexed: u8,
    pub named: Option<Named>,
}

pub const BACKGROUND: Shade = Shade {
    rgb: 0x1e1e2e,
    indexed: 235,
    named: None,
};
pub const TEXT: Shade = Shade {
    rgb: 0xcdd6f4,
    indexed: 189,
    named: None,
};
pub const DIM: Shade = Shade {
    rgb: 0x7f849c,
    indexed: 103,
    named: None,
};
pub const BORDER: Shade = Shade {
    rgb: 0x45475a,
    indexed: 239,
    named: None,
};
pub const ACCENT: Shade = Shade {
    rgb: 0x89b4fa,
    indexed: 111,
    named: Some(Named::Cyan),
};
pub const GOOD: Shade = Shade {
    rgb: 0xa6e3a1,
    indexed: 151,
    named: Some(Named::Green),
};
pub const WARNING: Shade = Shade {
    rgb: 0xf9e2af,
    indexed: 223,
    named: Some(Named::Yellow),
};
pub const BAD: Shade = Shade {
    rgb: 0xf38ba8,
    indexed: 211,
    named: Some(Named::Red),
};
pub const SURFACE: Shade = Shade {
    rgb: 0x313244,
    indexed: 237,
    named: Some(Named::DarkGray),
};

pub const WARNING_TINT: Shade = Shade {
    rgb: 0x3d3626,
    indexed: 58,
    named: None,
};
pub const BAD_TINT: Shade = Shade {
    rgb: 0x3b2330,
    indexed: 52,
    named: None,
};

pub const RESET: &str = "\x1b[0m";
pub const BOLD: &str = "\x1b[1m";
pub const FAINT: &str = "\x1b[2m";

pub fn sgr(shade: &Shade, depth: Depth) -> String {
    let [_, red, green, blue] = shade.rgb.to_be_bytes();
    match depth {
        Depth::TrueColor => format!("\x1b[38;2;{red};{green};{blue}m"),
        Depth::Ansi256 => format!("\x1b[38;5;{}m", shade.indexed),
        Depth::Ansi16 => shade
            .named
            .map_or(String::new(), |named| format!("\x1b[{}m", named.sgr())),
        Depth::NoColor => String::new(),
    }
}

pub fn sgr_or_faint(shade: &Shade, depth: Depth) -> String {
    match sgr(shade, depth) {
        code if code.is_empty() && depth != Depth::NoColor => FAINT.to_string(),
        code => code,
    }
}

pub fn shade(role: Role) -> &'static Shade {
    match role {
        Role::Good => &GOOD,
        Role::Warning => &WARNING,
        Role::Bad => &BAD,
        Role::Dim => &DIM,
    }
}

pub fn tint(role: Role) -> &'static Shade {
    match role {
        Role::Warning => &WARNING_TINT,
        Role::Bad => &BAD_TINT,
        Role::Good | Role::Dim => &SURFACE,
    }
}

pub fn role_sgr(role: Role, depth: Depth) -> String {
    sgr_or_faint(shade(role), depth)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARKS: [Mark; 6] = [
        Mark::Dot,
        Mark::Hollow,
        Mark::Triangle,
        Mark::Tick,
        Mark::Cross,
        Mark::Step,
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
    fn links_need_a_terminal_without_no_color_that_is_not_dumb() {
        assert!(links_on(true, None, Some("xterm-256color")));
        assert!(links_on(true, Some(""), None));
        assert!(!links_on(false, None, Some("xterm")));
        assert!(!links_on(true, Some("1"), Some("xterm")));
        assert!(!links_on(true, None, Some("dumb")));
    }

    #[test]
    fn a_link_drops_control_characters_from_its_address_and_its_text() {
        assert_eq!(
            link("u\x1b]8;;\x07\nv", "a\x1b]8;;x\x07b"),
            "\x1b]8;;u]8;;v\x1b\\a]8;;xb\x1b]8;;\x1b\\"
        );
    }

    #[test]
    fn emoji_are_on_unless_nobs_emoji_is_0() {
        assert!(emoji_on(None));
        assert!(emoji_on(Some("1")));
        assert!(!emoji_on(Some("0")));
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
    fn ascii_marks_are_plain_ascii_and_every_mark_differs_from_the_others() {
        for ascii in [true, false] {
            let mut glyphs = MARKS.map(|mark| glyph(mark, ascii)).to_vec();
            if ascii {
                assert!(glyphs.iter().all(|glyph| glyph.is_ascii()), "{glyphs:?}");
            }
            glyphs.sort_unstable();
            glyphs.dedup();
            assert_eq!(glyphs.len(), MARKS.len(), "ascii {ascii}");
        }
        assert_eq!(
            MARKS.map(|mark| glyph(mark, false)),
            ["●", "○", "▲", "✓", "✗", "›"]
        );
        assert_eq!(
            MARKS.map(|mark| glyph(mark, true)),
            ["*", "o", "^", "+", "x", ">"]
        );
    }

    #[test]
    fn a_role_starts_with_its_colour_in_every_depth() {
        assert_eq!(
            role_sgr(Role::Bad, Depth::TrueColor),
            "\x1b[38;2;243;139;168m"
        );
        assert_eq!(role_sgr(Role::Bad, Depth::Ansi256), "\x1b[38;5;211m");
        assert_eq!(role_sgr(Role::Bad, Depth::Ansi16), "\x1b[31m");
        assert_eq!(role_sgr(Role::Bad, Depth::NoColor), "");
        assert_eq!(role_sgr(Role::Good, Depth::Ansi16), "\x1b[32m");
        assert_eq!(role_sgr(Role::Warning, Depth::Ansi16), "\x1b[33m");
    }

    #[test]
    fn dim_without_a_colour_of_its_own_is_faint_except_without_colour() {
        assert_eq!(role_sgr(Role::Dim, Depth::Ansi16), FAINT);
        assert_eq!(role_sgr(Role::Dim, Depth::Ansi256), "\x1b[38;5;103m");
        assert_eq!(role_sgr(Role::Dim, Depth::NoColor), "");
        assert_eq!(sgr_or_faint(&BORDER, Depth::Ansi16), FAINT);
    }
}
